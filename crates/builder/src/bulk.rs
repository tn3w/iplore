// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};

use flate2::Compression;
use flate2::write::GzEncoder;
use jiff::Timestamp;
use serde::Serialize;

use crate::Inputs;
use crate::abuse::{Abuse, Record};
use crate::assemble::reserved_spans;
use crate::feeds::{Claims, Meaning};
use crate::fetch::input_path;
use crate::geo::{Geography, Places};
use crate::network::{NetworkRow, Route};
use crate::relations::RELATIONS;
use crate::spans::{
    Address, Families, Span, aligned_blocks, merged_families, minus, pick, prefix_range,
    push_merged, to_ip,
};
use crate::write::{Schema, netset, write_netset};

const FAMILIES: [usize; 2] = [4, 6];
const CRAWLER: &str = "search_engine_spider";

type Ranges = Vec<(usize, Address, Address)>;

struct Owned<'a> {
    network: String,
    provider: &'a str,
    region: &'a str,
}

struct List {
    name: &'static str,
    description: &'static str,
    holds: fn(&Record) -> bool,
}

const LISTS: [List; 6] = [
    List {
        name: "tor",
        description: "Exit nodes of the Tor network.",
        holds: |record| is_service(record, &["tor_exit_node"]),
    },
    List {
        name: "vpn",
        description: "Exit addresses and networks of VPN providers.",
        holds: |record| is_service(record, &["anonymous_vpn"]),
    },
    List {
        name: "proxies",
        description: "Public and residential proxies.",
        holds: |record| is_service(record, &["public_proxy", "residential_proxy"]),
    },
    List {
        name: "relays",
        description: "Private relays such as iCloud Private Relay and Cloudflare WARP.",
        holds: |record| is_service(record, &["private_relay"]),
    },
    List {
        name: "hosting",
        description: "Addresses of servers, clouds and data centres. Not included, as\n\
                      blocking them hurts: content delivery networks, known\n\
                      crawlers and mail services in clouds (Microsoft 365).",
        holds: |record| record.user_type.as_deref() == Some("hosting"),
    },
    List {
        name: "scanners",
        description: "Addresses that scan the internet.",
        holds: |record| record.threat.as_deref() == Some("scanner"),
    },
];

#[derive(Serialize)]
struct NetworkLine<'a> {
    asn: u32,
    handle: Option<&'a str>,
    company: Option<&'a str>,
    category: Option<&'a str>,
    country: Option<&'a str>,
    website: Option<&'a str>,
    abuse_email: Option<&'a str>,
    since: Option<u64>,
    tier: Option<u64>,
    cone: Option<u64>,
    users: Option<u64>,
    risk: Option<f64>,
}

