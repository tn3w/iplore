// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

use axum::http::StatusCode;
use reader::parse_address;
use serde_json::{Map, Value, json};
use store::{Store, host_name, registrable};

use crate::{
    Data, Failure, NOT_A_DOMAIN, NOT_A_NETWORK, NOT_AN_ADDRESS, NOT_AN_ASN,
    NOTHING_ASKED, NOTHING_TO_COMPARE, TOO_MANY, TOO_SHORT, UNKNOWN, UNKNOWN_KIND,
    address_in, atlas, current, describe_address, describe_domain, describe_entity,
    describe_network, emails, inspect_network, items, link, names, network_in,
    summarized,
};

const KINDS: [&str; 10] = [
    "asn", "company", "country", "city", "provider", "tld", "service", "category",
    "domain", "overview",
];
const NUMERIC: [&str; 2] = ["ip", "network"];
const SHORTEST_SEARCH: usize = 2;
// the index has no more for a word, something recognized may come on top
const MOST_FOUND: usize = 12;
const NOTHING_FOUND: [StatusCode; 2] = [StatusCode::NOT_FOUND, StatusCode::BAD_REQUEST];
const NOT_RECOGNIZED: Failure = Failure::invalid(
    "not_recognized",
    "not recognized: name the kind like company:name, /api/search finds names",
);
pub const RISKY: f64 = 0.4;
const BROAD_KINDS: [&str; 5] = ["country", "city", "tld", "category", "provider"];
const FEW: u64 = 100;
const MANY: u64 = 10_000;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Thing {
    pub kind: String,
    pub id: String,
}

impl Thing {
    fn new(kind: &str, id: impl ToString) -> Self {
        Self { kind: kind.into(), id: id.to_string() }
    }

    pub fn recognize(text: &str) -> Option<Self> {
        let text = text.trim().trim_matches(['"', '\'', '<', '>', ',']);
        let text = text.split_once("://").map_or(text, |(_, rest)| rest);
        if let Some((kind, id)) = text.split_once(':') {
            if KINDS.contains(&kind) {
                return Some(Self::new(kind, id));
            }
            if NUMERIC.contains(&kind) {
                return Self::recognize(id).filter(|thing| thing.kind == kind);
            }
        }
        if let Some((address, length)) = text.split_once('/')
            && let Some(address) = parse_address(address)
            && let Ok(length) = length.parse::<u8>()
        {
            let is_possible = length <= if address.is_ipv4() { 32 } else { 128 };
            let start =
                if is_possible { atlas::first_address(address, length) } else { address };
            return Some(Self::new("network", format!("{start}/{length}")));
        }

        let text = text.split(['/', '?', '#']).next()?;
        let host = text.rsplit_once('@').map_or(text, |(_, host)| host);
        let without_port = host.rsplit_once(':').map_or(host, |(host, _)| host);
        let address = [host, without_port, without_port.trim_matches(['[', ']'])];
        if let Some(address) = address.into_iter().find_map(parse_address) {
            return Some(Self::new("ip", address));
        }
        let number = host.get(..2).filter(|start| start.eq_ignore_ascii_case("as"));
        let number = number.map_or(host, |_| host[2..].trim());
        if let Ok(asn) = number.parse::<u32>() {
            return Some(Self::new("asn", asn));
        }
        let name = host_name(without_port);
        registrable(&name).map(|domain| Self::new("domain", domain))
    }

    pub fn find(store: &Store, text: &str) -> Option<Self> {
        let best = search(store, text, "").ok()?.into_iter().next()?;
        Some(Self::new(best["kind"].as_str()?, best["id"].as_str()?))
    }

    fn exact(store: &Store, text: &str) -> Option<Self> {
        Self::recognize(text).or_else(|| Self::by_code(store, text))
    }

    fn by_code(store: &Store, text: &str) -> Option<Self> {
        let text = text.trim();
        let kind = if text.starts_with('.') { "tld" } else { "country" };
        let is_known = atlas::has_entity(store, kind, text);
        is_known.then(|| Self::new(kind, atlas::known_id(kind, text)))
    }

