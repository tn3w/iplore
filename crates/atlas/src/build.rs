// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    hash::Hash,
    io,
    time::Instant,
};

use jiff::Timestamp;
use rayon::prelude::*;
use serde_json::{Value, json};
use store::{Writer, operator_name, pack_ranges, push_varint, slug};

use crate::{
    bulk::Fact,
    categories::{Brand, Categories, Service, industries, main_service},
    output::{Entities, Link, List, clean, largest},
    search::Search,
    sources::{Registered, Sources},
    space::{Prefix, address, is_public, is_v4, merged, range_text},
    world::{Summary, Website, Websites, World, ending, host_of, operators},
};

const LISTED_COMPANY: u64 = 65_536;
const PART: usize = 1 << 16;
const TOP: usize = 200;
const NEIGHBOUR_KM: f64 = 60.0;
const NEIGHBOURS: usize = 24;
const SEARCHABLE_DOMAINS: usize = 300_000;
const OWN_NETWORKS: usize = 50;
const HOSTS_PER_ADDRESS: usize = 20;

pub fn run(inputs: &str, output: &str) -> io::Result<()> {
    let started = Instant::now();
    let log = |step: &str| {
        eprintln!("{:>6.1?} {:>6} MB {step}", started.elapsed(), memory_in_use());
    };
    let sources = Sources { directory: inputs.into() };

    let mut world = World::load(&sources)?;
    log("sources read");
    world.read_addresses(&sources)?;
    log("addresses counted");
    world.read_relationships(&sources)?;
    world.read_websites(&sources)?;
    log("websites read");
    log(&world.check_countries(&sources)?);
    world.read_reverse_names(&sources)?;
    log("reverse names read");

    let draft = format!("{output}.new");
    world.write(&draft)?;
    log("written");
    fs::rename(draft, output)
}

impl World {
    fn write(&self, path: &str) -> io::Result<()> {
        let mut writer = Writer::create(path)?;
        let mut search = Search::default();
        let mut entities = Entities::default();
        let mut categories = Categories::default();
        let websites = self.websites_by_category();
        let services = self.service_users();

        let networks = self.add_networks(&mut entities, &mut search, &mut categories);
        write_table(&mut writer, "networks", "networks with categories", networks)?;
        let products = self.products(&services);
        let companies =
            self.add_companies(&mut entities, &mut search, &mut categories, &products);
        write_table(&mut writer, "companies", "companies with categories", companies)?;
        let categories =
            self.add_categories(&mut entities, &mut search, categories, &websites);
        self.add_countries(&mut entities, &mut search);
        self.add_cities(&mut entities, &mut search);
        let owners = self.companies_by_owner();
        self.add_providers(&mut entities, &mut search, &owners);
        self.add_endings(&mut entities, &mut search);
        let services = self.add_services(&mut entities, &mut search, services, &owners);
        self.add_overview(&mut entities, categories, &services);
        for (rank, website) in self.websites.iter().take(SEARCHABLE_DOMAINS).enumerate() {
            if let Some(website) = website {
                let weight = 24.0 - (rank as f64 + 1.0).log2();
                search.add(Link::new("domain", &website.name, "", ""), weight);
            }
        }
        write_table(&mut writer, "entities", "entities", entities.records)?;
        write_table(&mut writer, "pages", "further pages", entities.pages)?;
        write_table(&mut writer, "search", "search prefixes", search.records())?;

        self.write_routes(&mut writer)?;
        self.write_registered(&mut writer)?;
        write_facts(&mut writer, "transfers", &self.transfers.ranges)?;
        write_facts(&mut writer, "clouds", &self.clouds)?;
        write_facts(&mut writer, "relays", &self.relays)?;
        write_facts(&mut writer, "observed", &self.observed)?;
        self.write_websites(&mut writer)?;
        self.write_users(&mut writer)?;
        write_ranks(&mut writer, "category_users", websites)?;
        let services =
            services.into_iter().map(|(service, ranks)| (service.id.clone(), ranks));
        write_ranks(&mut writer, "service_users", services.collect())?;
        self.write_hosted(&mut writer)?;
        self.write_servers(&mut writer)?;
        self.write_domains(&mut writer)?;
        writer.finish()
    }

    fn name_of(&self, asn: u32) -> &str {
        let Some(network) = self.networks.get(&asn) else {
            return "";
        };
        let listed = network.operator["company"].as_str();
        let company = self.organisations.names.get(&network.company_id);
        let company = company.map(|(name, _)| name.as_str());
        listed.or(company).unwrap_or(&network.handle)
    }

    fn country_of(&self, asn: u32) -> &str {
        let Some(network) = self.networks.get(&asn) else {
            return "";
        };
        let company = self.organisations.names.get(&network.company_id);
        let company = company.map_or("", |(_, country)| country.as_str());
        network.operator["country"].as_str().unwrap_or(company)
    }

    fn network_link(&self, asn: u32) -> Link {
        Link::new("asn", asn, self.name_of(asn), self.country_of(asn))
    }

    fn network_links(&self, counts: &HashMap<u32, u64>) -> List {
        let counts = counts.iter().filter(|(asn, _)| **asn > 0);
        ranked(counts, |asn, count| Some(self.network_link(*asn).count(count)))
    }

    fn country_links(&self, counts: &HashMap<String, u64>) -> List {
        let counts = counts.iter().filter(|(code, _)| !code.is_empty());
        ranked(counts, |code, count| Some(self.country_link(code).count(count)))
    }

