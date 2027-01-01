// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap},
    io,
    sync::OnceLock,
};

use maxminddb::WithinOptions;
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};
use store::{operator, registrable};

use crate::{
    bulk::{CountryFacts, Fact, Relation, Ticker, TopLevelDomain, Transfers},
    categories::Service,
    names::{self, ReverseNames},
    resolve::UNANSWERED,
    routing::Routes,
    sources::{Organisations, Registered, Registration, Sources, Users, WikidataCompany},
    space::{MAPPED, Prefix, address, is_public, is_v4, number},
};

const ALL: usize = usize::MAX;
const WEBSITES_PER_ROUTE: usize = 20;
const DOMAINS_PER_ROUTE: usize = 10;
const RISKY: f64 = 0.4;
const POLICY_FIELDS: [&str; 5] =
    ["sender_policy", "services", "report_action", "certificate_issuers", "is_signed"];
const LABELS: [&str; 28] = [
    "botnet",
    "malware",
    "phishing",
    "bruteforce",
    "web_attack",
    "abuse",
    "spam",
    "scanner",
    "tor_exit_node",
    "private_relay",
    "anonymous_vpn",
    "residential_proxy",
    "public_proxy",
    "residential",
    "cellular",
    "business",
    "hosting",
    "cdn",
    "content",
    "transit",
    "exchange",
    "infrastructure",
    "education",
    "government",
    "military",
    "non-profit",
    "search_engine_spider",
    "user_triggered_fetcher",
];

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Answer {
    place: Option<Place>,
    network: Option<Network>,
    abuse: Option<Abuse>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Place {
    city: Option<CityName>,
    region: Option<Region>,
    country: Option<Value>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct CityName {
    geonames_id: Option<u32>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Region {
    name: Option<String>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Network {
    asn: Option<u32>,
    risk: Option<f64>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Abuse {
    risk: Option<f64>,
    threat: Option<String>,
    anonymizer: Option<String>,
    provider: Option<String>,
    user_type: Option<String>,
    flags: Option<Vec<String>>,
}

pub type Tally = Vec<(&'static str, u64)>;

#[derive(Default, Clone)]
pub struct Summary {
    pub addresses: u64,
    pub risky: u64,
    pub anycast: u64,
    pub services: Tally,
    pub threats: Tally,
    pub user_types: Tally,
}

#[derive(Default, Clone)]
pub struct RouteSummary {
    pub summary: Summary,
    pub cities: Vec<(u32, u64)>,
    pub websites: Websites,
    pub reverse: Vec<(u32, u64)>,
    pub named: u64,
}

#[derive(Default)]
pub struct Autonomous {
    pub handle: String,
    pub company_id: String,
    pub lei: Option<String>,
    pub item: Option<String>,
    pub users: u64,
    pub risk: Option<f64>,
    pub operator: Value,
    pub summary: Summary,
    pub countries: HashMap<String, u64>,
    pub cities: HashMap<u32, u64>,
    pub prefixes: Vec<Prefix>,
    pub providers: Vec<u32>,
    pub customers: Vec<u32>,
    pub peers: Vec<u32>,
    pub websites: Websites,
    pub hosting: Hosting,
    pub reverse: HashMap<u32, u64>,
}

#[derive(Default, Clone)]
pub struct Websites {
    pub total: usize,
    pub ranks: Vec<u32>,
}

#[derive(Default)]
pub struct Hosting {
    pub endings: HashMap<u32, u64>,
    pub name_servers: HashMap<u32, u64>,
    pub mail_servers: HashMap<u32, u64>,
}

#[derive(Default)]
pub struct Area {
    pub facts: Value,
    pub region: String,
    pub summary: Summary,
    pub networks: HashMap<u32, u64>,
    pub cities: HashMap<u32, u64>,
    pub websites: Websites,
}

pub struct City {
    pub name: String,
    // in other languages, such as München and Wien
    pub other_names: Vec<String>,
    pub country: String,
    pub latitude: f64,
    pub longitude: f64,
    pub population: u64,
    pub timezone: String,
}

#[derive(Default)]
pub struct Provider {
    pub summary: Summary,
    pub networks: HashMap<u32, u64>,
    pub countries: HashMap<String, u64>,
    pub cities: HashMap<u32, u64>,
    pub ranges: Vec<Prefix>,
}

#[derive(Default)]
pub struct Ending {
    pub websites: Websites,
    pub signed_websites: u64,
    pub networks: HashMap<u32, u64>,
    pub name_servers: HashMap<u32, u64>,
    pub mail_servers: HashMap<u32, u64>,
}

pub struct Website {
    pub name: String,
    pub addresses: Vec<u128>,
    name_servers: Box<str>,
    mail_servers: Box<str>,
    is_ipv6_unanswered: bool,
    policies: Option<Box<str>>,
    pub notes: Option<Box<Notes>>,
}

#[derive(Default)]
pub struct Notes {
    pub organisation: String,
    pub is_disposable: bool,
    pub is_blocked: bool,
    pub networks: Vec<u32>,
}

#[derive(Default)]
pub struct Policies<'a> {
    pub sender_policy: &'a str,
    pub services: Vec<&'static Service>,
    pub report_policy: &'a str,
    pub issuers: Vec<&'a str>,
    pub is_signed: bool,
}

#[derive(Default)]
pub struct Labels {
    numbers: HashMap<String, u32>,
    pub names: Vec<String>,
}

#[derive(Default, Clone, Copy)]
pub struct Popularity {
    pub tranco: u32,
    pub umbrella: u32,
    pub majestic: u32,
    pub referring_networks: u32,
    pub common_crawl: u32,
    pub chrome: u32,
}

#[derive(Default)]
pub struct CompanyFacts {
    pub relations: BTreeMap<String, Vec<String>>,
}

pub struct World {
    pub routes: Routes,
    pub route_order: Vec<Prefix>,
    pub route_numbers: HashMap<Prefix, u32>,
    pub route_summaries: Vec<RouteSummary>,
    pub organisations: Organisations,
    pub registered: Vec<Registered>,
    pub registrations: HashMap<u32, Registration>,
    pub users: Users,
    pub transfers: Transfers,
    pub clouds: Vec<Fact>,
    pub relays: Vec<Fact>,
    pub observed: Vec<Fact>,
    pub upstream_permits: HashMap<u32, Vec<u32>>,
    pub wikidata: HashMap<String, WikidataCompany>,
    pub company_facts: HashMap<String, CompanyFacts>,
    pub country_facts: BTreeMap<String, CountryFacts>,
    pub endings_known: HashMap<String, TopLevelDomain>,
    pub city_names: HashMap<u32, City>,
    pub networks: BTreeMap<u32, Autonomous>,
    pub countries: BTreeMap<String, Area>,
    pub cities: BTreeMap<u32, Area>,
    pub providers: BTreeMap<String, Provider>,
    pub websites: Vec<Option<Website>>,
    pub popularity: Vec<Popularity>,
    pub endings: BTreeMap<String, Ending>,
    pub labels: Labels,
    pub servers: BTreeMap<String, Vec<u128>>,
    pub reverse: ReverseNames,
    pub company_networks: OnceLock<HashMap<String, Vec<u32>>>,
}

pub fn add(tally: &mut Tally, label: &str, count: u64) {
    if let Some(known) = tally.iter_mut().find(|(known, _)| *known == label) {
        known.1 += count;
        return;
    }
    if let Some(label) = LABELS.iter().find(|known| **known == label) {
        tally.push((label, count));
    }
}

impl Summary {
    fn count(&mut self, abuse: &Abuse, addresses: u64) {
        self.addresses += addresses;
        if abuse.risk.is_some_and(|risk| risk >= RISKY) {
            self.risky += addresses;
        }
        if abuse.flags.iter().flatten().any(|flag| flag == "anycast") {
            self.anycast += addresses;
        }
        for (tally, label) in [
            (&mut self.services, &abuse.anonymizer),
            (&mut self.threats, &abuse.threat),
            (&mut self.user_types, &abuse.user_type),
        ] {
            if let Some(label) = label.as_ref().filter(|_| addresses > 0) {
                add(tally, label, addresses);
            }
        }
    }

    pub fn include(&mut self, other: &Self) {
        self.addresses += other.addresses;
        self.risky += other.risky;
        self.anycast += other.anycast;
        for (tally, others) in [
            (&mut self.services, &other.services),
            (&mut self.threats, &other.threats),
            (&mut self.user_types, &other.user_types),
        ] {
            others.iter().for_each(|(label, count)| add(tally, label, *count));
        }
    }

    pub fn facts(&self) -> Value {
        let counts = |tally: &Tally| {
            let mut tally = tally.clone();
            tally.sort_by_key(|(label, count)| (Reverse(*count), *label));
            let counts =
                tally.into_iter().map(|(label, count)| (label.into(), count.into()));
            Value::Object(counts.collect())
        };
        json!({
            "addresses": self.addresses,
            "risky_addresses": self.risky,
            "anycast_addresses": self.anycast,
            "services": counts(&self.services),
            "threats": counts(&self.threats),
            "user_types": counts(&self.user_types),
        })
    }
}

impl Websites {
    fn add(&mut self, rank: u32, limit: usize) {
        if self.ranks.last() == Some(&rank) {
            return;
        }
        self.total += 1;
        if self.ranks.len() < limit {
            self.ranks.push(rank);
        }
    }
}

impl Website {
    /// Large websites answer with other addresses in other places, some of a host.
    fn prefer_own_network(
        &mut self,
        elsewhere: Vec<u128>,
        origin: impl Fn(u128) -> Option<u32>,
    ) {
        let Some(notes) = &self.notes else {
            return;
        };
        let is_own = |address: &u128| {
            origin(*address).is_some_and(|asn| notes.networks.contains(&asn))
        };
        if !self.addresses.iter().any(is_own) {
            self.addresses.extend(elsewhere.into_iter().filter(is_own));
        }
        self.addresses.sort_by_key(|address| !is_own(address));
    }

    pub fn name_servers(&self) -> impl Iterator<Item = &str> {
        parts(&self.name_servers)
    }

    pub fn mail_servers(&self) -> impl Iterator<Item = &str> {
        let hosts = parts(&self.mail_servers).filter_map(|it| it.rsplit(' ').next());
        hosts.filter(|host| *host != ".")
    }

    pub fn is_mail_unanswered(&self) -> bool {
        &*self.mail_servers == UNANSWERED
    }

    pub fn policies(&self) -> Policies<'_> {
        let columns = self.policies.as_deref().unwrap_or_default().split('\t');
        let mut columns =
            columns.map(|column| if column == UNANSWERED { "" } else { column });
        let mut next = || columns.next().unwrap_or_default();
        Policies {
            sender_policy: next(),
            services: known_services(next()),
            report_policy: next(),
            issuers: parts(next()).collect(),
            is_signed: !next().is_empty(),
        }
    }

    pub fn unanswered(&self) -> Vec<&'static str> {
        let servers = [
            ("addresses", self.is_ipv6_unanswered),
            ("name_servers", &*self.name_servers == UNANSWERED),
            ("mail_servers", self.is_mail_unanswered()),
        ];
        let servers = servers.into_iter().filter(|(_, is_unanswered)| *is_unanswered);
        let policies = self.policies.as_deref().unwrap_or_default().split('\t');
        let policies =
            POLICY_FIELDS.into_iter().zip(policies.map(|column| column == UNANSWERED));
        let policies = policies.filter(|(_, is_unanswered)| *is_unanswered);
        servers.chain(policies).map(|(field, _)| field).collect()
    }
}

impl Policies<'_> {
    pub fn senders(&self) -> BTreeSet<String> {
        let terms = self.sender_policy.split_whitespace();
        let hosts = terms.filter_map(|term| {
            let term = term.trim_start_matches(['+', '?', '~']);
            term.strip_prefix("include:").or(term.strip_prefix("redirect="))
        });
        operators(hosts)
    }

    pub fn report_action(&self) -> &str {
        self.report_tag("p").trim()
    }

    pub fn report_readers(&self) -> BTreeSet<String> {
        let readers = self.report_tag("rua").split(',');
        let hosts = readers.filter_map(|reader| reader.rsplit_once('@'));
        operators(
            hosts.map(|(_, host)| host.split('!').next().unwrap_or_default().trim()),
        )
    }

    fn report_tag(&self, name: &str) -> &str {
        let mut tags =
            self.report_policy.split(';').filter_map(|tag| tag.split_once('='));
        tags.find(|(known, _)| known.trim() == name).map_or("", |(_, value)| value)
    }
}

impl Labels {
    pub fn number(&mut self, name: &str) -> u32 {
        if let Some(&number) = self.numbers.get(name) {
            return number;
        }
        let number = self.names.len() as u32;
        self.numbers.insert(name.to_string(), number);
        self.names.push(name.to_string());
        number
    }
}

pub fn operators<'a>(hosts: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
    hosts.filter_map(|host| operator(&host.to_lowercase()).map(String::from)).collect()
}

pub fn ending(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or_default()
}

fn known_services(tokens: &str) -> Vec<&'static Service> {
    let services = parts(tokens).filter_map(Service::known);
    let services: BTreeMap<&str, &Service> =
        services.map(|service| (&service.id[..], service)).collect();
    services.into_values().collect()
}

