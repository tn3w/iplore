// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use store::{Store, operator, read_varint};

use crate::{
    Failure, NOT_A_DOMAIN,
    atlas::{self, unpack_ranks},
    texts,
};

const LISTED: usize = 100;
const SHORTEST_NAME: usize = 4;
const MOST_NEIGHBOURS: u64 = 100;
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

    let items = found.iter().take(LISTED).map(|(candidate, change, known)| {
        let addresses = field(known, "addresses");
        let address = addresses.first().and_then(|address| address.parse().ok());
        json!({
            "kind": "domain",
            "id": candidate,
            "change": change,
            "rank": rank(known),
            "network": address.and_then(|address| atlas::origin(store, address)),
            "has_mail": !field(known, "mail_servers").is_empty(),
            "is_same_operator": is_same_operator(store, &name, &facts, known),
        })
    });
    Ok(json!({
        "kind": "domain",
        "id": name,
        "checked": candidates.len(),
        "total": found.len(),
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

fn is_same_operator(
    store: &Store,
    name: &str,
    facts: &Map<String, Value>,
    other: &Map<String, Value>,
) -> bool {
    let servers = ["name_servers", "mail_servers"].map(|role| field(other, role));
    let own_addresses = field(facts, "addresses");
    let is_shared = |address: &String| {
        own_addresses.contains(address) && websites_at(store, address) <= MOST_NEIGHBOURS
    };
    servers.concat().iter().any(|host| operator(host) == Some(name))
        || field(other, "addresses").iter().any(is_shared)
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
