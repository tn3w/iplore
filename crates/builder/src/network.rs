// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::ops::RangeInclusive;

use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

use crate::companies::{self, Company, Match, Subject, without_note};
use crate::feeds::Claims;
use crate::fetch::{geofeed_file, input_path};
use crate::geo::walk_mmdb;
use crate::relations::{CONES, RELATIONS};
use crate::reverse::{self, ReverseRules};
use crate::spans::{
    Address, Families, Span, aligned_blocks, minus, parse_range, pick, prefix_length,
    prefix_range, push_merged, slot, sweep,
};
use crate::text::{Text, decode_line};
use crate::whois::{WhoisObject, blocks, range_objects};
use crate::{load_json, log};

const HOSTING: &str = "hosting";
const CDN: &str = "cdn";
const CONTENT: &str = "content";
const DASH: &str = " - ";
const LEGAL_FORM: usize = 4;
const SHORTEST_BRAND: usize = 4;
const AS112: u32 = 112;

#[derive(Deserialize)]
struct Limits {
    minimum_prefix: HashMap<String, u32>,
    maximum_prefix: HashMap<String, u32>,
}

#[derive(Deserialize)]
pub struct Eyeball {
    users: u64,
    tier: u64,
    dominant_users: u64,
    company_users: u64,
    category: String,
    mobile_category: String,
    mobile_codes: HashMap<String, Vec<u32>>,
    mobile_names: Vec<String>,
    mobile_common_words: Vec<String>,
}

#[derive(Deserialize)]
struct Carrier {
    bgptools: String,
    cone: u64,
}

#[derive(Deserialize)]
pub struct Categories {
    bgptools: HashMap<String, String>,
    strength: Vec<String>,
    kind_strength: Vec<String>,
    covered_share: f64,
    weakest_tag: String,
    trusted: Vec<String>,
    known: HashMap<String, Vec<u32>>,
    handles: HashMap<String, Vec<String>>,
    carrier: Carrier,
    domains: HashMap<String, String>,
    keywords: Vec<(String, Vec<String>)>,
    institution: String,
    institution_users: u64,
    eyeball: Eyeball,
    company: CompanyNames,
}

#[derive(Deserialize)]
struct CompanyNames {
    category: String,
    forms: Vec<String>,
    provider_parts: Vec<String>,
}

#[derive(Deserialize)]
pub struct Reserved {
    pub registries: Vec<String>,
    pub reachable_column: usize,
    pub unreachable: Vec<String>,
    pub extra: Vec<String>,
}

#[derive(Deserialize)]
struct Websites {
    shared: Vec<String>,
    services: Vec<String>,
    wrong: HashMap<String, Vec<u32>>,
}

impl Websites {
    fn is_own(&self, website: &str, asn: u32, names: &[String], text: &Text) -> bool {
        let brand = website.split('.').next().unwrap_or_default();
        let names = text.fold(&names.concat()).replace(' ', "");
        let is_named = brand.len() >= SHORTEST_BRAND && names.contains(brand);
        let is_listed = |list: &[String]| list.iter().any(|listed| listed == website);
        let is_wrong = self.wrong.get(website).is_some_and(|asns| asns.contains(&asn));
        !is_wrong && !is_listed(&self.shared) && (is_named || !is_listed(&self.services))
    }
}

#[derive(Deserialize)]
struct Mailboxes {
    stated_by: String,
    registries: Vec<String>,
}

#[derive(Deserialize)]
pub struct NetworkRules {
    routes: Limits,
    holder_company_share: f64,
    regions: Vec<String>,
    countries: HashMap<u32, String>,
    websites: Websites,
    mailboxes: Mailboxes,
    // contacts of a national registry, which does not run the network
    registry_mailboxes: Vec<String>,
    lacnic: String,
    reverse: ReverseRules,
    rir_names: HashMap<String, String>,
    pub reserved: Reserved,
    minimum_year: i64,
    pub categories: Categories,
    unassigned: Vec<String>,
    pub largest_carriers: HashSet<u32>,
}