fn parts(list: &str) -> impl Iterator<Item = &str> {
    list.split(',').filter(|part| !part.is_empty() && *part != UNANSWERED)
}

impl World {
    pub fn load(sources: &Sources) -> io::Result<Self> {
        let mut organisations = Organisations::default();
        let mut networks: BTreeMap<u32, Autonomous> = BTreeMap::new();
        for known in sources.operators()? {
            let (legal, item) =
                known.company.map(|it| (it.legal, it.wikidata)).unwrap_or_default();
            // a group owns the website, its profile is not that of the company
            let item = item.filter(|item| item.matched_by != "group");
            let network = Autonomous {
                company_id: organisations.add(&known.network.operator),
                handle: known.network.handle.unwrap_or_default(),
                users: known.network.users.unwrap_or_default(),
                operator: known.network.operator,
                lei: legal.map(|legal| legal.lei),
                item: item.map(|item| item.id),
                ..Autonomous::default()
            };
            networks.insert(known.network.asn, network);
        }
        let companies = networks.iter().map(|(asn, it)| (*asn, it.company_id.clone()));
        organisations.holders = sources.holders(&companies.collect())?;
        let mut registered = sources.registered(&organisations.holders)?;
        registered.par_sort_by_key(|network| (network.first, Reverse(network.last)));
        registered.dedup_by_key(|network| (network.first, network.last));

        let routes = Routes::load(sources)?;
        let mut route_order: Vec<Prefix> = routes.origins.keys().copied().collect();
        route_order.par_sort_unstable_by_key(Prefix::key);
        let numbers = route_order.iter().enumerate();

        let endings_known = sources.endings()?;
        let endings = endings_known.keys().map(|name| (name.clone(), Ending::default()));
        let endings = endings.collect();
        let mut world = Self {
            route_numbers: numbers
                .map(|(number, prefix)| (*prefix, number as u32))
                .collect(),
            route_summaries: vec![RouteSummary::default(); route_order.len()],
            route_order,
            routes,
            registrations: sources.registrations()?,
            users: sources.users()?,
            transfers: sources.transfers()?,
            clouds: sources.clouds()?,
            relays: sources.relays()?,
            observed: sources.observed()?,
            upstream_permits: sources.upstream_permits()?,
            wikidata: sources.wikidata()?,
            company_facts: read_company_facts(sources)?,
            country_facts: sources.country_facts()?,
            endings_known,
            city_names: read_cities(sources)?,
            networks,
            countries: BTreeMap::new(),
            cities: BTreeMap::new(),
            providers: BTreeMap::new(),
            websites: Vec::new(),
            popularity: Vec::new(),
            endings,
            labels: Labels::default(),
            servers: BTreeMap::new(),
            reverse: ReverseNames::default(),
            company_networks: OnceLock::new(),
            organisations,
            registered,
        };
        for (&prefix, origins) in &world.routes.origins {
            for &(asn, _) in origins {
                world.networks.entry(asn).or_default().prefixes.push(prefix);
            }
        }
        Ok(world)
    }

