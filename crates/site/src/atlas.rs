// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr},
    ops::Range,
};

use serde::{Deserialize, Deserializer, de::Error};
use serde_json::{Map, Value, json};
use store::{
    Store, Table, address as address_of, host_name, is_v4, number, operator,
    operator_name, read_varint, registrable, slug, unpack_ranges,
};

use crate::{Failure, ending, items, link};

pub const PAGE: usize = 50;
const TABLE_PAGE: usize = 50_000;
const LARGEST_PAGE: usize = 1000;
const LONGEST_SEARCH: usize = 16;
const NETWORK_LISTS: [&str; 7] = [
    "more_specific",
    "registered_inside",
    "transfers_inside",
    "clouds_inside",
    "relays",
    "observed",
    "websites",
];
const DOMAIN_USERS: [&str; 5] =
    ["dns_users", "mail_users", "sender_users", "report_users", "issuer_users"];

const ADDRESS_LISTS: [&str; 2] = ["websites", "nearby_websites"];
const DOMAIN_LISTS: [&str; 8] = [
    "addresses",
    "ranges",
    "dns_users",
    "mail_users",
    "sender_users",
    "report_users",
    "issuer_users",
    "same_name",
];
const LISTS: [(&str, &[&str]); 12] = [
    ("ip", &ADDRESS_LISTS),
    ("network", &NETWORK_LISTS),
    ("domain", &DOMAIN_LISTS),
    (
        "asn",
        &[
            "authorised_upstreams",
            "cities",
            "contested_prefixes",
            "countries",
            "customers",
            "invalid_prefixes",
            "peers",
            "prefixes",
            "relays",
            "reverse_domains",
            "siblings",
            "upstreams",
            "user_countries",
            "website_dns",
            "website_endings",
            "website_mail",
            "websites",
        ],
    ),
    (
        "company",
        &["asns", "countries", "products", "registered", "transfers", "websites"],
    ),
    ("country", &["cities", "neighbours", "networks", "networks_by_users", "websites"]),
    ("city", &["nearby", "networks"]),
    ("provider", &["cities", "companies", "countries", "networks", "ranges"]),
    ("tld", &["networks", "website_dns", "website_mail", "websites"]),
    (
        "service",
        &["companies", "same_purpose", "used_together", "website_endings", "websites"],
    ),
    ("category", &["companies", "countries", "networks", "websites"]),
    (
        "overview",
        &[
            "categories",
            "cities",
            "countries",
            "dns_operators",
            "latest_transfers",
            "mail_operators",
            "networks_by_addresses",
            "networks_by_customers",
            "networks_by_risk",
            "networks_by_users",
            "networks_by_websites",
            "newest_networks",
            "providers",
            "services",
            "website_endings",
        ],
    ),
];

#[derive(Deserialize, Clone, Copy, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Json,
    Csv,
    Txt,
}

#[derive(Deserialize, Clone, Copy, Default)]
#[serde(default)]
pub struct Page {
    pub page: usize,
    #[serde(deserialize_with = "limit")]
    pub limit: Option<usize>,
    pub format: Format,
}

pub fn limit<'a, D: Deserializer<'a>>(value: D) -> Result<Option<usize>, D::Error> {
    let limit = usize::deserialize(value)?;
    let is_valid = (1..=LARGEST_PAGE).contains(&limit);
    is_valid.then_some(Some(limit)).ok_or_else(|| D::Error::custom("out of range"))
}

impl Page {
    pub fn number(page: usize) -> Self {
        Self { page, ..Self::default() }
    }

    fn size(self) -> usize {
        let usual = if self.format == Format::Json { PAGE } else { TABLE_PAGE };
        self.limit.unwrap_or(usual)
    }

    pub fn of<T>(self, entries: impl Iterator<Item = T>) -> impl Iterator<Item = T> {
        entries.skip(self.page.saturating_mul(self.size())).take(self.size())
    }
}