impl NetworkRules {
    pub fn load() -> NetworkRules {
        load_json("network.json")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Registration {
    pub rir: u8,
    pub country: [u8; 2],
    pub year: Option<u16>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NetworkSpan {
    pub network: u32,
    pub prefix: Option<u8>,
    pub rpki: Option<u8>,
}

#[derive(Default, Clone, PartialEq, Eq, Hash, Debug)]
pub struct Operator {
    pub company: Option<String>,
    pub category: Option<String>,
    pub website: Option<String>,
    pub address: Option<String>,
    pub country: Option<String>,
    pub abuse_email: Option<String>,
    pub since: Option<u64>,
    pub tier: Option<u64>,
    pub cone: Option<u64>,
}

#[derive(Default, Clone, Debug)]
pub struct NetworkRow {
    pub asn: Option<u32>,
    pub handle: Option<String>,
    pub operator: Operator,
    pub names: Vec<String>,
    pub users: Option<u64>,
    pub mobile_code: Option<String>,
}

pub struct Networks {
    pub rows: Vec<NetworkRow>,
    pub spans: Families<NetworkSpan>,
    pub announced: Families<Route>,
    pub registry: Families<Registration>,
    pub asn_rows: HashMap<u32, u32>,
    pub companies: HashMap<u32, Company>,
    pub whois_geofeeds: Vec<WhoisGeofeed>,
    pub reverse_users: Families<String>,
    pub list_categories: HashMap<u32, String>,
    pub rules: NetworkRules,
}

pub struct WhoisGeofeed {
    pub url: String,
    pub family: usize,
    pub first: Address,
    pub last: Address,
}

impl Networks {
    // nobody reaches them, so databases can only know the office of the holder
    pub fn unannounced(&self) -> [Vec<(Address, Address)>; 2] {
        [0, 1].map(|family| {
            let is_announced = |span: &&Span<NetworkSpan>| {
                self.rows[span.value.network as usize].asn.is_some()
            };
            let announced = self.spans[family].iter().filter(is_announced);
            let announced: Vec<Span<()>> = announced.map(|span| span.with(())).collect();
            minus(&self.registry[family], &announced).iter().map(Span::range).collect()
        })
    }
}

fn rir_list() -> Vec<String> {
    let schema: Value = load_json("schema.json");
    serde_json::from_value(schema["vocabularies"]["rir"].clone()).expect("rir vocabulary")
}

fn lines(name: &str) -> Vec<String> {
    let bytes = fs::read(input_path(name)).unwrap_or_default();
    bytes.split(|&byte| byte == b'\n').map(decode_line).collect()
}

fn own_table(name: &str) -> Vec<String> {
    let lines = lines(name);
    assert!(lines.len() > 1, "inputs/{name} is missing, run `builder relations`");
    lines
}

fn year_of(date: &str, minimum: i64) -> Option<u16> {
    let year: i64 = date.get(..4)?.parse().ok()?;
    (year >= minimum).then_some(year as u16)
}

#[derive(Default)]
struct Registry {
    spans: Families<Registration>,
    asns: HashMap<u32, Registration>,
    holder_blocks: Vec<(usize, Span<String>)>,
    holder_asns: HashMap<String, Vec<u32>>,
}

fn registry(rirs: &[String], rules: &NetworkRules, minimum_year: i64) -> Registry {
    let mut registry = Registry::default();
    for line in lines("nro_delegated") {
        let columns: Vec<&str> = line.split('|').collect();
        if columns.len() < 7
            || columns[1] == "*"
            || !matches!(columns[6], "allocated" | "assigned")
        {
            continue;
        }
        let rir_name = rules
            .rir_names
            .get(&columns[0].to_lowercase())
            .map_or(columns[0], String::as_str);
        let Some(rir) = rirs.iter().position(|known| known == rir_name) else {
            continue;
        };
        let holder = columns.get(7).filter(|id| !id.is_empty()).map(|id| id.to_string());
        // Windscribe told its registry that Toronto is in Antarctica
        let own = columns[3].parse().ok().filter(|_| columns[2] == "asn");
        let asns = holder.as_ref().and_then(|holder| registry.holder_asns.get(holder));
        let mut asns = own.into_iter().chain(asns.into_iter().flatten().copied());
        let fixed = asns.find_map(|asn: u32| rules.countries.get(&asn));
        let code = fixed.map_or(columns[1], String::as_str).as_bytes();
        let country = match *code {
            [first, second] if code.is_ascii() && first > 0 => [first, second],
            _ => *b"ZZ",
        };
        let registration = Registration {
            rir: rir as u8,
            country,
            year: year_of(columns[5], minimum_year),
        };
        let Ok(value) = columns[4].parse::<u128>() else {
            continue;
        };
        match columns[2] {
            "asn" => {
                let Ok(start) = columns[3].parse::<u32>() else {
                    continue;
                };
                for asn in start..start.saturating_add(value as u32) {
                    registry.asns.insert(asn, registration);
                    if let Some(holder) = &holder {
                        registry.holder_asns.entry(holder.clone()).or_default().push(asn);
                    }
                }
            }
            "ipv4" | "ipv6" => {
                let Some((family, first, _)) = parse_range(columns[3]) else {
                    continue;
                };
                let last = if family == 4 {
                    first + value - 1
                } else {
                    prefix_range(family, first, value as u32).1
                };
                registry.spans[slot(family)].push(Span {
                    first,
                    last,
                    value: registration,
                });
                if let Some(holder) = holder {
                    registry
                        .holder_blocks
                        .push((family, Span { first, last, value: holder }));
                }
            }
            _ => {}
        }
    }
    for family in registry.spans.iter_mut() {
        family.sort_by_key(|span| span.first);
        let merged = std::mem::take(family);
        for span in merged {
            push_merged(family, span.first, span.last, span.value);
        }
    }
    registry
}

fn representative_asn(
    asns: &[u32],
    rows: &[NetworkRow],
    asn_rows: &HashMap<u32, u32>,
    route_counts: &HashMap<u32, usize>,
    company_share: f64,
) -> Option<u32> {
    let company_of = |asn: &u32| {
        let row = &rows[*asn_rows.get(asn)? as usize];
        row.operator.company.as_deref()
    };
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for company in asns.iter().filter_map(company_of) {
        *counts.entry(company).or_default() += 1;
    }
    let named: usize = counts.values().sum();
    let (company, count) =
        counts.into_iter().max_by_key(|&(company, count)| (count, Reverse(company)))?;
    if (count as f64) < company_share * named as f64 {
        return None;
    }
    asns.iter()
        .filter(|asn| company_of(asn) == Some(company))
        .max_by_key(|asn| (route_counts.get(asn).copied().unwrap_or(0), Reverse(**asn)))
        .copied()
}

fn holder_spans(
    registry: &Registry,
    rows: &mut Vec<NetworkRow>,
    asn_rows: &HashMap<u32, u32>,
    routes: &Families<Route>,
    company_share: f64,
) -> Families<u32> {
    let mut route_counts: HashMap<u32, usize> = HashMap::new();
    for span in routes.iter().flatten() {
        *route_counts.entry(span.value.asn).or_default() += 1;
    }
    let mut holder_rows: HashMap<&str, Option<u32>> = HashMap::new();
    let mut spans = Families::default();
    for (family, block) in &registry.holder_blocks {
        let row = *holder_rows.entry(&block.value).or_insert_with(|| {
            let asns = registry.holder_asns.get(&block.value)?;
            let asn =
                representative_asn(asns, rows, asn_rows, &route_counts, company_share)?;
            let operator = rows[asn_rows[&asn] as usize].operator.clone();
            rows.push(NetworkRow { operator, ..NetworkRow::default() });
            Some(rows.len() as u32 - 1)
        });
        spans[slot(*family)].extend(row.map(|row| block.with(row)));
    }
    spans
}

type Vrps = HashMap<(usize, Address, u32), Vec<(u32, u32)>>;

fn load_vrps() -> Vrps {
    let mut vrps: Vrps = HashMap::new();
    for line in lines("vrps").iter().skip(1) {
        let columns: Vec<&str> = line.split(',').collect();
        if columns.len() < 3 {
            continue;
        }
        let asn = columns[0].trim_start_matches("AS").parse::<u32>();
        let Some((prefix, length)) = columns[1].split_once('/') else {
            continue;
        };
        let (Ok(asn), Ok(length), Ok(max_length)) =
            (asn, length.parse::<u32>(), columns[2].parse::<u32>())
        else {
            continue;
        };
        let Some((family, network, _)) = parse_range(&format!("{prefix}/{length}"))
        else {
            continue;
        };
        vrps.entry((family, network, length)).or_default().push((asn, max_length));
    }
    vrps
}

fn validate(vrps: &Vrps, family: usize, network: Address, length: u32, asn: u32) -> u8 {
    let mut covered = false;
    for covering_length in 0..=length {
        let (covering_network, _) = prefix_range(family, network, covering_length);
        for &(roa_asn, max_length) in
            vrps.get(&(family, covering_network, covering_length)).into_iter().flatten()
        {
            if roa_asn == asn && max_length >= length && asn != 0 {
                return 1;
            }
            covered = true;
        }
    }
    if covered { 2 } else { 0 }
}

#[derive(Clone, Copy)]
pub struct Route {
    pub asn: u32,
    pub prefix: u8,
    pub rpki: u8,
}

fn delegated_asns(is_wanted: fn(&str, &str) -> bool) -> Vec<RangeInclusive<u32>> {
    let range = |line: String| {
        let columns: Vec<&str> = line.split('|').collect();
        let [registry, _, "asn", first, count, _, status, ..] = columns[..] else {
            return None;
        };
        let (first, count): (u32, u32) = (first.parse().ok()?, count.parse().ok()?);
        is_wanted(registry, status).then(|| first..=first.saturating_add(count - 1))
    };
    lines("nro_delegated").into_iter().filter_map(range).collect()
}

fn unassigned_asns() -> Vec<RangeInclusive<u32>> {
    delegated_asns(|registry, _| registry == "iana")
}

pub fn known_asns(routed: &HashSet<u32>) -> HashSet<u32> {
    let unassigned = unassigned_asns();
    let is_assigned = |asn: &&u32| !unassigned.iter().any(|asns| asns.contains(asn));
    let registered =
        delegated_asns(|_, status| matches!(status, "allocated" | "assigned"));
    let routed = routed.iter().filter(is_assigned).copied();
    registered.into_iter().flatten().chain(routed).collect()
}

struct Routes {
    announced: Families<Route>,
    picked: Families<Route>,
}

fn routes(rules: &NetworkRules) -> Routes {
    let vrps = load_vrps();
    let unassigned = unassigned_asns();
    let is_assigned =
        |asn: u32| asn == AS112 || !unassigned.iter().any(|asns| asns.contains(&asn));
    let mut candidates: Families<(u8, Route)> = Default::default();
    let mut further: Families<Route> = Default::default();
    for (name, family) in [("routes_v4", 4), ("routes_v6", 6)] {
        let minimum = rules.routes.minimum_prefix[&family.to_string()];
        let maximum = rules.routes.maximum_prefix[&family.to_string()];
        for line in own_table(name) {
            let columns: Vec<&str> = line.split('\t').collect();
            let [network, length, ref origins @ ..] = columns[..] else {
                continue;
            };
            let Ok(length) = length.parse::<u32>() else {
                continue;
            };
            let Some((_, first, last)) = parse_range(&format!("{network}/{length}"))
            else {
                continue;
            };
            if !(minimum..=maximum).contains(&length) {
                continue;
            }
            let origins = origins.iter().step_by(2).filter_map(|asn| asn.parse().ok());
            let mut routes = origins.filter(|&asn| is_assigned(asn)).map(|asn| {
                let rpki = validate(&vrps, family, first, length, asn);
                Route { asn, prefix: length as u8, rpki }
            });
            if let Some(route) = routes.next() {
                candidates[slot(family)].push(Span { first, last, value: (0, route) });
            }
            further[slot(family)].extend(routes.map(|value| Span { first, last, value }));
        }
    }
    for line in lines("iptoasn") {
        let columns: Vec<&str> = line.split('\t').collect();
        if columns.len() < 3 {
            continue;
        }
        let Ok(asn) = columns[2].parse::<u32>() else {
            continue;
        };
        let (Some((family, first, _)), Some((_, last, _))) =
            (parse_range(columns[0]), parse_range(columns[1]))
        else {
            continue;
        };
        if !is_assigned(asn) {
            continue;
        }
        for (first, length) in aligned_blocks(family, first, last) {
            let (_, last) = prefix_range(family, first, length);
            let rpki = validate(&vrps, family, first, length, asn);
            let route = Route { asn, prefix: length as u8, rpki };
            candidates[slot(family)].push(Span { first, last, value: (1, route) });
        }
    }
    let picked = candidates.each_ref().map(|family| {
        let picked = pick(family, |span| (span.value.0, span.last - span.first));
        picked.iter().map(|span| span.with(family[span.value].value.1)).collect()
    });
    let mut announced = candidates.map(|family| {
        let announced = family.iter().filter(|span| span.value.0 == 0);
        announced.map(|span| span.with(span.value.1)).collect::<Vec<_>>()
    });
    for (announced, further) in announced.iter_mut().zip(further) {
        announced.extend(further);
    }
    Routes { announced, picked }
}

#[derive(Default)]
struct Sources {
    routed: HashMap<u32, Described>,
    tiers: HashMap<u32, u64>,
    cones: HashMap<u32, u64>,
    lacnic_cities: HashMap<u32, String>,
    abuse: HashMap<u32, String>,
    bgptools: HashMap<u32, Listed>,
    users: HashMap<u32, u64>,
    ipinfo: HashMap<u32, (Option<String>, Option<String>)>,
}

struct Described {
    description: String,
    country: String,
}

struct Listed {
    name: String,
    class: String,
    country: String,
}

impl Sources {
    fn is_carrier(&self, asn: u32, carrier: &Carrier) -> bool {
        let class = self.bgptools.get(&asn).map(|listed| &listed.class);
        let cone = self.cones.get(&asn);
        class == Some(&carrier.bgptools) && cone >= Some(&carrier.cone)
    }
}

fn load_sources(rules: &NetworkRules) -> Sources {
    let cone = |line: String| {
        let (asn, size) = line.split_once('|')?;
        Some((asn.parse().ok()?, size.parse().ok()?))
    };
    let mut sources = Sources {
        tiers: tiers(&load_sales(), &rules.largest_carriers),
        cones: own_table(CONES).into_iter().filter_map(cone).collect(),
        ..Sources::default()
    };
    for line in lines("iptoasn") {
        let columns: Vec<&str> = line.split('\t').collect();
        if let [_, _, asn, country, description] = columns[..]
            && let Ok(asn) = asn.parse()
            && asn != 0
        {
            sources.routed.entry(asn).or_insert_with(|| Described {
                description: description.to_string(),
                country: country.to_string(),
            });
        }
    }
    load_lacnic(&mut sources, rules);
    for line in lines("abuse_contacts").iter().skip(1) {
        if let Some((asn, mail)) = line.split_once('\t')
            && let Ok(asn) = asn.parse()
        {
            sources.abuse.insert(asn, mail.trim().to_string());
        }
    }
    load_bgptools(&mut sources);
    load_aspop(&mut sources);
    load_mmdb_asns(&mut sources);
    sources
}

fn split_description(text: &str, known_names: &[&str]) -> (String, String) {
    let half = text.len().saturating_sub(DASH.len()) / 2;
    let is_repeated = half > 0 && text.get(..half) == text.get(half + DASH.len()..);
    let (handle, company) = match text.split_once(DASH) {
        Some(_) if is_repeated => ("", &text[..half]),
        // so few letters are the legal form of the name before: "ES1 Star - PJSC"
        Some((before, after)) if before.contains(' ') && after.len() <= LEGAL_FORM => {
            text.split_once(' ').unwrap_or_default()
        }
        Some(parts) => parts,
        None if known_names.contains(&text) => ("", text),
        None => text.split_once(' ').unwrap_or((text, "")),
    };
    (handle.to_string(), company.to_string())
}

fn completed<'a>(company: &'a String, names: &'a [String]) -> &'a String {
    let continues = |name: &&String| {
        let rest = strip_prefix_ignoring_case(name, company);
        let rest = rest.and_then(|rest| rest.strip_prefix(' ')).unwrap_or_default();
        rest.starts_with(char::is_alphabetic)
    };
    let is_cut = !company.contains(' ');
    names.iter().find(|name| is_cut && continues(name)).unwrap_or(company)
}

fn load_sales() -> Vec<(u32, u32)> {
    let sale = |line: String| {
        let mut columns = line.split('|');
        let (seller, buyer) = (columns.next()?, columns.next()?);
        let is_sale = columns.next() == Some("-1");
        is_sale.then_some((seller.parse().ok()?, buyer.parse().ok()?))
    };
    own_table(RELATIONS).into_iter().filter_map(sale).collect()
}

fn tiers(sales: &[(u32, u32)], largest: &HashSet<u32>) -> HashMap<u32, u64> {
    let (sells, buys): (HashSet<u32>, HashSet<u32>) = sales.iter().copied().unzip();
    let all: BTreeSet<u32> = sells.iter().chain(&buys).copied().collect();
    let tier = |asn: &u32| match sells.contains(asn) {
        true if largest.contains(asn) && !buys.contains(asn) => 1,
        true => 2,
        false => 3,
    };
    all.iter().map(|asn| (*asn, tier(asn))).collect()
}

fn load_bgptools(sources: &mut Sources) {
    #[derive(Deserialize)]
    struct Row {
        asn: String,
        name: String,
        class: String,
        #[serde(rename = "cc")]
        country: String,
    }
    let file = fs::read(input_path("bgptools_asns")).unwrap_or_default();
    for row in csv::Reader::from_reader(&file[..]).into_deserialize::<Row>().flatten() {
        if let Ok(asn) = row.asn.trim_start_matches("AS").parse() {
            let Row { name, class, country, .. } = row;
            sources.bgptools.insert(asn, Listed { name, class, country });
        }
    }
}

fn load_lacnic(sources: &mut Sources, rules: &NetworkRules) {
    blocks(&input_path(&rules.lacnic), |attributes| {
        let get = |key: &str| {
            attributes.iter().find(|(name, _)| name == key).map(|(_, value)| value)
        };
        let asn = get("aut-num")
            .and_then(|asn| asn.trim_start_matches("AS").parse::<u32>().ok());
        if let (Some(asn), Some(city)) =
            (asn, get("city").filter(|city| !city.is_empty()))
        {
            sources.lacnic_cities.insert(asn, city.clone());
        }
    });
}

fn load_aspop(sources: &mut Sources) {
    let text = fs::read(input_path("apnic_aspop")).expect("apnic_aspop");
    sources.users = users_by_network(&text);
    // without them thousands of networks change their category
    assert!(!sources.users.is_empty(), "apnic_aspop has no users");
}

fn users_by_network(text: &[u8]) -> HashMap<u32, u64> {
    // the server promises ISO-8859-1, one such letter in a name is no reason to fail
    let text = String::from_utf8_lossy(text);
    let value: Value = serde_json::from_str(&text).expect("JSON of apnic_aspop");
    let mut users = HashMap::new();
    for entry in value["Data"].as_array().into_iter().flatten() {
        if let (Some(asn), Some(count)) = (entry["AS"].as_u64(), entry["Users"].as_u64())
        {
            *users.entry(asn as u32).or_default() += count;
        }
    }
    users
}

fn load_mmdb_asns(sources: &mut Sources) {
    #[derive(Deserialize)]
    struct Ipinfo<'a> {
        #[serde(borrow, default)]
        asn: Option<&'a str>,
        #[serde(borrow, default)]
        as_name: Option<&'a str>,
        #[serde(borrow, default)]
        as_domain: Option<&'a str>,
    }
    walk_mmdb(&input_path("ipinfo_lite"), |_, _, _, result| {
        let Ok(Some(record)) = result.decode::<Ipinfo>() else {
            return;
        };
        let Some(asn) =
            record.asn.and_then(|asn| asn.trim_start_matches("AS").parse::<u32>().ok())
        else {
            return;
        };
        sources.ipinfo.entry(asn).or_insert_with(|| {
            (record.as_name.map(str::to_string), record.as_domain.map(str::to_string))
        });
    });
}

fn text_of(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

fn operator_row(
    asn: u32,
    sources: &Sources,
    registration: Option<&Registration>,
    rules: &NetworkRules,
    text: &Text,
) -> (NetworkRow, Subject) {
    let is_assigned = |name: &String| !rules.unassigned.contains(name);
    let routed =
        sources.routed.get(&asn).filter(|routed| is_assigned(&routed.description));
    let listed = sources.bgptools.get(&asn);
    let (ipinfo_name, ipinfo_domain) =
        sources.ipinfo.get(&asn).cloned().unwrap_or_default();
    let known_names: Vec<&str> = listed
        .map(|listed| &*listed.name)
        .into_iter()
        .chain(ipinfo_name.as_deref())
        .collect();
    let (handle, company) = routed
        .map(|routed| split_description(&routed.description, &known_names))
        .unwrap_or_default();
    let handle = text.clean(&handle);
    let companies = [company.as_str()].into_iter().chain(known_names);
    let companies: Vec<String> = companies
        .filter_map(|company| text.company(company))
        .filter(is_assigned)
        .collect();
    let is_telling = |company: &&String| Some(*company) != handle.as_ref();
    let is_name =
        |company: &&String| !company.contains('?') && !text.is_postal_address(company);
    let mut telling = companies.iter().filter(is_telling);
    let company = telling.clone().find(is_name).or(telling.next());
    let company = company.or(companies.first());
    let names: Vec<String> = companies.iter().filter(is_name).cloned().collect();
    let company = company.map(|company| completed(company, &names).clone());
    let website = ipinfo_domain
        .and_then(|website| text.host(&website))
        .filter(|website| rules.websites.is_own(website, asn, &companies, text));
    let countries = [
        registration.map(|registration| {
            String::from_utf8_lossy(&registration.country).to_string()
        }),
        routed.map(|routed| routed.country.clone()),
        listed.map(|listed| listed.country.clone()),
    ];
    let country = countries
        .into_iter()
        .flatten()
        .find(|code| code.len() == 2 && !rules.regions.contains(code));
    let city = sources.lacnic_cities.get(&asn);
    let operator = Operator {
        company,
        category: None,
        website: website.clone(),
        address: city.and_then(|city| text.clean(city)),
        country,
        abuse_email: sources
            .abuse
            .get(&asn)
            .and_then(|mail| text.mailbox(mail))
            .filter(|mail| !rules.registry_mailboxes.iter().any(|it| mail.ends_with(it))),
        since: registration.and_then(|registration| registration.year).map(u64::from),
        tier: sources.tiers.get(&asn).copied(),
        cone: sources.cones.get(&asn).copied(),
    };
    let names = operator.company.iter().chain(&handle).cloned().collect();
    let without_notes: Vec<String> =
        companies.iter().filter_map(|company| without_note(company)).collect();
    let subject = Subject {
        asn,
        names: [companies, without_notes].concat(),
        country: operator.country.clone().unwrap_or_default(),
        website,
    };
    let row = NetworkRow {
        asn: Some(asn),
        handle,
        operator,
        names,
        users: sources.users.get(&asn).copied(),
        mobile_code: None,
    };
    (row, subject)
}

fn complete(
    asn: u32,
    operator: &mut Operator,
    known: &Company,
    websites: &Websites,
    text: &Text,
) {
    let item = known.wikidata.as_ref();
    let certain = item.filter(|item| item.matched_by != Match::Group);
    let legal = known.legal.as_ref();
    let names = [legal.map(|legal| &legal.name), certain.map(|item| &item.name)];
    let name = names.into_iter().flatten().find_map(|name| text.company(name));
    operator.company = operator.company.take().or(name);
    let website = item.and_then(|item| text.host(item.website.as_ref()?));
    let company = operator.company.as_slice();
    let website = website.filter(|website| websites.is_own(website, asn, company, text));
    operator.website = operator.website.take().or(website);
    let country = certain.map(|item| item.country.clone());
    let country = country.filter(|country| !country.is_empty());
    operator.country = operator.country.take().or(country);
    let Some(country) = operator.country.as_ref() else {
        return;
    };
    let headquarters = legal.and_then(|legal| {
        let country = format!(", {country}");
        legal.headquarters.strip_suffix(&country).map(str::to_string)
    });
    let seat = certain.filter(|item| item.country == *country);
    let seat = seat.and_then(|item| item.address.clone());
    let addresses = [headquarters, seat, operator.address.take(), known.city.clone()];
    let address =
        addresses.into_iter().flatten().find_map(|address| text.clean(&address));
    let registered = known.registered.as_ref().and_then(|registered| {
        Some((text.clean(&registered.address)?, registered.is_vague))
    });
    operator.address = located(address, registered, text);
}

// a company of the same name in another city is another company
fn located(
    known: Option<String>,
    registered: Option<(String, bool)>,
    text: &Text,
) -> Option<String> {
    let is_there = |(street, is_vague): &(String, bool)| match &known {
        None => !is_vague,
        Some(known) => {
            !has_number(known)
                && text.contains_word(&text.fold(street), &text.fold(known))
        }
    };
    let street = registered.filter(is_there).map(|(street, _)| street);
    street.or(known)
}

fn unify_spellings(rows: &mut [NetworkRow], text: &Text) {
    unify_by(rows, |operator| Some(text.fold(operator.company.as_ref()?)));
    // "U.S. Sprint" is "US Sprint", but "Fiber Net" of another country is not "Fibernet"
    unify_by(rows, |operator| {
        let name = text.fold(operator.company.as_ref()?).replace(' ', "");
        Some(format!("{name} {}", operator.country.as_ref()?))
    });
}

fn unify_by(rows: &mut [NetworkRow], key: impl Fn(&Operator) -> Option<String>) {
    let mut spellings: HashMap<String, BTreeMap<String, usize>> = HashMap::new();
    for operator in rows.iter().map(|row| &row.operator) {
        if let (Some(key), Some(company)) = (key(operator), &operator.company) {
            let known = spellings.entry(key).or_default();
            *known.entry(company.clone()).or_default() += 1;
        }
    }
    for operator in rows.iter_mut().map(|row| &mut row.operator) {
        let known = key(operator).and_then(|key| spellings.get(&key));
        let best = known.into_iter().flatten().max_by_key(|(spelling, count)| {
            let is_shouted = !spelling.contains(char::is_lowercase);
            (*count, !is_shouted, spelling.len(), Reverse(*spelling))
        });
        if let Some((spelling, _)) = best {
            operator.company = Some(spelling.clone());
        }
    }
}

fn share_addresses(rows: &mut [NetworkRow], text: &Text) {
    let owner = |operator: &Operator| {
        Some((operator.country.clone()?, text.fold(operator.company.as_ref()?)))
    };
    let mut known: HashMap<_, BTreeMap<String, usize>> = HashMap::new();
    for operator in rows.iter().map(|row| &row.operator) {
        let street = operator.address.as_ref().filter(|address| has_number(address));
        if let (Some(owner), Some(street)) = (owner(operator), street) {
            *known.entry(owner).or_default().entry(street.clone()).or_default() += 1;
        }
    }
    let most_common = |operator: &Operator| {
        let city = operator.address.as_deref().unwrap_or_default();
        let streets = known.get(&owner(operator)?)?.iter();
        let nearby = streets.filter(|(street, _)| street.contains(city));
        nearby.max_by_key(|(_, count)| **count).map(|(street, _)| street.clone())
    };
    for operator in rows.iter_mut().map(|row| &mut row.operator) {
        if !operator.address.as_deref().is_some_and(has_number) {
            operator.address = most_common(operator).or(operator.address.take());
        }
    }
}

/// A network without a contact takes that of the same company, or of its website
/// where the mailbox is on that website's domain.
fn share_mailboxes(rows: &mut [NetworkRow], text: &Text) {
    let company = |operator: &Operator| {
        let name = text.fold(operator.company.as_ref()?);
        Some(format!("{name} {}", operator.country.as_ref()?))
    };
    let mut known: HashMap<String, BTreeMap<String, usize>> = HashMap::new();
    for operator in rows.iter().map(|row| &row.operator) {
        let Some(mailbox) = &operator.abuse_email else {
            continue;
        };
        let domain = mailbox.split_once('@').map(|(_, domain)| domain);
        let website = operator.website.clone().filter(|site| Some(&**site) == domain);
        for key in [company(operator), website].into_iter().flatten() {
            *known.entry(key).or_default().entry(mailbox.clone()).or_default() += 1;
        }
    }
    let most_common = |key: String| {
        let mailboxes = known.get(&key)?.iter();
        mailboxes.max_by_key(|(_, count)| **count).map(|(mailbox, _)| mailbox.clone())
    };
    for operator in rows.iter_mut().map(|row| &mut row.operator) {
        if operator.abuse_email.is_none() {
            let website = operator.website.clone().and_then(most_common);
            let shared = website.or_else(|| most_common(company(operator)?));
            operator.abuse_email = shared;
        }
    }
}

/// A network without a category has that of all others of its company, if they agree.
fn share_categories(rows: &mut [NetworkRow], text: &Text) {
    let owner = |operator: &Operator| {
        Some((operator.country.clone()?, text.fold(operator.company.as_ref()?)))
    };
    let mut known: HashMap<_, BTreeSet<String>> = HashMap::new();
    for operator in rows.iter().map(|row| &row.operator) {
        if let (Some(owner), Some(category)) = (owner(operator), &operator.category) {
            known.entry(owner).or_default().insert(category.clone());
        }
    }
    for operator in rows.iter_mut().map(|row| &mut row.operator) {
        let shared = owner(operator).and_then(|owner| known.get(&owner));
        let shared =
            shared.filter(|found| found.len() == 1 && operator.category.is_none());
        if let Some(category) = shared.and_then(BTreeSet::first) {
            operator.category = Some(category.clone());
        }
    }
}

fn drop_carrier_mailboxes(
    rows: &mut [NetworkRow],
    is_stated: impl Fn(u32) -> bool,
    rules: &NetworkRules,
    text: &Text,
) {
    let names = |operator: &Operator| {
        let company = text.fold(operator.company.as_deref().unwrap_or_default());
        let brand = company.split_whitespace().next().map(str::to_string);
        brand.into_iter().chain(operator.website.clone())
    };
    let mut carriers: HashMap<String, HashSet<String>> = HashMap::new();
    for operator in rows.iter().map(|row| &row.operator) {
        let mailbox = operator.abuse_email.as_ref();
        let mailbox = mailbox.filter(|mailbox| {
            !rules.mailboxes.registries.iter().any(|domain| mailbox.ends_with(domain))
        });
        let is_carrier = operator.cone >= Some(rules.categories.carrier.cone);
        if let Some(mailbox) = mailbox.filter(|_| is_carrier) {
            carriers.entry(mailbox.clone()).or_default().extend(names(operator));
        }
    }
    for row in rows.iter_mut().filter(|row| !row.asn.is_some_and(&is_stated)) {
        let operator = &mut row.operator;
        let owners = operator.abuse_email.as_ref().and_then(|mail| carriers.get(mail));
        if owners
            .is_some_and(|owners| !names(operator).any(|name| owners.contains(&name)))
        {
            operator.abuse_email = None;
        }
    }
}

fn has_number(address: &str) -> bool {
    address.contains(|letter: char| letter.is_ascii_digit())
}

fn strongest_category(
    candidates: &[Option<String>],
    strength: &[String],
) -> Option<String> {
    let rank = |category: &String| strength.iter().position(|known| known == category);
    candidates
        .iter()
        .flatten()
        .filter_map(|category| Some((rank(category)?, category)))
        .min()
        .map(|(_, category)| category.clone())
}

type Typed<'a> = [Vec<(Address, Address, &'a str)>; 2];

fn provider_users(claims: &Claims) -> Typed<'_> {
    claims.ranges.each_ref().map(|spans| {
        let typed = spans.iter().filter_map(|span| {
            let meaning = claims.meaning(span.value);
            meaning.provider.as_ref()?;
            Some((span.first, span.last, meaning.user.as_deref()?))
        });
        typed.collect()
    })
}

