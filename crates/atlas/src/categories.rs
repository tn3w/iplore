// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::LazyLock,
};

use crate::{
    output::Link,
    world::{Autonomous, Notes, Summary, Website, World, operators},
};

const HOSTS_WEBSITES: usize = 1000;
const LARGE_TRANSIT: u64 = 1000;
const LARGE_ACCESS: u64 = 1_000_000;

pub struct Service {
    pub id: String,
    pub name: &'static str,
    pub purpose: &'static str,
    pub website: &'static str,
    pub company: &'static str,
    /// of the company in Wikidata, or empty
    pub item: &'static str,
    pub description: &'static str,
    tokens: &'static str,
}

/// What a provider of addresses offers, and who runs it.
pub struct Brand {
    pub purpose: &'static str,
    pub website: &'static str,
    pub company: &'static str,
    /// of the company in Wikidata, or empty
    pub item: &'static str,
}

static BRANDS: LazyLock<HashMap<&str, Brand>> = LazyLock::new(|| {
    let rows = include_str!("providers.tsv").lines().map(|row| {
        let fields: Vec<&str> = row.split('\t').collect();
        let &[name, purpose, website, company, item] = &fields[..] else {
            panic!("a provider needs five fields: {row}");
        };
        (name, Brand { purpose, website, company, item })
    });
    rows.collect()
});

impl Brand {
    pub fn known(name: &str) -> Option<&'static Self> {
        BRANDS.get(name)
    }

    pub fn owner(&self) -> &'static str {
        if self.item.is_empty() { self.website } else { self.item }
    }
}

static SERVICES: LazyLock<Vec<Service>> = LazyLock::new(|| {
    let rows = include_str!("services.tsv").lines().map(|row| {
        let fields: Vec<&str> = row.split('\t').collect();
        let &[name, purpose, tokens, website, company, item, description] = &fields[..]
        else {
            panic!("a service needs seven fields: {row}");
        };
        let id = name.to_lowercase().replace([' ', '.'], "-");
        Service { id, name, purpose, website, company, item, description, tokens }
    });
    rows.collect()
});

static TOKENS: LazyLock<HashMap<&str, &Service>> = LazyLock::new(|| {
    let services = SERVICES.iter();
    services.flat_map(|it| it.tokens.split(',').map(move |token| (token, it))).collect()
});

impl Service {
    pub fn known(token: &str) -> Option<&'static Self> {
        TOKENS.get(token).or_else(|| TOKENS.get(without_random_ending(token)?)).copied()
    }

    pub fn link(&self) -> Link {
        Link::new("service", &self.id, self.name, "").with("purpose", self.purpose)
    }
}

fn without_random_ending(token: &str) -> Option<&str> {
    const WORD: &str = "verification";
    Some(&token[..token.rfind(WORD)? + WORD.len()])
}

#[derive(Default)]
pub struct Members {
    pub networks: HashMap<u32, u64>,
    pub companies: Vec<(u64, Link)>,
}

#[derive(Default)]
pub struct Categories {
    pub members: BTreeMap<String, Members>,
}

impl Categories {
    pub fn add_network(&mut self, categories: &[String], asn: u32, addresses: u64) {
        for category in categories {
            let members = self.members.entry(category.clone()).or_default();
            members.networks.insert(asn, addresses);
        }
    }

    pub fn add_company(&mut self, categories: &[String], addresses: u64, company: &Link) {
        for category in categories {
            let members = self.members.entry(category.clone()).or_default();
            members.companies.push((addresses, company.clone()));
        }
    }
}

