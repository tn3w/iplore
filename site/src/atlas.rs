use std::net::{IpAddr, Ipv4Addr};

use serde::Deserialize;
use serde_json::{Map, Value, json};
use store::{Store, Table, read_varint, registrable, unpack_ranges};

const PAGE: usize = 50;
const LONGEST_SEARCH: usize = 16;
const MORE_SPECIFIC_ROUTES: usize = 100;
const SCANNED_ADDRESSES: usize = 2000;
const LISTED_FACTS: usize = 50;
const DOMAIN_USERS: [&str; 5] =
    ["dns_users", "mail_users", "sender_users", "report_users", "issuer_users"];
const V4: u128 = 0xffff << 32;

#[derive(Deserialize)]
pub struct Page {
    #[serde(default)]
    pub page: usize,
}

pub fn search(store: &Store, query: &str) -> String {
    let query = query.to_lowercase();
    let words = query.split(|letter: char| !letter.is_alphanumeric());
    let words = words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    let start: String = words.chars().take(LONGEST_SEARCH).collect();
    text(store.table("search").get(start.trim_end()).unwrap_or(b"[]"))
}

pub fn entity(store: &Store, kind: &str, id: &str) -> Option<String> {
    let id = known_id(kind, id);
    let found = store.table("entities").get(format!("{kind}/{id}"))?;
    let Some(users) = users_table(kind) else {
        return Some(text(found));
    };
    let mut entity = raw(found);
    if let Some(ranks) = store.table(users).get(&id) {
        entity["lists"]["websites"] = website_page(store, ranks, 0);
    }
    Some(entity.to_string())
}

pub fn list(
    store: &Store,
    kind: &str,
    id: &str,
    list: &str,
    page: usize,
) -> Option<String> {
    let ranks = match (kind, list) {
        ("ip", "websites") => {
            let address: IpAddr = id.parse().ok()?;
            return Some(hosted(store, number(address), page)?.to_string());
        }
        ("domain", "ranges") => return Some(range_page(store, id, page)?.to_string()),
        ("domain", "same_name") => store.table("same_name").get(id.split('.').next()?)?,
        ("domain", list) if DOMAIN_USERS.contains(&list) => store.table(list).get(id)?,
        ("service" | "category", "websites") => {
            store.table(users_table(kind)?).get(known_id(kind, id))?
        }
        _ => return entity_page(store, kind, &known_id(kind, id), list, page),
    };
    Some(website_page(store, ranks, page).to_string())
}

fn entity_page(
    store: &Store,
    kind: &str,
    id: &str,
    list: &str,
    page: usize,
) -> Option<String> {
    if page == 0 {
        let entity: Value = serde_json::from_str(&entity(store, kind, id)?).ok()?;
        return entity["lists"].get(list).map(Value::to_string);
    }
    let mut key = format!("{kind}/{id}/{list}/").into_bytes();
    key.extend(u32::try_from(page).ok()?.to_be_bytes());
    store.table("pages").get(key).map(text)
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
    let length = if address.is_ipv4() { 32 } else { 128 };
    let exact = |table: &str| store.table(table).get(number.to_be_bytes()).map(raw);
    let around = |table: &str| ranges_around(store, table, number, number);
    let routes = covering_routes(store, number, length);
    let neighbours = match address {
        IpAddr::V4(_) => websites_between(store, number & !0xff, number | 0xff),
        IpAddr::V6(_) => Value::Null,
    };

    let facts = json!({
        "routes": routes,
        "registered": around("registered"),
        "transfers": around("transfers"),
        "clouds": around("clouds"),
        "relays": around("relays"),
        "observed": around("observed"),
        "server": exact("servers"),
        "port": exact("ports"),
        "websites": hosted(store, number, 0),
        "nearby_websites": neighbours,
    });
    facts.as_object().cloned().unwrap_or_default()
}