fn covered_categories(
    typed: &Typed,
    routes: &Families<Route>,
    categories: &Categories,
) -> HashMap<u32, String> {
    let mut covered: HashMap<(usize, u32, &str), f64> = HashMap::new();
    let mut totals: HashMap<(usize, u32), f64> = HashMap::new();
    for (family_slot, family_routes) in routes.iter().enumerate() {
        let users = &typed[family_slot];
        let mut ranges: Vec<(Address, Address)> =
            family_routes.iter().map(Span::range).collect();
        ranges.extend(users.iter().map(|(first, last, _)| (*first, *last)));
        sweep(&ranges, |first, last, active| {
            let Some(&route) = active.iter().find(|&&index| index < family_routes.len())
            else {
                return;
            };
            let asn = family_routes[route].value.asn;
            let size = (last - first) as f64 + 1.0;
            *totals.entry((family_slot, asn)).or_default() += size;
            let found: HashSet<&str> = active
                .iter()
                .filter_map(|index| index.checked_sub(family_routes.len()))
                .map(|index| users[index].2)
                .collect();
            for user in found {
                *covered.entry((family_slot, asn, user)).or_default() += size;
            }
        });
    }
    let mut qualified: HashMap<u32, Vec<Option<String>>> = HashMap::new();
    for ((family_slot, asn, user), size) in covered {
        if size / totals[&(family_slot, asn)] >= categories.covered_share {
            qualified.entry(asn).or_default().push(Some(user.to_string()));
        }
    }
    qualified
        .into_iter()
        .filter_map(|(asn, users)| {
            Some((asn, strongest_category(&users, &categories.strength)?))
        })
        .collect()
}