    pub fn read_addresses(&mut self, sources: &Sources) -> io::Result<()> {
        let database = maxminddb::Reader::open_readfile(sources.path("iplore-full.mmdb"))
            .map_err(io::Error::other)?;
        let mut blocks: HashMap<usize, Vec<Prefix>> = HashMap::new();
        for found in
            database.networks(WithinOptions::default()).map_err(io::Error::other)?
        {
            let found = found.map_err(io::Error::other)?;
            let Some(offset) = found.offset() else {
                continue;
            };
            let network = found.network().map_err(io::Error::other)?;
            let prefix = Prefix::around(
                number(network.ip()),
                length(network.ip(), network.prefix()),
            );
            blocks.entry(offset).or_default().push(prefix);
        }

        let mut blocks: Vec<(usize, Vec<Prefix>)> = blocks.into_iter().collect();
        blocks.sort_unstable_by_key(|(offset, _)| *offset);
        for part in blocks.chunks(1 << 18) {
            let answers: Vec<(Answer, Vec<(u32, u64)>)> = part
                .par_iter()
                .map(|(_, prefixes)| {
                    let answer = database.lookup(address(prefixes[0].start));
                    let answer =
                        answer.ok().and_then(|found| found.decode().ok()).flatten();
                    (answer.unwrap_or_default(), self.routes_of(prefixes))
                })
                .collect();
            for ((answer, routes), (_, prefixes)) in answers.into_iter().zip(part) {
                self.count(answer, prefixes, &routes);
            }
        }
        if self.providers.values().all(|provider| provider.summary.services.is_empty()) {
            return Err(io::Error::other("the addresses name no anonymizers"));
        }
        Ok(())
    }