    pub async fn describe_now(self, data: &Data) -> Result<Value, Failure> {
        if self.kind == "domain" {
            return describe_domain(data, &self.id).await;
        }
        if let Some((address, length)) = self.id.split_once('/')
            && self.kind == "network"
        {
            let (address, length) = network_in(address, length)?;
            let found = move |data: &Data| inspect_network(data, address, length);
            return data.in_background(found).await;
        }
        data.in_background(move |data| self.describe(data)).await
    }

    pub fn describe(&self, data: &Data) -> Result<Value, Failure> {
        let store = current(&data.atlas)?;
        match &self.kind[..] {
            "ip" => {
                let address = address_in(&self.id)?;
                let names = names::scanned(&data.names, address);
                describe_address(data, address, names)
            }
            "network" => {
                let (address, length) = self.id.split_once('/').ok_or(NOT_A_NETWORK)?;
                let (address, length) = network_in(address, length)?;
                describe_network(data, address, length)
            }
            "domain" => {
                let email = emails::of_domain(data, &self.id);
                let bare = || atlas::describe_domain(&store, &self.id, Map::new());
                let found = atlas::domain(&store, &self.id);
                let mut found =
                    found.or_else(|| email.as_ref().map(|_| bare())).ok_or(UNKNOWN)?;
                if let Some(email) = email {
                    found["facts"]["email"] = email;
                }
                Ok(summarized("domain", found))
            }
            kind => describe_entity(data, kind, &self.id),
        }
    }
}

pub fn search(store: &Store, text: &str, kinds: &str) -> Result<Vec<Value>, Failure> {
    let is_kind = |kind: &str| KINDS.contains(&kind) || NUMERIC.contains(&kind);
    if !kinds.is_empty() && !kinds.split(',').all(|kind| is_kind(kind.trim())) {
        return Err(UNKNOWN_KIND);
    }
    let exact = Thing::exact(store, text);
    if exact.is_none() && text.trim().chars().count() < SHORTEST_SEARCH {
        return Err(TOO_SHORT);
    }

    let exact = exact.and_then(|it| atlas::named(store, &it.kind, &it.id));
    let mut found = match &exact {
        Some(exact) => atlas::search_exact(store, text, exact),
        None => atlas::search(store, text),
    };
    if let Some(exact) = exact {
        found
            .retain(|other| other["kind"] != exact["kind"] || other["id"] != exact["id"]);
        found.insert(0, exact);
        found.truncate(MOST_FOUND);
    }
    found.retain(|link| has_kind(kinds, link["kind"].as_str().unwrap_or_default()));
    for link in found.iter_mut().filter(|link| link["kind"] == "domain") {
        let named = link["id"].as_str().and_then(|id| atlas::named(store, "domain", id));
        link["name"] = named.map(|mut named| named["name"].take()).into();
    }
    Ok(found)
}

fn has_kind(kinds: &str, kind: &str) -> bool {
    kinds.is_empty() || kinds.split(',').any(|wanted| wanted.trim() == kind)
}

pub fn check(kind: &str, id: &str) -> Result<(), Failure> {
    let id = id.trim();
    let failure = match kind {
        "ip" => parse_address(id).is_none().then_some(NOT_AN_ADDRESS),
        "asn" => atlas::known_id(kind, id).parse::<u32>().is_err().then_some(NOT_AN_ASN),
        "domain" => registrable(&host_name(id)).is_none().then_some(NOT_A_DOMAIN),
        "network" => Some(NOT_A_NETWORK),
        _ => (!KINDS.contains(&kind)).then_some(UNKNOWN_KIND),
    };
    failure.map_or(Ok(()), Err)
}

