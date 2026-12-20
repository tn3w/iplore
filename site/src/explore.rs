use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

use reader::parse_address;
use serde_json::{Map, Value, json};
use store::{Store, registrable};

use crate::{
    Data, Failure, NOT_A_DOMAIN, NOT_A_NETWORK, NOT_AN_ADDRESS, NOT_AN_ASN,
    NOTHING_ASKED, TOO_MANY, UNKNOWN, UNKNOWN_KIND, address_in, atlas, current,
    describe_address, describe_domain, describe_network, names, network_in,
};

const KINDS: [&str; 12] = [
    "asn", "company", "country", "city", "exchange", "facility", "provider", "tld",
    "service", "category", "domain", "overview",
];
const RISKY: f64 = 0.4;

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
        if let Some((kind, id)) = text.split_once(':')
            && KINDS.contains(&kind)
        {
            return Some(Self::new(kind, id));
        }
        if let Some((address, length)) = text.split_once('/')
            && let Some(address) = parse_address(address)
            && let Ok(length) = length.parse::<u8>()
        {
            return Some(Self::new("network", format!("{address}/{length}")));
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
        let name = without_port.trim_end_matches('.').to_lowercase();
        registrable(&name).map(|domain| Self::new("domain", domain))
    }

    pub fn find(store: &Store, text: &str) -> Option<Self> {
        let best = matches(store, text).into_iter().next()?;
        Some(Self::new(best["kind"].as_str()?, best["id"].as_str()?))
    }

    fn by_code(store: &Store, text: &str) -> Option<Self> {
        let text = text.trim();
        let kind = if text.starts_with('.') { "tld" } else { "country" };
        let is_known = atlas::entity(store, kind, text).is_some();
        is_known.then(|| Self::new(kind, atlas::known_id(kind, text)))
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
            "domain" => atlas::domain(&store, &self.id).ok_or(UNKNOWN),
            kind => {
                let found = atlas::entity(&store, kind, &self.id).ok_or(UNKNOWN)?;
                serde_json::from_str(&found).map_err(|_| UNKNOWN)
            }
        }
    }
}

pub fn matches(store: &Store, text: &str) -> Vec<Value> {
    if let Some(Thing { kind, id }) = Thing::recognize(text) {
        return vec![json!({ "kind": kind, "id": id })];
    }
    let found: Vec<Value> =
        serde_json::from_str(&atlas::search(store, text)).unwrap_or_default();
    let Some(Thing { kind, id }) = Thing::by_code(store, text) else {
        return found;
    };
    let is_other = |other: &Value| other["kind"] != kind || other["id"] != id;
    let others = found.into_iter().filter(is_other);
    [json!({ "kind": kind, "id": id })].into_iter().chain(others).collect()
}