impl World {
    pub fn network_categories(&self, asn: u32, network: &Autonomous) -> Vec<String> {
        let summary = &network.summary;
        let is_mostly = |count: u64| count > 0 && count * 2 >= summary.addresses;
        let rpki: BTreeSet<&str> =
            network.prefixes.iter().map(|it| self.routes.rpki(*it, asn)).collect();
        let is_contested =
            network.prefixes.iter().any(|it| self.routes.origins[it].len() > 1);
        let has_v4 = network.prefixes.iter().any(|prefix| prefix.is_v4());
        let has_v6 = network.prefixes.iter().any(|prefix| !prefix.is_v4());
        let users =
            self.users.networks.get(&asn).map_or(network.users, |users| users.total);
        let service =
            |name: &str| summary.services.iter().any(|(known, _)| *known == name);
        let cone = network.operator["cone"].as_u64().unwrap_or(0);

        let found = [
            ("tier_1", network.operator["tier"] == 1),
            ("large_transit", cone >= LARGE_TRANSIT),
            ("large_access", users >= LARGE_ACCESS),
            ("edge", network.customers.is_empty() && !network.prefixes.is_empty()),
            ("multihomed", network.providers.len() > 1),
            ("anycast", is_mostly(summary.anycast)),
            ("web_hosting", network.websites.total >= HOSTS_WEBSITES),
            ("tor_exits", service("tor_exit_node")),
            ("vpn_exits", service("anonymous_vpn")),
            ("proxies", service("residential_proxy") || service("public_proxy")),
            ("risky", is_mostly(summary.risky)),
            ("ipv6", has_v6),
            ("ipv6_only", has_v6 && !has_v4),
            ("fully_signed", rpki.len() == 1 && rpki.contains("valid")),
            ("invalid_routes", rpki.contains("invalid")),
            ("contested_routes", is_contested),
            ("authorised_upstreams", self.upstream_permits.contains_key(&asn)),
            ("unannounced", network.prefixes.is_empty() && summary.addresses == 0),
        ];
        let kind = network.operator["category"].as_str().filter(|kind| !kind.is_empty());
        named(kind, &found)
    }

    pub fn website_categories(&self, website: &Website) -> Vec<String> {
        let networks: BTreeSet<u32> =
            website.addresses.iter().filter_map(|ip| self.routes.origin(*ip)).collect();
        let hosts: Vec<&Autonomous> =
            networks.iter().filter_map(|asn| self.networks.get(asn)).collect();
        let operator = |field: &str, value: &str| {
            hosts.iter().any(|network| network.operator[field] == value)
        };
        let name_servers = operators(website.name_servers());
        let mail_servers = operators(website.mail_servers());
        let policies = website.policies();
        let action = policies.report_action().to_lowercase();
        let has_v6 = website.addresses.iter().any(|ip| !crate::space::is_v4(*ip));
        let note =
            |is_true: fn(&Notes) -> bool| website.notes.as_deref().is_some_and(is_true);

        let found = [
            ("behind_cdn", operator("category", "cdn")),
            ("own_network", operator("website", &website.name)),
            ("several_networks", networks.len() > 1),
            ("ipv6", has_v6),
            ("own_dns", name_servers.contains(&website.name)),
            ("several_dns_operators", are_several(&name_servers)),
            ("own_mail", mail_servers.contains(&website.name)),
            ("no_mail_server", mail_servers.is_empty() && !website.is_mail_unanswered()),
            ("strict_senders", policies.sender_policy.trim_end().ends_with("-all")),
            ("dmarc_enforced", matches!(&action[..], "quarantine" | "reject")),
            ("dmarc_monitoring", action == "none"),
            ("limited_issuers", !policies.issuers.is_empty()),
            ("signed_dns", policies.is_signed),
            ("disposable_mail", note(|notes| notes.is_disposable)),
            ("blocked_by_ad_blockers", note(|notes| notes.is_blocked)),
            ("runs_a_network", note(|notes| !notes.networks.is_empty())),
        ];
        named(sector(&website.name), &found)
    }
}

struct Industry {
    id: &'static str,
    labels: Vec<&'static str>,
    name_parts: Vec<String>,
    exceptions: Vec<String>,
}

static INDUSTRIES: LazyLock<Vec<Industry>> = LazyLock::new(|| {
    let rows = include_str!("industries.tsv").lines().filter_map(|row| {
        let mut fields = row.split('\t');
        let (id, labels, parts) = (fields.next()?, fields.next()?, fields.next()?);
        let labels = labels.split(',').collect();
        let exceptions = whole_words(fields.next().unwrap_or_default());
        Some(Industry { id, labels, name_parts: whole_words(parts), exceptions })
    });
    rows.collect()
});

