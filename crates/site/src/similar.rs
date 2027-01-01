// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use store::{Store, operator, read_varint};

use crate::{
    Failure, NOT_A_DOMAIN,
    atlas::{self, unpack_ranks},
    ending, texts,
};

/// Domains of one owner per line, where neither DNS nor network shows it.
const SAME_OPERATORS: &str = include_str!("same-operators.txt");
const LISTED: usize = 100;
const SHORTEST_NAME: usize = 4;
const MOST_NEIGHBOURS: u64 = 100;
// who runs DNS or mail for more domains than this sells it to anybody
const MOST_OWN_DOMAINS: u64 = 10_000;
/// Services that read mail reports for customers have at least 5,000 of them.
const MOST_PRIVATE: u64 = 2_000;
const KEYBOARD: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"];
const LOOKALIKES: [(&str, &str); 22] = [
    ("o", "0"),
    ("0", "o"),
    ("l", "1"),
    ("1", "l"),
    ("i", "1"),
    ("1", "i"),
    ("i", "l"),
    ("l", "i"),
    ("e", "3"),
    ("a", "4"),
    ("s", "5"),
    ("5", "s"),
    ("b", "8"),
    ("g", "9"),
    ("g", "q"),
    ("m", "rn"),
    ("rn", "m"),
    ("w", "vv"),
    ("vv", "w"),
    ("d", "cl"),
    ("cl", "d"),
    ("u", "v"),
];
const WORDS: [&str; 32] = [
    "account", "app", "auth", "bank", "billing", "center", "check", "customer", "get",
    "help", "id", "info", "login", "mail", "my", "official", "online", "pay", "payment",
    "portal", "secure", "security", "service", "shop", "signin", "store", "support",
    "update", "verify", "wallet", "web", "www",
];
const COMMON_ENDINGS: [&str; 14] = [
    "com", "net", "org", "info", "app", "biz", "cc", "co", "online", "shop", "site",
    "top", "vip", "xyz",
];

pub fn find(store: &Store, name: &str) -> Result<Value, Failure> {
    let (name, facts) = atlas::domain_facts(store, name).ok_or(NOT_A_DOMAIN)?;
    let (label, ending) = name.split_once('.').ok_or(NOT_A_DOMAIN)?;
    let mut candidates = changed(label, ending);
    for other in other_endings(store, label) {
        candidates.entry(other).or_insert("other_ending");
    }
    candidates.remove(&name);

    let domains = store.table("domains");
    let found = candidates.iter().filter_map(|(candidate, change)| {
        let known = serde_json::from_slice(domains.get(candidate)?).ok()?;
        Some((candidate, *change, known))
    });
    let mut found: Vec<(&String, &str, Map<String, Value>)> = found.collect();
    let rank = |facts: &Map<String, Value>| facts.get("rank").and_then(Value::as_u64);
    found.sort_by_key(|(_, _, known)| rank(known).unwrap_or(u64::MAX));

    let total = found.len();
    found.truncate(LISTED);
    let is_proven = |(other, _, known): &&(&String, &str, Map<String, Value>)| {
        is_same_operator(store, (&name, &facts), (other, known))
    };
    let proven: Vec<_> = found.iter().filter(is_proven).collect();
    let is_same = |candidate: &String, known| {
        proven.iter().any(|(other, _, others)| {
            *other == candidate
                || label_of(other) == label_of(candidate)
                    && share_a_place(store, others, known, MOST_PRIVATE)
        })
    };
    let items = found.iter().map(|(candidate, change, known)| {
        let addresses = field(known, "addresses");
        let address = addresses.first().and_then(|address| address.parse().ok());
        json!({
            "kind": "domain",
            "id": candidate,
            "change": change,
            "rank": rank(known),
            "network": address.and_then(|address| atlas::origin(store, address)),
            "has_mail": !field(known, "mail_servers").is_empty(),
            "is_same_operator": is_same(candidate, known),
        })
    });
    Ok(json!({
        "kind": "domain",
        "id": name,
        "checked": candidates.len(),
        "total": total,
        "items": items.collect::<Vec<_>>(),
    }))
}

