// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    cmp::Reverse,
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
};

use reader::{Special, parse_address};
use serde_json::{Value, json};
use store::slug;

use crate::{Data, FAILED, Failure, explore::RISKY, find, items};

const MOST_ADDRESSES: usize = 5000;
const LISTED: usize = 20;
const LARGEST_NETWORK: u8 = 20;
const GLOBAL_V6: u16 = 0x2000;
const GROUPS: [&str; 6] =
    ["countries", "networks", "user_types", "services", "threats", "providers"];

const NO_TEXT: Failure =
    Failure::invalid("missing_query", "send a text with IP addresses as the body");

struct Seen {
    address: IpAddr,
    mentions: usize,
    risk: f64,
    facts: Value,
}

#[derive(Default)]
struct Group {
    link: Value,
    addresses: usize,
    mentions: usize,
}

pub fn of_network(data: &Data, start: IpAddr, length: u8) -> Result<Value, Failure> {
    let IpAddr::V4(start) = start else {
        return Ok(Value::Null);
    };
    if length < LARGEST_NETWORK {
        return Ok(Value::Null);
    }
    let first = start.to_bits();
    let addresses = (0..1u32 << (32 - length))
        .map(|offset| (IpAddr::from(Ipv4Addr::from_bits(first + offset)), 1));
    let mut found = sum_up(data, &addresses.collect::<Vec<_>>())?;
    let found = found.as_object_mut().ok_or(FAILED)?;
    for field in
        ["mentions", "left_out", "anycast", "countries", "networks", "most_mentioned"]
    {
        found.remove(field);
    }
    for list in found.values_mut().filter_map(Value::as_array_mut) {
        for entry in list.iter_mut().filter_map(Value::as_object_mut) {
            entry.remove("mentions");
        }
    }
    Ok(json!(found))
}

pub fn find_all(data: &Data, text: &str) -> Result<Value, Failure> {
    if text.trim().is_empty() {
        return Err(NO_TEXT);
    }
    sum_up(data, &addresses(text))
}

fn sum_up(data: &Data, found: &[(IpAddr, usize)]) -> Result<Value, Failure> {
    let left_out = found.len().saturating_sub(MOST_ADDRESSES);
    let mentions: usize = found.iter().map(|(_, mentions)| mentions).sum();
    let mut groups: [HashMap<String, Group>; GROUPS.len()] = Default::default();
    let mut seen = Vec::new();
    let (mut special, mut anycast) = (0, 0);

    for &(address, mentions) in found.iter().take(MOST_ADDRESSES) {
        if Special::of(address).is_some() {
            special += 1;
            continue;
        }
        let mut answer = json!(find(&data.database, address)?);
        if items(&answer["abuse"]["flags"]).any(|flag| flag == "anycast") {
            anycast += 1;
            // served from many countries, the registered one says nothing
            answer["place"]["country"].take();
        }
        for (group, link) in groups.iter_mut().zip(links(&answer)) {
            let Some(id) = link["id"].as_str() else {
                continue;
            };
            let group = group.entry(id.into()).or_default();
            group.addresses += 1;
            group.mentions += mentions;
            group.link = link;
        }
        seen.push(described(address, mentions, &answer));
    }

    let mut summary = json!({
        "addresses": found.len(),
        "mentions": mentions,
        "left_out": left_out,
        "special": special,
        "anycast": anycast,
        "risky": seen.iter().filter(|it| it.risk >= RISKY).count(),
    });
    for (name, group) in GROUPS.into_iter().zip(groups) {
        summary[name] = largest(group);
    }
    let listed = |seen: &[&Seen]| -> Value {
        seen.iter().take(LISTED).map(|it| it.facts.clone()).collect()
    };
    let mut most: Vec<&Seen> = seen.iter().collect();
    most.sort_by_key(|it| (Reverse(it.mentions), it.address));
    summary["most_mentioned"] = listed(&most);
    most.retain(|it| it.risk > 0.0);
    most.sort_by(|left, right| right.risk.total_cmp(&left.risk));
    summary["riskiest"] = listed(&most);
    Ok(summary)
}