pub fn network(store: &Store, address: IpAddr, length: u8) -> (IpAddr, Value) {
    let bits = if address.is_ipv4() { 32 } else { 128 };
    let size = u128::MAX.checked_shr(u32::from(128 - bits + length)).unwrap_or(0);
    let first = number(address) & !size;
    let start = self::address_of(first);
    let inside = store.table("routes").starting_at(&first.to_be_bytes());
    let mut inside = inside
        .take_while(|(key, _)| key[..16] <= (first | size).to_be_bytes()[..])
        .filter(|(key, _)| key[16] > 128 - bits + length)
        .map(|(_, route)| raw(route));
    let specific: Vec<Value> = inside.by_ref().take(MORE_SPECIFIC_ROUTES).collect();
    let more = inside.take(SCANNED_ADDRESSES).count();

    let description = json!({
        "prefix": format!("{start}/{length}"),
        "last": self::address_of(first | size),
        "addresses": address.is_ipv4().then(|| size as u64 + 1),
        "routes": covering_routes(store, first, length),
        "more_specific": { "total": specific.len() + more, "items": specific },
        "registered": ranges_around(store, "registered", first, first | size),
        "registered_inside": ranges_inside(store, "registered", first, first | size),
        "transfers": ranges_around(store, "transfers", first, first | size),
        "transfers_inside": ranges_inside(store, "transfers", first, first | size),
        "clouds": ranges_around(store, "clouds", first, first | size),
        "clouds_inside": ranges_inside(store, "clouds", first, first | size),
        "relays": ranges_inside(store, "relays", first, first | size),
        "observed": ranges_inside(store, "observed", first, first | size),
        "websites": websites_between(store, first, first | size),
    });
    (start, description)
}

pub fn domain(store: &Store, name: &str) -> Option<Value> {
    let (name, facts) = domain_facts(store, name)?;
    (!facts.is_empty()).then(|| describe_domain(store, &name, facts))
}

pub fn domain_facts(store: &Store, name: &str) -> Option<(String, Map<String, Value>)> {
    let name = name.trim_end_matches('.').to_lowercase();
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
        let addresses = addresses.as_array().into_iter().flatten();
        let addresses = addresses.filter_map(|address| address.as_str()?.parse().ok());
        addresses
            .map(|address: IpAddr| {
                json!({
                    "kind": "ip",
                    "id": address,
                    "network": origin(store, address),
                })
            })
            .collect()
    };
    let servers = |role: &str| -> Vec<Value> {
        let hosts = facts.get(role).and_then(Value::as_array).into_iter().flatten();
        let hosts = hosts.filter_map(Value::as_str).map(|host| {
            let addresses = store.table("hosts").get(host).map(raw).unwrap_or_default();
            json!({
                "host": host,
                "operator": registrable(host).map(domain_link),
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
                *name = domain_link(name.as_str().unwrap_or_default());
            });
        }
    }

    let ending = name.rsplit('.').next().unwrap_or_default();
    facts.insert("ending".into(), json!({ "kind": "tld", "id": ending }));
    let mut lists = json!({
        "addresses": { "total": addresses.len(), "items": addresses },
        "ranges": range_page(store, name, 0),
    });
    for table in DOMAIN_USERS {
        let ranks = store.table(table).get(name);
        lists[table] = json!(ranks.map(|ranks| website_page(store, ranks, 0)));
    }
    let label = name.split('.').next().unwrap_or_default();
    let same_name = store.table("same_name").get(label);
    lists["same_name"] = json!(same_name.map(|ranks| website_page(store, ranks, 0)));
    json!({ "kind": "domain", "id": name, "facts": facts, "lists": lists })
}

pub fn reverse_ranges(store: &Store, name: &str) -> Option<String> {
    let ranges = unpack_ranges(store.table("reverse").get(name.to_lowercase())?);
    let mut output = String::new();
    for (first, last) in ranges {
        output.push_str(&range(first, last));
        output.push('\n');
    }
    Some(output)
}

fn domain_link(name: &str) -> Value {
    json!({ "kind": "domain", "id": name })
}

fn users_table(kind: &str) -> Option<&'static str> {
    match kind {
        "service" => Some("service_users"),
        "category" => Some("category_users"),
        _ => None,
    }
}

pub fn known_id(kind: &str, id: &str) -> String {
    match kind {
        "country" => id.to_uppercase(),
        "tld" | "service" | "category" => id.trim_start_matches('.').to_lowercase(),
        "asn" => id.trim_start_matches(['A', 'a', 'S', 's']).to_string(),
        _ => id.to_string(),
    }
}

fn range(first: u32, last: u32) -> String {
    let [first, last] = [first, last].map(Ipv4Addr::from);
    if first == last { first.to_string() } else { format!("{first}-{last}") }
}

