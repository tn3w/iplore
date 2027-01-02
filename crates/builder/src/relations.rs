// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, ErrorKind, Read, Write};
use std::net::IpAddr;

use rayon::prelude::*;

use crate::fetch::input_path;
use crate::log;
use crate::network::{NetworkRules, known_asns};

pub const RELATIONS: &str = "relations";
pub const CONES: &str = "cones";
const ROUTES: [(&str, &str); 2] =
    [("routeviews_v4", "routes_v4"), ("routeviews_v6", "routes_v6")];
// one collector sees few peers, those at exchanges add the peers of their members
const EXCHANGES: [&str; 9] = [
    "routeviews_amsix",
    "routeviews_amsterdam",
    "routeviews_linx",
    "routeviews_sg",
    "routeviews_gru",
    "routeviews_napafrica",
    "routeviews_sydney",
    "routeviews_equinix",
    "routeviews_santiago",
];
const FEWEST_VIEWS: u32 = 3;
const CARRIER_SALES: usize = 20;
const TABLE_DUMP: u16 = 13;
const UNICAST: [u16; 2] = [2, 4];
const SEQUENCE: u8 = 2;
const AS_PATH: u8 = 2;
const LONG_LENGTH: u8 = 0x10;

type Links = HashSet<(u32, u32)>;
type Paths = Vec<Vec<u32>>;

struct Routed {
    networks: HashSet<u32>,
    sales: Links,
    peers: Links,
    cones: Links,
}

pub fn run() -> io::Result<()> {
    let largest = NetworkRules::load().largest_carriers;
    let read = |(table, routes): &(&str, &str)| relations(table, routes, &largest);
    let found: io::Result<Vec<Routed>> = ROUTES.par_iter().map(read).collect();
    let mut found = found?;
    let [first, ..] = &mut found[..] else { unreachable!("two tables") };
    let sales = &first.sales;
    let exchanges = EXCHANGES.par_iter().filter(|table| input_path(table).exists());
    let exchanged: io::Result<Vec<Links>> =
        exchanges.map(|table| peers(table, |a, b| sales.contains(&(a, b)))).collect();
    first.peers.extend(exchanged?.into_iter().flatten());
    let routed = found.iter().flat_map(|routed| &routed.networks).copied().collect();
    let registered = known_asns(&routed);
    for Routed { networks, sales, peers, cones } in &mut found {
        networks.retain(|asn| registered.contains(asn));
        for links in [sales, peers, cones] {
            links.retain(|(a, b)| registered.contains(a) && registered.contains(b));
        }
    }

    let mut known = HashSet::new();
    let mut sales = BTreeSet::new();
    let mut peers = BTreeSet::new();
    let mut cones: BTreeMap<u32, u64> = BTreeMap::new();
    for routed in found {
        let is_new = |asn: &u32| !known.contains(asn);
        peers.extend(routed.peers);
        sales.extend(routed.sales.into_iter().filter(|(_, buyer)| is_new(buyer)));
        for &asn in &routed.networks {
            cones.entry(asn).or_insert(1);
        }
        for (carrier, below) in routed.cones {
            if is_new(&carrier) || is_new(&below) {
                *cones.entry(carrier).or_insert(1) += 1;
            }
        }
        known.extend(routed.networks);
    }
    peers.retain(|&(a, b)| !sales.contains(&(a, b)) && !sales.contains(&(b, a)));
    let counts = [sales.len(), peers.len(), cones.len()];
    log(&format!("relations: {counts:?} sales, peers and cones"));
    let sales = sales.iter().map(|(seller, buyer)| format!("{seller}|{buyer}|-1\n"));
    let peers = peers.iter().map(|(a, b)| format!("{a}|{b}|0\n"));
    let cones = cones.iter().map(|(carrier, size)| format!("{carrier}|{size}\n"));
    fs::write(input_path(RELATIONS), sales.chain(peers).collect::<String>())?;
    fs::write(input_path(CONES), cones.collect::<String>())
}

fn relations(table: &str, routes: &str, largest: &HashSet<u32>) -> io::Result<Routed> {
    let is_peak = |a: u32, b: u32| largest.contains(&a) && largest.contains(&b);
    let certain = sales(table, largest, is_peak)?;
    let is_down = |a, b| is_peak(a, b) || certain.contains(&(a, b));
    let sales = sales(table, largest, is_down)?;
    let sold_length = |chain: &[u32]| {
        let is_sale = |pair: &[u32]| sales.contains(&(pair[0], pair[1]));
        chain.windows(2).take_while(|pair| is_sale(pair)).count() + 1
    };
    Ok(Routed {
        networks: write_routes(table, routes)?,
        peers: peers(table, |a, b| sales.contains(&(a, b)))?,
        cones: cones(table, largest, is_down, sold_length)?,
        sales,
    })
}

