use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, ErrorKind, Read, Write};
use std::net::IpAddr;

use rayon::prelude::*;

use crate::fetch::input_path;
use crate::log;
use crate::network::NetworkRules;

pub const RELATIONS: &str = "relations";
pub const CONES: &str = "cones";
const TABLES: [(&str, &str); 2] =
    [("routeviews_v4", "routes_v4"), ("routeviews_v6", "routes_v6")];
const FEWEST_VIEWS: u32 = 3;
const TABLE_DUMP: u16 = 13;
const UNICAST: [u16; 2] = [2, 4];
const SEQUENCE: u8 = 2;
const AS_PATH: u8 = 2;
const LONG_LENGTH: u8 = 0x10;

#[derive(Default)]
struct Found {
    sales: HashSet<(u32, u32)>,
    cones: HashSet<(u32, u32)>,
}

pub fn run() -> io::Result<()> {
    let largest = NetworkRules::load().largest_carriers;
    let found: io::Result<Vec<Found>> =
        TABLES.par_iter().map(|tables| read(tables, &largest)).collect();
    let mut all = Found::default();
    for found in found? {
        all.sales.extend(found.sales);
        all.cones.extend(found.cones);
    }
    let mut sizes: BTreeMap<u32, u64> = BTreeMap::new();
    for (carrier, _) in all.cones {
        *sizes.entry(carrier).or_insert(1) += 1;
    }
    let sales: BTreeSet<(u32, u32)> = all.sales.into_iter().collect();
    log(&format!("relations: {} sales, {} cones", sales.len(), sizes.len()));
    let sales = sales.iter().map(|(seller, buyer)| format!("{seller}|{buyer}|-1\n"));
    let cones = sizes.iter().map(|(carrier, size)| format!("{carrier}|{size}\n"));
    fs::write(input_path(RELATIONS), sales.collect::<String>())?;
    fs::write(input_path(CONES), cones.collect::<String>())
}

fn read((table, routes): &(&str, &str), largest: &HashSet<u32>) -> io::Result<Found> {
    let mut file = BufReader::with_capacity(1 << 20, File::open(input_path(table))?);
    let mut found = Found::default();
    let mut routed = BufWriter::new(File::create(input_path(routes))?);
    let mut header = [0; 12];
    let mut body = Vec::new();
    loop {
        match file.read_exact(&mut header) {
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => {
                routed.flush()?;
                return Ok(found);
            }
            read => read?,
        }
        let [_, _, _, _, kind @ .., a, b, c, d] = header;
        body.resize(u32::from_be_bytes([a, b, c, d]) as usize, 0);
        file.read_exact(&mut body)?;

        let [kind, subtype] = [[kind[0], kind[1]], [kind[2], kind[3]]];
        let subtype = u16::from_be_bytes(subtype);
        if u16::from_be_bytes(kind) != TABLE_DUMP || !UNICAST.contains(&subtype) {
            continue;
        }
        let mut origins: HashMap<u32, u32> = HashMap::new();
        let prefix = paths(&body, |path| {
            found.add(customers(path, largest));
            if let Some(&origin) = path.last() {
                *origins.entry(origin).or_default() += 1;
            }
        });
        let origin = origins.into_iter().max_by_key(|&(asn, views)| (views, asn));
        if let (Some((network, length)), Some((asn, FEWEST_VIEWS..))) = (prefix, origin) {
            let address = to_address(network, subtype == UNICAST[0]);
            writeln!(routed, "{address}\t{length}\t{asn}")?;
        }
    }
}

impl Found {
    fn add(&mut self, chain: &[u32]) {
        self.sales.extend(chain.windows(2).map(|pair| (pair[0], pair[1])));
        for (index, &carrier) in chain.iter().enumerate() {
            self.cones.extend(chain[index + 1..].iter().map(|&below| (carrier, below)));
        }
    }
}