/// What starts like the thing that was recognized. For DE that is Denmark, and not
/// every company with "de" somewhere in its name.
pub fn search_exact(store: &Store, query: &str, exact: &Value) -> Vec<Value> {
    let id = exact["id"].as_str().unwrap_or_default();
    let words = plain_words(if exact["kind"] == "asn" { query } else { id });
    let starts_alike = |link: &Value| {
        let number = format!("as{}", link["id"].as_str().unwrap_or_default());
        let names = ["name", "id", "handle"].map(|field| link[field].as_str());
        let mut names = names.into_iter().flatten().map(plain_words);
        names.any(|name| name.starts_with(&words))
            || link["kind"] == "asn" && number.starts_with(&words)
    };
    let mut found = with_words(store, &words);
    found.retain(starts_alike);
    found
}

pub fn search(store: &Store, query: &str) -> Vec<Value> {
    let words = plain_words(query);
    let found = with_words(store, &words);
    // nothing is called "Allianz SE", but Allianz is known
    match words.rsplit_once(' ') {
        Some((fewer, _)) if found.is_empty() => search(store, fewer),
        _ => found,
    }
}

fn with_words(store: &Store, words: &str) -> Vec<Value> {
    let start: String = words.chars().take(LONGEST_SEARCH).collect();
    let found = store.table("search").get(start.trim_end()).map(raw).unwrap_or_default();
    let names = |link: &Value| {
        let names = ["name", "id", "handle", "region"].map(|field| link[field].as_str());
        names.into_iter().flatten().map(plain_words).collect::<Vec<_>>()
    };
    let has_words = |link: &&Value| {
        words.len() <= start.len() || names(link).iter().any(|name| name.contains(words))
    };
    items(&found).filter(has_words).cloned().collect()
}

fn plain_words(text: &str) -> String {
    let text = text.to_lowercase();
    let words = text.split(|letter: char| !letter.is_alphanumeric());
    words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

pub fn paged(
    mut found: Value,
    page: Page,
    path: &str,
    query: &str,
) -> Result<Value, Failure> {
    let listed = found["listed"].as_u64().or(found["total"].as_u64()).unwrap_or(0);
    let pages = (listed as usize).div_ceil(page.size());
    if page.page > 0 && page.page >= pages {
        let last = pages.saturating_sub(1);
        let message = format!("there is no page {}, the last is {last}", page.page);
        return Err(Failure::naming("unknown_page", message));
    }
    let next = page.page.saturating_add(1);
    let number = format!("page={next}");
    let kept = query.split('&').filter(|it| !it.is_empty() && !it.starts_with("page="));
    let query: Vec<&str> = kept.chain([&number[..]]).collect();
    found["page"] = page.page.into();
    found["pages"] = pages.into();
    found["next"] = json!((next < pages).then(|| format!("{path}?{}", query.join("&"))));
    Ok(found)
}

pub fn entity(store: &Store, kind: &str, id: &str) -> Option<Value> {
    let id = known_id(kind, id);
    let mut entity = stored(store, kind, &id)?;
    let first = Page::default();
    if let Some(ranks) = users_table(kind).and_then(|users| store.table(users).get(&id)) {
        entity["lists"]["websites"] = website_page(store, ranks, first);
    }
    if let Some(siblings) = siblings(store, kind, &id, &entity, first) {
        entity["lists"]["siblings"] = siblings;
    }
    Some(entity)
}

pub fn has_entity(store: &Store, kind: &str, id: &str) -> bool {
    store.table("entities").get(format!("{kind}/{}", known_id(kind, id))).is_some()
}

pub fn named(store: &Store, kind: &str, id: &str) -> Option<Value> {
    if ["ip", "network", "domain"].contains(&kind) {
        return Some(operator_link(kind, id));
    }
    let id = known_id(kind, id);
    let facts = facts(store, kind, &id)?;
    let mut named = link(kind, id);
    for field in ["name", "country"] {
        if facts[field].is_string() {
            named[field] = facts[field].clone();
        }
    }
    Some(named)
}

#[derive(Deserialize)]
struct Facts {
    facts: Value,
}

/// Skips the lists, which are nearly all of a page.
pub fn facts(store: &Store, kind: &str, id: &str) -> Option<Value> {
    let entity = store.table("entities").get(format!("{kind}/{id}"))?;
    serde_json::from_slice(entity).ok().map(|Facts { facts }| facts)
}

fn stored(store: &Store, kind: &str, id: &str) -> Option<Value> {
    store.table("entities").get(format!("{kind}/{id}")).map(raw)
}

fn siblings(
    store: &Store,
    kind: &str,
    asn: &str,
    entity: &Value,
    page: Page,
) -> Option<Value> {
    let company = entity["facts"]["company"]["id"].as_str().filter(|_| kind == "asn")?;
    let networks = parts(store, "company", company, "asns", 0);
    let networks = networks.flat_map(|mut part| match part["items"].take() {
        Value::Array(networks) => networks,
        _ => Vec::new(),
    });
    let siblings: Vec<Value> = networks.filter(|network| network["id"] != asn).collect();
    let total = siblings.len();
    (total > 0).then(|| listed(total, page.of(siblings.into_iter())))
}

pub fn lists_of(kind: &str) -> &'static [&'static str] {
    LISTS.iter().find(|(name, _)| *name == kind).map_or(&[], |(_, lists)| lists)
}

