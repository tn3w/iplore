use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs, io,
    time::Instant,
};

use rayon::prelude::*;
use serde_json::{Value, json};
use store::{Writer, pack_ranges, push_varint};

use crate::{
    bulk::Fact,
    categories::{Categories, Service, industry, main_service},
    output::{Entities, Link, List, clean, largest},
    search::Search,
    sources::{Exchange, Facility, Registered, Sources},
    space::{Prefix, address, is_public, is_v4, number, range_text},
    world::{Summary, Website, Websites, World, ending, operators},
};

const LISTED: usize = 1000;
const PART: usize = 1 << 16;
const TOP: usize = 200;
const NEARBY_KM: f64 = 40.0;
const NEIGHBOUR_KM: f64 = 60.0;
const NEIGHBOURS: usize = 24;
const SEARCHABLE_DOMAINS: usize = 300_000;
const OWN_NETWORKS: usize = 50;
const HOSTS_PER_ADDRESS: usize = 20;
const VALUES_PER_RELATION: usize = 30;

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

        self.add_networks(&mut entities, &mut search, &mut categories);
        self.add_companies(&mut entities, &mut search, &mut categories);
        let categories =
            self.add_categories(&mut entities, &mut search, categories, &websites);
        self.add_countries(&mut entities, &mut search);
        self.add_cities(&mut entities, &mut search);
        self.add_exchanges(&mut entities, &mut search);
        self.add_facilities(&mut entities, &mut search);
        self.add_providers(&mut entities, &mut search);
        self.add_endings(&mut entities, &mut search);
        let services = self.add_services(&mut entities, &mut search, services);
        self.add_overview(&mut entities, categories, &services);
        for (rank, website) in self.websites.iter().take(SEARCHABLE_DOMAINS).enumerate() {
            if let Some(website) = website {
                let weight = 24.0 - (rank as f64 + 1.0).log2();
                search.add(Link::new("domain", &website.name, "", ""), weight);
            }
        }
        report(writer.table("entities", entities.records)?, "entities");
        report(writer.table("pages", entities.pages)?, "further pages");
        report(writer.table("search", search.records())?, "search prefixes");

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
        self.write_servers(&mut writer)?;
        self.write_domains(&mut writer)?;
        writer.finish()
    }

    fn name_of(&self, asn: u32) -> &str {
        let Some(network) = self.networks.get(&asn) else {
            return "";
        };
        let listed = network.operator["company"].as_str();
        let peering = || self.peering.get(&asn).map(|network| network.name.as_str());
        let company = || {
            let company = self.organisations.names.get(&network.company_id);
            company.map(|(name, _)| name.as_str())
        };
        listed.or_else(peering).or_else(company).unwrap_or(&network.handle)
    }

    fn country_of(&self, asn: u32) -> &str {
        let Some(network) = self.networks.get(&asn) else {
            return "";
        };
        let company = || {
            let company = self.organisations.names.get(&network.company_id);
            company.map_or("", |(_, country)| country.as_str())
        };
        network.operator["country"].as_str().unwrap_or_else(company)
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

    fn city_links<'a>(
        &self,
        counts: impl IntoIterator<Item = (&'a u32, &'a u64)>,
    ) -> List {
        ranked(counts, |id, count| Some(self.city_link(*id)?.count(count)))
    }

    fn operator_links(&self, counts: &HashMap<u32, u64>) -> List {
        ranked(counts, |label, count| {
            Some(domain_link(&self.labels.names[*label as usize]).count(count))
        })
    }

    fn ending_links(&self, counts: &HashMap<u32, u64>) -> List {
        ranked(counts, |label, count| {
            let name = &self.labels.names[*label as usize];
            Some(Link::new("tld", name, &format!(".{name}"), "").count(count))
        })
    }

    fn reverse_links<'a>(
        &self,
        counts: impl Iterator<Item = (&'a u32, &'a u64)>,
    ) -> List {
        let mut list = ranked(counts, |domain, count| {
            Some(domain_link(&self.reverse.domains[*domain as usize]).count(count))
        });
        list.links.truncate(TOP);
        list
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
        Some(domain_link(&website.name).note(format!("#{}", rank + 1)))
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
        let links = networks.iter().map(|&asn| match self.cone(asn) {
            0 => self.network_link(asn),
            cone => self.network_link(asn).note(format!("cone {cone}")),
        });
        links.collect::<Vec<_>>().into()
    }

    fn prefix_links(&self, asn: u32, prefixes: impl Iterator<Item = Prefix>) -> List {
        let mut prefixes: Vec<Prefix> = prefixes.collect();
        prefixes.sort_by_key(|prefix| (!prefix.is_v4(), *prefix));
        let links = prefixes.iter().map(|prefix| {
            let status = self.routes.rpki(*prefix, asn);
            let link = Link::new("network", prefix, "", "").count(prefix.addresses());
            link.note(format!("rpki {status}"))
        });
        links.collect::<Vec<_>>().into()
    }

    fn relay_links(&self, relays: &[&Fact]) -> List {
        let mut relays = relays.to_vec();
        let speed = |relay: &Fact| relay.value["bytes_per_second"].as_u64().unwrap_or(0);
        relays.sort_by_key(|relay| (Reverse(speed(relay)), relay.first));
        let links = relays.iter().map(|relay| {
            let name = relay.value["nickname"].as_str().unwrap_or_default();
            let role = if relay.value["is_exit"] == true { "exit" } else { "relay" };
            let speed = format!("{role}, {} Mbit/s", speed(relay) * 8 / 1_000_000);
            Link::new("ip", address(relay.first), name, "").note(speed)
        });
        links.collect::<Vec<_>>().into()
    }

    fn add_networks(
        &self,
        entities: &mut Entities,
        search: &mut Search,
        categories: &mut Categories,
    ) {
        let exchanges = by_id(&self.exchanges, |exchange| exchange.id);
        let facilities = by_id(&self.facilities, |facility| facility.id);
        let ports = self.ports_by_network();
        let presences = self.presences_by_network();
        let mut relays: HashMap<u32, Vec<&Fact>> = HashMap::new();
        for relay in &self.relays {
            if let Some(asn) = self.routes.origin(relay.first) {
                relays.entry(asn).or_default().push(relay);
            }
        }

        for (&asn, network) in &self.networks {
            let is_known = !network.operator.is_null() || !network.handle.is_empty();
            if !is_known && network.prefixes.is_empty() {
                continue;
            }
            let count_v4 =
                network.prefixes.iter().filter(|prefix| prefix.is_v4()).count();
            let mut permitted: BTreeMap<&str, u64> = BTreeMap::new();
            let mut documented: BTreeMap<&str, u64> = BTreeMap::new();
            for prefix in &network.prefixes {
                *permitted.entry(self.routes.rpki(*prefix, asn)).or_default() += 1;
                *documented.entry(self.routes.irr(*prefix, asn)).or_default() += 1;
            }
            let contested =
                network.prefixes.iter().filter(|it| self.routes.origins[*it].len() > 1);
            let invalid = network
                .prefixes
                .iter()
                .filter(|prefix| self.routes.rpki(**prefix, asn) == "invalid");
            let peering = self.peering.get(&asn);
            let registration = self.registrations.get(&asn);
            let users = self.users.get(&asn);

            let found = self.network_categories(asn, network);
            categories.add_network(&found, asn, network.summary.addresses);

            let mut facts = network.summary.facts();
            extend(
                &mut facts,
                json!({
                    "asn": asn,
                    "categories": found,
                    "name": self.name_of(asn),
                    "handle": network.handle,
                    "country": self.country_of(asn),
                    "company": self.company_link(&network.company_id),
                    "category": network.operator["category"],
                    "website": network.operator["website"],
                    "postal_address": network.operator["address"],
                    "abuse_email": network.operator["abuse_email"],
                    "tier": network.operator["tier"],
                    "cone": network.operator["cone"],
                    "risk": network.risk,
                    "users": users.map(|it| it.users).or(some(network.users)),
                    "country_share_percent": users.map(|users| users.country_percent),
                    "world_share_percent": users.map(|users| users.world_percent),
                    "registered": registration.map(|it| &it.date),
                    "registry": registration.map(|it| &it.registry),
                    "status": registration.map(|it| &it.status),
                    "prefixes_v4": count_v4,
                    "prefixes_v6": network.prefixes.len() - count_v4,
                    "rpki": permitted,
                    "irr": documented,
                    "probes": self.probes.get(&asn),
                    "websites": network.websites.total,
                    "tor_relays": relays.get(&asn).map(Vec::len),
                    "transfers": self.transfers.networks.get(&asn),
                    "peering": peering.map(|peering| json!({
                        "peeringdb": peering.id,
                        "type": peering.info_type,
                        "policy": peering.policy_general,
                        "traffic": peering.info_traffic,
                        "ratio": peering.info_ratio,
                        "scope": peering.info_scope,
                        "as_set": peering.irr_as_set,
                        "looking_glass": peering.looking_glass,
                        "website": peering.website,
                        "policy_page": peering.policy_url,
                        "also_known_as": peering.aka,
                        "status_page": peering.status_dashboard,
                    })),
                }),
            );

            let permits = self.upstream_permits.get(&asn).map_or(&[][..], |it| it);
            let ports = exchange_links(ports.get(&asn), &exchanges);
            let housed = presences.get(&asn).into_iter().flatten();
            let housed =
                housed.filter_map(|id| facilities.get(id).map(|it| facility_link(it)));
            let siblings =
                self.organisations.networks.get(&asn).map(|(_, company)| company);
            let siblings = siblings.filter(|company| !company.is_empty());
            let siblings = siblings.map(|company| self.siblings(company, asn));

            let lists = vec![
                ("prefixes", self.prefix_links(asn, network.prefixes.iter().copied())),
                ("contested_prefixes", self.prefix_links(asn, contested.copied())),
                ("invalid_prefixes", self.prefix_links(asn, invalid.copied())),
                ("upstreams", self.neighbours(&network.providers)),
                ("authorised_upstreams", self.neighbours(permits)),
                ("customers", self.neighbours(&network.customers)),
                ("peers", self.neighbours(&network.peers)),
                ("siblings", siblings.unwrap_or_default()),
                ("exchanges", ports),
                ("facilities", housed.collect::<Vec<_>>().into()),
                ("countries", self.country_links(&network.countries)),
                ("cities", self.city_links(&network.cities)),
                ("websites", self.website_links(&network.websites)),
                ("website_endings", self.ending_links(&network.hosting.endings)),
                ("website_dns", self.operator_links(&network.hosting.name_servers)),
                ("website_mail", self.operator_links(&network.hosting.mail_servers)),
                ("reverse_domains", self.reverse_links(network.reverse.iter())),
                ("relays", self.relay_links(relays.get(&asn).map_or(&[], |it| it))),
            ];
            entities.add("asn", &asn.to_string(), facts, lists);

            let size = network.summary.addresses / 256 + network.users / 64 + 1;
            search.add(self.network_link(asn).note(&network.handle), weight(size));
        }
    }

    fn siblings(&self, company: &str, asn: u32) -> List {
        let networks = self.companies().get(company).map_or(&[][..], |networks| networks);
        let networks = networks.iter().filter(|sibling| **sibling != asn);
        let counts: HashMap<u32, u64> = networks
            .map(|sibling| (*sibling, self.networks[sibling].summary.addresses))
            .collect();
        self.network_links(&counts)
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

    fn ports_by_network(&self) -> HashMap<u32, BTreeMap<u32, u64>> {
        let mut ports: HashMap<u32, BTreeMap<u32, u64>> = HashMap::new();
        for port in &self.ports {
            *ports.entry(port.asn).or_default().entry(port.ix_id).or_default() +=
                port.speed;
        }
        ports
    }

    fn presences_by_network(&self) -> HashMap<u32, BTreeSet<u32>> {
        let mut presences: HashMap<u32, BTreeSet<u32>> = HashMap::new();
        for presence in &self.presences {
            presences.entry(presence.local_asn).or_default().insert(presence.fac_id);
        }
        presences
    }

    fn add_companies(
        &self,
        entities: &mut Entities,
        search: &mut Search,
        categories: &mut Categories,
    ) {
        let exchanges = by_id(&self.exchanges, |exchange| exchange.id);
        let facilities = by_id(&self.facilities, |facility| facility.id);
        let ports = self.ports_by_network();
        let presences = self.presences_by_network();
        let mut ranges: HashMap<&str, Vec<&Registered>> = HashMap::new();
        for network in &self.registered {
            ranges.entry(&*network.company).or_default().push(network);
        }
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
            let mut websites = BTreeSet::new();
            let mut website_total = 0;
            let mut countries: HashMap<String, u64> = HashMap::new();
            let mut connected: BTreeMap<u32, u64> = BTreeMap::new();
            let mut housed: BTreeSet<u32> = BTreeSet::new();
            for asn in networks {
                let network = &self.networks[asn];
                summary.include(&network.summary);
                websites.extend(&network.websites.ranks);
                website_total += network.websites.total;
                for (code, count) in &network.countries {
                    *countries.entry(code.clone()).or_default() += count;
                }
                for (exchange, speed) in ports.get(asn).into_iter().flatten() {
                    *connected.entry(*exchange).or_default() += speed;
                }
                housed.extend(presences.get(asn).into_iter().flatten());
            }
            let websites = Websites {
                total: website_total,
                ranks: websites.into_iter().take(1000).collect(),
            };
            let addresses: HashMap<u32, u64> = networks
                .iter()
                .map(|asn| (*asn, self.networks[asn].summary.addresses))
                .collect();

            let mut facts = summary.facts();
            extend(&mut facts, json!({ "name": name, "country": country }));
            let contact = self.organisations.abuse_contacts.get(id);
            extend(&mut facts, json!({ "abuse_email": contact.map(|email| &**email) }));
            extend(&mut facts, self.encyclopedia(networks));
            let kinds =
                networks.iter().map(|asn| &self.networks[asn].operator["category"]);
            let industries = facts["industry"].as_array().into_iter().flatten();
            let found = kinds
                .filter_map(|kind| kind.as_str().map(String::from))
                .chain(industries.filter_map(|name| name.as_str().map(industry)));
            let found: BTreeSet<String> = found.filter(|it| !it.is_empty()).collect();
            let found: Vec<String> = found.into_iter().collect();
            let company = Link::new("company", id, name, country);
            categories.add_company(&found, summary.addresses, &company);
            extend(&mut facts, json!({ "categories": found }));
            ranges.sort_by_key(|range| {
                (!is_v4(range.first), Reverse(range.last - range.first))
            });
            let registered = List {
                total: ranges.len(),
                links: ranges
                    .iter()
                    .take(LISTED)
                    .map(|range| {
                        let link = range_link(range.first, range.last);
                        link.note(&range.name).count(size(range.first, range.last))
                    })
                    .collect(),
            };
            let transfers = transfers.get(&name.to_lowercase()).map_or(&[][..], |it| it);
            let housed = housed.iter().filter_map(|id| facilities.get(id));

            let lists = vec![
                ("asns", self.network_links(&addresses)),
                ("registered", registered),
                ("transfers", transfer_links(transfers, name)),
                ("countries", self.country_links(&countries)),
                ("websites", self.website_links(&websites)),
                ("exchanges", exchange_links(Some(&connected), &exchanges)),
                (
                    "facilities",
                    housed.map(|it| facility_link(it)).collect::<Vec<_>>().into(),
                ),
            ];
            let total = summary.addresses;
            entities.add("company", id, facts, lists);
            if total > 0 {
                search.add(company, weight(total / 256 + 1));
            }
        }
    }

    fn encyclopedia(&self, networks: &[u32]) -> Value {
        let Some(company) = networks.iter().find_map(|asn| self.wikidata.get(asn)) else {
            return json!({});
        };
        let id = company.item.rsplit('/').next().unwrap_or_default();
        let mut facts = json!({
            "description": company.description,
            "founded": company.founded.parse::<u32>().ok(),
            "employees": company.employees.parse::<f64>().ok().map(|count| count as u64),
            "parent": company.parent,
            "headquarters": company.headquarters,
            "website": company.website,
            "wikidata": id,
        });
        for (relation, values) in
            self.company_facts.get(id).into_iter().flat_map(|known| &known.relations)
        {
            if relation != "revenue" {
                let values: Vec<&String> =
                    values.iter().take(VALUES_PER_RELATION).collect();
                facts[relation] = json!(values);
            }
        }
        facts
    }

    fn add_countries(&self, entities: &mut Entities, search: &mut Search) {
        let mut exchanges: HashMap<&str, Vec<Link>> = HashMap::new();
        for exchange in &self.exchanges {
            let link = exchange_link(exchange).note(&exchange.city);
            exchanges.entry(&exchange.country).or_default().push(link);
        }
        let mut facilities: HashMap<&str, Vec<Link>> = HashMap::new();
        for facility in &self.facilities {
            facilities
                .entry(&facility.country)
                .or_default()
                .push(facility_link(facility));
        }
        let mut registered: HashMap<&str, Vec<u32>> = HashMap::new();
        for asn in self.networks.keys() {
            registered.entry(self.country_of(*asn)).or_default().push(*asn);
        }

        for (code, area) in &self.countries {
            let known = self.country_facts.get(code).cloned().unwrap_or_default();
            let networks =
                registered.get(code.as_str()).map_or(&[][..], |networks| networks);
            let mut permitted: BTreeMap<&str, u64> = BTreeMap::new();
            let mut by_users: HashMap<u32, u64> = HashMap::new();
            for asn in networks {
                for prefix in &self.networks[asn].prefixes {
                    *permitted.entry(self.routes.rpki(*prefix, *asn)).or_default() += 1;
                }
                if let Some(users) = self.users.get(asn) {
                    by_users.insert(*asn, users.users);
                }
            }
            let internet_users: u64 = by_users.values().sum();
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
                    "internet_users": some(internet_users),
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
                ("networks_by_users", self.network_links(&by_users)),
                ("cities", self.city_links(&area.cities)),
                ("websites", self.website_links(&area.websites)),
                ("exchanges", exchanges.remove(code.as_str()).unwrap_or_default().into()),
                (
                    "facilities",
                    facilities.remove(code.as_str()).unwrap_or_default().into(),
                ),
                ("neighbours", neighbours.collect::<Vec<_>>().into()),
            ];
            entities.add("country", code, facts, lists);
            search.add(self.country_link(code), 30.0);
        }
    }

    fn add_cities(&self, entities: &mut Entities, search: &mut Search) {
        let mut facilities: HashMap<&str, Vec<&Facility>> = HashMap::new();
        for facility in &self.facilities {
            facilities.entry(&facility.country).or_default().push(facility);
        }
        let mut places: HashMap<&str, Vec<(f64, u32)>> = HashMap::new();
        for id in self.cities.keys() {
            if let Some(city) = self.city_names.get(id) {
                places.entry(&city.country).or_default().push((city.latitude, *id));
            }
        }
        places
            .values_mut()
            .for_each(|it| it.sort_by(|left, right| left.0.total_cmp(&right.0)));

        for (id, area) in &self.cities {
            let Some(city) = self.city_names.get(id) else {
                continue;
            };
            let position = (city.latitude, city.longitude);
            let local = facilities.get(city.country.as_str()).into_iter().flatten();
            let mut local: Vec<(f64, &&Facility)> = local
                .filter_map(|facility| {
                    let place = (facility.latitude?, facility.longitude?);
                    Some((distance(position, place), facility))
                })
                .filter(|(distance, _)| *distance <= NEARBY_KM)
                .collect();
            local.sort_by(|left, right| left.0.total_cmp(&right.0));
            let near: HashSet<u32> =
                local.iter().map(|(_, facility)| facility.id).collect();
            let present = self.exchange_facilities.iter();
            let present = present.filter(|presence| near.contains(&presence.fac_id));
            let present: HashSet<u32> = present.map(|presence| presence.ix_id).collect();
            let exchanges = self.exchanges.iter().filter(|exchange| {
                present.contains(&exchange.id) && exchange.country == city.country
            });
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
            let facilities = local.iter().map(|(distance, facility)| {
                facility_link(facility).note(format!("{distance:.0} km"))
            });
            let lists = vec![
                ("networks", self.network_links(&area.networks)),
                ("facilities", facilities.collect::<Vec<_>>().into()),
                ("exchanges", exchanges.map(exchange_link).collect::<Vec<_>>().into()),
                ("nearby", self.nearby(*id, position, nearby)),
            ];
            entities.add("city", &id.to_string(), facts, lists);
            let link =
                Link::new("city", id, &city.name, &city.country).note(&area.region);
            search.add(link, weight(city.population / 16 + 1));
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
                        .note(format!("{distance:.0} km")),
                )
            });
        links.collect::<Vec<_>>().into()
    }

    fn add_exchanges(&self, entities: &mut Entities, search: &mut Search) {
        let facilities = by_id(&self.facilities, |facility| facility.id);
        let mut ports: HashMap<u32, BTreeMap<u32, u64>> = HashMap::new();
        let mut with_v6: HashMap<u32, BTreeSet<u32>> = HashMap::new();
        for port in &self.ports {
            *ports.entry(port.ix_id).or_default().entry(port.asn).or_default() +=
                port.speed;
            if port.ipaddr6.is_some() {
                with_v6.entry(port.ix_id).or_default().insert(port.asn);
            }
        }
        let mut prefixes: HashMap<u32, Vec<Link>> = HashMap::new();
        for prefix in &self.exchange_prefixes {
            let link = Link::new("network", &prefix.prefix, "", "");
            prefixes.entry(prefix.ixlan_id).or_default().push(link);
        }

        for exchange in &self.exchanges {
            let members = ports.remove(&exchange.id).unwrap_or_default();
            let capacity: u64 = members.values().sum();
            let count = members.len() as u64;
            let mut countries: HashMap<String, u64> = HashMap::new();
            let mut categories: BTreeMap<String, u64> = BTreeMap::new();
            for asn in members.keys() {
                *countries.entry(self.country_of(*asn).to_string()).or_default() += 1;
                let category = self.networks.get(asn).map(|network| &network.operator);
                let category =
                    category.and_then(|operator| operator["category"].as_str());
                if let Some(category) = category {
                    *categories.entry(category.to_string()).or_default() += 1;
                }
            }
            let members = ranked(&members, |asn, speed| {
                let link = self.network_link(*asn);
                Some(if speed > 0 { link.note(speed_text(speed)) } else { link })
            });
            let present =
                self.exchange_facilities.iter().filter(|it| it.ix_id == exchange.id);
            let present = present.filter_map(|presence| facilities.get(&presence.fac_id));
            let present = present.map(|facility| facility_link(facility));

            let facts = json!({
                "name": exchange.name,
                "long_name": exchange.name_long,
                "city": exchange.city,
                "country": self.country_link(&exchange.country),
                "website": exchange.website,
                "members": count,
                "members_with_ipv6": with_v6.get(&exchange.id).map(BTreeSet::len),
                "member_categories": categories,
                "capacity_mbps": capacity,
            });
            let lists = vec![
                ("members", members),
                ("member_countries", self.country_links(&countries)),
                ("prefixes", prefixes.remove(&exchange.id).unwrap_or_default().into()),
                ("facilities", present.collect::<Vec<_>>().into()),
            ];
            entities.add("exchange", &exchange.id.to_string(), facts, lists);
            search.add(
                exchange_link(exchange).note(&exchange.city),
                weight(count * 64 + 1),
            );
        }
    }

    fn add_facilities(&self, entities: &mut Entities, search: &mut Search) {
        let exchanges = by_id(&self.exchanges, |exchange| exchange.id);
        let mut tenants: HashMap<u32, BTreeSet<u32>> = HashMap::new();
        for presence in &self.presences {
            tenants.entry(presence.fac_id).or_default().insert(presence.local_asn);
        }
        let mut owned: HashMap<&str, Vec<&Facility>> = HashMap::new();
        for facility in &self.facilities {
            owned.entry(&facility.org_name).or_default().push(facility);
        }

        for facility in &self.facilities {
            let tenants = tenants.remove(&facility.id).unwrap_or_default();
            let count = tenants.len() as u64;
            let mut countries: HashMap<String, u64> = HashMap::new();
            for asn in &tenants {
                *countries.entry(self.country_of(*asn).to_string()).or_default() += 1;
            }
            let tenants: HashMap<u32, u64> = tenants
                .into_iter()
                .map(|asn| {
                    (asn, self.networks.get(&asn).map_or(0, |it| it.summary.addresses))
                })
                .collect();
            let present =
                self.exchange_facilities.iter().filter(|it| it.fac_id == facility.id);
            let present = present.filter_map(|presence| exchanges.get(&presence.ix_id));
            let same_owner = owned[facility.org_name.as_str()].iter();
            let same_owner = same_owner.filter(|other| other.id != facility.id);
            let place = facility.latitude.zip(facility.longitude);
            let mut nearby: Vec<(f64, &Facility)> = self
                .facilities
                .iter()
                .filter(|other| {
                    other.id != facility.id && other.country == facility.country
                })
                .filter_map(|other| {
                    let distance = distance(place?, other.latitude.zip(other.longitude)?);
                    (distance <= NEARBY_KM).then_some((distance, other))
                })
                .collect();
            nearby.sort_by(|left, right| left.0.total_cmp(&right.0));
            let nearby = nearby.iter().take(NEIGHBOURS).map(|(distance, other)| {
                facility_link(other).note(format!("{distance:.1} km"))
            });

            let facts = json!({
                "name": facility.name,
                "operator": facility.org_name,
                "postal_address": facility.address1,
                "city": facility.city,
                "country": self.country_link(&facility.country),
                "latitude": facility.latitude,
                "longitude": facility.longitude,
                "website": facility.website,
                "networks": count,
            });
            let present = present.map(|exchange| exchange_link(exchange));
            let lists = vec![
                ("networks", self.network_links(&tenants)),
                ("exchanges", present.collect::<Vec<_>>().into()),
                ("countries", self.country_links(&countries)),
                (
                    "same_operator",
                    same_owner.map(|it| facility_link(it)).collect::<Vec<_>>().into(),
                ),
                ("nearby", nearby.collect::<Vec<_>>().into()),
            ];
            entities.add("facility", &facility.id.to_string(), facts, lists);
            search.add(facility_link(facility), weight(count * 16 + 1));
        }
    }

    fn add_providers(&self, entities: &mut Entities, search: &mut Search) {
        for (name, provider) in
            self.providers.iter().filter(|(name, _)| !name.contains('/'))
        {
            let mut ranges = provider.ranges.clone();
            ranges.sort_by_key(|prefix| (!prefix.is_v4(), *prefix));
            let total = ranges.len();
            let ranges = ranges.into_iter().take(LISTED).map(|prefix| {
                if prefix.length == 128 {
                    return Link::new("ip", address(prefix.start), "", "");
                }
                Link::new("network", prefix, "", "").count(prefix.addresses())
            });
            let main = main_service(&provider.summary);

            let mut facts = provider.summary.facts();
            extend(&mut facts, json!({ "name": name, "service": main, "ranges": total }));
            let lists = vec![
                ("ranges", List { links: ranges.collect(), total }),
                ("networks", self.network_links(&provider.networks)),
                ("countries", self.country_links(&provider.countries)),
                ("cities", self.city_links(&provider.cities)),
            ];
            entities.add("provider", name, facts, lists);
            let link = Link::new("provider", name, name, "").note(main);
            search.add(link, weight(provider.summary.addresses + 4096));
        }
    }

    fn add_endings(&self, entities: &mut Entities, search: &mut Search) {
        for (name, found) in &self.endings {
            let known = self.endings_known.get(name);
            let country = self
                .country_facts
                .iter()
                .find(|(_, facts)| facts.top_level_domain == *name)
                .map(|(code, _)| self.country_link(code));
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
                ("websites", self.website_links(&found.websites)),
                ("networks", self.network_links(&found.networks)),
                ("website_dns", self.operator_links(&found.name_servers)),
                ("website_mail", self.operator_links(&found.mail_servers)),
            ];
            entities.add("tld", name, facts, lists);
            let link = Link::new("tld", name, &format!(".{name}"), "");
            search.add(link, weight(found.websites.total as u64 + 1));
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
            let companies =
                companies.map(|(addresses, company)| company.count(addresses));
            let companies: Vec<Link> = companies.collect();
            let mut countries: HashMap<String, u64> = HashMap::new();
            for asn in members.networks.keys() {
                *countries.entry(self.country_of(*asn).to_string()).or_default() += 1;
            }

            let total = members.networks.len().max(websites).max(companies.len());
            let link = Link::new("category", &id, &name, "").count(total as u64);
            search.add(link.clone(), weight(total as u64 + 1));
            links.push(link);

            let facts = json!({
                "name": name,
                "networks": some(members.networks.len() as u64),
                "companies": some(companies.len() as u64),
                "websites": some(websites as u64),
                "addresses": some(members.networks.values().sum()),
            });
            let lists = vec![
                ("networks", self.network_links(&members.networks)),
                (
                    "companies",
                    List {
                        total: companies.len(),
                        links: companies.into_iter().take(LISTED).collect(),
                    },
                ),
                ("countries", self.country_links(&countries)),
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
            let endings = ranked(&endings, |name, count| {
                Some(Link::new("tld", name, &format!(".{name}"), "").count(count))
            });
            let same_purpose = services.iter().filter(|(other, _)| {
                other.purpose == service.purpose && other.id != service.id
            });
            let same_purpose =
                same_purpose.map(|(other, ranks)| other.link().count(ranks.len() as u64));
            let facts = json!({
                "name": service.name,
                "purpose": service.purpose,
                "websites": ranks.len(),
            });
            let together =
                ranked(&together, |other, count| Some(links[other].clone().count(count)));
            let lists = vec![
                ("used_together", together),
                ("same_purpose", same_purpose.collect::<Vec<_>>().into()),
                ("website_endings", endings),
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
        let mut members: HashMap<u32, BTreeSet<u32>> = HashMap::new();
        for port in &self.ports {
            members.entry(port.ix_id).or_default().insert(port.asn);
        }
        let mut tenants: HashMap<u32, BTreeSet<u32>> = HashMap::new();
        for presence in &self.presences {
            tenants.entry(presence.fac_id).or_default().insert(presence.local_asn);
        }
        let exchanges = by_id(&self.exchanges, |exchange| exchange.id);
        let facilities = by_id(&self.facilities, |facility| facility.id);
        let size_of = |members: Option<&BTreeSet<u32>>| members.map_or(0, BTreeSet::len);
        let exchange_sizes: HashMap<u32, u64> =
            exchanges.keys().map(|id| (*id, size_of(members.get(id)) as u64)).collect();
        let facility_sizes: HashMap<u32, u64> =
            facilities.keys().map(|id| (*id, size_of(tenants.get(id)) as u64)).collect();

        let mut countries: HashMap<String, u64> = HashMap::new();
        for (code, area) in &self.countries {
            countries.insert(code.clone(), area.summary.addresses);
        }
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
        let newest = newest.map(|(date, asn)| self.network_link(*asn).note(date));
        let mut moved: Vec<&Fact> = self.transfers.ranges.iter().collect();
        let date = |fact: &Fact| fact.value["date"].as_str().unwrap_or("").to_string();
        moved.sort_by_key(|fact| Reverse(date(fact)));
        let moved = moved.iter().take(TOP).map(|fact| {
            let [from, to] = ["from", "to"].map(|side| fact.value[side].as_str());
            let [from, to] = [from, to].map(|side| side.unwrap_or("unknown"));
            let link = range_link(fact.first, fact.last);
            link.note(format!("{} {from} to {to}", date(fact)))
                .count(size(fact.first, fact.last))
        });

        let built = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs();
        let facts = json!({
            "built": built,
            "networks": self.networks.len(),
            "companies": self.organisations.names.len(),
            "routes": self.route_order.len(),
            "registered_ranges": self.registered.len(),
            "transfers": self.transfers.ranges.len(),
            "websites": self.ranked().count(),
            "domains_with_reverse_names": self.reverse.domains.len(),
            "countries": self.countries.len(),
            "cities": self.cities.len(),
            "exchanges": self.exchanges.len(),
            "facilities": self.facilities.len(),
            "providers": providers.len(),
            "website_endings": self.endings.len(),
            "services": services.len(),
            "categories": categories.total,
            "tor_relays": self.relays.len(),
        });
        let provider_link = |name: &String, count| {
            let service = main_service(&self.providers[name].summary);
            Some(Link::new("provider", name, name, "").note(service).count(count))
        };
        let lists = vec![
            ("categories", categories),
            (
                "networks_by_addresses",
                by(|world, asn| world.networks[&asn].summary.addresses),
            ),
            (
                "networks_by_users",
                by(|world, asn| world.users.get(&asn).map_or(0, |users| users.users)),
            ),
            ("networks_by_customers", by(Self::cone)),
            (
                "networks_by_websites",
                by(|world, asn| world.networks[&asn].websites.total as u64),
            ),
            ("networks_by_risk", by(|world, asn| world.networks[&asn].summary.risky)),
            ("newest_networks", newest.collect::<Vec<_>>().into()),
            ("latest_transfers", moved.collect::<Vec<_>>().into()),
            ("countries", self.country_links(&countries)),
            ("cities", self.city_links(&cities)),
            (
                "exchanges",
                ranked(&exchange_sizes, |id, count| {
                    Some(exchange_link(exchanges.get(id)?).count(count))
                }),
            ),
            (
                "facilities",
                ranked(&facility_sizes, |id, count| {
                    Some(facility_link(facilities.get(id)?).count(count))
                }),
            ),
            ("providers", ranked(&providers, provider_link)),
            ("services", services.into()),
            (
                "website_endings",
                ranked(&endings, |name, count| {
                    Some(Link::new("tld", name, &format!(".{name}"), "").count(count))
                }),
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
                    "summary": without(summary.summary.facts(), "addresses"),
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
        report(writer.table("routes", records)?, "routes");

        let exchanges = by_id(&self.exchanges, |exchange| exchange.id);
        let mut ports: BTreeMap<[u8; 16], String> = BTreeMap::new();
        for port in &self.ports {
            let Some(exchange) = exchanges.get(&port.ix_id) else {
                continue;
            };
            let facts = json!({
                "network": self.network_link(port.asn),
                "exchange": exchange_link(exchange).note(speed_text(port.speed)),
            });
            for address in [&port.ipaddr4, &port.ipaddr6].into_iter().flatten() {
                if let Ok(address) = address.parse() {
                    ports.insert(number(address).to_be_bytes(), facts.to_string());
                }
            }
        }
        report(writer.table("ports", ports)?, "exchange ports");
        Ok(())
    }

    fn write_registered(&self, writer: &mut Writer) -> io::Result<()> {
        let ends: Vec<(u128, u128)> =
            self.registered.iter().map(|network| (network.first, network.last)).collect();
        let found: Vec<(&Registered, u32)> =
            self.registered.iter().zip(parents(&ends)).collect();
        let records = in_parts(&found, |(network, parent)| {
            let facts = json!({
                "range": range_text(network.first, network.last),
                "name": network.name,
                "description": network.description,
                "company": self.company_link(&network.company),
                "country": network.country,
                "status": network.status,
                "created": network.created,
                "registry": network.registry,
                "abuse_email": network.abuse_email.as_deref(),
                "geofeed": network.geofeed,
            });
            range_record((network.first, network.last), *parent, facts)
        });
        report(writer.table("registered", records)?, "registered networks");
        Ok(())
    }

    fn ranked(&self) -> impl Iterator<Item = (u32, &Website)> {
        let ranked = self.websites.iter().enumerate();
        ranked.filter_map(|(rank, website)| Some((rank as u32, website.as_ref()?)))
    }

    fn write_websites(&self, writer: &mut Writer) -> io::Result<()> {
        let names =
            self.ranked().map(|(rank, website)| (rank.to_be_bytes(), &website.name));
        report(writer.table("ranks", names)?, "websites");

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
        report(writer.table("hosted", hosted)?, "addresses with websites");
        Ok(())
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
        report(writer.table("servers", records)?, "name and mail server addresses");

        let hosts = self.servers.iter().map(|(host, addresses)| {
            let addresses: Vec<String> =
                addresses.iter().map(|number| address(*number).to_string()).collect();
            (host, json!(addresses).to_string())
        });
        report(writer.table("hosts", hosts)?, "name and mail servers");
        Ok(())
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
        report(writer.table("domains", records)?, "domains");

        let records = groups.iter().filter_map(|group| {
            let position = group.iter().find_map(|(_, _, reverse)| *reverse)?;
            let ranges: Vec<(u32, u32)> =
                ranges[position].iter().map(|&(_, first, last)| (first, last)).collect();
            Some((group[0].0, pack_ranges(&ranges)))
        });
        report(writer.table("reverse", records)?, "domains with reverse names");
        Ok(())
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
    let links = counts.iter().take(LISTED).filter_map(|(key, count)| link(key, *count));
    List { links: links.collect(), total }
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
    report(writer.table(name, records)?, name);
    Ok(())
}

fn write_ranks(
    writer: &mut Writer,
    name: &str,
    users: BTreeMap<String, Vec<u32>>,
) -> io::Result<()> {
    let records = users.into_iter().map(|(key, ranks)| (key, pack_ranks(ranks)));
    report(writer.table(name, records)?, name);
    Ok(())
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
    let links = transfers.iter().take(LISTED).map(|transfer| {
        let is_sale = text(transfer, "from").eq_ignore_ascii_case(company);
        let (word, side) = if is_sale { ("to", "to") } else { ("from", "from") };
        let note = format!("{} {word} {}", text(transfer, "date"), text(transfer, side));
        let link = range_link(transfer.first, transfer.last).note(note);
        link.count(size(transfer.first, transfer.last))
    });
    List { links: links.collect(), total: transfers.len() }
}

fn exchange_links(
    ports: Option<&BTreeMap<u32, u64>>,
    exchanges: &HashMap<u32, &Exchange>,
) -> List {
    ranked(ports.into_iter().flatten(), |id, speed| {
        Some(exchange_link(exchanges.get(id)?).note(speed_text(speed)))
    })
}

fn range_link(first: u128, last: u128) -> Link {
    let text = range_text(first, last);
    if text.contains('/') {
        return Link::new("network", text, "", "");
    }
    Link::new("ip", address(first), &text, "")
}

fn size(first: u128, last: u128) -> u64 {
    if is_v4(first) { (last - first) as u64 + 1 } else { 0 }
}

fn some(count: u64) -> Option<u64> {
    (count > 0).then_some(count)
}

fn extend(facts: &mut Value, more: Value) {
    if let (Value::Object(facts), Value::Object(more)) = (facts, more) {
        facts.extend(more);
    }
}

fn without(mut facts: Value, field: &str) -> Value {
    facts.as_object_mut().and_then(|facts| facts.remove(field));
    facts
}

fn by_id<T>(items: &[T], id: impl Fn(&T) -> u32) -> HashMap<u32, &T> {
    items.iter().map(|item| (id(item), item)).collect()
}

fn domain_link(name: &str) -> Link {
    Link::new("domain", name, "", "")
}

fn exchange_link(exchange: &Exchange) -> Link {
    Link::new("exchange", exchange.id, &exchange.name, &exchange.country)
}

fn facility_link(facility: &Facility) -> Link {
    let link = Link::new("facility", facility.id, &facility.name, &facility.country)
        .note(&facility.city);
    match (facility.latitude, facility.longitude) {
        (Some(latitude), Some(longitude)) => link.at(latitude, longitude),
        _ => link,
    }
}

fn speed_text(megabits: u64) -> String {
    match megabits {
        0..1000 => format!("{megabits} Mbit/s"),
        1000..1_000_000 => format!("{} Gbit/s", megabits / 1000),
        _ => format!("{:.1} Tbit/s", megabits as f64 / 1e6),
    }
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

fn report(count: usize, name: &str) {
    eprintln!("       {count} {name}");
}

#[cfg(test)]
mod tests {
    use super::*;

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