    fn routes_of(&self, prefixes: &[Prefix]) -> Vec<(u32, u64)> {
        let mut blocks: Vec<Prefix> = prefixes.iter().map(|it| it.whole_unit()).collect();
        blocks.dedup();
        let mut parts = Vec::new();
        for block in blocks {
            block.split_around(&self.route_order, &mut parts);
        }

        let mut routes: BTreeMap<u32, u64> = BTreeMap::new();
        for part in parts {
            if let Some((route, _)) = self.routes.route(part.start) {
                *routes.entry(self.route_numbers[&route]).or_default() += part.units();
            }
        }
        routes.into_iter().collect()
    }

    fn count(&mut self, answer: Answer, prefixes: &[Prefix], routes: &[(u32, u64)]) {
        let addresses = prefixes.iter().map(Prefix::addresses).sum();
        let place = answer.place.unwrap_or_default();
        let abuse = answer.abuse.unwrap_or_default();
        let network = answer.network.unwrap_or_default();
        let country = place.country.unwrap_or_default();
        let code = country["code"].as_str().unwrap_or_default().to_string();
        let city = place.city.and_then(|city| city.geonames_id);
        let asn = network.asn.unwrap_or_default();

        for &(number, addresses) in routes {
            let route = &mut self.route_summaries[number as usize];
            route.summary.count(&abuse, addresses);
            let Some(city) = city else {
                continue;
            };
            match route.cities.iter_mut().find(|(known, _)| *known == city) {
                Some(known) => known.1 += addresses,
                None => route.cities.push((city, addresses)),
            }
        }

        if asn > 0 {
            let known = self.networks.entry(asn).or_default();
            known.risk = known.risk.or(network.risk);
            known.summary.count(&abuse, addresses);
            *known.countries.entry(code.clone()).or_default() += addresses;
            if let Some(city) = city {
                *known.cities.entry(city).or_default() += addresses;
            }
        }

        if let Some(name) = &abuse.provider {
            let provider = self.providers.entry(name.clone()).or_default();
            provider.summary.count(&abuse, addresses);
            provider.ranges.extend(prefixes);
            *provider.networks.entry(asn).or_default() += addresses;
            *provider.countries.entry(code.clone()).or_default() += addresses;
            if let Some(city) = city {
                *provider.cities.entry(city).or_default() += addresses;
            }
        }
        if code.is_empty() {
            return;
        }

        let area = self.countries.entry(code).or_default();
        area.facts = country;
        area.summary.count(&abuse, addresses);
        *area.networks.entry(asn).or_default() += addresses;
        let Some(city) = city else {
            return;
        };
        *area.cities.entry(city).or_default() += addresses;
        let area = self.cities.entry(city).or_default();
        area.region = place.region.and_then(|region| region.name).unwrap_or_default();
        area.summary.count(&abuse, addresses);
        *area.networks.entry(asn).or_default() += addresses;
    }

