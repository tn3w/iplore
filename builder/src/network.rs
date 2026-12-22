use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::companies::{self, Company, Match, Subject};
use crate::feeds::Claims;
use crate::fetch::{geofeed_file, input_path};
use crate::geo::walk_mmdb;
use crate::spans::{
    Address, Families, Span, aligned_blocks, bits, lookup, parse_range, pick,
    prefix_length, prefix_range, push_merged, slot, sweep,
};
use crate::text::{Text, decode_line};
use crate::whois::{
    WhoisObject, abuse_mailboxes, blocks, organisations, range_objects,
    registration_numbers,
};
use crate::{load_json, log};

const HOSTING: &str = "hosting";
const CDN: &str = "cdn";

#[derive(Deserialize)]
struct Limits {
    minimum_prefix: HashMap<String, u32>,
}

#[derive(Deserialize)]
pub struct Eyeball {
    users: u64,
    tier: u64,
    dominant_users: u64,
    category: String,
    mobile_category: String,
    mobile_names: Vec<String>,
}

#[derive(Deserialize)]
struct Carrier {
    peeringdb: String,
    bgptools: String,
    cone: u64,
}

#[derive(Deserialize)]
pub struct Categories {
    peeringdb: HashMap<String, String>,
    bgptools: HashMap<String, String>,
    asrank_ixp: String,
    strength: Vec<String>,
    covered_share: f64,
    netname_categories: Vec<String>,
    known: HashMap<String, Vec<u32>>,
    carrier: Carrier,
    domains: HashMap<String, String>,
    keywords: HashMap<String, Vec<String>>,
    eyeball: Eyeball,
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
    wrong: HashMap<String, Vec<u32>>,
}

impl Websites {
    fn is_wrong(&self, website: &str, asn: u32) -> bool {
        self.shared.iter().any(|shared| shared == website)
            || self.wrong.get(website).is_some_and(|asns| asns.contains(&asn))
    }
}

#[derive(Deserialize)]
struct Leases {
    class: String,
    geofeeds: Vec<String>,
}

