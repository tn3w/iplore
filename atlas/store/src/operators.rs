// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{collections::HashMap, sync::LazyLock};

use crate::registrable;

static OPERATORS: LazyLock<Vec<[&str; 3]>> = LazyLock::new(|| {
    let rows = include_str!("../../src/operators.tsv").lines();
    let rows = rows.map(|row| row.split('\t').collect::<Vec<_>>());
    rows.filter_map(|row| row.try_into().ok()).collect()
});
static DOMAINS: LazyLock<HashMap<&str, &str>> =
    LazyLock::new(|| OPERATORS.iter().map(|row| (row[0], row[1])).collect());
static NAMES: LazyLock<HashMap<&str, &str>> =
    LazyLock::new(|| OPERATORS.iter().map(|row| (row[1], row[2])).collect());

pub fn operator(host: &str) -> Option<&str> {
    let domain = registrable(host)?;
    let known = DOMAINS.get(domain).or_else(|| DOMAINS.get(&*pattern(domain)?));
    Some(known.copied().unwrap_or(domain))
}

pub fn operator_name(domain: &str) -> &'static str {
    NAMES.get(domain).copied().unwrap_or_default()
}

fn pattern(domain: &str) -> Option<String> {
    let (label, ending) = domain.split_once('.')?;
    let start = label.trim_end_matches(|letter: char| letter.is_ascii_digit());
    (start != label).then(|| format!("{start}*.{ending}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_of_one_operator_are_grouped() {
        for (host, domain, name) in [
            ("ns-1.awsdns-07.com", "amazonaws.com", "Amazon Web Services"),
            ("ns-2.awsdns-63.co.uk", "amazonaws.com", "Amazon Web Services"),
            ("ns4-37.azure-dns.info", "azure.com", "Microsoft Azure"),
            ("aspmx2.googlemail.com", "google.com", "Google"),
            ("a-b.mail.protection.outlook.com", "outlook.com", "Microsoft 365"),
            ("ns10.nic.in", "nic.in", "National Informatics Centre"),
            ("ns1.example.com", "example.com", ""),
            ("ns1.awsdns-7.example.com", "example.com", ""),
        ] {
            assert_eq!(operator(host), Some(domain), "{host}");
            assert_eq!(operator_name(domain), name, "{host}");
        }
        assert_eq!(operator("localhost"), None);
    }

    #[test]
    fn every_operator_is_listed_with_one_name() {
        for [pattern, domain, name] in &*OPERATORS {
            assert_eq!(operator_name(domain), *name, "{pattern}");
        }
        assert_eq!(
            DOMAINS.len(),
            include_str!("../../src/operators.tsv").lines().count()
        );
    }
}
