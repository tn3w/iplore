// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::net::IpAddr;

pub use store::{MAPPED, address, is_v4, number};

const V6_UNIT: u8 = 64;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Prefix {
    pub start: u128,
    pub length: u8,
}

impl Prefix {
    pub fn parse(text: &str) -> Option<Self> {
        let (address, length) = text.split_once('/')?;
        let address: IpAddr = address.trim().parse().ok()?;
        let length: u8 = length.trim().parse().ok()?;
        let length = if address.is_ipv4() { length.checked_add(96)? } else { length };
        (length <= 128).then(|| Self::around(number(address), length))
    }

    pub fn around(address: u128, length: u8) -> Self {
        let mask = u128::MAX.checked_shl(128 - u32::from(length)).unwrap_or(0);
        Self { start: address & mask, length }
    }

    pub fn is_v4(&self) -> bool {
        self.length >= 96 && is_v4(self.start)
    }

    pub fn addresses(&self) -> u64 {
        if self.is_v4() { 1 << (128 - self.length) } else { 0 }
    }

    pub fn units(&self) -> u64 {
        if self.is_v4() {
            self.addresses()
        } else {
            1 << V6_UNIT.saturating_sub(self.length)
        }
    }

    pub fn whole_unit(self) -> Self {
        let longest = if self.is_v4() { 128 } else { V6_UNIT };
        Self::around(self.start, self.length.min(longest))
    }

    pub fn contains(&self, address: u128) -> bool {
        Self::around(address, self.length).start == self.start
    }

    pub fn split_around(self, routes: &[Self], parts: &mut Vec<Self>) {
        let next = routes.partition_point(|route| route.key() <= self.key());
        if !routes.get(next).is_some_and(|route| self.contains(route.start)) {
            parts.push(self);
            return;
        }
        let length = self.length + 1;
        let middle = self.start | 1 << (128 - length);
        for start in [self.start, middle] {
            Self { start, length }.split_around(&routes[next..], parts);
        }
    }

    fn joined_with(self, right: Self) -> Option<Self> {
        let both = Self::around(self.start, self.length.checked_sub(1)?);
        let are_halves = self.length == right.length
            && self.start == both.start
            && both.contains(right.start);
        are_halves.then_some(both)
    }

    pub fn key(&self) -> [u8; 17] {
        let mut key = [self.length; 17];
        key[..16].copy_from_slice(&self.start.to_be_bytes());
        key
    }

    pub fn covering(self) -> impl Iterator<Item = Self> {
        let shortest = if self.is_v4() { 96 } else { 0 };
        (shortest..=self.length).rev().map(move |length| Self::around(self.start, length))
    }
}

impl std::fmt::Display for Prefix {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        let length = if self.is_v4() { self.length - 96 } else { self.length };
        write!(formatter, "{}/{length}", address(self.start))
    }
}

pub fn merged(prefixes: &[Prefix]) -> Vec<Prefix> {
    let mut prefixes = prefixes.to_vec();
    prefixes.sort_unstable();
    let mut found: Vec<Prefix> = Vec::new();
    for prefix in prefixes {
        if found.last().is_some_and(|last| last.contains(prefix.start)) {
            continue;
        }
        found.push(prefix);
        while let [.., left, right] = found[..]
            && let Some(both) = left.joined_with(right)
        {
            found.truncate(found.len() - 2);
            found.push(both);
        }
    }
    found
}

pub fn is_public(number: u128) -> bool {
    match address(number) {
        IpAddr::V4(address) => {
            let [first, second, ..] = address.octets();
            let is_shared = first == 100 && (64..128).contains(&second);
            !(matches!(first, 0 | 127 | 224..) || is_shared)
                && !address.is_private()
                && !address.is_link_local()
                && !address.is_documentation()
        }
        IpAddr::V6(address) => address.segments()[0] >> 13 == 1,
    }
}

pub fn parse_range(text: &str) -> Option<(u128, u128)> {
    if let Some((first, last)) = text.split_once(" - ") {
        let bounds = [first, last].map(|bound| bound.trim().parse().ok().map(number));
        return Some((bounds[0]?, bounds[1]?));
    }
    let prefix = Prefix::parse(text)?;
    let size = u128::MAX.checked_shr(u32::from(prefix.length)).unwrap_or(0);
    Some((prefix.start, prefix.start | size))
}