fn range_page(store: &Store, name: &str, page: usize) -> Option<Value> {
    let packed = store.table("reverse").get(name)?;
    let total = unpack_ranges(packed).count();
    let items = unpack_ranges(packed).skip(page.saturating_mul(PAGE)).take(PAGE);
    let items = items.map(|(first, last)| {
        json!({
            "kind": "ip",
            "id": Ipv4Addr::from(first),
            "name": range(first, last),
            "count": u64::from(last - first) + 1,
            "network": origin(store, Ipv4Addr::from(first).into()),
        })
    });
    Some(json!({ "total": total, "items": items.collect::<Vec<_>>() }))
}

fn website_page(store: &Store, mut packed: &[u8], page: usize) -> Value {
    let total = read_varint(&mut packed).unwrap_or(0);
    let ranks = unpack_ranks(packed);
    let ranks = ranks.skip(page.saturating_mul(PAGE)).take(PAGE);
    let table = store.table("ranks");
    let items = ranks.filter_map(|rank| website(table, rank));
    json!({ "total": total, "items": items.collect::<Vec<_>>() })
}

fn unpack_ranks(mut packed: &[u8]) -> impl Iterator<Item = u32> {
    let mut rank = 0;
    std::iter::from_fn(move || {
        rank += read_varint(&mut packed)?;
        Some(rank as u32)
    })
}

fn website(ranks: Table, rank: u32) -> Option<Value> {
    let name = text(ranks.get(rank.to_be_bytes())?);
    Some(json!({ "kind": "domain", "id": name, "note": format!("#{}", rank + 1) }))
}

fn hosted(store: &Store, number: u128, page: usize) -> Option<Value> {
    let ranks = store.table("hosted").get(number.to_be_bytes())?;
    Some(website_page(store, ranks, page))
}

fn websites_between(store: &Store, first: u128, last: u128) -> Value {
    let last = last.to_be_bytes();
    let hosted = store.table("hosted").starting_at(&first.to_be_bytes());
    let hosted = hosted.take_while(|(key, _)| key[..] <= last[..]);
    let mut total = 0;
    let mut best: Vec<(u32, u128)> = Vec::new();
    for (key, mut packed) in hosted.take(SCANNED_ADDRESSES) {
        let address = u128::from_be_bytes(key.try_into().unwrap_or_default());
        total += read_varint(&mut packed).unwrap_or(0);
        best.extend(unpack_ranks(packed).take(PAGE).map(|rank| (rank, address)));
    }
    best.sort_unstable();
    best.dedup_by_key(|(rank, _)| *rank);

    let ranks = store.table("ranks");
    let items = best.iter().take(PAGE).filter_map(|&(rank, address)| {
        let mut website = website(ranks, rank)?;
        website["address"] = json!(address_of(address));
        Some(website)
    });
    json!({ "total": total, "items": items.collect::<Vec<_>>() })
}

fn origin(store: &Store, address: IpAddr) -> Option<Value> {
    let length = if address.is_ipv4() { 32 } else { 128 };
    let route = covering_routes(store, number(address), length).into_iter().next()?;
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

fn ranges_inside(store: &Store, table: &str, first: u128, last: u128) -> Value {
    let whole = [first.to_be_bytes(), (!last).to_be_bytes()].concat();
    let inside = store.table(table).starting_at(&first.to_be_bytes());
    let last = last.to_be_bytes();
    let mut inside = inside
        .take_while(|(key, _)| key.get(..16).is_some_and(|start| start <= &last[..]))
        .filter(|(key, _)| *key != whole && key[16..] >= whole[16..]);
    let items: Vec<Value> = inside
        .by_ref()
        .filter_map(|(_, value)| value.get(4..).map(raw))
        .take(LISTED_FACTS)
        .collect();
    let more = inside.take(SCANNED_ADDRESSES).count();
    json!({ "total": items.len() + more, "items": items })
}

fn is_v4(number: u128) -> bool {
    number >> 32 == V4 >> 32
}

fn number(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(address) => V4 | u128::from(u32::from(address)),
        IpAddr::V6(address) => address.into(),
    }
}

fn address_of(number: u128) -> IpAddr {
    if is_v4(number) {
        return Ipv4Addr::from(number as u32).into();
    }
    std::net::Ipv6Addr::from(number).into()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn raw(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or_default()
}