#[derive(Deserialize)]
pub struct NetworkRules {
    routes: Limits,
    holders: Limits,
    holder_company_share: f64,
    whois: HashMap<String, String>,
    organisations: Vec<String>,
    regions: Vec<String>,
    websites: Websites,
    abuse_roles: String,
    lacnic: String,
    rir_names: HashMap<String, String>,
    pub reserved: Reserved,
    minimum_year: i64,
    pub categories: Categories,
    netnames: HashMap<String, Vec<String>>,
    descr_classes: HashMap<String, u32>,
    leases: Leases,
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

#[derive(Default, Clone, Serialize)]
pub struct Rank {
    #[serde(rename = "cone_rank")]
    pub rank: Option<u64>,
    pub cone_prefixes: Option<u64>,
    pub cone_addresses: Option<u64>,
    pub degree: Option<u64>,
    #[serde(skip)]
    cone: Option<u64>,
    #[serde(skip)]
    is_exchange: bool,
}

pub struct Networks {
    pub rows: Vec<NetworkRow>,
    pub spans: Families<NetworkSpan>,
    pub registry: Families<Registration>,
    pub asn_rows: HashMap<u32, u32>,
    pub ranks: HashMap<u32, Rank>,
    pub companies: HashMap<u32, Company>,
    pub whois_geofeeds: Vec<WhoisGeofeed>,
    pub org_ranges: HashMap<String, Vec<(usize, Address, Address)>>,
    pub netname_users: Families<String>,
    pub list_categories: HashMap<u32, String>,
    pub netname_coverage: HashMap<u32, String>,
    pub rules: NetworkRules,
}

pub struct WhoisGeofeed {
    pub url: String,
    pub family: usize,
    pub first: Address,
    pub last: Address,
    pub org: Option<String>,
}

fn rir_list() -> Vec<String> {
    let schema: Value = load_json("schema.json");
    serde_json::from_value(schema["vocabularies"]["rir"].clone()).expect("rir vocabulary")
}

fn lines(name: &str) -> Vec<String> {
    let bytes = fs::read(input_path(name)).unwrap_or_default();
    bytes.split(|&byte| byte == b'\n').map(decode_line).collect()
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
        let code = columns[1].as_bytes();
        let country = if code.len() == 2 { [code[0], code[1]] } else { [0, 0] };
        let registration = Registration {
            rir: rir as u8,
            country,
            year: year_of(columns[5], minimum_year),
        };
        let Ok(value) = columns[4].parse::<u128>() else {
            continue;
        };
        let holder = columns.get(7).filter(|id| !id.is_empty()).map(|id| id.to_string());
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
    let (company, count) = counts
        .into_iter()
        .max_by_key(|&(company, count)| (count, std::cmp::Reverse(company)))?;
    if (count as f64) < company_share * named as f64 {
        return None;
    }
    asns.iter()
        .filter(|asn| company_of(asn) == Some(company))
        .max_by_key(|asn| {
            (route_counts.get(asn).copied().unwrap_or(0), std::cmp::Reverse(**asn))
        })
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

fn first_asn(text: &str) -> Option<u32> {
    text.split(['_', ',', '{', '}']).find_map(|part| part.trim().parse().ok())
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
struct Route {
    asn: u32,
    prefix: u8,
    rpki: u8,
}

fn routes(rules: &NetworkRules) -> Families<Route> {
    let vrps = load_vrps();
    let mut candidates: Families<(u8, Route)> = Default::default();
    for (name, family) in [("pfx2as_v4", 4), ("pfx2as_v6", 6)] {
        let minimum = rules.routes.minimum_prefix[&family.to_string()];
        for line in lines(name) {
            let columns: Vec<&str> = line.split('\t').collect();
            if columns.len() < 3 {
                continue;
            }
            let (Ok(length), Some(asn)) =
                (columns[1].parse::<u32>(), first_asn(columns[2]))
            else {
                continue;
            };
            let Some((parsed_family, first, last)) =
                parse_range(&format!("{}/{length}", columns[0]))
            else {
                continue;
            };
            if parsed_family != family || length < minimum {
                continue;
            }
            let rpki = validate(&vrps, family, first, length, asn);
            let route = Route { asn, prefix: length as u8, rpki };
            candidates[slot(family)].push(Span { first, last, value: (0, route) });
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
        if asn == 0 {
            continue;
        }
        for (first, length) in aligned_blocks(family, first, last) {
            let (_, last) = prefix_range(family, first, length);
            let rpki = validate(&vrps, family, first, length, asn);
            let route = Route { asn, prefix: length as u8, rpki };
            candidates[slot(family)].push(Span { first, last, value: (1, route) });
        }
    }
    candidates.map(|family| {
        let picked = pick(&family, |span| (span.value.0, span.last - span.first));
        picked.iter().map(|span| span.with(family[span.value].value.1)).collect()
    })
}

type As2Org = (String, Option<String>, Option<String>, Option<String>);

#[derive(Default)]
struct Sources {
    asn_names: HashMap<u32, (String, String, Option<String>)>,
    as2org: HashMap<u32, As2Org>,
    registration_numbers: HashMap<u32, String>,
    tiers: HashMap<u32, u64>,
    asrank: HashMap<u32, Rank>,
    peeringdb: HashMap<u32, Value>,
    peeringdb_orgs: HashMap<u64, Value>,
    lacnic_cities: HashMap<u32, String>,
    abuse: HashMap<u32, String>,
    bgptools: HashMap<u32, String>,
    users: HashMap<u32, u64>,
    ipinfo: HashMap<u32, (Option<String>, Option<String>)>,
}

impl Sources {
    fn is_carrier(&self, asn: u32, carrier: &Carrier) -> bool {
        let kind = self.peeringdb.get(&asn).and_then(|net| text_of(&net["info_type"]));
        let class = self.bgptools.get(&asn);
        let cone = self.asrank.get(&asn).and_then(|rank| rank.cone).unwrap_or(0);
        kind == Some(carrier.peeringdb.as_str())
            && class == Some(&carrier.bgptools)
            && cone >= carrier.cone
    }
}

fn load_sources(rules: &NetworkRules) -> Sources {
    let mut sources = Sources { tiers: load_tiers(), ..Sources::default() };
    load_as2org(&mut sources, rules);
    for line in lines("ripe_asnames") {
        let Some((asn, name)) = line.split_once(' ') else {
            continue;
        };
        let Ok(asn) = asn.parse::<u32>() else {
            continue;
        };
        let has_handle = sources.as2org.get(&asn).is_none_or(|known| !known.0.is_empty());
        sources.asn_names.insert(asn, registry_name(name, has_handle));
    }
    for line in lines("iptoasn") {
        let columns: Vec<&str> = line.split('\t').collect();
        if let [_, _, asn, country, name] = columns[..]
            && let Ok(asn) = asn.parse()
            && asn != 0
        {
            sources.asn_names.entry(asn).or_insert_with(|| {
                let (handle, company, _) = registry_name(name, true);
                (handle, company, Some(country.to_string()))
            });
        }
    }
    load_asrank(&mut sources);
    load_peeringdb(&mut sources);
    load_lacnic(&mut sources, rules);
    for line in lines("abuse_contacts").iter().skip(1) {
        if let Some((asn, mail)) = line.split_once('\t')
            && let Ok(asn) = asn.parse()
        {
            sources.abuse.insert(asn, mail.trim().to_string());
        }
    }
    for line in lines("bgptools_asns").iter().skip(1) {
        let columns: Vec<&str> = line.split(',').collect();
        let asn =
            columns.first().and_then(|asn| asn.trim_start_matches("AS").parse().ok());
        if let (Some(asn), Some(class)) =
            (asn, columns.len().checked_sub(2).map(|index| columns[index]))
        {
            sources.bgptools.insert(asn, class.to_string());
        }
    }
    load_aspop(&mut sources);
    load_mmdb_asns(&mut sources);
    sources
}

fn registry_name(name: &str, has_handle: bool) -> (String, String, Option<String>) {
    let (name, country) = match name.rsplit_once(", ") {
        Some((name, country)) if country.len() == 2 => (name, Some(country.to_string())),
        _ => (name, None),
    };
    let (handle, company) = match name.split_once(" - ") {
        Some(parts) => parts,
        None if has_handle => name.split_once(' ').unwrap_or((name, "")),
        None => ("", name),
    };
    (handle.to_string(), company.to_string(), country)
}

fn load_tiers() -> HashMap<u32, u64> {
    let mut sells: HashSet<u32> = HashSet::new();
    let mut buys: HashSet<u32> = HashSet::new();

    for line in lines("caida_asrel") {
        if line.starts_with('#') {
            continue;
        }
        let columns: Vec<&str> = line.split('|').collect();
        if columns.len() < 3 {
            continue;
        }
        let (Ok(left), Ok(right)) =
            (columns[0].parse::<u32>(), columns[1].parse::<u32>())
        else {
            continue;
        };
        if columns[2] == "-1" {
            sells.insert(left);
            buys.insert(right);
        }
    }
    let all: BTreeSet<u32> = sells.iter().chain(&buys).copied().collect();
    let tier = |asn: &u32| match (sells.contains(asn), buys.contains(asn)) {
        (true, false) => 1,
        (true, true) => 2,
        _ => 3,
    };
    all.iter().map(|asn| (*asn, tier(asn))).collect()
}

fn load_as2org(sources: &mut Sources, rules: &NetworkRules) {
    let mut organisations: HashMap<String, (String, String)> = HashMap::new();
    let mut autonomous: Vec<(u32, String, String, String)> = Vec::new();
    let mut section = "";
    for line in lines("caida_as2org") {
        if line.starts_with("# format:org_id") {
            section = "org";
        } else if line.starts_with("# format:aut") {
            section = "aut";
        }
        if line.starts_with('#') {
            continue;
        }
        let columns: Vec<&str> = line.split('|').collect();
        match (section, columns.len()) {
            ("org", 5) => {
                let value = (columns[2].to_string(), columns[3].to_string());
                organisations.insert(columns[0].to_string(), value);
            }
            ("aut", 6) => {
                let Ok(asn) = columns[0].parse() else {
                    continue;
                };
                autonomous.push((
                    asn,
                    columns[2].to_string(),
                    columns[3].to_string(),
                    columns[5].to_string(),
                ));
            }
            _ => {}
        }
    }
    let numbers = registration_numbers(&organisation_paths(rules));
    for (asn, handle, org, source) in autonomous {
        if let Some(number) = numbers.get(&org) {
            sources.registration_numbers.insert(asn, number.clone());
        }
        let (company, country) = organisations.get(&org).cloned().unwrap_or_default();
        let rir = rules.rir_names.get(&source.to_lowercase()).cloned();
        let present = |text: String| (!text.is_empty()).then_some(text);
        sources.as2org.insert(asn, (handle, present(company), present(country), rir));
    }
}

fn load_asrank(sources: &mut Sources) {
    for line in lines("caida_asrank") {
        let Ok(page) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let edges = page["data"]["asns"]["edges"].as_array().cloned().unwrap_or_default();
        for edge in edges {
            let node = &edge["node"];
            let Some(asn) = node["asn"].as_str().and_then(|asn| asn.parse().ok()) else {
                continue;
            };
            let cone = &node["cone"];
            let rank = Rank {
                rank: node["rank"].as_u64(),
                cone_prefixes: cone["numberPrefixes"].as_u64(),
                cone_addresses: cone["numberAddresses"].as_u64(),
                degree: node["asnDegree"]["total"].as_u64(),
                cone: cone["numberAsns"].as_u64(),
                is_exchange: !node["ixp"].is_null() && node["ixp"] != Value::Bool(false),
            };
            sources.asrank.insert(asn, rank);
        }
    }
}

fn load_peeringdb(sources: &mut Sources) {
    let read = |name: &str| -> Vec<Value> {
        let text = fs::read_to_string(input_path(name)).unwrap_or_default();
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        value["data"].as_array().cloned().unwrap_or_default()
    };
    for net in read("peeringdb_net") {
        if let Some(asn) = net["asn"].as_u64() {
            sources.peeringdb.insert(asn as u32, net);
        }
    }
    for org in read("peeringdb_org") {
        if let Some(id) = org["id"].as_u64() {
            sources.peeringdb_orgs.insert(id, org);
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
    let text = fs::read_to_string(input_path("apnic_aspop")).unwrap_or_default();
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    for entry in value["Data"].as_array().into_iter().flatten() {
        if let (Some(asn), Some(users)) = (entry["AS"].as_u64(), entry["Users"].as_u64())
        {
            *sources.users.entry(asn as u32).or_default() += users;
        }
    }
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
    let net = sources.peeringdb.get(&asn);
    let org = net
        .and_then(|net| net["org_id"].as_u64())
        .and_then(|id| sources.peeringdb_orgs.get(&id));
    let field = |value: Option<&Value>, key: &str| {
        value.and_then(|value| text_of(&value[key])).map(str::to_string)
    };
    let names = sources.asn_names.get(&asn);
    let as2org = sources.as2org.get(&asn);
    let ipinfo = sources.ipinfo.get(&asn);
    let handle =
        names.map(|names| names.0.clone()).or_else(|| as2org.map(|org| org.0.clone()));
    let handle = handle.and_then(|handle| text.clean(&handle));
    let company_candidates = [
        names.map(|names| names.1.clone()),
        as2org.and_then(|org| org.1.clone()),
        field(org, "name"),
        ipinfo.and_then(|info| info.0.clone()),
    ];
    let companies = company_candidates.into_iter().flatten();
    let companies: Vec<String> =
        companies.filter_map(|company| text.company(&company)).collect();
    let is_telling = |company: &&String| Some(*company) != handle.as_ref();
    let company = companies.iter().find(is_telling).or(companies.first()).cloned();
    let guessed = ipinfo.and_then(|info| info.1.clone());
    let guessed = guessed.filter(|website| !rules.websites.is_wrong(website, asn));
    let websites = [field(net, "website"), field(org, "website"), guessed];
    let websites = websites.into_iter().flatten();
    let websites: Vec<String> =
        websites.filter_map(|website| text.website(&website)).collect();
    let peering_country = field(org, "country");
    let countries = [
        as2org.and_then(|org| org.2.clone()),
        names.and_then(|names| names.2.clone()),
        registration.map(|registration| {
            String::from_utf8_lossy(&registration.country).to_string()
        }),
        peering_country.clone(),
    ];
    let country = countries
        .into_iter()
        .flatten()
        .find(|code| code.len() == 2 && !rules.regions.contains(code));
    let is_of_parent = peering_country.is_some() && peering_country != country;
    let org = org.filter(|_| !is_of_parent);
    let city = field(org, "city").or_else(|| sources.lacnic_cities.get(&asn).cloned());
    let state_postal = [field(org, "state"), field(org, "zipcode")];
    let state_postal = state_postal.into_iter().flatten().collect::<Vec<_>>().join(" ");
    let parts = [field(org, "address1"), city, Some(state_postal)];
    let address = parts.into_iter().flatten().filter_map(|part| text.clean(&part));
    let address = address.collect::<Vec<_>>().join(", ");
    let operator = Operator {
        company,
        category: None,
        website: websites.first().cloned(),
        address: (!address.is_empty()).then_some(address),
        country,
        abuse_email: sources.abuse.get(&asn).and_then(|mail| text.mailbox(mail)),
        since: registration.and_then(|registration| registration.year).map(u64::from),
        tier: sources.tiers.get(&asn).copied(),
        cone: sources.asrank.get(&asn).and_then(|rank| rank.cone),
    };
    let mut names_list: Vec<String> =
        [field(net, "name"), field(net, "aka"), field(net, "name_long")]
            .into_iter()
            .flatten()
            .collect();
    names_list.extend(operator.company.clone());
    names_list.extend(handle.clone());
    let subject = Subject {
        asn,
        names: companies,
        country: operator.country.clone().unwrap_or_default(),
        websites,
        registration_number: sources.registration_numbers.get(&asn).cloned(),
    };
    let row = NetworkRow {
        asn: Some(asn),
        handle,
        operator,
        names: names_list,
        users: sources.users.get(&asn).copied(),
        mobile_code: None,
    };
    (row, subject)
}

fn complete(operator: &mut Operator, known: &Company, text: &Text) {
    let item = known.wikidata.as_ref();
    let certain = item.filter(|item| item.matched_by != Match::Group);
    let legal = known.legal.as_ref();
    let names = [legal.map(|legal| &legal.name), certain.map(|item| &item.name)];
    let name = names.into_iter().flatten().find_map(|name| text.company(name));
    operator.company = operator.company.take().or(name);
    let website = item.and_then(|item| item.website.clone());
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
    let address = operator.address.take().or(headquarters).or(seat);
    operator.address = address.and_then(|address| text.clean(&address));
}

fn strongest_category(
    candidates: &[Option<String>],
    categories: &Categories,
) -> Option<String> {
    let rank = |category: &String| {
        categories.strength.iter().position(|known| known == category)
    };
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

fn netname_users<'a>(users: &'a Families<String>, allowed: &[String]) -> Typed<'a> {
    users.each_ref().map(|spans| {
        let typed = spans.iter().filter(|span| allowed.contains(&span.value));
        typed.map(|span| (span.first, span.last, span.value.as_str())).collect()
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
        .filter_map(|(asn, users)| Some((asn, strongest_category(&users, categories)?)))
        .collect()
}

pub fn domain_category(
    website: Option<&str>,
    mailbox: Option<&str>,
    categories: &Categories,
) -> Option<String> {
    let rules = &categories.domains;
    let hosts = [
        website.map(|site| site.split('/').next().unwrap_or(site)),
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
    let mut keywords: Vec<(&String, &Vec<String>)> = categories.keywords.iter().collect();
    keywords.sort();
    for (category, words) in keywords {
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
    let peeringdb = sources
        .peeringdb
        .get(&asn)
        .and_then(|net| text_of(&net["info_type"]))
        .and_then(|kind| categories.peeringdb.get(kind).cloned());
    let bgptools = sources
        .bgptools
        .get(&asn)
        .and_then(|class| categories.bgptools.get(class).cloned());
    let exchange = sources
        .asrank
        .get(&asn)
        .is_some_and(|rank| rank.is_exchange)
        .then(|| categories.asrank_ixp.clone());
    let primary = vec![peeringdb, bgptools, exchange, covered.get(&asn).cloned()];
    let is_carrier = sources.is_carrier(asn, &categories.carrier);
    let tags = asn_users.get(&asn).into_iter().flatten();
    let tags = tags.filter(|tag| !(is_carrier && *tag == HOSTING));
    let tags = tags.cloned().map(Some).collect();
    (primary, tags)
}

fn categorize(
    row: &mut NetworkRow,
    (primary, tags): (Vec<Option<String>>, Vec<Option<String>>),
    guesses: [Option<String>; 3],
    categories: &Categories,
    text: &Text,
) -> Option<String> {
    let is_known = |asns: &Vec<u32>| row.asn.is_some_and(|asn| asns.contains(&asn));
    if let Some((known, _)) = categories.known.iter().find(|(_, asns)| is_known(asns)) {
        row.operator.category = Some(known.clone());
        return Some(known.clone());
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
    let lists = primary.into_iter().chain(tags);
    let lists = lists.filter(|list| !(rents_servers && list.as_deref() == Some(CDN)));
    let lists: Vec<Option<String>> = lists.collect();
    let lists = lists.as_slice();
    let listed = strongest_category(lists, categories);
    let named = domain_category(
        operator.website.as_deref(),
        operator.abuse_email.as_deref(),
        categories,
    )
    .or_else(|| keyword_category(&row.names, categories, text));
    row.operator.category = match listed {
        Some(_) => strongest_category(&[lists, &[eyeball]].concat(), categories),
        None => {
            let [netname, guess, described] = guesses;
            strongest_category(&[named, eyeball, netname, guess, described], categories)
        }
    };
    listed
}

struct MobileCode {
    needle: String,
    code: String,
}

fn mobile_codes(text: &Text) -> HashMap<String, Vec<MobileCode>> {
    let mut codes: HashMap<String, Vec<MobileCode>> = HashMap::new();
    let mut add = |country: &str, name: &str, mcc: &str, mnc: &str| {
        let code = MobileCode { needle: text.fold(name), code: format!("{mcc}-{mnc}") };
        codes.entry(country.to_uppercase()).or_default().push(code);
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
        for name in [&entry["brand"], &entry["operator"]].into_iter().filter_map(text_of)
        {
            add(&country, name, mcc, mnc);
        }
    }
    for line in lines("mcc_mnc_table").iter().skip(1) {
        let columns: Vec<&str> = line.split(',').collect();
        if columns.len() >= 8 {
            add(columns[4], columns[7].trim_matches('"'), columns[0], columns[2]);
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
    let category = row.operator.category.as_ref();
    let cellular = category == Some(&eyeball.mobile_category);
    let subscribers = category == Some(&eyeball.category) && row.users.is_some();
    if !cellular && !subscribers {
        return;
    }
    let country = row.operator.country.clone().unwrap_or_default();
    let haystack = text.fold(&row.names.join(" | "));
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for code in codes.get(&country).into_iter().flatten() {
        if text.contains_word(&haystack, &code.needle) {
            *counts.entry(&code.code).or_default() += 1;
        }
    }
    let best =
        counts.into_iter().max_by_key(|(code, count)| (*count, std::cmp::Reverse(*code)));
    row.mobile_code = best.map(|(code, _)| code.to_string());
}

pub fn build(text: &Text, claims: &Claims) -> Networks {
    let rules: NetworkRules = load_json("network.json");
    let rirs = rir_list();
    let registry = registry(&rirs, &rules, rules.minimum_year);
    let routes = routes(&rules);
    log(&format!("routes: v4 {} v6 {}", routes[0].len(), routes[1].len()));
    let organisation_abuse = load_mailboxes(&rules);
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
    let whois =
        load_whois(&rules, &routes, &registry.spans, &rirs, &organisation_abuse, text);
    let categories = &rules.categories;
    let covered = covered_categories(&provider_users(claims), &routes, categories);
    let netnames = netname_users(&whois.users, &categories.netname_categories);
    let netname_coverage = covered_categories(&netnames, &routes, categories);
    let mut asns: BTreeSet<u32> =
        routes.iter().flatten().map(|span| span.value.asn).collect();
    asns.extend(sources.asn_names.keys());
    asns.extend(registry.asns.keys());
    let operators = asns
        .into_iter()
        .map(|asn| operator_row(asn, &sources, registry.asns.get(&asn), &rules, text));
    let (operators, subjects): (Vec<_>, Vec<_>) = operators.unzip();
    let companies = companies::load(&subjects, text);
    let codes = mobile_codes(text);
    let mut rows = Vec::new();
    let mut asn_rows = HashMap::new();
    let mut list_categories = HashMap::new();
    for (mut row, Subject { asn, .. }) in operators.into_iter().zip(subjects) {
        let company = &companies[&asn];
        complete(&mut row.operator, company, text);
        let lists = list_sources(asn, &sources, &asn_users, &covered, &rules.categories);
        let mut described: Vec<_> =
            company.categories.iter().cloned().map(Some).collect();
        if runs_a_mobile_network(&row, &codes, text) {
            described.push(Some(categories.eyeball.category.clone()));
        }
        let guesses = [
            netname_coverage.get(&asn).cloned(),
            guessed_users.get(&asn).cloned(),
            strongest_category(&described, categories),
        ];
        if let Some(listed) = categorize(&mut row, lists, guesses, categories, text) {
            list_categories.insert(asn, listed);
        }
        assign_carrier(&mut row, &codes, &rules.categories.eyeball, text);
        asn_rows.insert(asn, rows.len() as u32);
        rows.push(row);
    }
    let share = rules.holder_company_share;
    let holder_spans = holder_spans(&registry, &mut rows, &asn_rows, &routes, share);
    let holders = whois.holders;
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
        for (holder, family, first, last) in &holders {
            if slot(*family) != family_slot {
                continue;
            }
            let row_index = rows.len() as u32;
            rows.push(holder.clone());
            let prefix = prefix_length(*family, *first, *last).map(|length| length as u8);
            let value = NetworkSpan { network: row_index, prefix, rpki: None };
            candidates.push(Span { first: *first, last: *last, value: (2, value) });
        }
        candidates.sort_by_key(|span| span.first);
        let picked = pick(&candidates, |span| {
            let size = span.last - span.first;
            (span.value.0, if span.value.0 == 0 { size } else { Address::MAX - size })
        });
        let mut output = Vec::new();
        for span in picked {
            let (_, value) = candidates[span.value].value;
            push_merged(&mut output, span.first, span.last, value);
        }
        spans[family_slot] = output;
    }
    log(&format!("networks: {} rows, {} holders", rows.len(), holders.len()));
    Networks {
        rows,
        spans,
        registry: registry.spans,
        asn_rows,
        ranks: sources.asrank,
        companies,
        whois_geofeeds: whois.geofeeds,
        org_ranges: whois.org_ranges,
        netname_users: whois.users,
        list_categories,
        netname_coverage,
        rules,
    }
}

fn organisation_paths(rules: &NetworkRules) -> Vec<PathBuf> {
    rules.organisations.iter().map(|name| input_path(name)).collect()
}

fn load_mailboxes(rules: &NetworkRules) -> HashMap<String, String> {
    let roles = input_path(&rules.abuse_roles);
    let mailboxes = abuse_mailboxes(&roles, &organisation_paths(rules));
    log(&format!("whois abuse: {} organisations", mailboxes.len()));
    mailboxes
}

#[derive(Default)]
struct Whois {
    holders: Vec<(NetworkRow, usize, Address, Address)>,
    geofeeds: Vec<WhoisGeofeed>,
    org_ranges: HashMap<String, Vec<(usize, Address, Address)>>,
    users: Families<String>,
}

fn netname_user(netname: &str, words: &HashMap<String, Vec<String>>) -> Option<String> {
    let tokens: HashSet<String> = netname
        .split(|character: char| !character.is_alphanumeric())
        .map(str::to_lowercase)
        .collect();
    let mut found =
        words.iter().filter(|(_, list)| list.iter().any(|word| tokens.contains(word)));
    let (user, _) = found.next()?;
    found.next().is_none().then(|| user.clone())
}

fn descr_user(object: &WhoisObject, rules: &NetworkRules) -> Option<String> {
    let lines = object.attributes.iter().filter(|(key, _)| key == "descr");
    let descr: Vec<&str> = lines.map(|(_, value)| value.as_str()).collect();
    let user = netname_user(&descr.join(" "), &rules.netnames)?;
    let minimum = *rules.descr_classes.get(&user)?;
    let length = prefix_width(object.family, object.first, object.last);
    (length >= minimum).then_some(user)
}

fn load_whois(
    rules: &NetworkRules,
    routes: &Families<Route>,
    registry: &Families<Registration>,
    rirs: &[String],
    organisation_abuse: &HashMap<String, String>,
    text: &Text,
) -> Whois {
    let org_names = organisations(&organisation_paths(rules));
    let url_pattern = Regex::new(&text.patterns().whois_geofeed_url).expect("regex");
    let mut whois = Whois::default();
    let mut whois_names: Vec<(&String, &String)> = rules.whois.iter().collect();
    whois_names.sort();
    for (name, rir_name) in whois_names {
        let rir = rirs.iter().position(|known| known == rir_name).map(|rir| rir as u8);
        range_objects(&input_path(name), |object| {
            let org = object.get("org").map(str::to_string);
            if let Some(org) = &org {
                let range = (object.family, object.first, object.last);
                whois.org_ranges.entry(org.clone()).or_default().push(range);
            }
            let geofeed = geofeed_url(&object, &url_pattern);
            if let Some(url) = &geofeed
                && geofeed_file(url).exists()
            {
                let (family, first, last) = (object.family, object.first, object.last);
                whois.geofeeds.push(WhoisGeofeed {
                    url: url.clone(),
                    family,
                    first,
                    last,
                    org: org.clone(),
                });
            }
            let family_slot = slot(object.family);
            let leases = &rules.leases;
            let leased = geofeed.is_some_and(|url| {
                leases.geofeeds.iter().any(|host| url.contains(host.as_str()))
            });
            let user = object
                .get("netname")
                .and_then(|name| netname_user(name, &rules.netnames))
                .or_else(|| leased.then(|| leases.class.clone()))
                .or_else(|| descr_user(&object, rules));
            if let Some(user) = user {
                let span = Span { first: object.first, last: object.last, value: user };
                whois.users[family_slot].push(span);
            }
            let minimum = rules.holders.minimum_prefix[&object.family.to_string()];
            let wide = prefix_width(object.family, object.first, object.last) < minimum;
            let routed = lookup(&routes[family_slot], object.first).is_some();
            let delegated =
                lookup(&registry[family_slot], object.first).map(|entry| entry.rir);
            if wide || routed || delegated != rir || rir.is_none() {
                return None::<()>;
            }
            let mut row =
                holder_row(&object, org.as_deref(), &org_names, &rules.regions, text);
            if row.operator.company.is_none() && row.handle.is_none() {
                return None;
            }
            row.operator.abuse_email = org
                .and_then(|org| organisation_abuse.get(&org))
                .and_then(|mail| text.mailbox(mail));
            row.operator.category = holder_category(&row, &rules.categories, text);
            whois.holders.push((row, object.family, object.first, object.last));
            None
        });
    }
    log(&format!(
        "whois: {} holders, {} geofeed references, {} typed netnames",
        whois.holders.len(),
        whois.geofeeds.len(),
        whois.users[0].len() + whois.users[1].len()
    ));
    whois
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

fn holder_row(
    object: &WhoisObject,
    org: Option<&str>,
    org_names: &HashMap<String, String>,
    regions: &[String],
    text: &Text,
) -> NetworkRow {
    let description = object.attributes.iter().find(|(key, _)| key == "descr");
    let company = org
        .and_then(|org| org_names.get(org))
        .or(description.map(|(_, value)| value))
        .and_then(|company| text.company(company));
    let handle = object.get("netname").and_then(|name| text.clean(name));
    let country = object.get("country").map(str::to_uppercase);
    let country = country.filter(|code| code.len() == 2 && !regions.contains(code));
    let operator = Operator { company, country, ..Operator::default() };
    NetworkRow { handle, operator, ..NetworkRow::default() }
}

fn holder_category(
    row: &NetworkRow,
    categories: &Categories,
    text: &Text,
) -> Option<String> {
    let names: Vec<String> = [row.operator.company.clone(), row.handle.clone()]
        .into_iter()
        .flatten()
        .collect();
    domain_category(None, row.operator.abuse_email.as_deref(), categories)
        .or_else(|| keyword_category(&names, categories, text))
}

fn prefix_width(family: usize, first: Address, last: Address) -> u32 {
    let size = last - first;
    bits(family) - (128 - size.leading_zeros())
}

fn strip_prefix_ignoring_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (head, rest) = text.split_at_checked(prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then_some(rest)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::spans::parse_range;

    #[test]
    fn registry_names_without_a_handle_stay_whole() {
        let name = |name: &str, has_handle| {
            let (handle, company, country) = registry_name(name, has_handle);
            [handle, company, country.unwrap_or_default()].join("|")
        };
        assert_eq!(name("Vodafone Limited, GB", false), "|Vodafone Limited|GB");
        assert_eq!(
            name("DTAG Deutsche Telekom AG, DE", true),
            "DTAG|Deutsche Telekom AG|DE"
        );
        assert_eq!(
            name("LVLT-1 - Level 3 Parent, LLC, US", true),
            "LVLT-1|Level 3 Parent, LLC|US"
        );
    }

    #[test]
    fn an_operator_keeps_its_own_country_and_name() {
        let rules: NetworkRules =
            serde_json::from_str(include_str!("../../data/network.json")).unwrap();
        let text = Text::from_rules(include_str!("../../data/text.json"));
        let mut sources = Sources::default();
        let known =
            (String::from("NTL"), Some("Virgin Media".into()), Some("GB".into()), None);
        sources.as2org.insert(5089, known);
        sources
            .asn_names
            .insert(5089, ("NTL".into(), "IDDQD-AS".into(), Some("EU".into())));
        sources.peeringdb.insert(5089, json!({ "org_id": 1 }));
        sources.ipinfo.insert(5089, (None, Some("pm.me".into())));
        let parent = json!({ "country": "NL", "address1": "Boeing Avenue 53" });
        sources.peeringdb_orgs.insert(1, parent);

        let operator = operator_row(5089, &sources, None, &rules, &text).0.operator;
        assert_eq!(operator.company.as_deref(), Some("Virgin Media"));
        assert_eq!(operator.country.as_deref(), Some("GB"));
        assert_eq!((operator.address, operator.website), (None, None));
    }

    #[test]
    fn large_carriers_are_told_from_hosters() {
        let mut sources = Sources::default();
        let carrier =
            Carrier { peeringdb: "NSP".into(), bgptools: "Carrier".into(), cone: 500 };
        for (asn, class, cone) in [(6939, "Carrier", 22093), (20473, "Content", 738)] {
            sources.peeringdb.insert(asn, json!({ "info_type": "NSP" }));
            sources.bgptools.insert(asn, class.into());
            sources.asrank.insert(asn, Rank { cone: Some(cone), ..Rank::default() });
        }
        assert!(sources.is_carrier(6939, &carrier));
        assert!(!sources.is_carrier(20473, &carrier));
    }

    #[test]
    fn names_of_holders_do_not_type_wide_blocks() {
        let rules = include_str!("../../data/network.json");
        let rules: NetworkRules = serde_json::from_str(rules).unwrap();
        let user = |range: &str, descr: &str| {
            let (family, first, last) = parse_range(range).unwrap();
            let attributes = vec![("descr".to_string(), descr.to_string())];
            descr_user(&WhoisObject { family, first, last, attributes }, &rules)
        };
        let softbank = "Japan Nation-wide Network of SoftBank Corp.";
        assert_eq!(user("218.176.0.0 - 218.183.255.255", softbank), None);
        let business = Some("business".to_string());
        assert_eq!(user("192.0.2.0 - 192.0.2.255", "Business Customers"), business);
        let residential = Some("residential".to_string());
        assert_eq!(user("81.128.0.0 - 81.135.255.255", "BT-ADSL"), residential);
    }
}