    pub fn read_relationships(&mut self, sources: &Sources) -> io::Result<()> {
        for line in sources.lines("relations")? {
            let fields: Vec<&str> = line.split('|').collect();
            let (Ok(left), Ok(right)) = (fields[0].parse(), fields[1].parse()) else {
                continue;
            };
            let is_peering = fields[2] == "0";
            let of_left = self.networks.entry(left).or_default();
            if is_peering { &mut of_left.peers } else { &mut of_left.customers }
                .push(right);
            let of_right = self.networks.entry(right).or_default();
            if is_peering { &mut of_right.peers } else { &mut of_right.providers }
                .push(left);
        }
        Ok(())
    }

    pub fn read_websites(&mut self, sources: &Sources) -> io::Result<()> {
        let ranked: Vec<String> = sources.lines("domains.txt")?.collect();
        let ranks: HashMap<&str, u32> = ranked
            .iter()
            .enumerate()
            .map(|(rank, name)| (name.as_str(), rank as u32))
            .collect();
        self.websites = (0..ranked.len()).map(|_| None).collect();

        for line in sources.lines("dns.tsv")? {
            let fields: Vec<&str> = line.split('\t').collect();
            let (&[name, v4, ..], [v6, name_servers, mail_servers]) = (
                &fields[..],
                [2, 3, 4].map(|field| fields.get(field).copied().unwrap_or("")),
            ) else {
                continue;
            };
            let Some(&rank) = ranks.get(name) else {
                continue;
            };
            let addresses = parts(v4).chain(parts(v6));
            let addresses =
                addresses.filter_map(|address| address.parse().ok().map(number));
            self.websites[rank as usize] = Some(Website {
                name: name.into(),
                addresses: addresses.collect(),
                name_servers: name_servers.into(),
                mail_servers: mail_servers.into(),
                is_ipv6_unanswered: v6 == UNANSWERED,
                policies: None,
                notes: None,
            });
        }
        for line in sources.lines("policies.tsv")? {
            let Some((name, policies)) = line.split_once('\t') else {
                continue;
            };
            let website = ranks.get(name).map(|&rank| &mut self.websites[rank as usize]);
            if let Some(Some(website)) = website {
                website.policies = Some(policies.into());
            }
        }
        for line in sources.lines("server-addresses.tsv")? {
            if let Some((host, addresses)) = line.split_once('\t') {
                let addresses =
                    parts(addresses).filter_map(|it| it.parse().ok().map(number));
                self.servers.insert(host.to_string(), addresses.collect());
            }
        }

        self.popularity = popularity(sources, &ranks, ranked.len())?;
        self.read_notes(sources, &ranks)?;
        for line in sources.lines("region-addresses.tsv")? {
            let Some((name, addresses)) = line.split_once('\t') else {
                continue;
            };
            let website = ranks.get(name).map(|&rank| &mut self.websites[rank as usize]);
            if let Some(Some(website)) = website {
                let addresses = parts(addresses).filter_map(|it| it.parse().ok());
                let origin = |address| self.routes.origin(address);
                website.prefer_own_network(addresses.map(number).collect(), origin);
            }
        }
        self.count_websites();
        Ok(())
    }

    fn read_notes(
        &mut self,
        sources: &Sources,
        ranks: &HashMap<&str, u32>,
    ) -> io::Result<()> {
        #[derive(Deserialize)]
        struct Government {
            #[serde(rename = "Domain name")]
            domain: String,
            #[serde(rename = "Organization name")]
            organisation: String,
        }
        let websites = &mut self.websites;
        let mut note = |name: &str, change: &mut dyn FnMut(&mut Notes)| {
            let website = ranks.get(name).map(|&rank| &mut websites[rank as usize]);
            if let Some(Some(website)) = website {
                change(website.notes.get_or_insert_default());
            }
        };

        for found in sources.table::<Government>("government.csv")? {
            note(&found.domain.to_lowercase(), &mut |notes| {
                notes.organisation.clone_from(&found.organisation);
            });
        }
        for name in sources.lines("disposable.txt")? {
            note(&name, &mut |notes| notes.is_disposable = true);
        }
        for line in sources.lines("blocked.txt")? {
            if let Some(name) = line.strip_prefix("0.0.0.0 ") {
                note(name, &mut |notes| notes.is_blocked = true);
            }
        }
        for (&asn, network) in &self.networks {
            let name = network.operator["website"].as_str().and_then(website_name);
            let handle = &network.handle;
            let owner = [network.operator["company"].as_str(), Some(handle)];
            let owner = owner.into_iter().flatten().collect::<Vec<_>>().join(" ");
            if let Some(name) = name.filter(|name| is_own_website(name, &owner)) {
                note(name, &mut |notes| notes.networks.push(asn));
            }
        }
        Ok(())
    }