fn sales(
    table: &str,
    largest: &HashSet<u32>,
    is_down: impl Fn(u32, u32) -> bool,
) -> io::Result<Links> {
    let mut viewers: HashMap<(u32, u32), HashSet<u32>> = HashMap::new();
    each_route(table, |_, _, paths| {
        for path in paths {
            for pair in customers(path, largest, &is_down).windows(2) {
                viewers.entry((pair[0], pair[1])).or_default().insert(path[0]);
            }
        }
        Ok(())
    })?;
    let views = viewers.into_iter().map(|(link, viewers)| (link, viewers.len()));
    Ok(sold(&views.collect()))
}

fn sold(views: &HashMap<(u32, u32), usize>) -> Links {
    let mut sales = views.clone();
    sales.retain(|&(seller, buyer), count| {
        *count > views.get(&(buyer, seller)).copied().unwrap_or(0)
    });
    let mut customers: HashMap<u32, usize> = HashMap::new();
    for (seller, _) in sales.keys() {
        *customers.entry(*seller).or_default() += 1;
    }
    // a leaked route turns a carrier into a customer, but only few see it
    sales.retain(|(_, buyer), count| {
        let is_carrier = customers.get(buyer).is_some_and(|&sold| sold >= CARRIER_SALES);
        !is_carrier || *count > 1
    });
    sales.into_keys().collect()
}

fn cones(
    table: &str,
    largest: &HashSet<u32>,
    is_down: impl Fn(u32, u32) -> bool,
    sold_length: impl Fn(&[u32]) -> usize,
) -> io::Result<Links> {
    let mut found = Links::new();
    each_route(table, |_, _, paths| {
        for path in paths {
            let chain = customers(path, largest, &is_down);
            everyone_below(&chain[..sold_length(chain).min(chain.len())], &mut found);
        }
        Ok(())
    })?;
    Ok(found)
}

fn peers(table: &str, is_sale: impl Fn(u32, u32) -> bool) -> io::Result<Links> {
    let mut found = Links::new();
    each_route(table, |_, _, paths| {
        for path in paths {
            found.extend(peers_at_the_top(path, &is_sale));
        }
        Ok(())
    })?;
    Ok(found)
}

fn peers_at_the_top(
    path: &[u32],
    is_sale: impl Fn(u32, u32) -> bool,
) -> Option<(u32, u32)> {
    let climbs = path.windows(2).take_while(|pair| is_sale(pair[1], pair[0])).count();
    let [left, right, down @ ..] = &path[climbs..] else {
        return None;
    };
    let below = [&[*right], down].concat();
    let is_top = below.windows(2).all(|pair| is_sale(pair[0], pair[1]));
    (is_top && !is_sale(*left, *right)).then(|| (*left.min(right), *left.max(right)))
}

fn write_routes(table: &str, routes: &str) -> io::Result<HashSet<u32>> {
    let mut routed = BufWriter::new(File::create(input_path(routes))?);
    let mut all = HashSet::new();
    each_route(table, |address, length, paths| {
        let mut origins: HashMap<u32, u32> = HashMap::new();
        for &origin in paths.iter().filter_map(|path| path.last()) {
            *origins.entry(origin).or_default() += 1;
        }
        let mut origins: Vec<(u32, u32)> =
            origins.into_iter().filter(|(_, views)| *views >= FEWEST_VIEWS).collect();
        origins.sort_by_key(|&(asn, views)| Reverse((views, asn)));
        let Some((asn, _)) = origins.first() else {
            return Ok(());
        };
        all.insert(*asn);
        let origins = origins.iter().map(|(asn, views)| format!("\t{asn}\t{views}"));
        writeln!(routed, "{address}\t{length}{}", origins.collect::<String>())
    })?;
    routed.flush()?;
    Ok(all)
}

fn each_route(
    table: &str,
    mut each: impl FnMut(IpAddr, usize, &Paths) -> io::Result<()>,
) -> io::Result<()> {
    let mut file = BufReader::with_capacity(1 << 20, File::open(input_path(table))?);
    let mut header = [0; 12];
    let mut body = Vec::new();
    loop {
        match file.read_exact(&mut header) {
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(()),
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
        if let Some((network, length, paths)) = route(&body) {
            each(to_address(network, subtype == UNICAST[0]), length, &paths)?;
        }
    }
}

fn everyone_below(chain: &[u32], links: &mut Links) {
    for (index, &carrier) in chain.iter().enumerate() {
        links.extend(chain[index + 1..].iter().map(|&below| (carrier, below)));
    }
}

fn customers<'a>(
    path: &'a [u32],
    largest: &HashSet<u32>,
    is_down: impl Fn(u32, u32) -> bool,
) -> &'a [u32] {
    let is_large = |asn: &u32| largest.contains(asn);
    let Some(first) = path.windows(2).position(|pair| is_down(pair[0], pair[1])) else {
        return &[];
    };
    let large = path[first..].iter().take_while(|asn| is_large(asn)).count();
    let chain = &path[first + large.saturating_sub(1)..];
    let is_leak = chain[1..].iter().any(is_large);
    if is_leak { &[] } else { chain }
}