pub fn write(
    inputs: &Inputs,
    places: &Places,
    abuse: &Abuse,
    schema: &Schema,
) -> io::Result<()> {
    let Inputs { networks, claims, geography, .. } = inputs;
    let reserved = reserved_spans(&networks.rules);

    let table = File::create("dist/networks.csv")?;
    write_networks(&networks.rows, &networks.asn_rows, &abuse.network_risk, table)?;
    let routes = GzEncoder::new(create("dist/routes.csv.gz")?, Compression::best());
    let rpki_names = &schema.vocabularies["rpki"];
    write_routes(&networks.announced, &reserved, rpki_names, routes)?.finish()?;
    let mut not_servers = selected(&claims.ranges, |&id| is_relay(claims.meaning(id)));
    widen_relays(&mut not_servers);
    not_servers.extend(selected(&reserved, |_| true));
    let clouds = owned_blocks(claims, &merged_families(not_servers), is_cloud);
    write_clouds(&clouds, File::create("dist/clouds.csv")?)?;
    let crawlers = owned_blocks(claims, &reserved, is_crawler);
    write_owners("crawler", &crawlers, File::create("dist/crawlers.csv")?)?;
    let services = owned_blocks(claims, &reserved, Meaning::is_online_service);
    write_owners("service", &services, File::create("dist/services.csv")?)?;
    let relations = fs::read_to_string(input_path(RELATIONS))?;
    let output = GzEncoder::new(create("dist/relations.csv.gz")?, Compression::best());
    write_relations(&relations, output)?.finish()?;
    let announced = networks.announced.iter().zip(FAMILIES);
    let announced = announced.flat_map(|(spans, family)| {
        spans.iter().map(move |span| (family, span.first, span.last))
    });
    let routed = merged_families(announced.clone().collect());
    let mut known = selected(&networks.registry, |_| true);
    known.extend(announced);
    let known = merged_families(known);
    write_countries(geography, places, &known, &reserved, "dist/countries.tar.gz")?;

    // many people let this list in, so only crawlers whose reports count for nothing
    let crawlers = selected(&claims.ranges, |&id| {
        let meaning = claims.meaning(id);
        meaning.trusted && is_crawler(meaning)
    });
    let description = "Crawlers whose addresses are published by their operator or\n\
                       verified by reverse DNS.";
    let blocks = public_blocks(crawlers, &reserved);
    write_netset("dist/crawlers.netset", "crawlers", description, &blocks)?;

    // nothing can arrive from space that nobody announces
    let hidden = [0, 1].map(|slot| {
        let everything = Span { first: 0, last: Address::MAX, value: () };
        minus(&[everything], &minus(&routed[slot], &reserved[slot]))
    });
    let answers = answers(abuse);
    let output = create("dist/anonymizers.csv.gz")?;
    let mut anonymizers = GzEncoder::new(output, Compression::best());
    write_anonymizers(&answers, &abuse.records, &hidden, &mut anonymizers)?;
    anonymizers.finish()?;
    for List { name, description, holds } in &LISTS {
        let ranges = selected(&answers, |&id| holds(&abuse.records[id as usize]));
        let blocks = public_blocks(ranges, &hidden);
        write_netset(&format!("dist/{name}.netset"), name, description, &blocks)?;
    }
    Ok(())
}

fn create(path: &str) -> io::Result<BufWriter<File>> {
    Ok(BufWriter::new(File::create(path)?))
}

fn is_service(record: &Record, services: &[&str]) -> bool {
    record.service.as_deref().is_some_and(|service| services.contains(&service))
}

fn is_crawler(meaning: &Meaning) -> bool {
    !meaning.weak && meaning.user.as_deref() == Some(CRAWLER)
}

fn is_cloud(meaning: &Meaning) -> bool {
    let is_server = matches!(meaning.user.as_deref(), Some("hosting" | "cdn"));
    is_server && !meaning.weak && meaning.provider.is_some()
}

fn is_relay(meaning: &Meaning) -> bool {
    meaning.service.as_deref() == Some("private_relay")
}

// relays are single /64 in blocks of others, which would cut those into thousands of rows
fn widen_relays(ranges: &mut Ranges) {
    for (family, first, last) in ranges {
        if *family == 6 {
            *first = prefix_range(6, *first, 48).0;
            *last = prefix_range(6, *last, 48).1;
        }
    }
}

fn answers(abuse: &Abuse) -> Families<u32> {
    [0, 1].map(|family_slot| {
        let hosts = abuse.hosts[family_slot].iter();
        let hosts: Vec<Span<u32>> =
            hosts.map(|&(first, value)| Span { first, last: first, value }).collect();
        let mut answers = minus(&abuse.spans[family_slot], &hosts);
        answers.extend(hosts);
        answers
    })
}

fn selected<T>(families: &Families<T>, holds: impl Fn(&T) -> bool) -> Ranges {
    let mut ranges = Vec::new();
    for (family, spans) in FAMILIES.into_iter().zip(families) {
        let held = spans.iter().filter(|span| holds(&span.value));
        ranges.extend(held.map(|span| (family, span.first, span.last)));
    }
    ranges
}