fn addresses(text: &str) -> Vec<(IpAddr, usize)> {
    let is_part = |letter: char| letter.is_alphanumeric() || ".:_".contains(letter);
    let words = text.split(|letter| !is_part(letter));
    let mut mentions: HashMap<IpAddr, usize> = HashMap::new();
    let mut order = Vec::new();
    for word in words.filter(|word| word.contains(['.', ':'])) {
        let word = word.trim_end_matches('.');
        let word = word.strip_suffix(':').filter(|it| !it.ends_with(':')).unwrap_or(word);
        let Some(address) = parse_address(word).filter(is_likely) else {
            continue;
        };
        let count = mentions.entry(address).or_default();
        if *count == 0 {
            order.push(address);
        }
        *count += 1;
    }
    order.into_iter().map(|address| (address, mentions[&address])).collect()
}

fn is_likely(address: &IpAddr) -> bool {
    match address {
        IpAddr::V4(_) => true,
        IpAddr::V6(address) => address.segments()[0] >= GLOBAL_V6,
    }
}

fn links(answer: &Value) -> [Value; GROUPS.len()] {
    let country = &answer["place"]["country"];
    let network = &answer["network"];
    let label = |field: &str| json!({ "id": answer["abuse"][field] });
    let provider = answer["abuse"]["provider"].as_str();
    let asn = network["asn"].as_u64().map(|asn| asn.to_string());
    [
        json!({ "kind": "country", "id": country["code"], "name": country["name"] }),
        json!({ "kind": "asn", "id": asn, "name": network["operator"]["company"] }),
        label("user_type"),
        label("anonymizer"),
        label("threat"),
        json!({ "kind": "provider", "id": provider.map(slug), "name": provider }),
    ]
}

fn described(address: IpAddr, mentions: usize, answer: &Value) -> Seen {
    let (network, abuse) = (&answer["network"], &answer["abuse"]);
    let facts = json!({
        "kind": "ip",
        "id": address,
        "mentions": mentions,
        "risk": abuse["risk"],
        "asn": network["asn"],
        "company": network["operator"]["company"],
        "country": answer["place"]["country"]["code"],
        "anonymizer": abuse["anonymizer"],
        "threat": abuse["threat"],
    });
    Seen { address, mentions, risk: abuse["risk"].as_f64().unwrap_or(0.0), facts }
}

fn largest(groups: HashMap<String, Group>) -> Value {
    let mut groups: Vec<(String, Group)> = groups.into_iter().collect();
    groups.sort_by(|(left_id, left), (right_id, right)| {
        right.mentions.cmp(&left.mentions).then_with(|| left_id.cmp(right_id))
    });
    let groups = groups.into_iter().take(LISTED).map(|(_, group)| {
        let mut link = group.link;
        if link["name"].is_null() {
            link.as_object_mut().and_then(|link| link.remove("name"));
        }
        link["addresses"] = group.addresses.into();
        link["mentions"] = group.mentions.into();
        link
    });
    groups.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_found_in_any_text() {
        let text = "8.8.8.8 - - [23/Dec/2026:12:30:45 +0000] \"GET /a.b HTTP/1.1\"\n\
            Received: from x (HELO y) ([2001:4860:4860::8888]) by 8.8.8.8:443; \
            client=1.1.1.1. std::string a::b version 1.2.3 peer 9.9.9.9: ok 10.0.0.1";
        let found: Vec<(String, usize)> = addresses(text)
            .into_iter()
            .map(|(address, mentions)| (address.to_string(), mentions))
            .collect();
        let expected = [
            ("8.8.8.8", 2),
            ("2001:4860:4860::8888", 1),
            ("1.1.1.1", 1),
            ("9.9.9.9", 1),
            ("10.0.0.1", 1),
        ];
        let expected = expected.map(|(address, count)| (address.to_string(), count));
        assert_eq!(found, expected);
    }

    #[test]
    fn providers_have_the_id_of_their_page() {
        let answer = json!({ "abuse": { "provider": "Cloudflare DNS" } });
        let [.., provider] = links(&answer);
        let expected = json!({ "kind": "provider", "id": "cloudflare-dns", "name": "Cloudflare DNS" });
        assert_eq!(provider, expected);
    }
}