pub fn things(query: &str, most: usize) -> Result<Vec<String>, Failure> {
    let parts = query.split([',', '\n']).map(str::trim);
    let things = parts.flat_map(|part| {
        let mut words = part.split_whitespace();
        let is_list = words.all(|word| Thing::recognize(word).is_some());
        let separator = if is_list { ' ' } else { '\n' };
        part.split(separator)
    });
    let things = things.filter(|thing| !thing.is_empty()).map(String::from);
    counted(things.take(most + 1).collect(), most)
}

pub fn counted(things: Vec<String>, most: usize) -> Result<Vec<String>, Failure> {
    match things.len() {
        0 => Err(NOTHING_ASKED),
        count if count > most => Err(TOO_MANY),
        _ => Ok(things),
    }
}

pub fn batch(data: &Data, things: &[String]) -> Result<Value, Failure> {
    let store = current(&data.atlas)?;
    let described = things.iter().map(|text| {
        let Some(thing) = Thing::exact(&store, text) else {
            return NOT_RECOGNIZED.of_entry(text);
        };
        let mut answer = match thing.describe(data) {
            Ok(found) => {
                json!({ "query": text, "facts": short_facts(&thing.kind, found) })
            }
            Err(failure) => failure.of_entry(text),
        };
        answer["kind"] = thing.kind.into();
        answer["id"] = thing.id.into();
        answer
    });
    Ok(atlas::listed(things.len(), described))
}

fn short_facts(kind: &str, mut found: Value) -> Value {
    match kind {
        "ip" => json!({
            "summary": found["summary"],
            "asn": found["network"]["asn"],
            "handle": found["network"]["handle"],
            "prefix": found["network"]["prefix"],
            "category": found["network"]["operator"]["category"],
            "abuse_email": found["network"]["operator"]["abuse_email"],
            "company": found["network"]["operator"]["company"],
            "city": found["place"]["city"]["name"],
            "region": found["place"]["region"]["name"],
            "country": found["place"]["country"]["code"],
            "risk": found["abuse"]["risk"],
            "address_risk": found["address_risk"],
            "network_risk": found["network_risk"],
            "special": found["special"]["kind"],
            "anonymizer": found["abuse"]["anonymizer"],
            "threat": found["abuse"]["threat"],
            "user_type": found["abuse"]["user_type"],
            "cloud_region": found["abuse"]["cloud_region"],
            "provider": found["abuse"]["provider"],
            "categories": found["categories"],
            "ptr": found["ptr"],
            "websites": found["websites"]["total"],
        }),
        "network" => json!({
            "addresses": found["addresses"],
            "origins": found["routes"][0]["origins"],
            "registered": found["registered"][0],
            "websites": found["websites"]["total"],
        }),
        "domain" => {
            let network = found.pointer("/lists/addresses/items/0/network").cloned();
            found["facts"]["network"] = json!(network);
            found["facts"]["summary"] = found["summary"].take();
            found["facts"].take()
        }
        _ => found["facts"].take(),
    }
}