/// A list that a thing could have but does not is empty.
pub fn list(
    store: &Store,
    kind: &str,
    id: &str,
    list: &str,
    page: Page,
) -> Option<Value> {
    let found = filled(store, kind, id, list, page);
    found.or_else(|| {
        let is_any = ["ip", "network", "domain"].contains(&kind);
        let lists = match is_any {
            true => Value::Null,
            false => stored(store, kind, &known_id(kind, id))?["lists"].take(),
        };
        let total = lists[list]["total"].as_u64().unwrap_or(0);
        Some(listed(total as usize, std::iter::empty()))
    })
}

fn filled(store: &Store, kind: &str, id: &str, list: &str, page: Page) -> Option<Value> {
    let id = &known_id(kind, id);
    let ranks = match (kind, list) {
        ("ip", list) if ADDRESS_LISTS.contains(&list) => {
            let address: IpAddr = id.parse().ok()?;
            let found = if list == "websites" { hosted } else { nearby };
            return found(store, address, page);
        }
        ("network", list) => {
            let (address, length) = id.split_once('/')?;
            let (first, last) = ends(address.parse().ok()?, length.parse().ok()?);
            return network_list(store, first, last, list, page);
        }
        ("domain", "ranges") => return range_page(store, id, page),
        ("domain", "same_name") => store.table("same_name").get(id.split('.').next()?)?,
        ("domain", list) if DOMAIN_USERS.contains(&list) => {
            store.table(list).get(operator(id)?)?
        }
        ("asn", "siblings") => {
            return siblings(store, kind, id, &stored(store, kind, id)?, page);
        }
        (kind, "websites") => store.table(users_table(kind)?).get(id)?,
        _ => return stored_page(store, kind, id, list, page),
    };
    Some(website_page(store, ranks, page))
}

fn stored_page(
    store: &Store,
    kind: &str,
    id: &str,
    list: &str,
    page: Page,
) -> Option<Value> {
    let first = page.page.saturating_mul(page.size());
    let skipped = first % PAGE;
    let count = (skipped + page.size()).div_ceil(PAGE);
    let mut parts = parts(store, kind, id, list, first / PAGE).take(count);
    let mut whole = parts.next()?;
    let entries: Vec<Value> = items(&whole["items"]).cloned().collect();
    let more = parts.flat_map(|part| items(&part["items"]).cloned().collect::<Vec<_>>());
    let entries = entries.into_iter().chain(more).skip(skipped).take(page.size());
    whole["items"] = entries.collect();
    Some(whole)
}