    fn countries_of<'a>(&self, networks: impl IntoIterator<Item = &'a u32>) -> List {
        let mut countries: HashMap<String, u64> = HashMap::new();
        for asn in networks {
            *countries.entry(self.country_of(*asn).to_string()).or_default() += 1;
        }
        self.country_links(&countries)
    }

    fn city_links<'a>(
        &self,
        counts: impl IntoIterator<Item = (&'a u32, &'a u64)>,
    ) -> List {
        ranked(counts, |id, count| Some(self.city_link(*id)?.count(count)))
    }

    fn operator_links(&self, counts: &HashMap<u32, u64>) -> List {
        ranked(counts, |label, count| {
            Some(operator_link(&self.labels.names[*label as usize]).count(count))
        })
    }

    fn ending_links(&self, counts: &HashMap<u32, u64>) -> List {
        ranked(counts, |label, count| {
            Some(ending_link(&self.labels.names[*label as usize]).count(count))
        })
    }

    fn reverse_links<'a>(
        &self,
        counts: impl Iterator<Item = (&'a u32, &'a u64)>,
    ) -> List {
        ranked(counts, |domain, count| {
            Some(domain_link(&self.reverse.domains[*domain as usize]).count(count))
        })
    }

    fn provider_link(&self, name: &str) -> Link {
        let brand = Brand::known(name).map(|brand| brand.purpose);
        let purpose =
            brand.unwrap_or_else(|| main_service(&self.providers[name].summary));
        Link::new("provider", slug(name), name, "").with("purpose", purpose)
    }

    fn country_link(&self, code: &str) -> Link {
        let area = self.countries.get(code);
        let name = area.and_then(|area| area.facts["name"].as_str()).unwrap_or_default();
        Link::new("country", code, name, code)
    }

    fn city_link(&self, id: u32) -> Option<Link> {
        let city = self.city_names.get(&id)?;
        let link = Link::new("city", id, &city.name, &city.country);
        Some(link.at(city.latitude, city.longitude))
    }

    fn company_link(&self, id: &str) -> Option<Link> {
        let (name, country) = self.organisations.names.get(id)?;
        Some(Link::new("company", id, name, country))
    }

    fn website_link(&self, rank: u32) -> Option<Link> {
        let website = self.websites[rank as usize].as_ref()?;
        Some(domain_link(&website.name).with("rank", rank + 1))
    }

    fn website_links(&self, websites: &Websites) -> List {
        let links = websites.ranks.iter().filter_map(|&rank| self.website_link(rank));
        List { links: links.collect(), total: websites.total }
    }

    fn cone(&self, asn: u32) -> u64 {
        self.networks.get(&asn).and_then(|it| it.operator["cone"].as_u64()).unwrap_or(0)
    }

    fn neighbours(&self, networks: &[u32]) -> List {
        let mut networks: Vec<u32> = networks.to_vec();
        networks.sort_by_key(|asn| (Reverse(self.cone(*asn)), *asn));
        networks.dedup();
        let links = networks
            .iter()
            .map(|&asn| self.network_link(asn).with("cone", self.cone(asn)));
        links.collect()
    }

    fn prefix_links(&self, asn: u32, prefixes: impl Iterator<Item = Prefix>) -> List {
        let mut prefixes: Vec<Prefix> = prefixes.collect();
        prefixes.sort_by_key(|prefix| (!prefix.is_v4(), *prefix));
        let links = prefixes.iter().map(|prefix| {
            let status = self.routes.rpki(*prefix, asn);
            let link = Link::new("network", prefix, "", "").count(prefix.addresses());
            link.with("rpki", status)
        });
        links.collect()
    }

    fn relay_links(&self, relays: &[&Fact]) -> List {
        let mut relays = relays.to_vec();
        let speed = |relay: &Fact| relay.value["bytes_per_second"].as_u64().unwrap_or(0);
        relays.sort_by_key(|relay| (Reverse(speed(relay)), relay.first));
        let links = relays.iter().map(|relay| {
            let name = relay.value["nickname"].as_str().unwrap_or_default();
            Link::new("ip", address(relay.first), name, "")
                .with("is_exit", relay.value["is_exit"] == true)
                .with("bytes_per_second", speed(relay))
        });
        links.collect()
    }

    fn add_networks(
        &self,
        entities: &mut Entities,
        search: &mut Search,
        categories: &mut Categories,
    ) -> Vec<([u8; 4], String)> {
        let mut listed = Vec::new();
        let relays = self.relays.iter();
        let relays: HashMap<u32, Vec<&Fact>> =
            grouped(relays.filter_map(|it| Some((self.routes.origin(it.first)?, it))));

        for (&asn, network) in &self.networks {
            let is_known = !network.operator.is_null() || !network.handle.is_empty();
            if !is_known && network.prefixes.is_empty() {
                continue;
            }
            let count_v4 =
                network.prefixes.iter().filter(|prefix| prefix.is_v4()).count();
            let mut permitted: BTreeMap<&str, u64> = BTreeMap::new();
            for prefix in &network.prefixes {
                *permitted.entry(self.routes.rpki(*prefix, asn)).or_default() += 1;
            }
            let contested =
                network.prefixes.iter().filter(|it| self.routes.origins[*it].len() > 1);
            let invalid = network
                .prefixes
                .iter()
                .filter(|prefix| self.routes.rpki(**prefix, asn) == "invalid");
            let registration = self.registrations.get(&asn);
            let users = self.users.networks.get(&asn);
            let country = self.country_of(asn);

            let found = self.network_categories(asn, network);
            let addresses = network.summary.addresses;
            categories.add_network(&found, asn, addresses);
            let link = self.network_link(asn).count(addresses);
            listed.push((Reverse(addresses), asn, with_categories(link, &found)));

            let announced: u64 =
                merged(&network.prefixes).iter().map(Prefix::addresses).sum();
            let mut facts = network.summary.facts();
            extend(
                &mut facts,
                json!({
                    "asn": asn,
                    "categories": found,
                    "name": self.name_of(asn),
                    "handle": network.handle,
                    "country": country,
                    "company": self.company_link(&network.company_id),
                    "category": network.operator["category"],
                    "website": network.operator["website"],
                    "postal_address": network.operator["address"],
                    "abuse_email": network.operator["abuse_email"],
                    "tier": network.operator["tier"],
                    "cone": network.operator["cone"],
                    "risk": network.risk,
                    "users": users.map(|it| it.total).or(some(network.users)),
                    "country_share_percent": self.users.country_percent(asn, country),
                    "world_share_percent": users.map(|users| users.world_percent),
                    "registered": registration.map(|it| &it.date),
                    "registry": registration.map(|it| &it.registry),
                    "status": registration.map(|it| &it.status),
                    "announced_addresses": announced,
                    "prefixes_v4": count_v4,
                    "prefixes_v6": network.prefixes.len() - count_v4,
                    "rpki": permitted,
                    "websites": network.websites.total,
                    "tor_relays": relays.get(&asn).map(|it| count_relays(it.iter().copied())),
                    "transfers": self.transfers.networks.get(&asn),
                }),
            );

            let permits = self.upstream_permits.get(&asn).map_or(&[][..], |it| it);

            let lists = vec![
                ("prefixes", self.prefix_links(asn, network.prefixes.iter().copied())),
                ("contested_prefixes", self.prefix_links(asn, contested.copied())),
                ("invalid_prefixes", self.prefix_links(asn, invalid.copied())),
                ("upstreams", self.neighbours(&network.providers)),
                ("authorised_upstreams", self.neighbours(permits)),
                ("customers", self.neighbours(&network.customers)),
                ("peers", self.neighbours(&network.peers)),
                ("countries", self.country_links(&network.countries)),
                ("user_countries", self.user_countries(asn)),
                ("cities", self.city_links(&network.cities)),
                ("website_endings", self.ending_links(&network.hosting.endings)),
                ("website_dns", self.operator_links(&network.hosting.name_servers)),
                ("website_mail", self.operator_links(&network.hosting.mail_servers)),
                ("reverse_domains", self.reverse_links(network.reverse.iter())),
                ("relays", self.relay_links(relays.get(&asn).map_or(&[], |it| it))),
            ];
            entities.add("asn", &asn.to_string(), facts, lists);

            let size = network.summary.addresses / 256 + network.users / 64 + 1;
            search.add(
                self.network_link(asn).with("handle", &network.handle[..]),
                weight(size),
            );
        }
        numbered(listed)
    }

    fn user_countries(&self, asn: u32) -> List {
        let Some(users) = self.users.networks.get(&asn) else {
            return List::default();
        };
        ranked(&users.countries, |code, count| {
            let percent = self.users.country_percent(asn, code)?;
            let link = self.country_link(code).count(count);
            Some(link.with("country_share_percent", percent))
        })
    }

    fn companies(&self) -> &HashMap<String, Vec<u32>> {
        self.company_networks.get_or_init(|| {
            let mut companies: HashMap<String, Vec<u32>> = HashMap::new();
            for (asn, network) in &self.networks {
                if !network.company_id.is_empty() {
                    companies.entry(network.company_id.clone()).or_default().push(*asn);
                }
            }
            companies
        })
    }

    fn add_companies(
        &self,
        entities: &mut Entities,
        search: &mut Search,
        categories: &mut Categories,
        products: &HashMap<&str, Vec<Link>>,
    ) -> Vec<([u8; 4], String)> {
        let mut largest_first = Vec::new();
        let mut ranges: HashMap<&str, Vec<&Registered>> =
            grouped(self.registered.iter().map(|it| (&*it.company, it)));
        let mut transfers: HashMap<String, Vec<&Fact>> = HashMap::new();
        for transfer in &self.transfers.ranges {
            for side in ["from", "to"] {
                let name =
                    transfer.value[side].as_str().unwrap_or_default().to_lowercase();
                transfers.entry(name).or_default().push(transfer);
            }
        }

        for (id, (name, country)) in &self.organisations.names {
            let networks = self.companies().get(id).map_or(&[][..], |networks| networks);
            let mut ranges = ranges.remove(id.as_str()).unwrap_or_default();
            if networks.is_empty() && ranges.is_empty() {
                continue;
            }

            let mut summary = Summary::default();
            let mut countries: HashMap<String, u64> = HashMap::new();
            for asn in networks {
                let network = &self.networks[asn];
                summary.include(&network.summary);
                for (code, count) in &network.countries {
                    *countries.entry(code.clone()).or_default() += count;
                }
            }
            let addresses: HashMap<u32, u64> = networks
                .iter()
                .map(|asn| (*asn, self.networks[asn].summary.addresses))
                .collect();

            let mut facts = summary.facts();
            extend(&mut facts, json!({ "name": name, "country": country }));
            let largest = networks.iter().map(|asn| &self.networks[asn]);
            let largest = largest.max_by_key(|network| network.summary.addresses);
            let contact = largest.map(|network| &network.operator["abuse_email"]);
            extend(&mut facts, json!({ "abuse_email": contact }));
            let lei = networks.iter().find_map(|asn| self.networks[asn].lei.as_ref());
            extend(&mut facts, json!({ "lei": lei.map(|lei| [lei]) }));
            let item = self.item_of(name, networks);
            extend(&mut facts, item.map_or(json!({}), |item| self.encyclopedia(item)));
            let kinds =
                networks.iter().map(|asn| &self.networks[asn].operator["category"]);
            let labels = facts["industry"].as_array().into_iter().flatten();
            let labels: Vec<String> =
                labels.filter_map(|label| label.as_str().map(String::from)).collect();
            let found = kinds
                .filter_map(|kind| kind.as_str().map(String::from))
                .chain(industries(name, &labels));
            let found: BTreeSet<String> = found.filter(|it| !it.is_empty()).collect();
            let found: Vec<String> = found.into_iter().collect();
            let company = Link::new("company", id, name, country);
            categories.add_company(&found, summary.addresses, &company);
            let entry = with_categories(company.clone().count(summary.addresses), &found);
            largest_first.push((Reverse(summary.addresses), id, entry));
            let websites = some(self.websites_of(networks).len() as u64);
            extend(&mut facts, json!({ "categories": found, "websites": websites }));
            ranges.sort_by_key(|range| {
                (!is_v4(range.first), Reverse(range.last - range.first))
            });
            let registered =
                ranges.iter().map(|range| range_link(range.first, range.last));
            let transfers = transfers.get(&name.to_lowercase()).map_or(&[][..], |it| it);

            let owners = self.owners(name, networks).into_iter();
            let products = owners.filter_map(|owner| products.get(owner)).flatten();
            let lists = vec![
                ("asns", self.network_links(&addresses)),
                ("products", products.cloned().collect()),
                ("registered", registered.collect()),
                ("transfers", transfer_links(transfers, name)),
                ("countries", self.country_links(&countries)),
            ];
            // Samsung Electronics has few addresses, but is who most people look for
            let fame = if facts["exchange"].is_null() { 1 } else { LISTED_COMPANY };
            let weight = weight(summary.addresses / 256 + fame);
            entities.add("company", id, facts, lists);
            search.add(company, weight);
        }
        numbered(largest_first)
    }

    fn websites_of(&self, networks: &[u32]) -> Vec<u32> {
        let ranks = networks.iter().flat_map(|asn| &self.networks[asn].websites.ranks);
        let mut ranks: Vec<u32> = ranks.copied().collect();
        ranks.sort_unstable();
        ranks.dedup();
        ranks
    }

    fn item_of(&self, name: &str, networks: &[u32]) -> Option<&String> {
        let mut stated: BTreeMap<&String, usize> = BTreeMap::new();
        for item in networks.iter().filter_map(|asn| self.networks[asn].item.as_ref()) {
            // Amazon Web Services runs the networks of Amazon.com, but is not that company
            let parent = self.wikidata.get(item).map_or("", |known| &known.parent);
            if !is_named_after(name, parent) {
                *stated.entry(item).or_default() += 1;
            }
        }
        stated.into_iter().max_by_key(|(_, networks)| *networks).map(|(item, _)| item)
    }

    /// By the entry in Wikidata and by the website of the networks.
    fn companies_by_owner(&self) -> HashMap<&str, Vec<Link>> {
        let mut companies: HashMap<&str, Vec<Link>> = HashMap::new();
        for (id, networks) in self.companies() {
            let (name, country) = &self.organisations.names[id];
            let addresses = networks.iter().map(|it| &self.networks[it].summary);
            let addresses = addresses.map(|it| it.addresses).sum();
            let company = Link::new("company", id, name, country).count(addresses);
            for owner in self.owners(name, networks) {
                companies.entry(owner).or_default().push(company.clone());
            }
        }
        for known in companies.values_mut() {
            known.sort_by_key(|company| (Reverse(company.count), company.id.clone()));
        }
        companies
    }

    fn owners(&self, name: &str, networks: &[u32]) -> BTreeSet<&str> {
        let websites = networks.iter().map(|asn| &self.networks[asn].operator["website"]);
        let item = self.item_of(name, networks).map(String::as_str);
        websites.filter_map(Value::as_str).chain(item).collect()
    }

    fn products(
        &self,
        services: &[(&'static Service, Vec<u32>)],
    ) -> HashMap<&'static str, Vec<Link>> {
        let is_service = |name: &str| services.iter().any(|(it, _)| it.name == name);
        let brands = self.providers.keys().filter(|name| !is_service(name));
        let brands = brands.filter_map(|name| {
            Some((Brand::known(name)?.owner(), self.provider_link(name)))
        });
        let services = services.iter().map(|(it, _)| (it.item, it.link()));
        let known = brands.chain(services).filter(|(item, _)| !item.is_empty());
        grouped(known)
    }

    /// SAP is from 1972, but not SAP SuccessFactors, so its facts are kept apart.
    fn company_facts_of(&self, item: &str) -> Value {
        ["description", "website"].into_iter().fold(self.encyclopedia(item), without)
    }

    fn encyclopedia(&self, id: &str) -> Value {
        let Some(company) = self.wikidata.get(id) else { return json!({}) };
        let mut facts = json!({
            "description": company.description,
            "founded": company.founded.parse::<u32>().ok(),
            "employees": company.employees.as_ref().map(|it| it.count as u64),
            "employees_year": company.employees.as_ref().map(|it| it.year),
            "parent": company.parent,
            "headquarters": company.headquarters,
            "website": host_of(&company.website),
            "wikidata": id,
        });
        for (relation, values) in
            self.company_facts.get(id).into_iter().flat_map(|known| &known.relations)
        {
            if relation != "revenue" {
                facts[relation] = json!(values);
            }
        }
        facts
    }

    fn add_countries(&self, entities: &mut Entities, search: &mut Search) {
        let registered: HashMap<&str, Vec<u32>> =
            grouped(self.networks.keys().map(|asn| (self.country_of(*asn), *asn)));

        for (code, area) in &self.countries {
            let known = self.country_facts.get(code).cloned().unwrap_or_default();
            let networks =
                registered.get(code.as_str()).map_or(&[][..], |networks| networks);
            let mut permitted: BTreeMap<&str, u64> = BTreeMap::new();
            for asn in networks {
                for prefix in &self.networks[asn].prefixes {
                    *permitted.entry(self.routes.rpki(*prefix, *asn)).or_default() += 1;
                }
            }
            let users = self.users.countries.get(code);
            let internet_users = users.map(|users| match known.population {
                0 => users.people(),
                population => users.people().min(population),
            });
            let by_users = users.map(|users| self.network_links(&users.networks));
            let per_person =
                area.summary.addresses as f64 / known.population.max(1) as f64;

            let mut facts = area.facts.clone();
            extend(&mut facts, area.summary.facts());
            extend(
                &mut facts,
                json!({
                    "capital": known.capital,
                    "population": some(known.population),
                    "square_kilometers": known.square_kilometers,
                    "top_level_domain": known.top_level_domain,
                    "internet_users": internet_users,
                    "addresses_per_person": (known.population > 0)
                        .then(|| (per_person * 100.0).round() / 100.0),
                    "asns": networks.len(),
                    "rpki": permitted,
                    "websites": area.websites.total,
                }),
            );
            let neighbours = known.neighbours.iter().map(|code| self.country_link(code));
            let lists = vec![
                ("networks", self.network_links(&area.networks)),
                ("networks_by_users", by_users.unwrap_or_default()),
                ("cities", self.city_links(&area.cities)),
                ("neighbours", neighbours.collect()),
            ];
            entities.add("country", code, facts, lists);
            search.add(self.country_link(code), 30.0);
        }
    }

    fn add_cities(&self, entities: &mut Entities, search: &mut Search) {
        let mut places: HashMap<&str, Vec<(f64, u32)>> =
            grouped(self.cities.keys().filter_map(|id| {
                let city = self.city_names.get(id)?;
                Some((&*city.country, (city.latitude, *id)))
            }));
        places
            .values_mut()
            .for_each(|it| it.sort_by(|left, right| left.0.total_cmp(&right.0)));

        for (id, area) in &self.cities {
            let Some(city) = self.city_names.get(id) else {
                continue;
            };
            let position = (city.latitude, city.longitude);
            let nearby = &places[city.country.as_str()];

            let mut facts = area.summary.facts();
            extend(
                &mut facts,
                json!({
                    "name": city.name,
                    "region": area.region,
                    "country": self.country_link(&city.country),
                    "latitude": city.latitude,
                    "longitude": city.longitude,
                    "population": some(city.population),
                    "timezone": city.timezone,
                }),
            );
            let lists = vec![
                ("networks", self.network_links(&area.networks)),
                ("nearby", self.nearby(*id, position, nearby)),
            ];
            entities.add("city", &id.to_string(), facts, lists);
            let link = Link::new("city", id, &city.name, &city.country)
                .with("region", &area.region[..]);
            let names = city.other_names.clone();
            search.add_named(link, weight(city.population / 16 + 1), names);
        }
    }

    fn nearby(&self, own: u32, position: (f64, f64), places: &[(f64, u32)]) -> List {
        const KM_PER_DEGREE: f64 = 111.0;
        let reach = NEIGHBOUR_KM / KM_PER_DEGREE;
        let start =
            places.partition_point(|(latitude, _)| *latitude < position.0 - reach);
        let places = places[start..].iter();
        let places = places.take_while(|(latitude, _)| *latitude <= position.0 + reach);
        let mut places: Vec<(u64, f64, u32)> = places
            .filter(|(_, id)| *id != own)
            .filter_map(|(latitude, id)| {
                let distance =
                    distance(position, (*latitude, self.city_names[id].longitude));
                let addresses = self.cities[id].summary.addresses;
                (distance <= NEIGHBOUR_KM).then_some((addresses, distance, *id))
            })
            .collect();
        places.sort_by_key(|(addresses, _, id)| (Reverse(*addresses), *id));
        let links =
            places.iter().take(NEIGHBOURS).filter_map(|(addresses, distance, id)| {
                Some(
                    self.city_link(*id)?
                        .count(*addresses)
                        .with("distance_km", distance.round() as u64),
                )
            });
        links.collect()
    }

    fn add_providers(
        &self,
        entities: &mut Entities,
        search: &mut Search,
        owners: &HashMap<&str, Vec<Link>>,
    ) {
        for (name, provider) in
            self.providers.iter().filter(|(name, _)| !name.contains('/'))
        {
            let mut ranges = merged(&provider.ranges);
            ranges.sort_by_key(|prefix| (!prefix.is_v4(), *prefix));
            let total = ranges.len();
            let ranges = ranges.into_iter().map(|prefix| {
                if prefix.length == 128 {
                    return Link::new("ip", address(prefix.start), "", "");
                }
                Link::new("network", prefix, "", "").count(prefix.addresses())
            });
            let main = main_service(&provider.summary);

            let mut facts = provider.summary.facts();
            let brand = Brand::known(name);
            let item = brand.map_or("", |brand| brand.item);
            extend(
                &mut facts,
                json!({
                    "name": name,
                    "purpose": brand.map(|brand| brand.purpose),
                    "company": brand.map(|brand| brand.company),
                    "company_facts": self.company_facts_of(item),
                    "website": brand.map(|brand| brand.website),
                    "anonymizer": main,
                    "ranges": total,
                }),
            );
            let companies = brand.and_then(|brand| {
                owners.get(brand.item).or_else(|| owners.get(brand.website))
            });
            let companies = companies.cloned().unwrap_or_default();
            let lists = vec![
                ("ranges", ranges.collect()),
                ("companies", companies.into_iter().collect()),
                ("networks", self.network_links(&provider.networks)),
                ("countries", self.country_links(&provider.countries)),
                ("cities", self.city_links(&provider.cities)),
            ];
            entities.add("provider", &slug(name), facts, lists);
            let link = self.provider_link(name);
            search.add(link, weight(provider.summary.addresses + 4096));
        }
    }

    fn add_endings(&self, entities: &mut Entities, search: &mut Search) {
        // .рф belongs to a country, but the operator of .ею sits in one it is not for
        let union = self.endings_known.get("eu").map(|known| &known.operator);
        for (name, found) in &self.endings {
            let known = self.endings_known.get(name);
            let national = known.filter(|known| {
                known.kind == "country-code"
                    && !known.operator_country.is_empty()
                    && Some(&known.operator) != union
            });
            let country = self
                .country_facts
                .iter()
                .find(|(_, facts)| facts.top_level_domain == *name)
                .map(|(code, _)| code)
                .or(national.map(|known| &known.operator_country))
                .map(|code| self.country_link(code));
            let facts = json!({
                "name": format!(".{name}"),
                "country": country,
                "operator": known.map(|known| &known.operator),
                "operator_country": known.map(|known| &known.operator_country),
                "technical_operator": known.map(|known| &known.technical_operator),
                "type": known.map(|known| &known.kind),
                "since": known.and_then(|known| known.since),
                "websites": found.websites.total,
                "signed_websites": some(found.signed_websites),
            });
            let lists = vec![
                ("networks", self.network_links(&found.networks)),
                ("website_dns", self.operator_links(&found.name_servers)),
                ("website_mail", self.operator_links(&found.mail_servers)),
            ];
            entities.add("tld", name, facts, lists);
            search.add(ending_link(name), weight(found.websites.total as u64 + 1));
        }
    }

    fn service_users(&self) -> Vec<(&'static Service, Vec<u32>)> {
        let mut users: BTreeMap<&str, (&Service, Vec<u32>)> = BTreeMap::new();
        for (rank, website) in self.ranked() {
            for service in website.policies().services {
                users.entry(&service.id).or_insert((service, Vec::new())).1.push(rank);
            }
        }
        users.into_values().collect()
    }

    fn websites_by_category(&self) -> BTreeMap<String, Vec<u32>> {
        let mut users: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for (rank, website) in self.ranked() {
            for category in self.website_categories(website) {
                users.entry(category).or_default().push(rank);
            }
        }
        users
    }

    fn add_categories(
        &self,
        entities: &mut Entities,
        search: &mut Search,
        mut found: Categories,
        websites: &BTreeMap<String, Vec<u32>>,
    ) -> List {
        for category in websites.keys() {
            found.members.entry(category.clone()).or_default();
        }
        let mut links = Vec::new();
        for (id, mut members) in found.members {
            let name = id.replace('_', " ");
            let websites = websites.get(&id).map_or(0, Vec::len);
            members.companies.sort_by_key(|(addresses, _)| Reverse(*addresses));
            let companies = members.companies.into_iter();
            let companies = companies
                .map(|(addresses, company)| company.count(addresses))
                .collect::<List>();

            let total = members.networks.len().max(websites).max(companies.total);
            let link = Link::new("category", &id, &name, "").count(total as u64);
            search.add(link.clone(), weight(total as u64 + 1));
            links.push(link);

            let facts = json!({
                "name": name,
                "networks": some(members.networks.len() as u64),
                "companies": some(companies.total as u64),
                "websites": some(websites as u64),
                "addresses": some(members.networks.values().sum()),
            });
            let lists = vec![
                ("networks", self.network_links(&members.networks)),
                ("companies", companies),
                ("countries", self.countries_of(members.networks.keys())),
            ];
            entities.add("category", &id, facts, lists);
        }
        links.sort_by_key(|link| Reverse(link.count));
        links.into()
    }

    fn add_services(
        &self,
        entities: &mut Entities,
        search: &mut Search,
        services: Vec<(&'static Service, Vec<u32>)>,
        owners: &HashMap<&str, Vec<Link>>,
    ) -> Vec<(&'static Service, Vec<u32>)> {
        let links: HashMap<&str, Link> =
            services.iter().map(|(it, _)| (&it.id[..], it.link())).collect();
        for (service, ranks) in &services {
            let mut together: HashMap<&str, u64> = HashMap::new();
            let mut endings: BTreeMap<&str, u64> = BTreeMap::new();
            for rank in ranks {
                let website =
                    self.websites[*rank as usize].as_ref().expect("a known website");
                *endings.entry(ending(&website.name)).or_default() += 1;
                let others = website.policies().services.into_iter();
                for other in others.filter(|other| other.id != service.id) {
                    *together.entry(&other.id).or_default() += 1;
                }
            }
            let endings =
                ranked(&endings, |name, count| Some(ending_link(name).count(count)));
            let same_purpose = services.iter().filter(|(other, _)| {
                other.purpose == service.purpose && other.id != service.id
            });
            let same_purpose =
                same_purpose.map(|(other, ranks)| other.link().count(ranks.len() as u64));
            let facts = json!({
                "name": service.name,
                "purpose": service.purpose,
                "description": service.description,
                "website": service.website,
                "company": service.company,
                "company_facts": self.company_facts_of(service.item),
                "websites": ranks.len(),
            });
            let companies = owners.get(service.item).cloned();
            let together =
                ranked(&together, |other, count| Some(links[other].clone().count(count)));
            let lists = vec![
                ("used_together", together),
                ("same_purpose", same_purpose.collect()),
                ("website_endings", endings),
                ("companies", companies.unwrap_or_default().into_iter().collect()),
            ];
            entities.add("service", &service.id, facts, lists);
            search.add(service.link(), weight(ranks.len() as u64 + 1));
        }
        services
    }

    fn add_overview(
        &self,
        entities: &mut Entities,
        categories: List,
        services: &[(&Service, Vec<u32>)],
    ) {
        let by = |count: fn(&Self, u32) -> u64| {
            let counts = self.networks.keys().map(|asn| (*asn, count(self, *asn)));
            let counts: HashMap<u32, u64> = counts.filter(|(_, it)| *it > 0).collect();
            self.network_links(&counts)
        };
        let countries = self.countries.iter();
        let countries: HashMap<String, u64> = countries
            .map(|(code, area)| (code.clone(), area.summary.addresses))
            .collect();
        let cities = self.cities.iter().map(|(id, area)| (*id, area.summary.addresses));
        let cities: HashMap<u32, u64> = cities.collect();
        let mut dns: HashMap<u32, u64> = HashMap::new();
        let mut mail: HashMap<u32, u64> = HashMap::new();
        for found in self.endings.values() {
            for (totals, counts) in
                [(&mut dns, &found.name_servers), (&mut mail, &found.mail_servers)]
            {
                for (operator, count) in counts {
                    *totals.entry(*operator).or_default() += count;
                }
            }
        }
        let providers = self.providers.iter().filter(|(name, _)| !name.contains('/'));
        let providers: HashMap<String, u64> = providers
            .map(|(name, provider)| (name.clone(), provider.summary.addresses))
            .collect();
        let endings = self.endings.iter();
        let endings: HashMap<String, u64> = endings
            .filter(|(_, found)| found.websites.total > 0)
            .map(|(name, found)| (name.clone(), found.websites.total as u64))
            .collect();

        let mut services: Vec<Link> = services
            .iter()
            .map(|(service, ranks)| service.link().count(ranks.len() as u64))
            .collect();
        services.sort_by_key(|link| Reverse(link.count));
        let mut newest: Vec<(&str, u32)> = self
            .registrations
            .iter()
            .filter(|(asn, _)| self.networks.contains_key(asn))
            .map(|(asn, found)| (&found.date[..], *asn))
            .collect();
        newest.sort_unstable_by(|left, right| right.cmp(left));
        let newest = newest.iter().take(TOP);
        let newest =
            newest.map(|(date, asn)| self.network_link(*asn).with("date", *date));
        let mut moved: Vec<&Fact> = self.transfers.ranges.iter().collect();
        let date = |fact: &Fact| fact.value["date"].as_str().unwrap_or("").to_string();
        moved.sort_by_key(|fact| Reverse(date(fact)));
        let moved = moved.iter().take(TOP).map(|fact| {
            range_link(fact.first, fact.last)
                .with("date", date(fact))
                .with("from", fact.value["from"].clone())
                .with("to", fact.value["to"].clone())
        });

        let facts = json!({
            "built": Timestamp::now().strftime("%Y-%m-%d").to_string(),
            "networks": self.networks.len(),
            "companies": self.organisations.names.len(),
            "routes": self.route_order.len(),
            "registered_ranges": self.registered.len(),
            "transfers": self.transfers.ranges.len(),
            "websites": self.ranked().count(),
            "domains_with_reverse_names": self.reverse.domains.len(),
            "countries": self.countries.len(),
            "cities": self.cities.len(),
            "providers": providers.len(),
            "website_endings": endings.len(),
            "services": services.len(),
            "categories": categories.total,
            "tor_relays": count_relays(&self.relays),
        });
        let provider_link =
            |name: &String, count| Some(self.provider_link(name).count(count));
        let lists = vec![
            ("categories", categories),
            (
                "networks_by_addresses",
                by(|world, asn| world.networks[&asn].summary.addresses),
            ),
            (
                "networks_by_users",
                by(|world, asn| world.users.networks.get(&asn).map_or(0, |it| it.total)),
            ),
            ("networks_by_customers", by(Self::cone)),
            (
                "networks_by_websites",
                by(|world, asn| world.networks[&asn].websites.total as u64),
            ),
            ("networks_by_risk", by(|world, asn| world.networks[&asn].summary.risky)),
            ("newest_networks", newest.collect()),
            ("latest_transfers", moved.collect()),
            ("countries", self.country_links(&countries)),
            ("cities", self.city_links(&cities)),
            ("providers", ranked(&providers, provider_link)),
            ("services", services.into()),
            (
                "website_endings",
                ranked(&endings, |name, count| Some(ending_link(name).count(count))),
            ),
            ("dns_operators", self.operator_links(&dns)),
            ("mail_operators", self.operator_links(&mail)),
        ];
        entities.add("overview", "all", facts, lists);
    }

    fn write_routes(&self, writer: &mut Writer) -> io::Result<()> {
        let found: Vec<_> = self.route_order.iter().zip(&self.route_summaries).collect();
        let records = in_parts(&found, |(prefix, summary)| {
            let mut route = self.routes.describe(**prefix, |asn| self.network_link(asn));
            let cities =
                self.city_links(summary.cities.iter().map(|(id, count)| (id, count)));
            let reverse =
                self.reverse_links(summary.reverse.iter().map(|(id, count)| (id, count)));
            let websites = self.website_links(&summary.websites);
            extend(
                &mut route,
                json!({
                    "summary": block_summary(&summary.summary, prefix.is_v4()),
                    "named_addresses": some(summary.named),
                    "cities": cities.links.iter().take(10).collect::<Vec<_>>(),
                    "reverse_domains": reverse.links,
                    "websites": (websites.total > 0).then(|| json!({
                        "total": websites.total,
                        "items": websites.links,
                    })),
                }),
            );
            (prefix.key(), clean(route).to_string())
        });
        write_table(writer, "routes", "routes", records)
    }

    fn write_registered(&self, writer: &mut Writer) -> io::Result<()> {
        let ends: Vec<(u128, u128)> =
            self.registered.iter().map(|network| (network.first, network.last)).collect();
        let found: Vec<(&Registered, u32)> =
            self.registered.iter().zip(parents(&ends)).collect();
        let records = in_parts(&found, |(network, parent)| {
            let facts = json!({
                "range": range_text(network.first, network.last),
                "company": self.company_link(&network.company),
                "country": network.country,
                "status": network.status,
                "created": network.created,
                "registry": network.registry,
            });
            range_record((network.first, network.last), *parent, facts)
        });
        write_table(writer, "registered", "registered networks", records)
    }

    fn ranked(&self) -> impl Iterator<Item = (u32, &Website)> {
        let ranked = self.websites.iter().enumerate();
        ranked.filter_map(|(rank, website)| Some((rank as u32, website.as_ref()?)))
    }

    fn write_websites(&self, writer: &mut Writer) -> io::Result<()> {
        let names =
            self.ranked().map(|(rank, website)| (rank.to_be_bytes(), &website.name));
        write_table(writer, "ranks", "websites", names)?;

        let mut hosted: Vec<([u8; 16], u32)> = Vec::new();
        for (rank, website) in self.ranked() {
            let addresses = website.addresses.iter().filter(|ip| is_public(**ip));
            hosted.extend(addresses.map(|ip| (ip.to_be_bytes(), rank)));
        }
        hosted.par_sort_unstable();
        hosted.dedup();
        let groups = hosted.chunk_by(|left, right| left.0 == right.0);
        let hosted =
            groups.map(|group| (group[0].0, pack_ranks(group.iter().map(|it| it.1))));
        write_table(writer, "hosted", "addresses with websites", hosted)
    }

    fn write_users(&self, writer: &mut Writer) -> io::Result<()> {
        type Operators = fn(&Website) -> BTreeSet<String>;
        let kinds: [(&str, Operators); 5] = [
            ("dns_users", |website| operators(website.name_servers())),
            ("mail_users", |website| operators(website.mail_servers())),
            ("sender_users", |website| website.policies().senders()),
            ("report_users", |website| website.policies().report_readers()),
            ("issuer_users", |website| operators(website.policies().issuers.into_iter())),
        ];
        for (table, operators) in kinds {
            let mut users: BTreeMap<String, Vec<u32>> = BTreeMap::new();
            for (rank, website) in self.ranked() {
                for operator in operators(website) {
                    if operator != website.name {
                        users.entry(operator).or_default().push(rank);
                    }
                }
            }
            write_ranks(writer, table, users)?;
        }

        let mut same_name: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for (rank, website) in self.ranked() {
            if let Some((name, _)) = website.name.split_once('.') {
                same_name.entry(name.to_string()).or_default().push(rank);
            }
        }
        same_name.retain(|_, ranks| ranks.len() > 1);
        write_ranks(writer, "same_name", same_name)
    }

    fn write_hosted(&self, writer: &mut Writer) -> io::Result<()> {
        let networks = self.networks.iter();
        let networks = networks.map(|(asn, it)| (asn.to_string(), &it.websites));
        write_ranks(writer, "asn_users", ranks_by(networks))?;
        let countries = self.countries.iter();
        let countries = countries.map(|(code, area)| (code.clone(), &area.websites));
        write_ranks(writer, "country_users", ranks_by(countries))?;
        let endings = self.endings.iter();
        let endings = endings.map(|(name, found)| (name.clone(), &found.websites));
        write_ranks(writer, "tld_users", ranks_by(endings))?;

        let companies = self.companies().iter();
        let companies = companies.map(|(id, asns)| (id.clone(), self.websites_of(asns)));
        let companies = companies.filter(|(_, ranks)| !ranks.is_empty());
        write_ranks(writer, "company_users", companies.collect())
    }

    fn write_servers(&self, writer: &mut Writer) -> io::Result<()> {
        let mut usage: HashMap<&str, [u64; 2]> = HashMap::new();
        for (_, website) in self.ranked() {
            website
                .name_servers()
                .for_each(|host| usage.entry(host).or_default()[0] += 1);
            website
                .mail_servers()
                .for_each(|host| usage.entry(host).or_default()[1] += 1);
        }
        let mut roles: BTreeMap<[u8; 16], Vec<(&str, [u64; 2])>> = BTreeMap::new();
        for (host, addresses) in &self.servers {
            let usage = usage.get(host.as_str()).copied().unwrap_or_default();
            for address in addresses.iter().filter(|address| is_public(**address)) {
                roles.entry(address.to_be_bytes()).or_default().push((host, usage));
            }
        }

        let records = roles.into_iter().map(|(address, mut hosts)| {
            hosts.sort_by_key(|(host, usage)| (Reverse(usage[0] + usage[1]), *host));
            let total =
                |role: usize| hosts.iter().map(|(_, usage)| usage[role]).sum::<u64>();
            let names = hosts.iter().take(HOSTS_PER_ADDRESS).map(|(host, usage)| {
                json!({
                    "host": host,
                    "name_server_for": some(usage[0]),
                    "mail_server_for": some(usage[1]),
                })
            });
            let facts = json!({
                "name_server_for": some(total(0)),
                "mail_server_for": some(total(1)),
                "host_count": hosts.len(),
                "hosts": names.collect::<Vec<_>>(),
            });
            (address, clean(facts).to_string())
        });
        write_table(writer, "servers", "name and mail server addresses", records)?;

        let hosts = self.servers.iter().map(|(host, addresses)| {
            let addresses: Vec<String> =
                addresses.iter().map(|number| address(*number).to_string()).collect();
            (host, json!(addresses).to_string())
        });
        write_table(writer, "hosts", "name and mail servers", hosts)
    }

    fn write_domains(&self, writer: &mut Writer) -> io::Result<()> {
        let ranges: Vec<&[(u32, u32, u32)]> =
            self.reverse.ranges.chunk_by(|left, right| left.0 == right.0).collect();
        let mut domains: Vec<(&str, Option<u32>, Option<usize>)> = Vec::new();
        for (rank, website) in self.ranked() {
            domains.push((&website.name, Some(rank), None));
        }
        for (position, group) in ranges.iter().enumerate() {
            let name = &self.reverse.domains[group[0].0 as usize];
            domains.push((name, None, Some(position)));
        }
        domains.par_sort_unstable_by_key(|(name, rank, _)| (*name, rank.is_none()));

        let groups: Vec<_> = domains.chunk_by(|left, right| left.0 == right.0).collect();
        let records = in_parts(&groups, |group| {
            let rank = group.iter().find_map(|(_, rank, _)| *rank);
            let reverse = group.iter().find_map(|(_, _, reverse)| *reverse);
            let reverse = reverse.map(|position| self.describe_reverse(ranges[position]));
            (group[0].0, self.describe_domain(rank, reverse).to_string())
        });
        write_table(writer, "domains", "domains", records)?;

        let records = groups.iter().filter_map(|group| {
            let position = group.iter().find_map(|(_, _, reverse)| *reverse)?;
            let ranges: Vec<(u32, u32)> =
                ranges[position].iter().map(|&(_, first, last)| (first, last)).collect();
            Some((group[0].0, pack_ranges(&ranges)))
        });
        write_table(writer, "reverse", "domains with reverse names", records)
    }

    fn describe_domain(&self, rank: Option<u32>, reverse: Option<Value>) -> Value {
        let Some(rank) = rank else {
            return json!({ "reverse": reverse });
        };
        let website = self.websites[rank as usize].as_ref().expect("a known website");
        let addresses = website.addresses.iter().map(|ip| address(*ip).to_string());
        let popularity = self.popularity[rank as usize];
        let policies = website.policies();
        let notes = website.notes.as_deref();
        let networks = notes.into_iter().flat_map(|notes| &notes.networks);
        let networks = networks.map(|&asn| self.network_link(asn));
        clean(json!({
            "rank": rank + 1,
            "ranks": {
                "tranco": some(popularity.tranco.into()),
                "umbrella": some(popularity.umbrella.into()),
                "majestic": some(popularity.majestic.into()),
                "common_crawl": some(popularity.common_crawl.into()),
                "chrome": some(popularity.chrome.into()),
            },
            "referring_networks": some(popularity.referring_networks.into()),
            "addresses": addresses.collect::<Vec<_>>(),
            "name_servers": website.name_servers().collect::<Vec<_>>(),
            "mail_servers": website.mail_servers().collect::<Vec<_>>(),
            "unanswered": website.unanswered(),
            "sender_policy": policies.sender_policy,
            "senders": policies.senders(),
            "report_action": policies.report_action(),
            "report_readers": policies.report_readers(),
            "certificate_issuers": policies.issuers,
            "is_signed": policies.is_signed.then_some(true),
            "organisation": notes.map(|notes| &notes.organisation),
            "networks": networks.take(OWN_NETWORKS).collect::<Vec<_>>(),
            "services": policies.services.iter().map(|it| it.link()).collect::<Vec<_>>(),
            "categories": self.website_categories(website),
            "reverse": reverse,
        }))
    }

    fn describe_reverse(&self, ranges: &[(u32, u32, u32)]) -> Value {
        let total: u64 =
            ranges.iter().map(|(_, first, last)| u64::from(last - first) + 1).sum();
        let hosts = self.reverse.samples[ranges[0].0 as usize].iter();
        let mut seen = HashSet::new();
        let hosts = hosts
            .filter(|(_, name)| seen.insert(name.as_str()))
            .map(|(ip, name)| json!([std::net::Ipv4Addr::from(*ip).to_string(), name]));
        let hosts: Vec<Value> = hosts.collect();
        json!({ "addresses": total, "ranges": ranges.len(), "hosts": hosts })
    }
}

fn in_parts<Item: Sync, Record: Send>(
    items: &[Item],
    describe: impl Fn(&Item) -> Record + Sync,
) -> impl Iterator<Item = Record> {
    let parts = items.chunks(PART);
    parts.flat_map(move |part| part.par_iter().map(&describe).collect::<Vec<_>>())
}

fn ranked<'a, Key: Ord + Clone + 'a>(
    counts: impl IntoIterator<Item = (&'a Key, &'a u64)>,
    link: impl Fn(&Key, u64) -> Option<Link>,
) -> List {
    let counts = counts.into_iter().map(|(key, count)| (key.clone(), *count));
    let counts = largest(counts, usize::MAX);
    let total = counts.len();
    let links = counts.iter().filter_map(|(key, count)| link(key, *count));
    List { links: links.collect(), total }
}

fn count_relays<'a>(addresses: impl IntoIterator<Item = &'a Fact>) -> usize {
    let relays = addresses.into_iter().map(|it| it.value["fingerprint"].as_str());
    relays.collect::<HashSet<_>>().len()
}