fn public_blocks(ranges: Ranges, reserved: &Families<()>) -> Families<()> {
    let merged = merged_families(ranges);
    [0, 1].map(|family_slot| minus(&merged[family_slot], &reserved[family_slot]))
}

// space that is neither announced nor given out belongs to no country
fn within(blocks: Families<()>, known: &Families<()>) -> Families<()> {
    [0, 1].map(|slot| minus(&blocks[slot], &minus(&blocks[slot], &known[slot])))
}

fn write_networks(
    rows: &[NetworkRow],
    asn_rows: &HashMap<u32, u32>,
    risks: &HashMap<u32, u32>,
    output: impl Write,
) -> io::Result<()> {
    let mut table = csv::Writer::from_writer(output);
    let mut asns: Vec<(u32, u32)> =
        asn_rows.iter().map(|(&asn, &row)| (asn, row)).collect();
    asns.sort_unstable();
    for (asn, index) in asns {
        let row = &rows[index as usize];
        let operator = &row.operator;
        table.serialize(NetworkLine {
            asn,
            handle: row.handle.as_deref(),
            company: operator.company.as_deref(),
            category: operator.category.as_deref(),
            country: operator.country.as_deref(),
            website: operator.website.as_deref(),
            abuse_email: operator.abuse_email.as_deref(),
            since: operator.since,
            tier: operator.tier,
            cone: operator.cone,
            users: row.users,
            risk: risks.get(&index).map(|&percent| f64::from(percent) / 100.0),
        })?;
    }
    table.flush()
}

fn write_routes<W: Write>(
    announced: &Families<Route>,
    reserved: &Families<()>,
    rpki_names: &[String],
    mut output: W,
) -> io::Result<W> {
    writeln!(output, "network,asn,rpki")?;
    for (family_slot, family) in FAMILIES.into_iter().enumerate() {
        let is_public = |route: &&Span<Route>| {
            !reserved[family_slot]
                .iter()
                .any(|block| block.first <= route.last && route.first <= block.last)
        };
        let mut routes: Vec<_> =
            announced[family_slot].iter().filter(is_public).collect();
        let key =
            |route: &&Span<Route>| (route.first, route.value.prefix, route.value.asn);
        routes.sort_by_key(key);
        routes.dedup_by_key(|route| key(route));
        for route in routes {
            let Route { asn, prefix, rpki } = route.value;
            let network = to_ip(family, route.first);
            writeln!(output, "{network}/{prefix},{asn},{}", rpki_names[rpki as usize])?;
        }
    }
    Ok(output)
}

fn owned_blocks<'a>(
    claims: &'a Claims,
    reserved: &Families<()>,
    holds: fn(&Meaning) -> bool,
) -> Vec<Owned<'a>> {
    let mut blocks = Vec::new();
    for (family_slot, family) in FAMILIES.into_iter().enumerate() {
        let ranges = claims.ranges[family_slot].iter();
        let held: Vec<Span<&Meaning>> = ranges
            .map(|span| span.with(claims.meaning(span.value)))
            .filter(|span| holds(span.value))
            .collect();
        let picked = pick(&held, |span| {
            let meaning = span.value;
            let size = span.last - span.first;
            (meaning.yields_to.is_some(), meaning.cloud_region.is_none(), size)
        });
        let mut named = Vec::new();
        for span in picked {
            let meaning = held[span.value].value;
            let value = (meaning.provider.as_deref(), meaning.cloud_region.as_deref());
            push_merged(&mut named, span.first, span.last, value);
        }
        for span in minus(&named, &reserved[family_slot]) {
            let (provider, region) = span.value;
            blocks.extend(cidrs(family, &span).map(|network| Owned {
                network,
                provider: provider.unwrap_or_default(),
                region: region.unwrap_or_default(),
            }));
        }
    }
    blocks
}