fn parts(
    store: &Store,
    kind: &str,
    id: &str,
    list: &str,
    first: usize,
) -> impl Iterator<Item = Value> {
    (first..).map_while(move |part| {
        if part == 0 {
            let first = stored(store, kind, id)?["lists"][list].take();
            return first.is_object().then_some(first);
        }
        let mut key = format!("{kind}/{id}/{list}/").into_bytes();
        key.extend(u32::try_from(part).ok()?.to_be_bytes());
        store.table("pages").get(key).map(raw)
    })
}

pub fn sizes<'a>(
    store: &'a Store,
    kind: &str,
) -> impl Iterator<Item = (usize, &'a str)> + use<'a> {
    let start = format!("{kind}/").into_bytes();
    let entities = store.table("entities").starting_at(&start);
    let entities = entities.map_while(move |(key, entity)| {
        Some((entity.len(), key.strip_prefix(&start[..])?))
    });
    entities.filter_map(|(size, id)| Some((size, std::str::from_utf8(id).ok()?)))
}

pub fn servers(store: &Store) -> impl Iterator<Item = (u64, IpAddr)> + use<'_> {
    store.table("servers").starting_at(&[]).filter_map(|(address, facts)| {
        let facts = raw(facts);
        let users =
            ["name_server_for", "mail_server_for"].map(|role| facts[role].as_u64());
        let address = u128::from_be_bytes(address.try_into().ok()?);
        Some((users.into_iter().flatten().sum(), address_of(address)))
    })
}

pub fn address(store: &Store, address: IpAddr) -> Map<String, Value> {
    let number = number(address);
    let exact = |table: &str| store.table(table).get(number.to_be_bytes()).map(raw);
    let around = |table: &str| ranges_around(store, table, number, number);
    let routes = covering_routes(store, number, bits(address));
    let websites = hosted(store, address, Page::default());
    let nearby = nearby(store, address, Page::default());
    let facts = json!({
        "routes": routes,
        "registered": around("registered"),
        "transfers": around("transfers"),
        "clouds": around("clouds"),
        "relays": around("relays"),
        "observed": around("observed"),
        "server": exact("servers"),
        "websites": websites,
        "nearby_websites": nearby,
    });
    facts.as_object().cloned().unwrap_or_default()
}

pub fn first_address(address: IpAddr, length: u8) -> IpAddr {
    address_of(ends(address, length).0)
}

fn ends(address: IpAddr, length: u8) -> (u128, u128) {
    let fixed = u32::from(128 - bits(address) + length);
    let size = u128::MAX.checked_shr(fixed).unwrap_or(0);
    let first = number(address) & !size;
    (first, first | size)
}

pub fn network(store: &Store, address: IpAddr, length: u8) -> (IpAddr, Value) {
    let (first, last) = ends(address, length);
    let start = address_of(first);
    let around = |table: &str| ranges_around(store, table, first, last);

    let prefix = format!("{start}/{length}");
    let mut description = json!({
        "kind": "network",
        "id": prefix,
        "prefix": prefix,
        "last": address_of(last),
        "addresses": address.is_ipv4().then(|| (last - first) as u64 + 1),
        "routes": covering_routes(store, first, length),
        "registered": around("registered"),
        "transfers": around("transfers"),
        "clouds": around("clouds"),
    });
    for list in NETWORK_LISTS {
        description[list] =
            json!(network_list(store, first, last, list, Page::default()));
    }
    (start, description)
}