pub fn domain_category(
    website: Option<&str>,
    mailbox: Option<&str>,
    categories: &Categories,
) -> Option<String> {
    let rules = &categories.domains;
    let hosts = [
        website,
        mailbox.and_then(|mail| mail.split_once('@').map(|(_, domain)| domain)),
    ];
    for host in hosts.into_iter().flatten() {
        let mut matches: Vec<&String> = rules
            .iter()
            .filter(|(_, pattern)| {
                Regex::new(pattern).is_ok_and(|pattern| pattern.is_match(host))
            })
            .map(|(category, _)| category)
            .collect();
        matches.sort();
        if let Some(category) = matches.first() {
            return Some((*category).clone());
        }
    }
    None
}

pub fn keyword_category(
    names: &[String],
    categories: &Categories,
    text: &Text,
) -> Option<String> {
    let haystack = text.fold(&names.join(" | "));
    for (category, words) in &categories.keywords {
        if words.iter().any(|word| text.contains_word(&haystack, &text.fold(word))) {
            return Some(category.clone());
        }
    }
    None
}

pub fn users_category(
    row: &NetworkRow,
    categories: &Categories,
    text: &Text,
) -> Option<String> {
    let eyeball = &categories.eyeball;
    let users = row.users.unwrap_or_default();
    let stub = row.operator.tier.is_none_or(|tier| tier == eyeball.tier);
    if users <= eyeball.users || !(stub || users >= eyeball.dominant_users) {
        return None;
    }
    let haystack = text.fold(&row.names.join(" | "));
    let mobile = eyeball
        .mobile_names
        .iter()
        .any(|name| text.contains_word(&haystack, &text.fold(name)));
    Some(if mobile { &eyeball.mobile_category } else { &eyeball.category }.clone())
}