fn changed(label: &str, ending: &str) -> BTreeMap<String, &'static str> {
    let mut found = BTreeMap::new();
    let mut add = |label: String, ending: &str, change| {
        let is_valid =
            !label.is_empty() && !label.starts_with('-') && !label.ends_with('-');
        if is_valid {
            found.entry(format!("{label}.{ending}")).or_insert(change);
        }
    };

    let others = COMMON_ENDINGS.into_iter().filter(|other| *other != ending);
    let endings: Vec<&str> = [ending].into_iter().chain(others).collect();
    if label.len() >= SHORTEST_NAME && label.is_ascii() {
        for (typo, change) in typos(label) {
            for ending in endings.iter().take(2) {
                add(typo.clone(), ending, change);
            }
        }
    }
    for word in WORDS {
        for ending in &endings {
            for (first, second) in [(label, word), (word, label)] {
                add(format!("{first}{second}"), ending, "added_word");
                add(format!("{first}-{second}"), ending, "added_word");
            }
        }
    }
    found
}

fn typos(label: &str) -> Vec<(String, &'static str)> {
    let mut found = Vec::new();
    for (from, to) in LOOKALIKES {
        for (at, _) in label.match_indices(from) {
            let changed = [&label[..at], to, &label[at + from.len()..]].concat();
            found.push((changed, "lookalike"));
        }
    }
    for at in 0..label.len() {
        let (start, rest) = label.split_at(at);
        let (letter, end) = rest.split_at(1);
        found.push(([start, end].concat(), "missing_letter"));
        found.push(([start, letter, letter, end].concat(), "double_letter"));
        if let Some(next) = end.get(..1) {
            found.push(([start, next, letter, &end[1..]].concat(), "swapped_letters"));
        }
        if at > 0 {
            found.push(([start, "-", rest].concat(), "hyphen"));
        }
        for key in neighbours(letter) {
            found.push(([start, key, end].concat(), "wrong_key"));
        }
    }
    for at in 0..=label.len() {
        let (start, end) = label.split_at(at);
        for letter in 'a'..='z' {
            found.push((format!("{start}{letter}{end}"), "added_letter"));
        }
    }
    found.retain(|(changed, _)| changed != label);
    found
}

fn neighbours(letter: &str) -> impl Iterator<Item = &'static str> {
    let keys = KEYBOARD.iter().find_map(|row| Some((*row, row.find(letter)?)));
    keys.into_iter().flat_map(|(row, at)| {
        let before = at.checked_sub(1).and_then(|at| row.get(at..=at));
        before.into_iter().chain(row.get(at + 1..at + 2))
    })
}

fn other_endings(store: &Store, label: &str) -> Vec<String> {
    let Some(mut packed) = store.table("same_name").get(label) else {
        return Vec::new();
    };
    read_varint(&mut packed);
    let names = store.table("ranks");
    let names = unpack_ranks(packed).filter_map(|rank| names.get(rank.to_be_bytes()));
    names.map(|name| String::from_utf8_lossy(name).into_owned()).collect()
}

type Domain<'a> = (&'a str, &'a Map<String, Value>);

fn is_same_operator(
    store: &Store,
    (name, facts): Domain,
    (other_name, other): Domain,
) -> bool {
    let is_own_operator = |host: &String| {
        operator(host) == Some(name) && users_of(store, name) <= MOST_OWN_DOMAINS
    };
    let servers = ["name_servers", "mail_servers"].map(|role| field(other, role));
    let own_servers = field(facts, "name_servers");
    let is_private = |host: &String| {
        operator(host).is_some_and(|operator| {
            label_of(operator) == label_of(name)
                || users_of(store, operator) <= MOST_NEIGHBOURS
        })
    };
    let is_shared_server = |host: &String| own_servers.contains(host) && is_private(host);
    // anybody can name such a reader, so lookalikes need better proof
    let is_same_name = label_of(name) == label_of(other_name);
    let own_readers = field(facts, "report_readers");
    let is_own_reader = |reader: &String| {
        reader == name
            || label_of(name) == ending(reader)
            || own_readers.contains(reader)
                && count_of(store, "report_users", reader) <= MOST_PRIVATE
    };
    operator(name) == operator(other_name)
        || is_known_family(name, other_name)
        || is_same_name && field(other, "report_readers").iter().any(is_own_reader)
        || servers.concat().iter().any(is_own_operator)
        || servers[0].iter().any(is_shared_server)
        || share_a_place(store, facts, other, MOST_NEIGHBOURS)
}