fn network_list(
    store: &Store,
    first: u128,
    last: u128,
    list: &str,
    page: Page,
) -> Option<Value> {
    let within = |table| Some(facts_inside(store, table, first, last, page));
    match list {
        "more_specific" => Some(more_specific(store, first, last, page)),
        "registered_inside" => within("registered"),
        "transfers_inside" => within("transfers"),
        "clouds_inside" => within("clouds"),
        "relays" => within("relays"),
        "observed" => within("observed"),
        "websites" => Some(websites_between(store, first, last, &HashSet::new(), page)),
        _ => None,
    }
}

pub fn domain(store: &Store, name: &str) -> Option<Value> {
    let (name, facts) = domain_facts(store, name)?;
    (!facts.is_empty()).then(|| describe_domain(store, &name, facts))
}

pub fn domain_facts(store: &Store, name: &str) -> Option<(String, Map<String, Value>)> {
    let name = host_name(name);
    let domains = store.table("domains");
    let is_known = domains.get(&name).is_some();
    let name = if is_known { name } else { registrable(&name)?.to_string() };
    let facts = domains.get(&name).map(raw).unwrap_or_default();
    Some((name, facts.as_object().cloned().unwrap_or_default()))
}

pub fn describe_domain(
    store: &Store,
    name: &str,
    mut facts: Map<String, Value>,
) -> Value {
    let located = |addresses: &Value| -> Vec<Value> {
        let addresses = items(addresses);
        let addresses = addresses.filter_map(|address| address.as_str()?.parse().ok());
        let located = addresses.map(|address: IpAddr| {
            json!({ "kind": "ip", "id": address, "network": origin(store, address) })
        });
        located.collect()
    };
    let servers = |role: &str| -> Vec<Value> {
        let hosts = facts.get(role).into_iter().flat_map(items);
        let hosts = hosts.filter_map(Value::as_str).map(|host| {
            let addresses = store.table("hosts").get(host).map(raw).unwrap_or_default();
            json!({
                "host": host,
                "operator": operator(host).map(|it| operator_link("domain", it)),
                "addresses": located(&addresses),
            })
        });
        hosts.collect()
    };
    let (name_servers, mail_servers) = (servers("name_servers"), servers("mail_servers"));
    let addresses = located(&facts.remove("addresses").unwrap_or_default());
    facts.insert("name_servers".into(), name_servers.into());
    facts.insert("mail_servers".into(), mail_servers.into());

    for field in ["senders", "report_readers", "certificate_issuers"] {
        if let Some(Value::Array(names)) = facts.get_mut(field) {
            names.iter_mut().for_each(|name| {
                *name = operator_link("domain", name.as_str().unwrap_or_default());
            });
        }
    }

    facts.insert("ending".into(), link("tld", ending(name)));
    let websites = |table: &str, key: &str| {
        let ranks = store.table(table).get(key)?;
        Some((table.to_string(), json!(website_page(store, ranks, Page::default()))))
    };
    let mut lists = json!({
        "addresses": { "total": addresses.len(), "items": addresses },
        "ranges": range_page(store, name, Page::default())
            .unwrap_or_else(|| listed(0, std::iter::empty())),
    });
    let users = DOMAIN_USERS.map(|table| websites(table, operator(name).unwrap_or(name)));
    let same_name = websites("same_name", name.split('.').next().unwrap_or_default());
    let others = users.into_iter().chain([same_name]).flatten();
    lists.as_object_mut().expect("an object").extend(others);
    json!({ "kind": "domain", "id": name, "facts": facts, "lists": lists })
}

/// How many a packed list holds, without reading it.
pub fn count(store: &Store, table: &str, key: impl AsRef<[u8]>) -> Option<u64> {
    read_varint(&mut store.table(table).get(key)?)
}