fn list_sources(
    asn: u32,
    sources: &Sources,
    asn_users: &HashMap<u32, Vec<String>>,
    covered: &HashMap<u32, String>,
    categories: &Categories,
) -> (Vec<Option<String>>, Vec<Option<String>>) {
    let class = sources.bgptools.get(&asn);
    let class = class.and_then(|listed| categories.bgptools.get(&listed.class).cloned());
    let is_carrier = sources.is_carrier(asn, &categories.carrier);
    let tags = asn_users.get(&asn).into_iter().flatten();
    let tags = tags.filter(|tag| !(is_carrier && *tag == HOSTING));
    let tags = tags.cloned().map(Some).collect();
    let is_home = |tag: &Option<String>| {
        let eyeball = &categories.eyeball;
        tag.as_ref()
            .is_some_and(|it| *it == eyeball.category || *it == eyeball.mobile_category)
    };
    let tags: Vec<Option<String>> = tags;
    let covered =
        covered.get(&asn).filter(|it| *it != HOSTING || !tags.iter().any(is_home));
    let primary = vec![class, covered.cloned()];
    (primary, tags)
}

fn known_category(row: &NetworkRow, categories: &Categories) -> Option<String> {
    let asn = row.asn?;
    let handle = row.handle.as_deref().unwrap_or_default();
    let starts_with = |start: &String| handle.starts_with(start);
    let known = categories.known.iter().find(|(_, asns)| asns.contains(&asn));
    if let Some((category, _)) = known {
        return Some(category.clone());
    }
    let named = categories.handles.iter().find(|(_, all)| all.iter().any(starts_with));
    named.map(|(category, _)| category.clone())
}

fn categorize(
    row: &mut NetworkRow,
    (primary, tags): (Vec<Option<String>>, Vec<Option<String>>),
    guesses: [Option<String>; 3],
    company_users: u64,
    categories: &Categories,
    text: &Text,
) -> Option<String> {
    if let Some(known) = known_category(row, categories) {
        row.operator.category = Some(known.clone());
        return Some(known);
    }
    let operator = &row.operator;
    let eyeball = users_category(row, categories, text);
    let household = |category: &String| {
        [&categories.eyeball.category, &categories.eyeball.mobile_category]
            .contains(&category)
    };
    let mobile = &categories.eyeball.mobile_category;
    let tagged = |category: &str| tags.iter().flatten().any(|tag| tag == category);
    let declared = tags.iter().flatten().any(household);
    let converged = tagged(&categories.eyeball.category) && tagged(mobile);
    let kept =
        |tag: &String| (!declared || household(tag)) && !(converged && tag == mobile);
    let rents_servers = tagged(HOSTING);
    let tags: Vec<_> =
        tags.into_iter().filter(|tag| tag.as_ref().is_some_and(kept)).collect();
    let named = domain_category(
        operator.website.as_deref(),
        operator.abuse_email.as_deref(),
        categories,
    )
    .or_else(|| keyword_category(&row.names, categories, text));
    let [reverse, guess, described] = guesses;
    let own_words = [&named, &reverse, &guess, &described];
    let is_no_provider = !declared
        && described.is_some()
        && company_users < categories.eyeball.company_users
        && !own_words.into_iter().flatten().any(household);
    let is_institution = !declared
        && named.as_ref() == Some(&categories.institution)
        && row.users.unwrap_or_default() < categories.institution_users;
    let believed = |vote: Option<String>| {
        vote.filter(|category| {
            let is_content = is_institution && category == CONTENT;
            !((is_no_provider || is_institution) && household(category)) && !is_content
        })
    };
    let eyeball = believed(eyeball);
    let [reverse, guess, described] = [reverse, guess, described].map(&believed);
    let named =
        named.filter(|named| *named != categories.institution || described.is_none());
    let primary: Vec<_> = primary.into_iter().map(&believed).collect();
    let is_unlisted = primary.iter().all(Option::is_none);
    let lists = primary.into_iter().chain(tags);
    let lists = lists.filter(|list| !(rents_servers && list.as_deref() == Some(CDN)));
    let lists: Vec<Option<String>> = lists.collect();
    let is_told_by_a_tag_alone =
        is_unlisted && lists.iter().flatten().all(|list| *list == categories.weakest_tag);
    let mut votes = lists.clone();
    votes.push(eyeball);
    if is_told_by_a_tag_alone {
        votes.extend([named, reverse, guess, described]);
    } else if described.as_ref().is_some_and(|own| categories.trusted.contains(own)) {
        votes.push(described);
    }
    row.operator.category = strongest_category(&votes, &categories.strength)
        .or_else(|| likely_category(row, categories, text));
    strongest_category(&lists, &categories.strength)
}

/// For networks that no list and no word of their name tells anything about.
fn likely_category(
    row: &NetworkRow,
    categories: &Categories,
    text: &Text,
) -> Option<String> {
    let Categories { eyeball, company, .. } = categories;
    let users = row.users.unwrap_or_default();
    if users > eyeball.users {
        return Some(eyeball.category.clone());
    }
    let operator = &row.operator;
    let name = text.fold(operator.company.as_deref()?);
    let has_form = company.forms.iter().any(|form| text.contains_word(&name, form));
    let website = operator.website.as_deref().unwrap_or_default();
    let names = text.fold(&format!("{name} {website} {}", row.names.join(" ")));
    let is_provider = company.provider_parts.iter().any(|part| names.contains(part));
    let sells_nothing = users == 0 && operator.tier == Some(eyeball.tier);
    (has_form && sells_nothing && !is_provider).then(|| company.category.clone())
}