fn is_known_family(name: &str, other: &str) -> bool {
    let has = |line: &str, name| line.split(' ').any(|it| it == name);
    SAME_OPERATORS.lines().any(|line| has(line, name) && has(line, other))
}

fn label_of(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

/// An address with few other websites, or networks of one company that hosts nobody else.
fn share_a_place(
    store: &Store,
    facts: &Map<String, Value>,
    other: &Map<String, Value>,
    most_websites: u64,
) -> bool {
    let own = field(facts, "addresses");
    let is_shared = |address: &String| {
        own.contains(address) && websites_at(store, address) <= most_websites
    };
    let company = private_company(store, facts);
    field(other, "addresses").iter().any(is_shared)
        || company.is_some() && company == private_company(store, other)
}

fn users_of(store: &Store, operator: &str) -> u64 {
    count_of(store, "dns_users", operator).max(count_of(store, "mail_users", operator))
}

fn count_of(store: &Store, table: &str, name: &str) -> u64 {
    store.table(table).get(name).and_then(|mut it| read_varint(&mut it)).unwrap_or(0)
}

fn private_company(store: &Store, facts: &Map<String, Value>) -> Option<Value> {
    let address = field(facts, "addresses").first()?.parse().ok()?;
    let network = atlas::origin(store, address)?["id"].as_str()?.to_string();
    let mut facts = atlas::stored(store, "asn", &network)?["facts"].take();
    let is_private = facts["websites"].as_u64().unwrap_or(0) <= MOST_PRIVATE
        && matches!(facts["category"].as_str(), Some("business" | "content"));
    is_private.then(|| facts["company"]["id"].take()).filter(Value::is_string)
}

fn websites_at(store: &Store, address: &str) -> u64 {
    let address =
        address.parse().ok().map(|address| store::number(address).to_be_bytes());
    let hosted = address.and_then(|address| store.table("hosted").get(address));
    hosted.and_then(|mut packed| read_varint(&mut packed)).unwrap_or(0)
}

fn field(facts: &Map<String, Value>, name: &str) -> Vec<String> {
    facts.get(name).map(texts).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use store::{Writer, push_varint};

    #[test]
    fn one_operator_is_seen_by_its_own_servers() {
        let path = std::env::temp_dir().join("iplore-similar-test.db");
        let count = |number| {
            let mut output = Vec::new();
            push_varint(&mut output, number);
            output
        };
        let users =
            [("google.com", 70_000), ("telekom.de", 1_892), ("wikimedia.org", 72)];
        let mut writer = Writer::create(&path).unwrap();
        writer.table("dns_users", users.map(|(name, it)| (name, count(it)))).unwrap();
        let readers = [("agari.com", 5_025), ("google.com", 1_622)];
        let readers = readers.map(|(name, it)| (name, count(it)));
        writer.table("report_users", readers).unwrap();
        writer.finish().unwrap();
        let store = Store::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        for (name, other, own_server, server, is_same) in [
            ("telekom.com", "telekom.de", "dns1.telekom.de", "dns1.telekom.de", true),
            ("telekom.com", "telekon.com", "dns1.telekom.de", "ns1.x.com", false),
            ("a.com", "b.com", "dns1.telekom.de", "dns1.telekom.de", false),
            (
                "wikipedia.org",
                "wikipedia.com",
                "ns0.wikimedia.org",
                "ns0.wikimedia.org",
                true,
            ),
            ("google.com", "gogle.com", "ns1.google.com", "ns1.google.com", true),
            (
                "google.com",
                "g00gle.com",
                "ns1.google.com",
                "ns-cloud-a1.googledomains.com",
                false,
            ),
            ("github.com", "github.io", "a.x.net", "b.x.net", true),
        ] {
            let [own, others] = [own_server, server]
                .map(|server| Map::from_iter([("name_servers".into(), json!([server]))]));
            let found = is_same_operator(&store, (name, &own), (other, &others));
            assert_eq!(found, is_same, "{name} {other}");
        }
        for (name, other, own_reader, reader, is_same) in [
            ("youtube.com", "youtube.de", "google.com", "google.com", true),
            ("dhl.com", "dhl.de", "agari.com", "dhl.com", true),
            ("microsoft.com", "microsoft.de", "microsoft.com", "dmarc.microsoft", true),
            ("apple.com", "apple.top", "agari.com", "agari.com", false),
            ("dhl.com", "dhi.com", "agari.com", "dhl.com", false),
        ] {
            let [own, others] = [own_reader, reader].map(|reader| {
                Map::from_iter([("report_readers".into(), json!([reader]))])
            });
            let found = is_same_operator(&store, (name, &own), (other, &others));
            assert_eq!(found, is_same, "{name} {other}");
        }
    }

    #[test]
    fn families_are_known_by_name_and_no_domain_has_two() {
        assert!(is_known_family("github.com", "github.dev"));
        assert!(is_known_family("amazon.jobs", "amazon.com"));
        assert!(!is_known_family("github.com", "amazon.jobs"));
        assert!(!is_known_family("github.com", "githubhelp.com"));

        let mut names: Vec<&str> = SAME_OPERATORS.split_whitespace().collect();
        let listed = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), listed);
    }

    #[test]
    fn places_are_shared_by_addresses_and_by_networks_of_one_company() {
        let path = std::env::temp_dir().join("iplore-places-test.db");
        let mut writer = Writer::create(&path).unwrap();
        let hosted = [("10.0.0.1", 500), ("10.0.0.2", 5_000)].map(|(address, count)| {
            let mut packed = Vec::new();
            push_varint(&mut packed, count);
            (store::number(address.parse().unwrap()).to_be_bytes(), packed)
        });
        writer.table("hosted", hosted).unwrap();
        writer.finish().unwrap();
        let store = Store::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        let at = |address: &str| Map::from_iter([("addresses".into(), json!([address]))]);
        for (one, two, most, is_shared) in [
            ("10.0.0.1", "10.0.0.1", MOST_PRIVATE, true),
            ("10.0.0.1", "10.0.0.1", MOST_NEIGHBOURS, false),
            ("10.0.0.2", "10.0.0.2", MOST_PRIVATE, false),
            ("10.0.0.1", "10.0.0.3", MOST_PRIVATE, false),
        ] {
            let found = share_a_place(&store, &at(one), &at(two), most);
            assert_eq!(found, is_shared, "{one} {two} {most}");
        }
    }

    #[test]
    fn names_are_changed_like_scammers_and_typists_do() {
        let found = changed("paypal", "com");
        for (name, change) in [
            ("paypa1.com", "lookalike"),
            ("payal.com", "missing_letter"),
            ("payppal.com", "double_letter"),
            ("papyal.com", "swapped_letters"),
            ("oaypal.com", "wrong_key"),
            ("pay-pal.net", "hyphen"),
            ("paypals.com", "added_letter"),
            ("paypal-login.xyz", "added_word"),
            ("securepaypal.com", "added_word"),
        ] {
            assert_eq!(found.get(name), Some(&change), "{name}");
        }
        assert!(!found.contains_key("paypal.com"));
        assert!(!found.keys().any(|name| name.starts_with('-')));
        assert!(!changed("hp", "com").contains_key("np.com"));
    }
}