fn grouped<Key: Eq + Hash, Item, Group: Default + Extend<Item>>(
    pairs: impl IntoIterator<Item = (Key, Item)>,
) -> HashMap<Key, Group> {
    let mut groups: HashMap<Key, Group> = HashMap::new();
    for (key, item) in pairs {
        groups.entry(key).or_default().extend([item]);
    }
    groups
}

fn with_categories(link: Link, categories: &[String]) -> String {
    let mut entry = json!(link);
    entry["categories"] = json!(categories);
    entry.to_string()
}

fn numbered<Key: Ord>(
    mut entries: Vec<(Reverse<u64>, Key, String)>,
) -> Vec<([u8; 4], String)> {
    entries.sort_unstable();
    let entries = (0u32..).zip(entries);
    entries.map(|(position, (_, _, entry))| (position.to_be_bytes(), entry)).collect()
}

fn ranks_by<'a>(
    websites: impl Iterator<Item = (String, &'a Websites)>,
) -> BTreeMap<String, Vec<u32>> {
    let websites = websites.filter(|(_, websites)| websites.total > 0);
    websites.map(|(id, websites)| (id, websites.ranks.clone())).collect()
}

fn write_table<Key: AsRef<[u8]>, Value: AsRef<[u8]>>(
    writer: &mut Writer,
    name: &str,
    content: &str,
    records: impl IntoIterator<Item = (Key, Value)>,
) -> io::Result<()> {
    let count = writer.table(name, records)?;
    eprintln!("       {count} {content}");
    Ok(())
}