struct MobileCode {
    needle: String,
    /// none for one that is no longer in operation
    code: Option<String>,
    bands: usize,
}

fn mobile_codes(
    text: &Text,
    common_words: &[String],
) -> HashMap<String, Vec<MobileCode>> {
    let mut codes: HashMap<String, Vec<MobileCode>> = HashMap::new();
    let mut unused = HashSet::new();
    let mut add = |country: &str, name: &str, code: Option<String>, bands: usize| {
        let needle = text.fold(name);
        if !common_words.contains(&needle) {
            let code = MobileCode { needle, code, bands };
            codes.entry(country.to_uppercase()).or_default().push(code);
        }
    };
    let json = fs::read_to_string(input_path("mcc_mnc")).unwrap_or_default();
    let entries: Vec<Value> = serde_json::from_str(&json).unwrap_or_default();
    for entry in entries {
        let country = text_of(&entry["countryCode"]).unwrap_or_default();
        let country: String = country.chars().take(2).collect();
        let (Some(mcc), Some(mnc)) = (text_of(&entry["mcc"]), text_of(&entry["mnc"]))
        else {
            continue;
        };
        let mut code = Some(format!("{mcc}-{mnc}"));
        if text_of(&entry["status"]) == Some("Not operational") {
            unused.extend(code.take());
        }
        let bands = text_of(&entry["bands"]).map_or(0, |bands| bands.split('/').count());
        add(&country, text_of(&entry["brand"]).unwrap_or_default(), code.clone(), bands);
        // the operators of India are named by their state
        if country != "IN" {
            add(&country, text_of(&entry["operator"]).unwrap_or_default(), code, bands);
        }
    }
    for line in lines("mcc_mnc_table").iter().skip(1) {
        let columns: Vec<&str> = line.split(',').collect();
        if columns.len() >= 8 {
            let code = Some(format!("{}-{}", columns[0], columns[2]));
            let code = code.filter(|code| !unused.contains(code));
            add(columns[4], columns[7].trim_matches('"'), code, 0);
        }
    }
    codes
}

fn runs_a_mobile_network(
    row: &NetworkRow,
    codes: &HashMap<String, Vec<MobileCode>>,
    text: &Text,
) -> bool {
    let country = row.operator.country.as_ref();
    let company = text.fold(row.operator.company.as_deref().unwrap_or_default());
    let codes = country.and_then(|country| codes.get(country)).into_iter().flatten();
    codes.into_iter().any(|code| text.contains_word(&company, &code.needle))
}

fn assign_carrier(
    row: &mut NetworkRow,
    codes: &HashMap<String, Vec<MobileCode>>,
    eyeball: &Eyeball,
    text: &Text,
) {
    let is_known =
        |(_, asns): &(&String, &Vec<u32>)| asns.contains(&row.asn.unwrap_or(0));
    if let Some((code, _)) = eyeball.mobile_codes.iter().find(is_known) {
        row.mobile_code = Some(code.clone());
        return;
    }
    let category = row.operator.category.as_ref();
    let cellular = category == Some(&eyeball.mobile_category);
    let subscribers = category == Some(&eyeball.category) && row.users.is_some();
    if !cellular && !subscribers {
        return;
    }
    let country = row.operator.country.clone().unwrap_or_default();
    let website = row.operator.website.as_deref().unwrap_or_default();
    let brand = website.split('.').next().unwrap_or_default();
    let haystack = text.fold(&format!("{} | {brand}", row.names.join(" | ")));
    let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
    for MobileCode { needle, code, bands } in codes.get(&country).into_iter().flatten() {
        let is_named = text.contains_word(&haystack, needle)
            || needle.contains(' ')
                && text.contains_word(&haystack, &needle.replace(' ', ""));
        if let Some(code) = code.as_ref().filter(|_| is_named) {
            let (names, most_bands) = counts.entry(code).or_default();
            *names += 1;
            *most_bands = (*most_bands).max(*bands);
        }
    }
    let best = counts.into_iter().max_by_key(|(code, count)| (*count, Reverse(*code)));
    row.mobile_code = best.map(|(code, _)| code.to_string());
}

fn operators(
    asns: BTreeSet<u32>,
    sources: &Sources,
    registry: &Registry,
    rules: &NetworkRules,
    text: &Text,
) -> (Vec<NetworkRow>, Vec<Subject>) {
    let operator = |asn| operator_row(asn, sources, registry.asns.get(&asn), rules, text);
    asns.into_iter().map(operator).unzip()
}

pub fn subjects(text: &Text) -> Vec<Subject> {
    let rules = NetworkRules::load();
    let registry = registry(&rir_list(), &rules, rules.minimum_year);
    let asns = registry.asns.keys().copied().collect();
    operators(asns, &load_sources(&rules), &registry, &rules, text).1
}

pub fn build(text: &Text, claims: &Claims) -> Networks {
    let rules = NetworkRules::load();
    let rirs = rir_list();
    let registry = registry(&rirs, &rules, rules.minimum_year);
    let Routes { announced, picked: routes } = routes(&rules);
    log(&format!("routes: v4 {} v6 {}", routes[0].len(), routes[1].len()));
    let sources = load_sources(&rules);
    let mut asn_users: HashMap<u32, Vec<String>> = HashMap::new();
    let mut guessed_users: HashMap<u32, String> = HashMap::new();
    for &(asn, meaning) in &claims.asns {
        let meaning = claims.meaning(meaning);
        let Some(user) = &meaning.user else {
            continue;
        };
        if meaning.weak {
            guessed_users.insert(asn, user.clone());
        } else {
            asn_users.entry(asn).or_default().push(user.clone());
        }
    }
    let categories = &rules.categories;
    let covered = covered_categories(&provider_users(claims), &routes, categories);
    let reverse_users = reverse::users(&rules.reverse);
    let typed = reverse_users.each_ref().map(|spans| {
        spans.iter().map(|span| (span.first, span.last, &*span.value)).collect()
    });
    let named = covered_categories(&typed, &routes, categories);
    let mut asns: BTreeSet<u32> =
        routes.iter().chain(&announced).flatten().map(|span| span.value.asn).collect();
    asns.extend(registry.asns.keys());
    let (operators, subjects) = operators(asns, &sources, &registry, &rules, text);
    let companies = companies::load(&subjects, text);
    let codes = mobile_codes(text, &categories.eyeball.mobile_common_words);
    let mut rows = Vec::new();
    let mut asn_rows = HashMap::new();
    let item = |asn: u32| companies[&asn].wikidata.as_ref().map(|item| &item.id);
    let mut item_users: HashMap<&String, u64> = HashMap::new();
    for (asn, users) in
        subjects.iter().filter_map(|it| sources.users.get_key_value(&it.asn))
    {
        if let Some(item) = item(*asn) {
            *item_users.entry(item).or_default() += users;
        }
    }
    let mut list_categories = HashMap::new();
    for (mut row, Subject { asn, .. }) in operators.into_iter().zip(subjects) {
        let company = &companies[&asn];
        complete(asn, &mut row.operator, company, &rules.websites, text);
        let lists = list_sources(asn, &sources, &asn_users, &covered, &rules.categories);
        let mut described: Vec<_> =
            company.categories.iter().cloned().map(Some).collect();
        if runs_a_mobile_network(&row, &codes, text) {
            described.push(Some(categories.eyeball.category.clone()));
        }
        let guesses = [
            named.get(&asn).cloned(),
            guessed_users.get(&asn).cloned(),
            strongest_category(&described, &categories.kind_strength),
        ];
        let users = item(asn).and_then(|item| item_users.get(item)).copied();
        let users = users.or(row.users).unwrap_or_default();
        let listed = categorize(&mut row, lists, guesses, users, categories, text);
        if let Some(listed) = listed {
            list_categories.insert(asn, listed);
        }
        row.names.extend(company.wikidata.as_ref().map(|item| item.name.clone()));
        assign_carrier(&mut row, &codes, &rules.categories.eyeball, text);
        asn_rows.insert(asn, rows.len() as u32);
        rows.push(row);
    }
    unify_spellings(&mut rows, text);
    share_addresses(&mut rows, text);
    share_categories(&mut rows, text);
    let is_stated = |asn: u32| {
        let registration = registry.asns.get(&asn);
        registration.is_some_and(|it| rirs[it.rir as usize] == rules.mailboxes.stated_by)
    };
    drop_carrier_mailboxes(&mut rows, is_stated, &rules, text);
    share_mailboxes(&mut rows, text);
    let share = rules.holder_company_share;
    let holder_spans = holder_spans(&registry, &mut rows, &asn_rows, &routes, share);
    let mut spans: Families<NetworkSpan> = Default::default();
    for family_slot in 0..2 {
        let mut candidates: Vec<Span<(u8, NetworkSpan)>> = Vec::new();
        for span in &routes[family_slot] {
            let route = &span.value;
            let value = NetworkSpan {
                network: asn_rows[&route.asn],
                prefix: Some(route.prefix),
                rpki: Some(route.rpki),
            };
            candidates.push(span.with((0, value)));
        }
        let family = [4, 6][family_slot];
        for span in &holder_spans[family_slot] {
            let prefix =
                prefix_length(family, span.first, span.last).map(|length| length as u8);
            let value = NetworkSpan { network: span.value, prefix, rpki: None };
            candidates.push(span.with((1, value)));
        }
        candidates.sort_by_key(|span| span.first);
        let picked = pick(&candidates, |span| (span.value.0, span.last - span.first));
        let mut output = Vec::new();
        for span in picked {
            let (_, value) = candidates[span.value].value;
            push_merged(&mut output, span.first, span.last, value);
        }
        spans[family_slot] = output;
    }
    log(&format!("networks: {} rows", rows.len()));
    Networks {
        rows,
        spans,
        announced,
        registry: registry.spans,
        asn_rows,
        companies,
        whois_geofeeds: whois_geofeeds(&rules, text),
        reverse_users,
        list_categories,
        rules,
    }
}