pub async fn shared(data: &Data, things: &[String]) -> Result<Value, Failure> {
    type Places = BTreeMap<usize, BTreeSet<String>>;
    let store = current(&data.atlas)?;
    if things.len() < 2 {
        return Err(NOTHING_TO_COMPARE);
    }
    let mut found: Vec<Thing> = Vec::new();
    let mut unknown: Vec<&String> = Vec::new();
    let mut links: BTreeMap<(String, String), (Value, Places)> = BTreeMap::new();

    for asked in things {
        let description = match Thing::exact(&store, asked) {
            Some(thing) => thing.clone().describe_now(data).await.map(|it| (thing, it)),
            None => Err(UNKNOWN),
        };
        let (thing, description) = match description {
            Ok(described) => described,
            Err(failure) if NOTHING_FOUND.contains(&failure.status) => {
                unknown.push(asked);
                continue;
            }
            Err(failure) => return Err(failure),
        };
        let position = found.len();
        found.push(thing);
        collect(&description, "", &mut |place, link| {
            let key = (text(&link["kind"]), text(&link["id"]));
            let entry = links.entry(key).or_insert((json!({}), Places::new()));
            for field in ["kind", "id", "name", "country"] {
                if link[field].is_string() {
                    entry.0[field] = link[field].clone();
                }
            }
            entry.1.entry(position).or_default().insert(place.to_string());
        });
    }
    for (position, thing) in found.iter().enumerate() {
        let key = (thing.kind.clone(), thing.id.clone());
        if let Some((_, places)) = links.get_mut(&key) {
            places.entry(position).or_default().insert("itself".into());
        }
    }

    let mut links: Vec<(Value, Places)> =
        links.into_values().filter(|(_, places)| places.len() > 1).collect();
    for (link, _) in &mut links {
        let used_by = atlas::used_by(&store, link);
        link["used_by"] = json!(used_by);
        link["strength"] = strength(text(&link["kind"]).as_str(), used_by).into();
    }
    let strengths = ["strong", "medium", "weak"];
    links.sort_by_key(|(link, places)| {
        let strength = strengths.iter().position(|name| link["strength"] == *name);
        (Reverse(places.len()), strength, link["used_by"].as_u64().unwrap_or(u64::MAX))
    });
    let total = links.len();
    let items = links.into_iter().take(200).map(|(mut link, places)| {
        let places = places
            .into_iter()
            .map(|(position, places)| json!({ "thing": position, "found_in": places }));
        link["shared_by"] = places.collect();
        link
    });
    let items: Value = items.collect();
    let named = |it: &Thing| atlas::named(&store, &it.kind, &it.id);
    let things =
        found.iter().map(|it| named(it).unwrap_or_else(|| link(&it.kind, &it.id)));
    Ok(json!({
        "things": things.collect::<Value>(), "total": total, "items": items,
        "unknown": unknown,
    }))
}

fn strength(kind: &str, used_by: Option<u64>) -> &'static str {
    let is_broad = BROAD_KINDS.contains(&kind);
    match used_by {
        _ if is_broad => "weak",
        Some(count) if count <= FEW => "strong",
        Some(count) if count > MANY => "weak",
        _ => "medium",
    }
}