fn cidrs<T>(family: usize, span: &Span<T>) -> impl Iterator<Item = String> {
    aligned_blocks(family, span.first, span.last)
        .into_iter()
        .map(move |(start, length)| format!("{}/{length}", to_ip(family, start)))
}

fn write_clouds(blocks: &[Owned], output: impl Write) -> io::Result<()> {
    let mut table = csv::Writer::from_writer(output);
    table.write_record(["network", "provider", "region"])?;
    for Owned { network, provider, region } in blocks {
        table.write_record([network.as_str(), provider, region])?;
    }
    table.flush()
}

fn write_owners(kind: &str, blocks: &[Owned], output: impl Write) -> io::Result<()> {
    let mut table = csv::Writer::from_writer(output);
    table.write_record(["network", kind])?;
    for Owned { network, provider, .. } in blocks {
        table.write_record([network.as_str(), provider])?;
    }
    table.flush()
}

fn write_anonymizers(
    answers: &Families<u32>,
    records: &[Record],
    reserved: &Families<()>,
    output: impl Write,
) -> io::Result<()> {
    let mut table = csv::Writer::from_writer(output);
    table.write_record(["network", "anonymizer", "provider", "evidence"])?;
    for (family_slot, family) in FAMILIES.into_iter().enumerate() {
        let mut spans = answers[family_slot].clone();
        spans.sort_by_key(|span| span.first);
        let mut named = Vec::new();
        for span in spans {
            let record = &records[span.value as usize];
            let Some(service) = record.service.as_deref() else {
                continue;
            };
            let provider = record.provider.as_deref().unwrap_or_default();
            let evidence = record.evidence.as_deref().unwrap_or_default();
            let value = [service, provider, evidence];
            push_merged(&mut named, span.first, span.last, value);
        }
        for span in minus(&named, &reserved[family_slot]) {
            let [service, provider, evidence] = span.value;
            for network in cidrs(family, &span) {
                table.write_record([&network, service, provider, evidence])?;
            }
        }
    }
    table.flush()
}

fn write_relations<W: Write>(relations: &str, mut output: W) -> io::Result<W> {
    writeln!(output, "asn,neighbour,neighbour_is")?;
    for line in relations.lines() {
        if let Some(pair) = line.strip_suffix("|-1") {
            writeln!(output, "{},customer", pair.replace('|', ","))?;
        } else if let Some(pair) = line.strip_suffix("|0") {
            writeln!(output, "{},peer", pair.replace('|', ","))?;
        }
    }
    Ok(output)
}