fn whole_words(parts: &str) -> Vec<String> {
    let parts = parts.split(',').filter(|part| !part.is_empty());
    parts.map(|part| format!(" {part} ")).collect()
}

pub fn industries(company: &str, labels: &[String]) -> Vec<String> {
    let words = company.split(|letter: char| !letter.is_alphanumeric());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    let name = format!(" {} ", words.join(" ").to_lowercase());
    let labels: Vec<String> = labels.iter().map(|label| label.to_lowercase()).collect();

    let has = |parts: &[String]| parts.iter().any(|part| name.contains(part));

    let found = INDUSTRIES.iter().filter(|industry| {
        let is_labelled =
            labels.iter().any(|label| industry.labels.contains(&&label[..]));
        (has(&industry.name_parts) || is_labelled) && !has(&industry.exceptions)
    });
    found.map(|industry| industry.id.to_string()).collect()
}

pub fn main_service(summary: &Summary) -> &'static str {
    let main = summary.services.iter().find(|(_, count)| count * 2 > summary.addresses);
    main.map_or("", |(service, _)| service)
}

fn named(kind: Option<&str>, found: &[(&str, bool)]) -> Vec<String> {
    let found = found.iter().filter(|(_, is_found)| *is_found).map(|(name, _)| *name);
    kind.into_iter().chain(found).map(String::from).collect()
}

fn are_several(operators: &BTreeSet<String>) -> bool {
    let mut names = operators.iter().filter_map(|domain| domain.split('.').next());
    let first = names.next();
    names.any(|name| Some(name) != first)
}

static SECTORS: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    include_str!("sectors.tsv").lines().filter_map(|row| row.split_once('\t')).collect()
});

fn sector(name: &str) -> Option<&'static str> {
    SECTORS.get(name).copied().or_else(|| sector_of_ending(name))
}