pub fn used_by(store: &Store, link: &Value) -> Option<u64> {
    let (kind, id) = (link["kind"].as_str()?, link["id"].as_str()?);
    let count = |table: &str, key: &[u8]| count(store, table, key);
    match kind {
        "domain" => {
            let id = operator(id).unwrap_or(id);
            DOMAIN_USERS.iter().filter_map(|table| count(table, id.as_bytes())).max()
        }
        "ip" => {
            let address = number(id.parse().ok()?).to_be_bytes();
            let server = store.table("servers").get(address).map(raw).unwrap_or_default();
            let served = ["name_server_for", "mail_server_for"];
            let served = served.iter().filter_map(|role| server[role].as_u64()).max();
            count("hosted", &address).max(served)
        }
        "service" => count("service_users", id.as_bytes()),
        "asn" | "company" => {
            let facts = facts(store, kind, id)?;
            facts["websites"].as_u64().max(facts["addresses"].as_u64())
        }
        "network" => link["count"].as_u64(),
        _ => None,
    }
}

fn operator_link(kind: &str, id: &str) -> Value {
    let mut found = link(kind, id);
    let name = operator_name(id);
    if !name.is_empty() {
        found["name"] = name.into();
    }
    found
}

fn users_table(kind: &str) -> Option<&'static str> {
    match kind {
        "asn" => Some("asn_users"),
        "company" => Some("company_users"),
        "country" => Some("country_users"),
        "tld" => Some("tld_users"),
        "service" => Some("service_users"),
        "category" => Some("category_users"),
        _ => None,
    }
}

pub fn known_id(kind: &str, id: &str) -> String {
    match kind {
        "country" => id.to_uppercase(),
        "domain" => host_name(id),
        "tld" => host_name(id.trim_start_matches('.')),
        "service" | "category" => id.trim_start_matches('.').to_lowercase(),
        "asn" => id.trim_start_matches(['A', 'a', 'S', 's']).to_string(),
        "provider" => slug(id),
        _ => id.to_string(),
    }
}

fn range(first: u32, last: u32) -> String {
    let [first, last] = [first, last].map(Ipv4Addr::from);
    if first == last { first.to_string() } else { format!("{first}-{last}") }
}

pub fn listed(total: usize, items: impl Iterator<Item = Value>) -> Value {
    json!({ "total": total, "items": items.collect::<Vec<_>>() })
}

pub fn part_of(all: &Value, page: Page) -> Value {
    listed(items(all).count(), page.of(items(all).cloned()))
}

fn range_page(store: &Store, name: &str, page: Page) -> Option<Value> {
    let packed = store.table("reverse").get(name)?;
    let is_described = page.format != Format::Txt;
    let items = page.of(unpack_ranges(packed)).map(|(first, last)| {
        json!({
            "kind": "ip",
            "id": Ipv4Addr::from(first),
            "name": range(first, last),
            "count": u64::from(last - first) + 1,
            "network": is_described.then(|| origin(store, Ipv4Addr::from(first).into())),
        })
    });
    Some(listed(unpack_ranges(packed).count(), items))
}

fn website_page(store: &Store, mut packed: &[u8], page: Page) -> Value {
    let total = read_varint(&mut packed).unwrap_or(0);
    websites(store, total as usize, page.of(unpack_ranks(packed)))
}

pub fn websites(store: &Store, total: usize, ranks: impl Iterator<Item = u32>) -> Value {
    let names = store.table("ranks");
    listed(total, ranks.filter_map(|rank| website(names, rank)))
}

pub fn unpack_ranks(mut packed: &[u8]) -> impl Iterator<Item = u32> {
    let mut rank = 0;
    std::iter::from_fn(move || {
        rank += read_varint(&mut packed)?;
        Some(rank as u32)
    })
}

fn website(ranks: Table, rank: u32) -> Option<Value> {
    let name = text(ranks.get(rank.to_be_bytes())?);
    Some(json!({ "kind": "domain", "id": name, "rank": rank + 1 }))
}

fn hosted(store: &Store, address: IpAddr, page: Page) -> Option<Value> {
    let ranks = store.table("hosted").get(number(address).to_be_bytes())?;
    Some(website_page(store, ranks, page))
}