fn write_facts(writer: &mut Writer, name: &str, facts: &[Fact]) -> io::Result<()> {
    let mut ranges: BTreeMap<(u128, Reverse<u128>), Vec<&Value>> = BTreeMap::new();
    for fact in facts {
        ranges.entry((fact.first, Reverse(fact.last))).or_default().push(&fact.value);
    }
    let ends: Vec<(u128, u128)> =
        ranges.keys().map(|(first, last)| (*first, last.0)).collect();
    let records =
        ranges.into_iter().zip(parents(&ends)).map(|(((first, last), facts), parent)| {
            let facts = json!({ "range": range_text(first, last.0), "facts": facts });
            range_record((first, last.0), parent, facts)
        });
    write_table(writer, name, name, records)
}

fn write_ranks(
    writer: &mut Writer,
    name: &str,
    users: BTreeMap<String, Vec<u32>>,
) -> io::Result<()> {
    let records = users.into_iter().map(|(key, ranks)| (key, pack_ranks(ranks)));
    write_table(writer, name, name, records)
}

fn range_record(
    (first, last): (u128, u128),
    parent: u32,
    facts: Value,
) -> ([u8; 32], Vec<u8>) {
    let mut key = [0; 32];
    key[..16].copy_from_slice(&first.to_be_bytes());
    key[16..].copy_from_slice(&(!last).to_be_bytes());
    let mut value = parent.to_be_bytes().to_vec();
    value.extend(clean(facts).to_string().bytes());
    (key, value)
}