fn write_countries(
    geography: &Geography,
    places: &Places,
    known: &Families<()>,
    reserved: &Families<()>,
    path: &str,
) -> io::Result<()> {
    let mut countries: BTreeMap<&str, Ranges> = BTreeMap::new();
    for (family, spans) in FAMILIES.into_iter().zip(&places.exact) {
        for span in spans {
            let country = places.points[span.value as usize].country;
            let code = places.country_codes[country as usize].as_str();
            let ranges = countries.entry(code).or_default();
            ranges.push((family, span.first, span.last));
        }
    }

    let output = GzEncoder::new(create(path)?, Compression::best());
    let mut archive = tar::Builder::new(output);
    for (code, ranges) in countries {
        let Some(country) = geography.countries.get(code) else {
            continue;
        };
        let blocks = within(public_blocks(ranges, reserved), known);
        if blocks.iter().all(Vec::is_empty) {
            continue;
        }
        let title = format!("country {code}");
        let text = netset(&title, &format!("Addresses in {}.", country.name), &blocks);
        let mut header = tar::Header::new_gnu();
        header.set_size(text.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(Timestamp::now().as_second() as u64);
        let name = format!("{}.netset", code.to_lowercase());
        archive.append_data(&mut header, name, text.as_bytes())?;
    }
    archive.into_inner()?.finish()?.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::Operator;
    use crate::spans::parse_range;

    fn blocks(ranges: &[&str]) -> Families<()> {
        merged_families(ranges.iter().filter_map(|range| parse_range(range)).collect())
    }

    fn entries(text: &str) -> Vec<&str> {
        text.lines().filter(|line| !line.starts_with('#')).collect()
    }

    #[test]
    fn neighbours_become_one_block_without_reserved_space() {
        let ranges = ["2a00::/33", "8.0.0.0/24", "2a00:0:8000::/33", "8.0.1.0/24"];
        let ranges = [&ranges[..], &["9.255.255.254-10.0.0.9"]].concat();
        let ranges = ranges.iter().filter_map(|range| parse_range(range)).collect();

        let public = public_blocks(ranges, &blocks(&["10.0.0.0/8"]));

        let text = netset("test", "First line.\nSecond line.", &public);
        assert_eq!(entries(&text), ["8.0.0.0/23", "9.255.255.254/31", "2a00::/32"]);
        assert!(text.starts_with("#\n# iplore test\n#\n# First line.\n# Second line.\n"));
        assert!(text.contains("# Entries: 3\n# IPv4 addresses: 514\n"));
    }

    #[test]
    fn countries_hold_known_space_and_relays_whole_blocks() {
        let kept = within(blocks(&["8.0.0.0-9.255.255.255"]), &blocks(&["9.0.0.0/8"]));
        let ranges =
            |held: &Families<()>| held[0].iter().map(Span::range).collect::<Vec<_>>();
        assert_eq!(ranges(&kept), ranges(&blocks(&["9.0.0.0/8"])));

        let mut relays = vec![parse_range("2a02:26f7:1:2::/64").unwrap()];
        widen_relays(&mut relays);
        assert_eq!(relays, [parse_range("2a02:26f7:1::/48").unwrap()]);
    }

    #[test]
    fn a_host_replaces_the_answer_of_its_range() {
        let range = Span { first: 0, last: 3, value: 0 };
        let abuse = Abuse {
            records: Vec::new(),
            spans: [vec![range.clone()], vec![range]],
            hosts: [vec![(1, 7)], Vec::new()],
            network_risk: HashMap::new(),
            blocklist: Families::default(),
        };
        let answers = answers(&abuse);

        assert_eq!(selected(&answers, |&id| id == 7), [(4, 1, 1)]);
        assert_eq!(selected(&answers, |&id| id == 0), [(4, 0, 0), (4, 2, 3), (6, 0, 3)]);
    }

    #[test]
    fn network_cells_are_quoted() {
        let operator = Operator {
            company: Some("Example \"Net\", Inc.".into()),
            ..Operator::default()
        };
        let row = NetworkRow { asn: Some(9), operator, ..NetworkRow::default() };
        let networks = [(9, 0), (10, 1)].into();
        let rows = [row, NetworkRow { asn: Some(10), ..NetworkRow::default() }];
        let mut output = Vec::new();

        write_networks(&rows, &networks, &HashMap::from([(0, 17)]), &mut output).unwrap();

        let expected = "asn,handle,company,category,country,website,abuse_email,since,\
                        tier,cone,users,risk\n\
                        9,,\"Example \"\"Net\"\", Inc.\",,,,,,,,,0.17\n\
                        10,,,,,,,,,,,\n";
        assert_eq!(String::from_utf8(output).unwrap(), expected);
    }

    #[test]
    fn routes_are_sorted_with_every_origin() {
        let route = |cidr: &str, asn, rpki| {
            let (_, first, last) = parse_range(cidr).unwrap();
            let prefix = cidr.split_once('/').unwrap().1.parse().unwrap();
            Span { first, last, value: Route { asn, prefix, rpki } }
        };
        let announced = [
            vec![
                route("9.0.0.0/24", 2, 0),
                route("9.0.0.0/24", 1, 1),
                route("9.0.0.0/24", 1, 1),
                route("9.0.0.0/16", 3, 2),
                route("10.1.0.0/16", 4, 0),
            ],
            vec![route("2a00::/32", 5, 1)],
        ];
        let names = ["unknown", "valid", "invalid"].map(String::from);
        let reserved = blocks(&["10.0.0.0/8"]);

        let output = write_routes(&announced, &reserved, &names, Vec::new()).unwrap();

        let expected = "network,asn,rpki\n9.0.0.0/16,3,invalid\n9.0.0.0/24,1,valid\n\
                        9.0.0.0/24,2,unknown\n2a00::/32,5,valid\n";
        assert_eq!(String::from_utf8(output).unwrap(), expected);
    }

    #[test]
    fn a_cloud_range_with_a_region_comes_first() {
        let mut claims = Claims::default();
        let mut claim = |cidr: &str, region: Option<&str>, user: &str| {
            let (_, first, last) = parse_range(cidr).unwrap();
            let value = claims.meanings.id(&Meaning {
                provider: Some("Cloud, Inc.".into()),
                cloud_region: region.map(str::to_string),
                user: Some(user.into()),
                ..Meaning::default()
            });
            claims.ranges[0].push(Span { first, last, value });
        };
        claim("9.0.0.0/23", Some("one"), "hosting");
        claim("9.0.0.0/24", None, "hosting");
        claim("9.0.2.0/24", None, "cdn");
        claim("9.0.3.0/24", None, "content");
        let mut output = Vec::new();

        let clouds = owned_blocks(&claims, &Families::default(), is_cloud);
        write_clouds(&clouds, &mut output).unwrap();

        let expected = "network,provider,region\n9.0.0.0/23,\"Cloud, Inc.\",one\n\
                        9.0.2.0/24,\"Cloud, Inc.\",\n";
        assert_eq!(String::from_utf8(output).unwrap(), expected);
    }

    #[test]
    fn ranges_name_their_service() {
        let mut claims = Claims::default();
        let mut claim = |cidr: &str, user: &str, threat: Option<&str>| {
            let (_, first, last) = parse_range(cidr).unwrap();
            let value = claims.meanings.id(&Meaning {
                provider: Some("Mailer".into()),
                user: Some(user.into()),
                threat: threat.map(str::to_string),
                ..Meaning::default()
            });
            claims.ranges[0].push(Span { first, last, value });
        };
        claim("9.0.0.0/24", "content", None);
        claim("9.0.1.0/24", "business", None);
        claim("9.0.2.0/24", "hosting", None);
        claim("9.0.3.0/24", "content", Some("scanner"));
        let mut output = Vec::new();

        let services =
            owned_blocks(&claims, &Families::default(), Meaning::is_online_service);
        write_owners("service", &services, &mut output).unwrap();

        let expected = "network,service\n9.0.0.0/23,Mailer\n";
        assert_eq!(String::from_utf8(output).unwrap(), expected);
    }

    #[test]
    fn anonymizers_name_provider_and_evidence() {
        let vpn = Record {
            service: Some("anonymous_vpn".into()),
            provider: Some("Example VPN".into()),
            evidence: Some("published".into()),
            ..Record::default()
        };
        let records = [vpn, Record::default()];
        let span = |first, last, value| Span { first, last, value };
        let answers = [vec![span(2, 3, 0), span(4, 9, 1), span(0, 1, 0)], Vec::new()];
        let mut output = Vec::new();

        write_anonymizers(&answers, &records, &Families::default(), &mut output).unwrap();

        let expected = "network,anonymizer,provider,evidence\n\
                        0.0.0.0/30,anonymous_vpn,Example VPN,published\n";
        assert_eq!(String::from_utf8(output).unwrap(), expected);
    }

    #[test]
    fn relations_tell_customers_from_peers() {
        let output = write_relations("1|2|-1\n1|3|0\n", Vec::new()).unwrap();

        let expected = "asn,neighbour,neighbour_is\n1,2,customer\n1,3,peer\n";
        assert_eq!(String::from_utf8(output).unwrap(), expected);
    }
}