fn collect(value: &Value, place: &str, add: &mut impl FnMut(&str, &Value)) {
    items(value).for_each(|item| collect(item, place, add));
    let Some(fields) = value.as_object() else {
        return;
    };
    let is_link = value["kind"].is_string() && value["id"].is_string();
    if !place.is_empty() && is_link && value["kind"] != "tld" {
        add(place, value);
    }
    for (name, field) in fields {
        let is_wrapper = ["facts", "lists", "items"].contains(&&name[..]);
        let is_outer = place.is_empty() && !is_wrapper;
        collect(field, if is_outer { name } else { place }, add);
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

pub fn address_categories(address: IpAddr, facts: &Map<String, Value>) -> Vec<String> {
    let field = |name: &str| facts.get(name).unwrap_or(&Value::Null);
    let has = |name: &str| !field(name).is_null();
    let has_any = |name: &str| field(name).as_array().is_some_and(|it| !it.is_empty());
    let (abuse, server) = (field("abuse"), field("server"));
    let is_invalid =
        items(&field("routes")[0]["origins"]).any(|origin| origin["rpki"] == "invalid");
    let is_crawler = items(field("observed"))
        .flat_map(|range| items(&range["facts"]))
        .any(|fact| fact["role"] == "crawler");

    let found = [
        ("ipv6", address.is_ipv6()),
        ("anycast", items(&abuse["flags"]).any(|flag| flag == "anycast")),
        ("cloud", has_any("clouds")),
        ("tor_relay", has_any("relays")),
        ("crawler", is_crawler),
        ("name_server", server["name_server_for"].is_number()),
        ("mail_server", server["mail_server_for"].is_number()),
        ("hosts_websites", has("websites")),
        ("has_reverse_name", has_any("ptr")),
        ("risky", abuse["risk"].as_f64().is_some_and(|risk| risk >= RISKY)),
        ("invalid_routes", is_invalid),
        ("unannounced", !has_any("routes") && !has("special")),
    ];
    let labels = ["user_type", "anonymizer", "threat"];
    let labels = labels.into_iter().filter_map(|label| abuse[label].as_str());
    let labels = field("special")["kind"].as_str().into_iter().chain(labels);
    let found = found.into_iter().filter(|(_, is_found)| *is_found).map(|(name, _)| name);
    let mut categories: Vec<String> = labels.chain(found).map(String::from).collect();
    categories.dedup();
    categories
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anything_pasted_is_recognized() {
        for (text, kind, id) in [
            (" 1.1.1.1 ", "ip", "1.1.1.1"),
            ("1.1.1.1:443", "ip", "1.1.1.1"),
            ("[2606:4700::1]:443", "ip", "2606:4700::1"),
            ("https://8.8.8.8/dns", "ip", "8.8.8.8"),
            ("104.16.0.0/13", "network", "104.16.0.0/13"),
            ("1.1.1.77/24", "network", "1.1.1.0/24"),
            ("2606:4700::1/32", "network", "2606:4700::/32"),
            ("1.1.1.0/99", "network", "1.1.1.0/99"),
            ("as13335", "asn", "13335"),
            ("AS 3320", "asn", "3320"),
            ("3320", "asn", "3320"),
            ("https://www.Example.co.uk/a?b", "domain", "example.co.uk"),
            ("someone@mail.example.com", "domain", "example.com"),
            ("asn:3320", "asn", "3320"),
            ("category:hosting", "category", "hosting"),
            ("ip:2606:4700::1", "ip", "2606:4700::1"),
            ("network:1.1.1.0/24", "network", "1.1.1.0/24"),
        ] {
            assert_eq!(Thing::recognize(text), Some(Thing::new(kind, id)), "{text}");
        }
        for text in ["", "deutsche telekom", "banana", "de.", "ä", "a"] {
            assert_eq!(Thing::recognize(text), None, "{text}");
        }
    }

    #[test]
    fn domains_without_addresses_have_no_network() {
        let found = json!({ "facts": {}, "lists": { "addresses": { "items": [] } } });
        assert_eq!(
            short_facts("domain", found),
            json!({ "network": null, "summary": null })
        );
    }

    #[test]
    fn anonymizers_are_categories() {
        let facts = json!({ "abuse": { "anonymizer": "tor_exit_node" } });
        let address = "192.0.2.1".parse().unwrap();
        let categories = address_categories(address, facts.as_object().unwrap());
        assert_eq!(categories, ["tor_exit_node", "unannounced"]);
    }

    #[test]
    fn lists_are_split_but_names_are_not() {
        let found = |query: &str| things(query, 2).unwrap_or_default();
        assert_eq!(things(" ,\n", 2), Err(NOTHING_ASKED));
        assert_eq!(things("a.com,b.com,c.com", 2), Err(TOO_MANY));
        assert_eq!(found("1.1.1.1 a.com"), ["1.1.1.1", "a.com"]);
        assert_eq!(
            found("provider:Amazon Web Services, AS 3320"),
            ["provider:Amazon Web Services", "AS 3320"]
        );
    }

    #[test]
    fn links_are_collected_with_the_list_they_are_in() {
        let link = json!({ "kind": "asn", "id": "1" });
        let found = json!({
            "kind": "domain",
            "id": "a.com",
            "facts": { "name_servers": [{ "addresses": [{ "network": link }] }] },
            "lists": { "ranges": { "items": [link] } },
        });
        let mut places = Vec::new();
        collect(&found, "", &mut |place, link| {
            places.push((place.to_string(), link["id"].clone()));
        });
        places.sort_by(|left, right| left.0.cmp(&right.0));
        let expected =
            [("name_servers".into(), json!("1")), ("ranges".into(), json!("1"))];
        assert_eq!(places, expected);
    }
}