pub fn range_text(first: u128, last: u128) -> String {
    let size = last - first;
    let length = 128 - (u128::BITS - size.leading_zeros()) as u8;
    let is_prefix = (size + 1).is_power_of_two() && first & size == 0;
    if is_prefix {
        return Prefix { start: first, length }.to_string();
    }
    format!("{} - {}", address(first), address(last))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_read_and_write_both_families() {
        for text in ["1.1.1.0/24", "0.0.0.0/0", "2001:db8::/32", "::/0", "8.8.8.8/32"] {
            assert_eq!(Prefix::parse(text).unwrap().to_string(), text);
        }
        assert_eq!(Prefix::parse("1.1.1.9/24").unwrap().to_string(), "1.1.1.0/24");
        assert!(Prefix::parse("1.1.1.0/33").is_none());
        assert_eq!(Prefix::parse("1.0.0.0/8").unwrap().addresses(), 1 << 24);
    }

    #[test]
    fn blocks_are_split_where_a_smaller_route_begins() {
        let prefix = |text: &str| Prefix::parse(text).unwrap();
        let split = |block, routes: &[&str]| {
            let routes: Vec<Prefix> = routes.iter().map(|route| prefix(route)).collect();
            let mut parts = Vec::new();
            prefix(block).split_around(&routes, &mut parts);
            parts.iter().map(Prefix::to_string).collect::<Vec<_>>()
        };
        let routes = ["1.0.0.0/8", "1.1.0.0/16", "1.1.1.0/24"];
        assert_eq!(
            split("1.1.0.0/22", &routes),
            ["1.1.0.0/24", "1.1.1.0/24", "1.1.2.0/23"]
        );
        assert_eq!(split("1.1.0.0/23", &["1.1.0.0/23", "1.1.0.0/24"]).len(), 2);
        assert_eq!(split("1.2.0.0/16", &routes), ["1.2.0.0/16"]);
        assert_eq!(split("2a00::/31", &["2a01::/32"]), ["2a00::/31"]);
        assert_eq!(split("2a00::/31", &["2a00::/32"]).len(), 2);
    }

    #[test]
    fn neighbouring_blocks_are_merged() {
        let merge = |blocks: &[&str]| {
            let blocks = blocks.iter().map(|block| Prefix::parse(block).unwrap());
            let found = merged(&blocks.collect::<Vec<_>>());
            found.iter().map(Prefix::to_string).collect::<Vec<_>>()
        };
        let parts = ["1.0.1.0/25", "1.0.0.0/24", "1.0.1.128/25", "1.0.1.7/32"];
        assert_eq!(merge(&parts), ["1.0.0.0/23"]);
        assert_eq!(merge(&["1.0.1.0/24", "1.0.2.0/24"]), ["1.0.1.0/24", "1.0.2.0/24"]);
        assert_eq!(merge(&["2a00::/33", "2a00:0:8000::/33"]), ["2a00::/32"]);
    }

    #[test]
    fn networks_of_64_bits_are_the_unit_of_ipv6() {
        let units = |text| Prefix::parse(text).unwrap().whole_unit().units();
        assert_eq!(units("1.1.1.0/24"), 256);
        assert_eq!(units("2a00::/48"), 1 << 16);
        assert_eq!(units("2a00::1/128"), 1);
    }

    #[test]
    fn reserved_addresses_are_not_public() {
        let is_public = |text: &str| is_public(number(text.parse().unwrap()));
        for text in ["1.1.1.1", "100.128.0.1", "172.32.0.1", "2606:4700::1"] {
            assert!(is_public(text), "{text}");
        }
        for text in ["10.0.0.1", "127.0.0.1", "100.64.0.1", "240.0.0.1", "::1", "fd00::1"]
        {
            assert!(!is_public(text), "{text}");
        }
    }

    #[test]
    fn ranges_become_prefixes_where_possible() {
        let text = |range: &str| parse_range(range).map(|(a, b)| range_text(a, b));
        assert_eq!(text("1.0.0.0 - 1.0.0.255").unwrap(), "1.0.0.0/24");
        assert_eq!(text("1.0.0.1 - 1.0.0.2").unwrap(), "1.0.0.1 - 1.0.0.2");
        assert_eq!(text("1.0.0.7 - 1.0.0.7").unwrap(), "1.0.0.7/32");
        assert_eq!(text("2001:db8::/32").unwrap(), "2001:db8::/32");
    }
}