fn parents(ranges: &[(u128, u128)]) -> Vec<u32> {
    let mut open: Vec<usize> = Vec::new();
    let mut parents = Vec::with_capacity(ranges.len());
    for (number, (_, last)) in ranges.iter().enumerate() {
        while open.last().is_some_and(|&outer| ranges[outer].1 < *last) {
            open.pop();
        }
        parents.push(open.last().map_or(u32::MAX, |&outer| outer as u32));
        open.push(number);
    }
    parents
}

fn pack_ranks(ranks: impl IntoIterator<Item = u32>) -> Vec<u8> {
    let ranks: Vec<u32> = ranks.into_iter().collect();
    let mut output = Vec::new();
    push_varint(&mut output, ranks.len() as u64);
    let mut previous = 0;
    for rank in ranks {
        push_varint(&mut output, u64::from(rank - previous));
        previous = rank;
    }
    output
}

fn transfer_links(transfers: &[&Fact], company: &str) -> List {
    let mut transfers = transfers.to_vec();
    let text = |transfer: &Fact, field: &str| {
        transfer.value[field].as_str().unwrap_or_default().to_string()
    };
    transfers.sort_by_key(|transfer| (Reverse(text(transfer, "date")), transfer.first));
    let links = transfers.iter().map(|transfer| {
        let is_sale = text(transfer, "from").eq_ignore_ascii_case(company);
        let side = if is_sale { "to" } else { "from" };
        range_link(transfer.first, transfer.last)
            .with("date", text(transfer, "date"))
            .with(side, text(transfer, side))
    });
    links.collect()
}