pub fn check(kind: &str, id: &str) -> Result<(), Failure> {
    let id = id.trim();
    let failure = match kind {
        "ip" => parse_address(id).is_none().then_some(NOT_AN_ADDRESS),
        "asn" => atlas::known_id(kind, id).parse::<u32>().is_err().then_some(NOT_AN_ASN),
        "domain" => registrable(&id.to_lowercase()).is_none().then_some(NOT_A_DOMAIN),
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
    let things: Vec<String> = things.take(most + 1).collect();
    match things.len() {
        0 => Err(NOTHING_ASKED),
        count if count > most => Err(TOO_MANY),
        _ => Ok(things),
    }
}

pub fn batch(data: &Data, things: &[String]) -> Result<Value, Failure> {
    let store = current(&data.atlas)?;
    let described = things.iter().map(|text| {
        let Some(thing) = Thing::find(&store, text) else {
            return json!({ "query": text, "error": "not recognized" });
        };
        let mut answer = json!({ "query": text, "kind": thing.kind, "id": thing.id });
        match thing.describe(data) {
            Ok(found) => answer["facts"] = short_facts(&thing.kind, found),
            Err(failure) => answer["error"] = failure.message.into(),
        }
        answer
    });
    Ok(described.collect())
}

fn short_facts(kind: &str, mut found: Value) -> Value {
    match kind {
        "ip" => json!({
            "asn": found["network"]["asn"],
            "company": found["network"]["operator"]["company"],
            "city": found["place"]["city"]["name"],
            "country": found["place"]["country"]["code"],
            "risk": found["abuse"]["risk"],
            "address_risk": found["address_risk"],
            "network_risk": found["network_risk"],
            "special": found["special"]["kind"],
            "service": found["abuse"]["service"],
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
            found["facts"].take()
        }
        _ => found["facts"].take(),
    }
}

pub async fn shared(data: &Data, things: &[String]) -> Result<Value, Failure> {
    type Places = BTreeMap<usize, BTreeSet<String>>;
    let store = current(&data.atlas)?;
    let found = things.iter().filter_map(|text| Thing::find(&store, text));
    let found: Vec<Thing> = found.collect();
    let mut links: BTreeMap<(String, String), (Value, Places)> = BTreeMap::new();

    for (position, thing) in found.iter().enumerate() {
        let description = match &thing.kind[..] {
            "domain" => describe_domain(data, &thing.id).await,
            _ => {
                let thing = thing.clone();
                data.in_background(move |data| thing.describe(data)).await
            }
        };
        collect(&description.unwrap_or_default(), "", &mut |place, link| {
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
    links.sort_by_key(|(_, places)| std::cmp::Reverse(places.len()));
    let total = links.len();
    let items = links.into_iter().take(200).map(|(mut link, places)| {
        let places = places
            .into_iter()
            .map(|(position, places)| json!({ "thing": position, "found_in": places }));
        link["shared_by"] = places.collect();
        link
    });
    let items: Value = items.collect();
    let things = found.iter().map(|it| json!({ "kind": it.kind, "id": it.id }));
    Ok(json!({ "things": things.collect::<Value>(), "total": total, "items": items }))
}

fn collect(value: &Value, place: &str, add: &mut impl FnMut(&str, &Value)) {
    let list = value.as_array().into_iter().flatten();
    list.for_each(|item| collect(item, place, add));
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
    let origins = field("routes")[0]["origins"].as_array();
    let is_invalid = origins.into_iter().flatten().any(|it| it["rpki"] == "invalid");
    let mut observed = field("observed").as_array().into_iter().flatten();
    let is_crawler = observed.any(|it| {
        it["facts"].as_array().into_iter().flatten().any(|it| it["role"] == "crawler")
    });
    let mut flags = abuse["flags"].as_array().into_iter().flatten();

    let found = [
        ("ipv6", address.is_ipv6()),
        ("anycast", flags.any(|flag| flag == "anycast")),
        ("cloud", has_any("clouds")),
        ("tor_relay", has_any("relays")),
        ("crawler", is_crawler),
        ("name_server", server["name_server_for"].is_number()),
        ("mail_server", server["mail_server_for"].is_number()),
        ("exchange_port", has("port")),
        ("hosts_websites", has("websites")),
        ("has_reverse_name", has_any("ptr")),
        ("risky", abuse["risk"].as_f64().is_some_and(|risk| risk >= RISKY)),
        ("invalid_routes", is_invalid),
        ("unannounced", !has_any("routes") && !has("special")),
    ];
    let labels = ["user_type", "service", "threat"];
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
            ("as13335", "asn", "13335"),
            ("AS 3320", "asn", "3320"),
            ("3320", "asn", "3320"),
            ("https://www.Example.co.uk/a?b", "domain", "example.co.uk"),
            ("someone@mail.example.com", "domain", "example.com"),
            ("asn:3320", "asn", "3320"),
            ("category:hosting", "category", "hosting"),
        ] {
            assert_eq!(Thing::recognize(text), Some(Thing::new(kind, id)), "{text}");
        }
        for text in ["", "deutsche telekom", "ä", "a"] {
            assert_eq!(Thing::recognize(text), None, "{text}");
        }
    }

    #[test]
    fn domains_without_addresses_have_no_network() {
        let found = json!({ "facts": {}, "lists": { "addresses": { "items": [] } } });
        assert_eq!(short_facts("domain", found), json!({ "network": null }));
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