fn customers<'a>(path: &'a [u32], largest: &HashSet<u32>) -> &'a [u32] {
    let is_large = |asn: &u32| largest.contains(asn);
    let Some(first) = path.windows(2).position(|pair| pair.iter().all(is_large)) else {
        return &[];
    };
    let chain = &path[first + 1..];
    let start = chain.iter().take_while(|asn| is_large(asn)).count() - 1;
    let is_leak = chain[start + 1..].iter().any(is_large);
    if is_leak { &[] } else { &chain[start..] }
}

fn to_address(network: &[u8], is_v4: bool) -> IpAddr {
    let mut bytes = [0; 16];
    bytes[..network.len()].copy_from_slice(network);
    let [a, b, c, d, ..] = bytes;
    if is_v4 { [a, b, c, d].into() } else { bytes.into() }
}

fn paths(mut route: &[u8], mut each: impl FnMut(&[u32])) -> Option<(&[u8], usize)> {
    take(&mut route, 4)?;
    let prefix = number(&mut route, 1).filter(|&length| length <= 128)?;
    let network = take(&mut route, prefix.div_ceil(8))?;
    let entries = number(&mut route, 2)?;
    for _ in 0..entries {
        take(&mut route, 6)?;
        let length = number(&mut route, 2)?;
        let mut attributes = take(&mut route, length)?;
        while !attributes.is_empty() {
            let [flags, kind] = *take(&mut attributes, 2)? else { return None };
            let width = if flags & LONG_LENGTH == 0 { 1 } else { 2 };
            let length = number(&mut attributes, width)?;
            let value = take(&mut attributes, length)?;
            if kind == AS_PATH
                && let Some(path) = path(value)
            {
                each(&path);
            }
        }
    }
    Some((network, prefix))
}

fn path(mut segments: &[u8]) -> Option<Vec<u32>> {
    let mut path = Vec::new();
    while !segments.is_empty() {
        let [kind, count] = *take(&mut segments, 2)? else { return None };
        let numbers = take(&mut segments, usize::from(count) * 4)?;
        if kind != SEQUENCE {
            break;
        }
        path.extend(numbers.as_chunks().0.iter().map(|asn| u32::from_be_bytes(*asn)));
    }
    path.dedup();
    Some(path)
}

fn take<'a>(bytes: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    bytes.split_off(..count)
}

fn number(bytes: &mut &[u8], width: usize) -> Option<usize> {
    let bytes = take(bytes, width)?;
    Some(bytes.iter().fold(0, |number, &byte| number << 8 | usize::from(byte)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_follows_two_large_carriers_is_a_customer() {
        let largest = HashSet::from([1, 2, 3]);
        assert_eq!(customers(&[9, 1, 2, 7, 8], &largest), [2, 7, 8]);
        assert_eq!(customers(&[1, 2, 3, 7], &largest), [3, 7]);
        assert!(customers(&[9, 1, 7, 8], &largest).is_empty());
        assert!(customers(&[1, 2, 7, 3, 8], &largest).is_empty());
    }

    #[test]
    fn a_cone_holds_every_network_seen_below() {
        let mut found = Found::default();
        found.add(&[1, 2, 3]);
        assert_eq!(found.sales, HashSet::from([(1, 2), (2, 3)]));
        assert_eq!(found.cones, HashSet::from([(1, 2), (1, 3), (2, 3)]));
    }

    #[test]
    fn paths_are_read_from_a_table_entry() {
        let numbers = [9u32, 1, 1, 2, 7].map(u32::to_be_bytes).concat();
        let value = [&[SEQUENCE, 5], &numbers[..]].concat();
        let attributes = [&[0x40, AS_PATH, value.len() as u8], &value[..]].concat();
        let entry = [&[0; 6], &[0, attributes.len() as u8][..], &attributes].concat();
        let route = [&[0, 0, 0, 1, 24, 10, 0, 0, 0, 1], &entry[..]].concat();
        let mut found = Vec::new();
        let prefix = paths(&route, |path| found.push(path.to_vec()));
        assert_eq!(prefix, Some((&[10, 0, 0][..], 24)));
        assert_eq!(found, [[9, 1, 2, 7]]);
        assert_eq!(to_address(&[10, 0, 0], true).to_string(), "10.0.0.0");
        assert_eq!(to_address(&[32, 1], false).to_string(), "2001::");
    }
}