    fn count_websites(&mut self) {
        for (rank, website) in self.websites.iter().enumerate() {
            let Some(website) = website else {
                continue;
            };
            let rank = rank as u32;
            let routes: BTreeSet<(Prefix, u32)> = website
                .addresses
                .iter()
                .filter(|&&ip| is_public(ip))
                .filter_map(|&ip| self.routes.route(ip))
                .collect();
            let networks: BTreeSet<u32> = routes.iter().map(|(_, asn)| *asn).collect();
            let mut numbers = |operators: BTreeSet<String>| -> Vec<u32> {
                operators.iter().map(|operator| self.labels.number(operator)).collect()
            };
            let name_servers = numbers(operators(website.name_servers()));
            let mail_servers = numbers(operators(website.mail_servers()));
            let end = ending(&website.name);
            let end_number = self.labels.number(end);

            for (prefix, _) in routes {
                let route =
                    &mut self.route_summaries[self.route_numbers[&prefix] as usize];
                route.websites.add(rank, WEBSITES_PER_ROUTE);
            }
            let of_ending = self.endings.entry(end.to_string()).or_default();
            of_ending.websites.add(rank, ALL);
            of_ending.signed_websites += u64::from(website.policies().is_signed);
            increase(&mut of_ending.networks, &networks);
            increase(&mut of_ending.name_servers, &name_servers);
            increase(&mut of_ending.mail_servers, &mail_servers);

            for asn in networks {
                let network = self.networks.entry(asn).or_default();
                network.websites.add(rank, ALL);
                increase(&mut network.hosting.endings, &[end_number]);
                increase(&mut network.hosting.name_servers, &name_servers);
                increase(&mut network.hosting.mail_servers, &mail_servers);
                let country = network.operator["country"].as_str().unwrap_or_default();
                if let Some(area) = self.countries.get_mut(country) {
                    area.websites.add(rank, ALL);
                }
            }
        }
    }

    /// A website is usually one server, so where its IPv4 and IPv6 address in the same
    /// network lie in two countries, one of them is wrong.
    pub fn check_countries(&self, sources: &Sources) -> io::Result<String> {
        let database = maxminddb::Reader::open_readfile(sources.path("iplore-full.mmdb"))
            .map_err(io::Error::other)?;
        let country = |number: u128| {
            let answer: Answer =
                database.lookup(address(number)).ok()?.decode().ok().flatten()?;
            let mut flags = answer.abuse.and_then(|abuse| abuse.flags).into_iter();
            let is_anycast =
                flags.any(|flags| flags.iter().any(|flag| flag == "anycast"));
            let code = answer.place?.country?["code"].as_str().map(String::from);
            code.filter(|_| !is_anycast)
        };
        let compared = self.websites.par_iter().flatten().filter_map(|website| {
            let (v4, v6): (Vec<u128>, Vec<u128>) =
                website.addresses.iter().partition(|number| is_v4(**number));
            let (&[v4], &[v6]) = (&v4[..], &v6[..]) else {
                return None;
            };
            let asn = self.routes.origin(v4)?;
            let is_one_network = self.routes.origin(v6) == Some(asn);
            let countries = is_one_network.then(|| Some((country(v4)?, country(v6)?)));
            let (v4, v6) = countries??;
            Some((asn, v4 != v6))
        });
        let compared: Vec<(u32, bool)> = compared.collect();
        let mut networks: HashMap<u32, usize> = HashMap::new();
        for (asn, _) in compared.iter().filter(|(_, differs)| *differs) {
            *networks.entry(*asn).or_default() += 1;
        }
        let total: usize = networks.values().sum();
        let mut networks: Vec<(u32, usize)> = networks.into_iter().collect();
        networks.sort_unstable_by_key(|(asn, count)| (Reverse(*count), *asn));
        networks.truncate(20);
        let worst: Vec<String> =
            networks.iter().map(|(asn, count)| format!("AS{asn} {count}")).collect();
        Ok(format!(
            "IPv4 and IPv6 in two countries: {total} of {} websites, most in {}",
            compared.len(),
            worst.join(", ")
        ))
    }

    pub fn read_reverse_names(&mut self, sources: &Sources) -> io::Result<()> {
        self.reverse = names::load(&sources.path("rdns-v4.rdns"))?;
        let mut found: Vec<(u32, u32, u64)> = self
            .reverse
            .ranges
            .par_iter()
            .filter_map(|&(domain, first, last)| {
                let (route, _) = self.routes.route(MAPPED | u128::from(first))?;
                Some((self.route_numbers[&route], domain, u64::from(last - first) + 1))
            })
            .collect();
        found.par_sort_unstable();

        for group in found.chunk_by(|left, right| left.0 == right.0) {
            let route = &mut self.route_summaries[group[0].0 as usize];
            let origin = self.routes.origins[&self.route_order[group[0].0 as usize]][0].0;
            let mut counts: Vec<(u32, u64)> = group
                .chunk_by(|left, right| left.1 == right.1)
                .map(|same| (same[0].1, same.iter().map(|(_, _, count)| count).sum()))
                .collect();
            route.named = counts.iter().map(|(_, count)| count).sum();
            if let Some(network) = self.networks.get_mut(&origin) {
                for (domain, count) in &counts {
                    *network.reverse.entry(*domain).or_default() += count;
                }
            }
            counts.sort_by_key(|(domain, count)| (Reverse(*count), *domain));
            counts.truncate(DOMAINS_PER_ROUTE);
            counts.shrink_to_fit();
            route.reverse = counts;
        }
        Ok(())
    }
}