fn whois_geofeeds(rules: &NetworkRules, text: &Text) -> Vec<WhoisGeofeed> {
    let url_pattern = Regex::new(&text.patterns().whois_geofeed_url).expect("regex");
    range_objects(&input_path(&rules.lacnic), |object| {
        let url = geofeed_url(&object, &url_pattern)?;
        let WhoisObject { family, first, last, .. } = object;
        geofeed_file(&url).exists().then_some(WhoisGeofeed { url, family, first, last })
    })
}

fn geofeed_url(object: &WhoisObject, pattern: &Regex) -> Option<String> {
    object.attributes.iter().find_map(|(key, value)| {
        let value = match key.as_str() {
            "geofeed" => value.as_str(),
            "remarks" => strip_prefix_ignoring_case(value, "geofeed")?,
            _ => return None,
        };
        pattern.captures(value.trim()).map(|captures| captures[1].to_string())
    })
}

fn strip_prefix_ignoring_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (head, rest) = text.split_at_checked(prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_that_is_no_utf8_keeps_all_users() {
        let text =
            b"{\"Data\": [{\"AS\": 1, \"Description\": \"Telef\xf3nica\", \"Users\": 2},
            {\"AS\": 1, \"Users\": 3}]}";
        assert_eq!(users_by_network(text), HashMap::from([(1, 5)]));
    }

    #[test]
    fn a_mobile_code_is_in_operation_and_has_the_most_bands() {
        let rules: NetworkRules =
            serde_json::from_str(include_str!("../../../data/network.json")).unwrap();
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let code = |needle: &str, code: Option<&str>, bands| MobileCode {
            needle: needle.into(),
            code: code.map(String::from),
            bands,
        };
        let codes = HashMap::from([(
            "US".into(),
            vec![
                code("t mobile", None, 9),
                code("t mobile", Some("310-160"), 1),
                code("t mobile", Some("310-260"), 5),
                code("china telecom", Some("460-03"), 5),
            ],
        )]);
        for (name, expected) in [
            ("T-Mobile USA, Inc.", Some("310-260")),
            ("CHINATELECOM Hubei", Some("460-03")),
            ("Example Wireless", None),
        ] {
            let operator = Operator {
                category: Some("cellular".into()),
                country: Some("US".into()),
                ..Operator::default()
            };
            let names = vec![name.into()];
            let mut row = NetworkRow { operator, names, ..NetworkRow::default() };
            assign_carrier(&mut row, &codes, &rules.categories.eyeball, &text);
            assert_eq!(row.mobile_code.as_deref(), expected, "{name}");
        }
    }

    #[test]
    fn networks_of_a_company_share_its_most_common_street() {
        let row = |address: Option<&str>| NetworkRow {
            operator: Operator {
                company: Some("Example".into()),
                country: Some("FR".into()),
                address: address.map(str::to_string),
                ..Operator::default()
            },
            ..NetworkRow::default()
        };
        let known = [
            Some("Rue 1"),
            Some("Rue 1"),
            Some("Rue 2"),
            Some("Rue"),
            Some("Paris"),
            None,
        ];
        let mut rows = known.map(row);

        let text = Text::from_rules(include_str!("../../../data/text.json"));
        share_addresses(&mut rows, &text);

        let addresses = rows.each_ref().map(|row| row.operator.address.as_deref());
        let shared = ["Rue 1", "Rue 1", "Rue 2", "Rue 1", "Paris", "Rue 1"];
        assert_eq!(addresses, shared.map(Some));
    }

    #[test]
    fn networks_of_a_company_share_a_category_they_agree_on() {
        let row = |company: &str, country: &str, category: Option<&str>| {
            let operator = Operator {
                company: Some(company.into()),
                country: Some(country.into()),
                category: category.map(Into::into),
                ..Operator::default()
            };
            NetworkRow { operator, ..NetworkRow::default() }
        };
        let mut rows = [
            row("Bank AG", "CH", Some("business")),
            row("BANK AG", "CH", None),
            row("Bank AG", "DE", None),
            row("Mixed Ltd", "GB", Some("hosting")),
            row("Mixed Ltd", "GB", Some("transit")),
            row("Mixed Ltd", "GB", None),
        ];
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        share_categories(&mut rows, &text);
        let found = rows.each_ref().map(|row| row.operator.category.as_deref());
        let expected = [
            Some("business"),
            Some("business"),
            None,
            Some("hosting"),
            Some("transit"),
            None,
        ];
        assert_eq!(found, expected);
    }

    #[test]
    fn networks_of_a_company_share_its_mailbox() {
        let row = |company: &str, website: &str, mailbox: Option<&str>| NetworkRow {
            operator: Operator {
                company: Some(company.into()),
                website: Some(website.into()),
                country: Some("US".into()),
                abuse_email: mailbox.map(Into::into),
                ..Operator::default()
            },
            ..NetworkRow::default()
        };
        let mut rows = [
            row("Example, Inc.", "example.com", Some("abuse@example.com")),
            row("Example Inc", "example.net", None),
            row("Example Labs", "example.com", None),
            row("Carrier", "shop.com", Some("abuse@carrier.net")),
            row("Shop", "shop.com", None),
        ];
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        share_mailboxes(&mut rows, &text);
        let mailboxes = rows.each_ref().map(|row| row.operator.abuse_email.as_deref());
        let own = Some("abuse@example.com");
        assert_eq!(mailboxes, [own, own, own, Some("abuse@carrier.net"), None]);
    }

    #[test]
    fn a_register_only_adds_streets_in_the_known_city() {
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let found = |known: Option<&str>, street: &str, is_vague| {
            let known = known.map(str::to_string);
            located(known, Some((street.into(), is_vague)), &text).unwrap_or_default()
        };
        let street = "Rua Bahia 220, 01000 SAO PAULO";
        assert_eq!(found(Some("São Paulo"), street, true), street);
        assert_eq!(found(Some("Osasco"), street, false), "Osasco");
        assert_eq!(found(Some("Rua A 1, Osasco"), street, false), "Rua A 1, Osasco");
        assert_eq!(found(None, street, false), street);
        assert_eq!(found(None, street, true), "");
    }

    #[test]
    fn a_company_is_spelled_one_way() {
        let row = |company: &str| NetworkRow {
            operator: Operator { company: Some(company.into()), ..Operator::default() },
            ..NetworkRow::default()
        };
        let mut rows = ["Renater", "RENATER", "RENATER", "Xerox", "XEROX"].map(row);
        unify_spellings(
            &mut rows,
            &Text::from_rules(include_str!("../../../data/text.json")),
        );
        let companies = rows.each_ref().map(|row| row.operator.company.as_deref());
        let expected = ["RENATER", "RENATER", "RENATER", "Xerox", "Xerox"];
        assert_eq!(companies, expected.map(Some));

        let row = |(company, country): (&str, &str)| {
            let mut row = row(company);
            row.operator.country = Some(country.into());
            row
        };
        let sprints = [("U.S. Sprint", "US"), ("U.S. Sprint", "US"), ("US Sprint", "US")];
        let mut rows = [&sprints[..], &[("USSprint", "BR")]].concat();
        let mut rows: Vec<_> = rows.drain(..).map(row).collect();
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        unify_spellings(&mut rows, &text);
        let companies: Vec<_> =
            rows.iter().filter_map(|row| row.operator.company.as_deref()).collect();
        assert_eq!(companies, ["U.S. Sprint", "U.S. Sprint", "U.S. Sprint", "USSprint"]);
    }

    #[test]
    fn shared_websites_belong_to_their_brand_alone() {
        let rules = include_str!("../../../data/network.json");
        let rules: NetworkRules = serde_json::from_str(rules).unwrap();
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let is_own = |website: &str, company: &str| {
            rules.websites.is_own(website, 1, &[company.to_string()], &text)
        };
        assert!(is_own("facebook.com", "Facebook Inc"));
        assert!(is_own("meta.ua", "\"META UA\" LLC"));
        assert!(!is_own("facebook.com", "GEMSTAR CABLE TV"));
        assert!(!is_own("spb.ru", "SPB Telecom"));
        assert!(is_own("example.net", "Example"));
    }

    #[test]
    fn only_the_largest_carriers_are_tier_1() {
        let sales = [(174, 1), (23911, 2), (1, 3)];
        let tiers = tiers(&sales, &HashSet::from([174]));
        let expected = [(174, 1), (23911, 2), (1, 2), (2, 3), (3, 3)];
        assert_eq!(tiers, HashMap::from(expected));
    }

    #[test]
    fn weak_signs_make_no_provider_of_a_bank() {
        let rules = include_str!("../../../data/network.json");
        let rules: NetworkRules = serde_json::from_str(rules).unwrap();
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let category = |name: &str, users| {
            let names = vec![name.to_string()];
            let mut row =
                NetworkRow { users: Some(users), names, ..NetworkRow::default() };
            let guesses = [None, None, Some("residential".to_string())];
            let categories = &rules.categories;
            categorize(&mut row, (vec![], vec![]), guesses, users, categories, &text);
            row.operator.category.unwrap()
        };
        assert_eq!(category("MTS Bank", 0), "business");
        assert_eq!(category("John Hancock Life Insurance", 8405), "business");
        assert_eq!(category("South Africa Reserve Bank", 2016), "government");
        assert_eq!(category("Left Bank Cable", 90_000), "residential");
        assert_eq!(category("MTS", 0), "residential");
    }

    #[test]
    fn credit_unions_are_businesses() {
        let rules = include_str!("../../../data/network.json");
        let rules: NetworkRules = serde_json::from_str(rules).unwrap();
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let category =
            |name: &str| keyword_category(&[name.to_string()], &rules.categories, &text);

        let business = Some("business".to_string());
        assert_eq!(category("Navy Army Community Credit Union"), business);
        assert_eq!(category("University Federal Credit Union"), business);
        assert_eq!(category("Federal Office").as_deref(), Some("government"));
    }

    #[test]
    fn only_armed_forces_are_military() {
        let rules = include_str!("../../../data/network.json");
        let rules: NetworkRules = serde_json::from_str(rules).unwrap();
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        for (name, expected) in [
            ("Royal Thai Army", "military"),
            ("Bangladesh NAVY", "military"),
            ("New Zealand Defence Forces", "military"),
            ("Old Navy", "business"),
            ("The Salvation Army", "non-profit"),
            ("Military commercial join stock bank", "business"),
            ("Daemon Defense Systems Inc.", "business"),
            ("National Institute of Social Defence(NISD), Dwarka", "government"),
            ("Byteplus Cloud", "hosting"),
            ("Cloud 9 Wireless LLC", "residential"),
        ] {
            let found = keyword_category(&[name.into()], &rules.categories, &text);
            assert_eq!(found.as_deref(), Some(expected), "{name}");
        }
    }

    #[test]
    fn a_company_with_few_users_is_no_provider() {
        let rules = include_str!("../../../data/network.json");
        let rules: NetworkRules = serde_json::from_str(rules).unwrap();
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let category = |tag: Option<&str>, described: Option<&str>, company_users| {
            let mut row = NetworkRow { users: Some(2000), ..NetworkRow::default() };
            let eyeball = Some("residential".to_string());
            let lists = (vec![eyeball], vec![tag.map(str::to_string)]);
            let guesses = [None, None, described.map(str::to_string)];
            let categories = &rules.categories;
            categorize(&mut row, lists, guesses, company_users, categories, &text);
            row.operator.category
        };

        let business = Some("business");
        assert_eq!(category(None, business, 2000).as_deref(), business);
        let provider = Some("residential".to_string());
        assert_eq!(category(None, business, 900_000), provider);
        assert_eq!(category(Some("residential"), business, 2000), provider);
        assert_eq!(category(None, None, 2000), provider);
    }

    #[test]
    fn unlisted_networks_get_a_likely_category() {
        let rules = include_str!("../../../data/network.json");
        let rules: NetworkRules = serde_json::from_str(rules).unwrap();
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let category = |company: &str, users, tier| {
            let mut row = NetworkRow { users, ..NetworkRow::default() };
            row.operator.company = Some(company.into());
            row.operator.tier = Some(tier);
            likely_category(&row, &rules.categories, &text)
        };
        assert_eq!(category("CONECEL", Some(970_000), 2).unwrap(), "residential");
        assert_eq!(category("Mattress Firm, Inc.", None, 3).unwrap(), "business");
        assert_eq!(category("Example Networks, Inc.", None, 3), None);
        assert_eq!(category("Example, Inc.", None, 2), None);
        assert_eq!(category("Someone", None, 3), None);
    }

    #[test]
    fn mailboxes_of_carriers_stay_with_their_own_networks() {
        let row = |asn, company: &str, mailbox: &str, cone| NetworkRow {
            asn: Some(asn),
            operator: Operator {
                company: Some(company.into()),
                abuse_email: Some(mailbox.into()),
                cone: Some(cone),
                ..Operator::default()
            },
            ..NetworkRow::default()
        };
        let mut rows = [
            row(9498, "BHARTI Airtel Ltd.", "ip.misuse@airtel.com", 4000),
            row(2, "University of Delaware", "ip.misuse@airtel.com", 6),
            row(45609, "Bharti Airtel Ltd.", "ip.misuse@airtel.com", 1),
            row(3, "Example", "ip.misuse@airtel.com", 1),
            row(4766, "Korea Telecom", "irt@nic.or.kr", 900),
            row(9782, "WooSong University", "irt@nic.or.kr", 1),
        ];
        let rules = include_str!("../../../data/network.json");
        let rules = serde_json::from_str(rules).unwrap();
        let text = Text::from_rules(include_str!("../../../data/text.json"));

        drop_carrier_mailboxes(&mut rows, |asn| asn == 3, &rules, &text);

        let kept = rows.each_ref().map(|row| row.operator.abuse_email.is_some());
        assert_eq!(kept, [true, false, true, true, true, true]);
    }

    #[test]
    fn descriptions_are_split_into_handle_and_company() {
        let split = |text| {
            let (handle, company) = split_description(text, &["Orange S.A."]);
            [handle, company].join("|")
        };
        assert_eq!(split("Orange S.A."), "|Orange S.A.");
        assert_eq!(split("DTAG Deutsche Telekom AG"), "DTAG|Deutsche Telekom AG");
        assert_eq!(split("LVLT-1 - Level 3 Parent, LLC"), "LVLT-1|Level 3 Parent, LLC");
        assert_eq!(split("Maren - Net - Maren - Net"), "|Maren - Net");
        assert_eq!(split("Gait Ltd - Gait Ltd"), "|Gait Ltd");
        assert_eq!(split("SKYNET"), "SKYNET|");
        assert_eq!(split("ES1 Star Satellite - PJSC"), "ES1|Star Satellite - PJSC");
        assert_eq!(
            split("RANGE CLOUD - Range Cloud Inc."),
            "RANGE CLOUD|Range Cloud Inc."
        );
    }

    #[test]
    #[should_panic(expected = "run `builder relations`")]
    fn missing_routes_stop_the_build() {
        own_table("missing");
    }

    #[test]
    fn cut_names_are_completed() {
        let names =
            ["Evergreen", "Evergreens", "Evergreen Outdoor LLC"].map(String::from);
        assert_eq!(completed(&names[0], &names), "Evergreen Outdoor LLC");
        let names = ["ICANN", "ICANN - L-root"].map(String::from);
        assert_eq!(completed(&names[0], &names), "ICANN");
    }

    #[test]
    fn large_carriers_are_told_from_hosters() {
        let mut sources = Sources::default();
        let carrier = Carrier { bgptools: "Carrier".into(), cone: 500 };
        for (asn, class, cone) in [(6939, "Carrier", 22093), (20473, "Content", 738)] {
            let [name, class, country] = ["", class, ""].map(String::from);
            sources.bgptools.insert(asn, Listed { name, class, country });
            sources.cones.insert(asn, cone);
        }
        assert!(sources.is_carrier(6939, &carrier));
        assert!(!sources.is_carrier(20473, &carrier));
    }

    #[test]
    fn handles_and_own_words_beat_other_lists() {
        let rules = include_str!("../../../data/network.json");
        let rules: NetworkRules = serde_json::from_str(rules).unwrap();
        let known = |asn, handle: &str| {
            let handle = Some(handle.to_string());
            let row = NetworkRow { asn: Some(asn), handle, ..NetworkRow::default() };
            known_category(&row, &rules.categories)
        };
        assert_eq!(known(749, "DNIC-AS-00749").as_deref(), Some("military"));
        assert_eq!(known(13335, "CLOUDFLARENET").as_deref(), Some("cdn"));
        assert_eq!(known(2, "DNIC-DISKOMINFO-NUNUKAN-AS-ID"), None);
    }
}