fn sector_of_ending(name: &str) -> Option<&'static str> {
    let mut labels = name.rsplit('.');
    let ending = labels.next()?;
    let second = labels.next().filter(|_| ending.len() == 2 && labels.next().is_some());
    match (ending, second.unwrap_or_default()) {
        ("it", "go") => None,
        ("gov", _)
        | (_, "gov" | "gob" | "gouv" | "gv" | "govt" | "go" | "gub")
        | ("br", "def" | "jus" | "leg" | "mp")
        | ("ca", "gc")
        | ("dz" | "ht", "pol")
        | ("ee", "riik")
        | ("il", "muni")
        | ("in", "nic")
        | ("jp", "lg")
        | ("no", "dep" | "kommune")
        | ("nz", "parliament")
        | ("pk", "gkp" | "gog" | "gok" | "gop" | "gos")
        | ("tr", "bel" | "pol")
        | ("uk", "police")
        | ("us", "nsn") => Some("government"),
        ("edu", _)
        | (_, "edu" | "ac" | "sch" | "k12")
        | ("ao" | "cr" | "jp", "ed")
        | ("bj" | "sn", "univ")
        | ("br", "g12")
        | ("eg", "eun")
        | ("ge" | "in" | "nz" | "za", "school")
        | ("ke" | "tz" | "ug", "sc")
        | ("kr", "es" | "hs" | "kg" | "ms" | "sc")
        | ("no", "fhs" | "vgs")
        | ("tn", "ens")
        | ("ve", "e12") => Some("education"),
        ("mil", _)
        | (_, "mil")
        | ("gi", "mod")
        | ("il", "idf")
        | ("th", "mi")
        | ("tr", "tsk") => Some("military"),
        ("us", _) if name.contains(".k12.") => Some("education"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endings_tell_the_sector() {
        assert_eq!(sector("nasa.gov"), Some("government"));
        assert_eq!(sector("service.gov.uk"), Some("government"));
        assert_eq!(sector("ox.ac.uk"), Some("education"));
        assert_eq!(sector("cra-arc.gc.ca"), Some("government"));
        assert_eq!(sector("lausd.k12.ca.us"), Some("education"));
        for name in ["example.ac", "go.com", "edu.com", "ac.uk", "example.go.it"] {
            assert_eq!(sector(name), None, "{name}");
        }
    }

    #[test]
    fn listed_websites_have_a_sector() {
        assert_eq!(sector("bund.de"), Some("government"));
        assert_eq!(sector("ethz.ch"), Some("education"));
        assert_eq!(sector("bundeswehr.de"), Some("military"));

        let rows: Vec<&str> = include_str!("sectors.tsv").lines().collect();
        assert_eq!(SECTORS.len(), rows.len(), "invalid row or domain twice");
        for (domain, sector) in SECTORS.iter() {
            assert_eq!(store::registrable(domain), Some(*domain));
            assert_eq!(sector_of_ending(domain), None, "{domain} is known by its ending");
            assert!(["government", "education", "military"].contains(sector), "{domain}");
        }
    }

    #[test]
    fn one_name_with_several_endings_is_one_operator() {
        let several = |domains: &[&str]| {
            are_several(&domains.iter().map(|domain| domain.to_string()).collect())
        };
        assert!(several(&["azure.com", "nsone.net"]));
        for domains in [&["npodns.net", "npodns.nl"][..], &["azure.com"], &[]] {
            assert!(!several(domains), "{domains:?}");
        }
    }

    #[test]
    fn providers_have_a_purpose_and_a_company() {
        let brand = Brand::known("ProtonVPN").unwrap();
        assert_eq!((brand.purpose, brand.company), ("VPN", "Proton AG"));
        assert!(BRANDS.values().all(|brand| !brand.purpose.is_empty()));
        assert!(Brand::known("unheard of").is_none());
    }

    #[test]
    fn verification_records_name_their_service() {
        let service = Service::known("ms").unwrap();
        assert_eq!((&service.id[..], service.name), ("microsoft-365", "Microsoft 365"));
        assert!(Service::known("include").is_none());
        assert_eq!((service.company, service.item), ("Microsoft", "Q2283"));

        let anthropic = Service::known("anthropic-domain-verification-c1b7dr").unwrap();
        assert_eq!(anthropic.name, "Anthropic");
        let webex = Service::known("webexdomainverification.8c462").unwrap();
        assert_eq!(webex.name, "Webex");
    }

    #[test]
    fn names_and_labels_tell_the_industry() {
        assert_eq!(industries("Gulf Bank K.S.C.", &[]), ["banking"]);
        assert_eq!(industries("Bankside Fibre", &[]), [""; 0]);
        assert_eq!(industries("University Federal Credit Union", &[]), ["banking"]);
        assert_eq!(industries("Simpson Internet Via Radio", &[]), [""; 0]);
        assert_eq!(industries("Sveriges Radio AB", &[]), ["media"]);
        let labels = ["Video game industry".to_string()];
        assert_eq!(industries("Valve Corporation", &labels), ["video_games"]);
        let labels = ["fintech", "payment processing", "e-commerce"].map(String::from);
        assert_eq!(industries("GoDaddy.com, LLC", &labels), ["retail"]);
    }

    #[test]
    fn every_industry_is_explained() {
        let glossary = include_str!("../../site/static/glossary.json");
        let glossary: serde_json::Value = serde_json::from_str(glossary).unwrap();
        for industry in INDUSTRIES.iter() {
            assert!(glossary["categories"][industry.id].is_string(), "{}", industry.id);
        }
    }

    #[test]
    fn providers_of_all_sources_have_a_purpose() {
        let sources = [
            include_str!("../../../data/feeds.json"),
            include_str!("../../../data/crawlers.json"),
        ];
        for source in sources {
            let source: Vec<serde_json::Value> = serde_json::from_str(source).unwrap();
            for name in source.iter().filter_map(|it| it["provider"].as_str()) {
                assert!(Brand::known(name).is_some(), "{name} misses in providers.tsv");
            }
        }
    }
}