pub fn item_id(address: &str) -> &str {
    address.rsplit('/').next().unwrap_or_default()
}

pub fn host_of(address: &str) -> &str {
    let (_, rest) = address.split_once("://").unwrap_or(("", address));
    let host = rest.split(['/', ':', '?']).next().unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(host)
}

fn website_name(address: &str) -> Option<&str> {
    let host = host_of(address);
    let name = registrable(host)?;
    (name == host || !is_shared(host)).then_some(name)
}

fn is_own_website(name: &str, owner: &str) -> bool {
    let brand = name.split('.').next().unwrap_or_default();
    let mut words = owner.split(|letter: char| !letter.is_alphanumeric());
    !is_shared(name) || words.any(|word| word.eq_ignore_ascii_case(brand))
}

fn is_shared(host: &str) -> bool {
    include_str!("shared-hosts.txt").lines().any(|shared| shared == host)
}

fn increase<'a>(counts: &mut HashMap<u32, u64>, keys: impl IntoIterator<Item = &'a u32>) {
    for key in keys {
        *counts.entry(*key).or_default() += 1;
    }
}

fn length(address: std::net::IpAddr, length: u8) -> u8 {
    if address.is_ipv4() { length + 96 } else { length }
}

fn popularity(
    sources: &Sources,
    ranks: &HashMap<&str, u32>,
    count: usize,
) -> io::Result<Vec<Popularity>> {
    let mut found = vec![Popularity::default(); count];
    let positions = |file: &str| -> io::Result<Vec<(usize, u32)>> {
        let names = sources.ranking(file)?;
        let known = names.iter().zip(1..).filter_map(|(name, position)| {
            Some((*ranks.get(name.as_str())? as usize, position))
        });
        Ok(known.collect())
    };
    for (rank, position) in positions("tranco.zip")? {
        found[rank].tranco = position;
    }
    for (rank, position) in positions("umbrella.zip")? {
        found[rank].umbrella = position;
    }
    for line in sources.lines("majestic.csv")?.skip(1) {
        let fields: Vec<&str> = line.split(',').collect();
        if let Some(&rank) = fields.get(2).and_then(|name| ranks.get(name)) {
            found[rank as usize].majestic = fields[0].parse().unwrap_or_default();
            let networks = fields.get(4).and_then(|networks| networks.parse().ok());
            found[rank as usize].referring_networks = networks.unwrap_or_default();
        }
    }
    for line in sources.lines("commoncrawl.tsv.zst")?.skip(1) {
        let fields: Vec<&str> = line.split('\t').collect();
        let name = fields.get(2).unwrap_or(&"").rsplit('.').collect::<Vec<_>>().join(".");
        if let Some(&rank) = ranks.get(name.as_str()) {
            found[rank as usize].common_crawl = fields[0].parse().unwrap_or_default();
        }
    }
    for line in sources.lines("chrome.csv.gz")?.skip(1) {
        let Some((origin, position)) = line.rsplit_once(',') else {
            continue;
        };
        if let Some(&rank) = website_name(origin).and_then(|name| ranks.get(name)) {
            let best = &mut found[rank as usize].chrome;
            let position = position.parse().unwrap_or(0);
            *best = if *best == 0 { position } else { position.min(*best) };
        }
    }
    Ok(found)
}

fn read_company_facts(sources: &Sources) -> io::Result<HashMap<String, CompanyFacts>> {
    let mut companies: HashMap<String, CompanyFacts> = HashMap::new();
    let mut add = |item: &str, relation: &str, value: String| {
        let id = item_id(item).to_string();
        let relations = &mut companies.entry(id).or_default().relations;
        let values = relations.entry(relation.to_string()).or_default();
        let is_unnamed = value.strip_prefix('Q').is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
        });
        if !is_unnamed && !values.contains(&value) {
            values.push(value);
        }
    };
    for file in ["wikidata-facts.csv", "wikidata-subsidiaries.csv", "wikidata-ids.csv"] {
        for row in sources.table::<Relation>(file)? {
            add(&row.item, &row.relation, row.value);
        }
    }
    for row in sources.table::<Ticker>("wikidata-tickers.csv")? {
        add(&row.item, "ticker", row.ticker);
    }
    Ok(companies)
}