fn to_address(network: &[u8], is_v4: bool) -> IpAddr {
    let mut bytes = [0; 16];
    bytes[..network.len()].copy_from_slice(network);
    let [a, b, c, d, ..] = bytes;
    if is_v4 { [a, b, c, d].into() } else { bytes.into() }
}

fn route(mut route: &[u8]) -> Option<(&[u8], usize, Paths)> {
    take(&mut route, 4)?;
    let prefix = number(&mut route, 1).filter(|&length| length <= 128)?;
    let network = take(&mut route, prefix.div_ceil(8))?;
    let entries = number(&mut route, 2)?;
    let mut paths = Vec::with_capacity(entries);
    for _ in 0..entries {
        take(&mut route, 6)?;
        let length = number(&mut route, 2)?;
        let mut attributes = take(&mut route, length)?;
        while !attributes.is_empty() {
            let [flags, kind] = *take(&mut attributes, 2)? else { return None };
            let width = if flags & LONG_LENGTH == 0 { 1 } else { 2 };
            let length = number(&mut attributes, width)?;
            let value = take(&mut attributes, length)?;
            if kind == AS_PATH {
                paths.extend(path(value));
            }
        }
    }
    Some((network, prefix, paths))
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
    fn whoever_follows_a_peak_is_a_customer() {
        let largest = HashSet::from([1, 2, 3]);
        let is_peak = |a: u32, b: u32| largest.contains(&a) && largest.contains(&b);
        let below = |path: &[u32]| customers(path, &largest, is_peak).to_vec();
        assert_eq!(below(&[9, 1, 2, 7, 8]), [2, 7, 8]);
        assert_eq!(below(&[1, 2, 3, 7]), [3, 7]);
        assert!(below(&[9, 1, 7, 8]).is_empty());
        assert!(below(&[1, 2, 7, 3, 8]).is_empty());
        assert_eq!(customers(&[9, 5, 6, 7], &largest, |a, _| a == 5), [5, 6, 7]);
    }

    #[test]
    fn peers_meet_at_the_top_of_a_path() {
        let sold = HashSet::from([(2, 1), (3, 4), (4, 5)]);
        let top = |path: &[u32]| peers_at_the_top(path, |a, b| sold.contains(&(a, b)));
        assert_eq!(top(&[1, 2, 3, 4, 5]), Some((2, 3)));
        assert_eq!(top(&[3, 2]), Some((2, 3)));
        assert_eq!(top(&[1, 2, 3, 6]), None);
        assert_eq!(top(&[3, 4, 5]), None);
    }

    #[test]
    fn a_cone_holds_every_network_seen_below() {
        let mut below = Links::new();
        everyone_below(&[1, 2, 3], &mut below);
        assert_eq!(below, HashSet::from([(1, 2), (1, 3), (2, 3)]));
    }

    #[test]
    fn a_leak_that_few_see_is_no_sale() {
        let customers = (100..120).map(|buyer| ((2, buyer), 1));
        let leaks = [((1, 2), 1), ((3, 2), 2), ((4, 5), 9), ((5, 4), 2), ((6, 7), 1)];
        let sold = sold(&customers.chain(leaks).collect());
        let is_sale = |seller, buyer| sold.contains(&(seller, buyer));
        assert!(!is_sale(1, 2) && is_sale(3, 2));
        assert!(is_sale(4, 5) && !is_sale(5, 4));
        assert!(is_sale(6, 7) && is_sale(2, 100));
    }

    #[test]
    fn paths_are_read_from_a_table_entry() {
        let numbers = [9u32, 1, 1, 2, 7].map(u32::to_be_bytes).concat();
        let value = [&[SEQUENCE, 5], &numbers[..]].concat();
        let attributes = [&[0x40, AS_PATH, value.len() as u8], &value[..]].concat();
        let entry = [&[0; 6], &[0, attributes.len() as u8][..], &attributes].concat();
        let bytes = [&[0, 0, 0, 1, 24, 10, 0, 0, 0, 1], &entry[..]].concat();
        let paths = vec![vec![9, 1, 2, 7]];
        assert_eq!(route(&bytes), Some((&[10, 0, 0][..], 24, paths)));
        assert_eq!(to_address(&[10, 0, 0], true).to_string(), "10.0.0.0");
        assert_eq!(to_address(&[32, 1], false).to_string(), "2001::");
    }
}