fn nearby(store: &Store, address: IpAddr, page: Page) -> Option<Value> {
    let number = number(address);
    let is_v4 = address.is_ipv4();
    let own = store.table("hosted").get(number.to_be_bytes()).unwrap_or_default();
    let own: HashSet<u32> = ranks_of(own).collect();
    is_v4.then(|| websites_between(store, number & !0xff, number | 0xff, &own, page))
}

pub fn ranks_of(mut packed: &[u8]) -> impl Iterator<Item = u32> {
    read_varint(&mut packed);
    unpack_ranks(packed)
}

fn websites_between(
    store: &Store,
    first: u128,
    last: u128,
    without: &HashSet<u32>,
    page: Page,
) -> Value {
    let hosted = store.table("hosted");
    let records = records_between(hosted, &first.to_be_bytes(), last);
    let mut found: Vec<(u32, usize)> = records
        .filter_map(|position| Some((position, hosted.record(position)?.1)))
        .flat_map(|(position, packed)| ranks_of(packed).map(move |rank| (rank, position)))
        .filter(|(rank, _)| !without.contains(rank))
        .collect();
    found.sort_unstable();
    found.dedup_by_key(|(rank, _)| *rank);

    let names = store.table("ranks");
    let items = page.of(found.iter()).filter_map(|&(rank, position)| {
        let mut website = website(names, rank)?;
        let (address, _) = hosted.record(position)?;
        let address = u128::from_be_bytes(address.try_into().ok()?);
        website["address"] = json!(address_of(address));
        Some(website)
    });
    listed(found.len(), items)
}

pub fn origin(store: &Store, address: IpAddr) -> Option<Value> {
    let routes = covering_routes(store, number(address), bits(address));
    let route = routes.into_iter().next()?;
    route["origins"][0].get("network").cloned()
}

fn covering_routes(store: &Store, number: u128, length: u8) -> Vec<Value> {
    let (from, to) =
        if is_v4(number) { (104, 96 + length.min(24)) } else { (16, length.min(48)) };
    let routes = store.table("routes");
    let found = (from..=to).rev().filter_map(|length| {
        let start = number & (u128::MAX << (128 - length));
        routes.get([&start.to_be_bytes()[..], &[length]].concat())
    });
    found.map(raw).collect()
}

fn ranges_around(store: &Store, table: &str, first: u128, last: u128) -> Vec<Value> {
    let table = store.table(table);
    let after = first.checked_add(1).unwrap_or(first).to_be_bytes();
    let mut current = table.position(&after).checked_sub(1);
    let mut found = Vec::new();
    while let Some((key, value)) = current.and_then(|number| table.record(number)) {
        let (Some((parent, facts)), Some(end)) =
            (value.split_first_chunk::<4>(), key.last_chunk::<16>())
        else {
            break;
        };
        if !u128::from_be_bytes(*end) >= last {
            found.push(raw(facts));
        }
        let parent = u32::from_be_bytes(*parent);
        current = (parent != u32::MAX).then_some(parent as usize);
    }
    found
}

fn records_between(table: Table, start: &[u8], last: u128) -> Range<usize> {
    let end = last.checked_add(1).map(|next| table.position(&next.to_be_bytes()));
    table.position(start)..end.unwrap_or(table.len())
}

fn more_specific(store: &Store, first: u128, last: u128, page: Page) -> Value {
    let table = store.table("routes");
    let length = (first ^ last).leading_zeros() as u8;
    let start = [&first.to_be_bytes()[..], &[length + 1]].concat();
    let routes = records_between(table, &start, last);
    let total = routes.len();
    let routes = page.of(routes).filter_map(|position| table.record(position));
    listed(total, routes.map(|(_, route)| raw(route)))
}