fn range_link(first: u128, last: u128) -> Link {
    let text = range_text(first, last);
    let size = if is_v4(first) { (last - first) as u64 + 1 } else { 0 };
    if text.contains('/') {
        return Link::new("network", text, "", "").count(size);
    }
    Link::new("ip", address(first), &text, "").count(size)
}

fn some(count: u64) -> Option<u64> {
    (count > 0).then_some(count)
}

fn extend(facts: &mut Value, more: Value) {
    if let (Value::Object(facts), Value::Object(more)) = (facts, more) {
        facts.extend(more);
    }
}

/// The IPv6 blocks are too large to count their addresses.
fn block_summary(summary: &Summary, is_v4: bool) -> Value {
    let mut facts = without(summary.facts(), "addresses");
    facts["unit"] = if is_v4 { "address" } else { "/64" }.into();
    facts
}

fn without(mut facts: Value, field: &str) -> Value {
    facts.as_object_mut().and_then(|facts| facts.remove(field));
    facts
}

fn domain_link(name: &str) -> Link {
    Link::new("domain", name, "", "")
}

fn operator_link(name: &str) -> Link {
    Link::new("domain", name, operator_name(name), "")
}

fn is_named_after(company: &str, parent: &str) -> bool {
    let words = |name: &str| {
        let words = name.split(|letter: char| !letter.is_alphanumeric());
        let words = words.filter(|word| !word.is_empty()).map(str::to_lowercase);
        words.collect::<Vec<_>>()
    };
    !parent.is_empty() && words(company).starts_with(&words(parent))
}

