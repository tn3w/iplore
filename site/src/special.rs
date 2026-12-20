use std::net::IpAddr;

use serde::Serialize;

const SPECIAL: [(&str, &str, &str); 27] = [
    ("255.255.255.255/32", "broadcast", "RFC 919"),
    ("0.0.0.0/8", "this_network", "RFC 791"),
    ("10.0.0.0/8", "private", "RFC 1918"),
    ("100.64.0.0/10", "carrier_nat", "RFC 6598"),
    ("127.0.0.0/8", "loopback", "RFC 1122"),
    ("169.254.0.0/16", "link_local", "RFC 3927"),
    ("172.16.0.0/12", "private", "RFC 1918"),
    ("192.0.0.0/24", "protocol", "RFC 6890"),
    ("192.0.2.0/24", "documentation", "RFC 5737"),
    ("192.168.0.0/16", "private", "RFC 1918"),
    ("198.18.0.0/15", "benchmarking", "RFC 2544"),
    ("198.51.100.0/24", "documentation", "RFC 5737"),
    ("203.0.113.0/24", "documentation", "RFC 5737"),
    ("224.0.0.0/4", "multicast", "RFC 5771"),
    ("240.0.0.0/4", "reserved", "RFC 1112"),
    ("::/128", "this_network", "RFC 4291"),
    ("::1/128", "loopback", "RFC 4291"),
    ("64:ff9b:1::/48", "private", "RFC 8215"),
    ("100::/64", "discard", "RFC 6666"),
    ("2001:2::/48", "benchmarking", "RFC 5180"),
    ("2001:db8::/32", "documentation", "RFC 3849"),
    ("3fff::/20", "documentation", "RFC 9637"),
    ("5f00::/16", "protocol", "RFC 9602"),
    ("fc00::/7", "private", "RFC 4193"),
    ("fe80::/10", "link_local", "RFC 4291"),
    ("fec0::/10", "private", "RFC 3879"),
    ("ff00::/8", "multicast", "RFC 4291"),
];

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
pub struct Special {
    pub kind: &'static str,
    network: &'static str,
    reference: &'static str,
}

pub fn find(address: IpAddr) -> Option<Special> {
    let found = SPECIAL.iter().find(|(network, _, _)| contains(network, address));
    found.map(|&(network, kind, reference)| Special { kind, network, reference })
}

fn contains(network: &str, address: IpAddr) -> bool {
    let (start, length) = network.split_once('/').expect("a network");
    let length: u32 = length.parse().expect("a length");
    match (start.parse().expect("an address"), address) {
        (IpAddr::V4(start), IpAddr::V4(address)) => {
            (start.to_bits() ^ address.to_bits()).leading_zeros() >= length
        }
        (IpAddr::V6(start), IpAddr::V6(address)) => {
            (start.to_bits() ^ address.to_bits()).leading_zeros() >= length
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_addresses_are_named() {
        let kind = |address: &str| find(address.parse().unwrap()).map(|it| it.kind);
        for (address, expected) in [
            ("10.1.2.3", "private"),
            ("172.31.255.255", "private"),
            ("100.64.0.1", "carrier_nat"),
            ("255.255.255.255", "broadcast"),
            ("250.0.0.1", "reserved"),
            ("::1", "loopback"),
            ("fd00::1", "private"),
            ("2001:db8::1", "documentation"),
        ] {
            assert_eq!(kind(address), Some(expected), "{address}");
        }
        for address in ["172.32.0.1", "8.8.8.8", "100.128.0.1", "2606:4700::1", "::2"] {
            assert_eq!(kind(address), None, "{address}");
        }
        assert!(SPECIAL.iter().all(|(network, _, _)| network.contains('/')));
    }
}