fn facts_inside(store: &Store, name: &str, first: u128, last: u128, page: Page) -> Value {
    let table = store.table(name);
    let whole = [first.to_be_bytes(), (!last).to_be_bytes()].concat();
    let mut ranges = records_between(table, &whole, last);
    let has_own_field = ["registered", "transfers", "clouds"].contains(&name);
    if has_own_field && table.get(&whole).is_some() {
        ranges.start += 1;
    }
    let total = ranges.len();
    let ranges = page.of(ranges).filter_map(|position| table.record(position));
    listed(total, ranges.filter_map(|(_, value)| value.get(4..).map(raw)))
}

fn bits(address: IpAddr) -> u8 {
    if address.is_ipv4() { 32 } else { 128 }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn raw(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn websites_nearby_repeat_none_of_the_address() {
        let path = std::env::temp_dir().join(format!("nearby-{}", std::process::id()));
        let key = |address: &str| number(address.parse().unwrap()).to_be_bytes();
        let hosted = [(key("192.0.2.1"), [2, 0, 1]), (key("192.0.2.2"), [2, 1, 1])];
        let names = [(0u32, "a.de"), (1, "b.de"), (2, "c.de")];
        let names = names.map(|(rank, name)| (rank.to_be_bytes(), name));
        let mut writer = store::Writer::create(&path).unwrap();
        writer.table("hosted", hosted).unwrap();
        writer.table("ranks", names).unwrap();
        writer.finish().unwrap();
        let store = Store::open(&path).unwrap();
        let found = |ip: &str| nearby(&store, ip.parse().unwrap(), Page::default());
        let ids = |ip: &str| {
            let found = found(ip).unwrap();
            let ids: Vec<Value> =
                items(&found["items"]).map(|it| it["id"].clone()).collect();
            (found["total"].clone(), json!(ids))
        };
        assert_eq!(ids("192.0.2.1"), (json!(1), json!(["c.de"])));
        assert_eq!(ids("192.0.2.2"), (json!(1), json!(["a.de"])));
        assert_eq!(ids("192.0.2.3"), (json!(3), json!(["a.de", "b.de", "c.de"])));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn pages_after_the_last_are_refused() {
        let asked = |total: usize, page| {
            paged(json!({ "total": total }), Page::number(page), "/api/a", "")
        };
        assert_eq!(asked(51, 0).unwrap()["next"], "/api/a?page=1");
        assert_eq!(asked(51, 1).unwrap()["next"], Value::Null);
        assert!(asked(0, 0).is_ok());
        let message = asked(51, 2).unwrap_err().message;
        assert_eq!(message, "there is no page 2, the last is 1");
    }

    #[test]
    fn pages_of_any_size_have_every_entry_once() {
        let path = std::env::temp_dir().join(format!("pages-{}", std::process::id()));
        let part =
            |ids: Range<u32>| json!({ "total": 120, "items": Vec::from_iter(ids) });
        let entity = json!({ "lists": { "peers": part(0..50) } }).to_string();
        let parts = [(1u32, 50..100), (2, 100..120)].map(|(number, ids)| {
            ([b"asn/1/peers/", &number.to_be_bytes()[..]].concat(), part(ids).to_string())
        });
        let mut writer = store::Writer::create(&path).unwrap();
        writer.table("entities", [("asn/1", entity)]).unwrap();
        writer.table("pages", parts).unwrap();
        writer.finish().unwrap();
        let store = Store::open(&path).unwrap();
        for limit in [1, 3, 49, 50, 75, 120, 1000] {
            let numbers = (0..120usize.div_ceil(limit)).flat_map(|number| {
                let page = Page { limit: Some(limit), ..Page::number(number) };
                let found = stored_page(&store, "asn", "1", "peers", page).unwrap();
                items(&found["items"]).filter_map(Value::as_u64).collect::<Vec<_>>()
            });
            assert!(numbers.eq(0..120), "{limit}");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn providers_are_known_by_name_and_slug() {
        for name in ["Cloudflare DNS", "cloudflare dns", "cloudflare-dns"] {
            assert_eq!(known_id("provider", name), "cloudflare-dns");
        }
    }
}