fn ending_link(name: &str) -> Link {
    Link::new("tld", name, &format!(".{name}"), "")
}

fn weight(size: u64) -> f64 {
    (size as f64).log2()
}

fn distance(left: (f64, f64), right: (f64, f64)) -> f64 {
    const EARTH_KM: f64 = 6371.0;
    let [latitude, longitude] = [right.0 - left.0, right.1 - left.1].map(f64::to_radians);
    let [from, to] = [left.0, right.0].map(|degrees| degrees.to_radians().cos());
    let half =
        (latitude / 2.0).sin().powi(2) + from * to * (longitude / 2.0).sin().powi(2);
    2.0 * EARTH_KM * half.sqrt().asin()
}

fn memory_in_use() -> usize {
    const PAGES_PER_MEGABYTE: usize = 256;
    let pages = fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let resident = pages.split(' ').nth(1).and_then(|pages| pages.parse::<usize>().ok());
    resident.unwrap_or(0) / PAGES_PER_MEGABYTE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_subsidiary_is_not_the_company_it_belongs_to() {
        assert!(is_named_after("Amazon.com, Inc.", "Amazon"));
        assert!(!is_named_after("Google LLC", "Alphabet Inc."));
        assert!(!is_named_after("Amazonas Net", "Amazon"));
        assert!(!is_named_after("Google LLC", ""));
    }

    #[test]
    fn parents_enclose_their_ranges() {
        let ranges = [(0, 99), (0, 9), (3, 4), (10, 19), (200, 201)];
        assert_eq!(parents(&ranges), [u32::MAX, 0, 1, 0, u32::MAX]);
    }

    #[test]
    fn distances_are_in_kilometers() {
        let (berlin, munich) = ((52.52, 13.405), (48.137, 11.575));
        assert!((distance(berlin, munich) - 504.0).abs() < 5.0);
    }
}