fn read_cities(sources: &Sources) -> io::Result<HashMap<u32, City>> {
    let file = std::fs::File::open(sources.path("cities.zip"))?;
    let mut archive = zip::ZipArchive::new(file)?;
    let rows = io::read_to_string(archive.by_index(0)?)?;
    let cities = rows.lines().filter_map(|row| {
        let fields: Vec<&str> = row.split('\t').collect();
        let city = City {
            name: fields.get(1)?.to_string(),
            other_names: fields.get(3)?.split(',').map(String::from).collect(),
            latitude: fields.get(4)?.parse().ok()?,
            longitude: fields.get(5)?.parse().ok()?,
            country: fields.get(8)?.to_string(),
            population: fields.get(14)?.parse().ok()?,
            timezone: fields.get(17)?.to_string(),
        };
        Some((fields[0].parse().ok()?, city))
    });
    Ok(cities.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policies_name_the_companies_behind_them() {
        let website = Website {
            name: "example.com".into(),
            addresses: Vec::new(),
            name_servers: "ns1.a.com,ns2.a.com".into(),
            mail_servers: "0 .,10 mx.b.com,20 mx.c.com".into(),
            is_ipv6_unanswered: false,
            policies: Some(
                "v=spf1 include:_spf.google.com ?include:mail.zendesk.com \
                 -all\tms,docusign\t\
                 v=DMARC1; p=reject; rua=mailto:a@rua.agari.com!10m\tpki.goog\tsigned"
                    .into(),
            ),
            notes: None,
        };
        let policies = website.policies();
        let names = |found: BTreeSet<String>| found.into_iter().collect::<Vec<_>>();
        assert_eq!(names(policies.senders()), ["google.com", "zendesk.com"]);
        assert_eq!(names(policies.report_readers()), ["agari.com"]);
        assert_eq!(policies.report_action(), "reject");
        assert!(policies.is_signed);
        let services = policies.services.iter().map(|service| service.name);
        assert_eq!(services.collect::<Vec<_>>(), ["Docusign", "Microsoft 365"]);
        assert_eq!(names(operators(website.name_servers())), ["a.com"]);
        assert_eq!(names(operators(website.mail_servers())), ["b.com", "c.com"]);
        assert!(website.unanswered().is_empty());
    }

    #[test]
    fn failed_questions_are_told_apart_from_missing_records() {
        let website = Website {
            name: "example.com".into(),
            addresses: Vec::new(),
            name_servers: "".into(),
            mail_servers: UNANSWERED.into(),
            is_ipv6_unanswered: true,
            policies: Some("?\t?\t\tpki.goog\t".into()),
            notes: None,
        };
        let unanswered = ["addresses", "mail_servers", "sender_policy", "services"];
        assert_eq!(website.unanswered(), unanswered);
        assert_eq!(website.mail_servers().count(), 0);
        assert_eq!(website.policies().sender_policy, "");
        assert_eq!(website.policies().issuers, ["pki.goog"]);
    }

    #[test]
    fn addresses_in_a_network_of_the_owner_come_first() {
        let origin = |address: u128| Some(if address < 10 { 1 } else { 2 });
        let preferred = |networks: &[u32], own: &[u128], others: &[u128]| {
            let notes = Notes { networks: networks.to_vec(), ..Notes::default() };
            let mut website = Website {
                name: "example.com".into(),
                addresses: own.to_vec(),
                name_servers: "".into(),
                mail_servers: "".into(),
                is_ipv6_unanswered: false,
                policies: None,
                notes: Some(notes.into()),
            };
            website.prefer_own_network(others.to_vec(), origin);
            website.addresses
        };
        assert_eq!(preferred(&[1], &[20], &[21, 3]), [3, 20]);
        assert_eq!(preferred(&[1], &[20, 5], &[3]), [5, 20]);
        assert_eq!(preferred(&[1], &[20], &[21]), [20]);
        assert_eq!(preferred(&[], &[20], &[3]), [20]);
    }

    #[test]
    fn profiles_on_shared_websites_are_no_website_of_their_own() {
        assert!(is_own_website("github.com", "GitHub, Inc. GITHUB"));
        assert!(is_own_website("example-cable.net", "Gemstar Cable TV"));
        assert!(!is_own_website("facebook.com", "Gemstar Cable TV GEMSTAR-AS"));
        assert!(!is_own_website("t.me", "TRAVELSOFT LLC"));
        assert_eq!(website_name("https://bgp.he.net/AS61595"), None);
        assert_eq!(website_name("http://he.net"), Some("he.net"));
    }

    #[test]
    fn summaries_add_up() {
        let abuse = Abuse {
            risk: Some(0.9),
            threat: Some("spam".into()),
            anonymizer: Some("unheard_of".into()),
            ..Abuse::default()
        };
        let mut summary = Summary::default();
        summary.count(&abuse, 4);
        let mut both = summary.clone();
        both.include(&summary);
        assert_eq!((both.addresses, both.risky), (8, 8));
        assert_eq!((both.threats, both.services), (vec![("spam", 8)], vec![]));
    }

    #[test]
    fn anonymizers_of_the_reader_are_counted() {
        let found = serde_json::json!({ "anonymizer": "tor_exit_node" });
        let mut summary = Summary::default();
        summary.count(&serde_json::from_value(found).unwrap(), 4);
        assert_eq!(summary.services, [("tor_exit_node", 4)]);
    }
}
