// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::net::IpAddr;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

const SPECIAL: [(&str, &str, &str, bool); 51] = [
    ("255.255.255.255/32", "broadcast", "RFC 919", false),
    ("0.0.0.0/8", "this_network", "RFC 791", false),
    ("10.0.0.0/8", "private", "RFC 1918", false),
    ("100.64.0.0/10", "carrier_nat", "RFC 6598", false),
    ("127.0.0.0/8", "loopback", "RFC 1122", false),
    ("169.254.0.0/16", "link_local", "RFC 3927", false),
    ("172.16.0.0/12", "private", "RFC 1918", false),
    ("192.0.0.0/29", "service_continuity", "RFC 7335", false),
    ("192.0.0.8/32", "dummy", "RFC 7600", false),
    ("192.0.0.9/32", "port_control", "RFC 7723", true),
    ("192.0.0.10/32", "turn_relay", "RFC 8155", true),
    ("192.0.0.170/31", "nat64_discovery", "RFC 7050", false),
    ("192.0.0.0/24", "protocol", "RFC 6890", false),
    ("192.0.2.0/24", "documentation", "RFC 5737", false),
    ("192.31.196.0/24", "as112", "RFC 7535", true),
    ("192.52.193.0/24", "multicast_tunnel", "RFC 7450", true),
    ("192.88.99.0/24", "6to4_relay", "RFC 7526", false),
    ("192.168.0.0/16", "private", "RFC 1918", false),
    ("192.175.48.0/24", "as112", "RFC 7534", true),
    ("198.18.0.0/15", "benchmarking", "RFC 2544", false),
    ("198.51.100.0/24", "documentation", "RFC 5737", false),
    ("203.0.113.0/24", "documentation", "RFC 5737", false),
    ("233.252.0.0/24", "documentation", "RFC 6676", false),
    ("224.0.0.0/4", "multicast", "RFC 5771", false),
    ("240.0.0.0/4", "reserved", "RFC 1112", false),
    ("::/128", "this_network", "RFC 4291", false),
    ("::1/128", "loopback", "RFC 4291", false),
    ("64:ff9b::/96", "nat64", "RFC 6052", true),
    ("64:ff9b:1::/48", "private", "RFC 8215", false),
    ("100::/64", "discard", "RFC 6666", false),
    ("100:0:0:1::/64", "dummy", "RFC 9780", false),
    ("2001::/32", "teredo", "RFC 4380", false),
    ("2001:1::1/128", "port_control", "RFC 7723", true),
    ("2001:1::2/128", "turn_relay", "RFC 8155", true),
    ("2001:1::3/128", "service_registration", "RFC 9665", true),
    ("2001:2::/48", "benchmarking", "RFC 5180", false),
    ("2001:3::/32", "multicast_tunnel", "RFC 7450", true),
    ("2001:4:112::/48", "as112", "RFC 7535", true),
    ("2001:10::/28", "orchid", "RFC 4843", false),
    ("2001:20::/28", "orchid", "RFC 7343", true),
    ("2001:30::/28", "drone_id", "RFC 9374", true),
    ("2001::/23", "protocol", "RFC 2928", false),
    ("2001:db8::/32", "documentation", "RFC 3849", false),
    ("2002::/16", "6to4", "RFC 3056", false),
    ("2620:4f:8000::/48", "as112", "RFC 7534", true),
    ("3fff::/20", "documentation", "RFC 9637", false),
    ("5f00::/16", "protocol", "RFC 9602", false),
    ("fc00::/7", "private", "RFC 4193", false),
    ("fe80::/10", "link_local", "RFC 4291", false),
    ("fec0::/10", "private", "RFC 3879", false),
    ("ff00::/8", "multicast", "RFC 4291", false),
];

static NETWORKS: LazyLock<Vec<(u128, u32, Special)>> =
    LazyLock::new(|| SPECIAL.iter().map(network).collect());

/// A network reserved for a purpose, such as `private`, `loopback` or `documentation`.
#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq)]
#[serde(default)]
#[non_exhaustive]
pub struct Special {
    pub kind: String,
    pub network: String,
    pub reference: String,
    /// Whether the internet can reach it.
    pub reachable: bool,
}

impl Special {
    /// All of them with the first address and the prefix length, IPv4 as mapped IPv6.
    /// Where two overlap, the first one counts.
    pub fn networks() -> impl Iterator<Item = (u128, u32, &'static Special)> {
        NETWORKS.iter().map(|(first, length, special)| (*first, *length, special))
    }

    pub fn of(address: IpAddr) -> Option<Special> {
        let address = number(address);
        let mut networks = Self::networks();
        let found = networks
            .find(|(start, length, _)| (start ^ address).leading_zeros() >= *length);
        found.map(|(_, _, special)| special.clone())
    }
}

fn network(
    &(network, kind, reference, reachable): &(&str, &str, &str, bool),
) -> (u128, u32, Special) {
    let (start, length) = network.split_once('/').expect("a network");
    let start: IpAddr = start.parse().expect("an address");
    let length: u32 = length.parse().expect("a length");
    let length = if start.is_ipv4() { length + 96 } else { length };
    let special = Special {
        kind: kind.into(),
        network: network.into(),
        reference: reference.into(),
        reachable,
    };
    (number(start), length, special)
}

fn number(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(v4) => v4.to_ipv6_mapped().into(),
        IpAddr::V6(v6) => v6.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_addresses_are_named() {
        let find = |address: &str| Special::of(address.parse().unwrap());
        for (address, kind) in [
            ("10.1.2.3", "private"),
            ("172.31.255.255", "private"),
            ("100.64.0.1", "carrier_nat"),
            ("192.0.0.9", "port_control"),
            ("192.0.0.99", "protocol"),
            ("233.252.0.1", "documentation"),
            ("239.1.1.1", "multicast"),
            ("255.255.255.255", "broadcast"),
            ("250.0.0.1", "reserved"),
            ("::1", "loopback"),
            ("fd00::1", "private"),
            ("64:ff9b::808:808", "nat64"),
            ("2001:0:1::1", "teredo"),
            ("2001:db8::1", "documentation"),
            ("2002:808:808::1", "6to4"),
        ] {
            assert_eq!(find(address).unwrap().kind, kind, "{address}");
        }
        for address in ["172.32.0.1", "8.8.8.8", "100.128.0.1", "2606:4700::1", "::2"] {
            assert_eq!(find(address), None, "{address}");
        }
        assert!(find("192.175.48.1").unwrap().reachable);
        assert!(!find("192.168.1.1").unwrap().reachable);
    }

    #[test]
    fn every_network_is_found_by_its_first_address() {
        for (network, ..) in SPECIAL {
            let (first, _) = network.split_once('/').unwrap();
            let found = Special::of(first.parse().unwrap()).unwrap().network;
            let is_nested = ["192.0.0.0/24", "2001::/23"].contains(&network);
            assert!(is_nested || found == network, "{network}");
        }
    }
}
