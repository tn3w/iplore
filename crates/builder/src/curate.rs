// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;
use std::{fs, io};

use reader::{Answer, Reader};
use serde::Deserialize;

use crate::fetch::input_path;
use crate::log;

const ABUSE_LIST: &str = "tn3w_abuse";
const PREVIOUS_DATABASE: &str = "previous_iplore";
const THREATS: [&str; 3] = ["bruteforce", "web_attack", "scanner"];
const SHARED_SERVICES: [&str; 3] = ["private_relay", "anonymous_vpn", "tor_exit_node"];
const INNOCENT_USERS: [&str; 4] = ["search_engine_spider", "content", "cdn", "cellular"];
const WEB_ATTACKS: [&str; 8] = [
    "admin",
    "exploit",
    "injection",
    "method",
    "php",
    "secrets",
    "traversal",
    "wordpress",
];

#[derive(Deserialize)]
struct Entry {
    categories: Vec<String>,
}

pub fn run() -> io::Result<()> {
    let list = fs::read(input_path(ABUSE_LIST))?;
    let entries: BTreeMap<String, Entry> = serde_json::from_slice(&list)?;
    let previous = Reader::open(input_path(PREVIOUS_DATABASE))?;

    let mut feeds: BTreeMap<&str, Vec<&str>> =
        THREATS.map(|threat| (threat, Vec::new())).into();
    for (network, entry) in &entries {
        let address = network.split('/').next().unwrap_or(network);
        let known = previous.lookup(address).unwrap_or_default();
        if !is_shared_or_innocent(&known) {
            feeds.entry(threat(&entry.categories)).or_default().push(network);
        }
    }

    for (threat, networks) in feeds {
        log(&format!("curated {threat}: {} of {}", networks.len(), entries.len()));
        fs::write(input_path(&format!("feeds/tn3w_{threat}")), networks.join("\n"))?;
    }
    Ok(())
}

fn is_shared_or_innocent(known: &Answer) -> bool {
    let abuse = known.abuse.as_ref();
    let service = abuse.and_then(|abuse| abuse.anonymizer.as_deref()).unwrap_or_default();
    let user = abuse.and_then(|abuse| abuse.user_type.as_deref()).unwrap_or_default();
    let operator = known.network.as_ref().and_then(|network| network.operator.as_ref());
    let is_mobile = operator.and_then(|operator| operator.category.as_deref())
        == Some("cellular")
        && user != "hosting";
    let is_provider = abuse.is_some_and(|abuse| abuse.provider.is_some());
    let is_innocent = is_provider && INNOCENT_USERS.contains(&user);
    is_mobile || SHARED_SERVICES.contains(&service) || is_innocent
}

fn threat(categories: &[String]) -> &'static str {
    let has = |wanted: &[&str]| {
        categories.iter().any(|category| wanted.contains(&category.as_str()))
    };
    if has(&["bruteforce"]) {
        "bruteforce"
    } else if has(&WEB_ATTACKS) {
        "web_attack"
    } else {
        "scanner"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json};

    #[test]
    fn strongest_threat_wins() {
        let threat =
            |names: &[&str]| threat(&names.iter().map(|&n| n.into()).collect::<Vec<_>>());
        assert_eq!(threat(&["portscan", "php"]), "web_attack");
        assert_eq!(threat(&["scanner", "bruteforce", "ssh"]), "bruteforce");
        assert_eq!(threat(&["portscan"]), "scanner");
    }

    #[test]
    fn shared_and_innocent_addresses_are_left_out() {
        let left_out = |answer| is_shared_or_innocent(&from_value(answer).unwrap());
        assert!(left_out(json!({"abuse": {"anonymizer": "tor_exit_node"}})));
        assert!(left_out(json!({"abuse": {"user_type": "cdn", "provider": "A"}})));
        assert!(!left_out(json!({"abuse": {"user_type": "content"}})));
        let mobile = json!({"operator": {"category": "cellular"}});
        assert!(left_out(json!({"network": mobile})));
        let hosted = json!({"network": mobile, "abuse": {"user_type": "hosting"}});
        assert!(!left_out(hosted));
        assert!(!left_out(json!({})));
    }
}
