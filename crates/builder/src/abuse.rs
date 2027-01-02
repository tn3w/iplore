// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Deserialize;

use crate::feeds::{Claims, Meaning, per_mille};
use crate::interner::Interner;
use crate::network::Networks;
use crate::spans::{Address, Families, Span, bits, push_merged, slot, sweep};
use crate::text::Text;
use crate::{load_json, log};

#[derive(Deserialize)]
struct Trusted {
    accepted_evidence: Vec<String>,
}

#[derive(Deserialize)]
struct NetworkRating {
    v6_unit_bits: u32,
    minimum: f64,
}

#[derive(Deserialize)]
struct BlocklistRules {
    minimum_risk: f64,
}

#[derive(Deserialize)]
struct Inference {
    evidence: String,
    /// Brands of every service, each with the words a network of it is named by.
    services: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    flags: BTreeMap<String, Vec<String>>,
    flag_asns: BTreeMap<String, Vec<u32>>,
    neighbors: Neighbors,
}

#[derive(Deserialize)]
struct Neighbors {
    service: String,
    minimum: u128,
}

#[derive(Deserialize)]
struct Neighborhood {
    prefix: HashMap<String, u32>,
    risk_by_count: Vec<(u32, f64)>,
}

#[derive(Deserialize)]
struct Hosting {
    category: String,
    neighborhood: Neighborhood,
}

#[derive(Deserialize)]
struct Scoring {
    freshness: Vec<(u32, f64)>,
    service_risk: HashMap<String, f64>,
    evidence_weight: HashMap<String, f64>,
    service_order: Vec<String>,
    trusted: Trusted,
    network: NetworkRating,
    risk_cap: f64,
    blocklist: BlocklistRules,
    inference: Inference,
    hosting: Hosting,
}

impl Scoring {
    fn unit(&self, family_slot: usize) -> u32 {
        if family_slot == slot(4) { 0 } else { self.network.v6_unit_bits }
    }

    fn size(&self, family_slot: usize, first: Address, last: Address) -> f64 {
        ((last - first) as f64 + 1.0) / 2f64.powi(self.unit(family_slot) as i32)
    }
}

const NEIGHBORHOOD: &str = "neighborhood";
const SCANNER: &str = "scanner";
const TOR: &str = "Tor";

#[derive(Clone, PartialEq, Eq, Hash, Default, Debug)]
pub struct Record {
    pub risk: Option<u32>,
    pub threat: Option<String>,
    pub reports: Option<u32>,
    pub last_seen_days: Option<u32>,
    pub service: Option<String>,
    pub evidence: Option<String>,
    pub provider: Option<String>,
    pub cloud_region: Option<String>,
    pub user_type: Option<String>,
    pub flags: u64,
}

pub struct Abuse {
    pub records: Vec<Record>,
    pub spans: Families<u32>,
    pub hosts: [Vec<(Address, u32)>; 2],
    pub network_risk: HashMap<u32, u32>,
    pub blocklist: Families<()>,
}

#[derive(Clone, Copy)]
struct Active<'a> {
    meaning: &'a Meaning,
    size: Address,
    baseline: bool,
}

struct Rater<'a> {
    scoring: &'a Scoring,
    flags: Vec<String>,
}

impl Rater<'_> {
    fn strength(
        &self,
        claim: &Active,
    ) -> (bool, u32, usize, bool, std::cmp::Reverse<u32>, Address, String) {
        let order = &self.scoring.service_order;
        let meaning = claim.meaning;
        let evidence = meaning.evidence.as_ref();
        let weight = evidence.and_then(|e| self.scoring.evidence_weight.get(e)).copied();
        let doubt = per_mille(1.0 - weight.unwrap_or(0.0));
        let service = meaning.service.as_ref();
        let rank =
            service.and_then(|service| order.iter().position(|item| item == service));
        (
            meaning.weak,
            doubt,
            rank.unwrap_or(order.len()),
            claim.baseline,
            std::cmp::Reverse(meaning.quality),
            claim.size,
            meaning.feed.clone(),
        )
    }

    fn accepted(&self, claim: &Active, is_shared: bool) -> bool {
        let accepted = &self.scoring.trusted.accepted_evidence;
        !is_shared || claim.meaning.evidence.as_ref().is_none_or(|e| accepted.contains(e))
    }

    fn is_published_service(&self, claim: &Active) -> bool {
        let accepted = &self.scoring.trusted.accepted_evidence;
        claim.meaning.service.is_some()
            && claim.meaning.evidence.as_ref().is_some_and(|e| accepted.contains(e))
    }

    fn service_floor(&self, claim: &Active) -> f64 {
        let meaning = claim.meaning;
        let worth =
            meaning.service.as_ref().and_then(|s| self.scoring.service_risk.get(s));
        let evidence = meaning.evidence.as_ref();
        let weight = evidence.and_then(|e| self.scoring.evidence_weight.get(e));
        let quality = f64::from(meaning.quality) / 1000.0;
        worth.copied().unwrap_or(0.0) * weight.copied().unwrap_or(0.0) * quality
    }

    fn snap_days(&self, window: u32) -> u32 {
        let days = self.scoring.freshness.iter().map(|(days, _)| *days);
        let last = self.scoring.freshness.last().map_or(window, |(days, _)| *days);
        days.clone().find(|&days| days >= window).unwrap_or(last)
    }

    fn rate(&self, claims: &[Active], category: Option<&String>) -> (Record, f64) {
        let mut claims = without_yielding(claims);
        claims.retain(|it| {
            it.meaning.not_in.is_none() || it.meaning.not_in.as_ref() != category
        });
        let claims = &claims;
        let trusted = claims.iter().any(|claim| claim.meaning.trusted);
        // lists take scanners and inner Tor relays for the VPNs and proxies they are not
        let is_known = |claim: &Active| {
            let provider = claim.meaning.provider.as_deref();
            is_known_scanner(claim.meaning) || provider == Some(TOR)
        };
        let shared = is_shared(claims) || claims.iter().any(is_known);
        let usable = || claims.iter().filter(move |claim| self.accepted(claim, shared));
        let service = usable()
            .filter(|claim| claim.meaning.service.is_some())
            .min_by_key(|claim| self.strength(claim));
        let named = usable().filter(|claim| claim.meaning.provider.is_some());
        let provider = named.min_by_key(|claim| {
            let hides_visitors = self.is_published_service(claim);
            let order = (!hides_visitors, !claim.meaning.trusted);
            (order, self.strength(claim))
        });
        let own = || claims.iter().filter(|claim| !claim.baseline);
        // clouds publish smaller ranges than the crawlers in them, which would win
        let is_crawled =
            own().any(|claim| claim.meaning.trusted && claim.meaning.is_crawler());
        let is_server = |claim: &Active| claim.meaning.user.as_deref() == Some("hosting");
        let user = own()
            .filter(|claim| claim.meaning.user.is_some())
            .filter(|claim| !(is_crawled && is_server(claim)))
            .min_by_key(|claim| {
                let meaning = claim.meaning;
                let is_unnamed = meaning.provider.is_none();
                (
                    meaning.weak,
                    is_unnamed,
                    claim.size,
                    !meaning.trusted,
                    meaning.feed.clone(),
                )
            });
        let located = claims.iter().filter(|claim| claim.meaning.cloud_region.is_some());
        let located = located.min_by_key(|claim| claim.size);
        let mut record = Record {
            service: service.and_then(|claim| claim.meaning.service.clone()),
            evidence: service.and_then(|claim| claim.meaning.evidence.clone()),
            provider: provider.and_then(|claim| claim.meaning.provider.clone()),
            cloud_region: located.and_then(|claim| claim.meaning.cloud_region.clone()),
            user_type: user
                .and_then(|claim| claim.meaning.user.clone())
                .or_else(|| category.cloned()),
            ..Record::default()
        };
        for flag in claims.iter().flat_map(|claim| &claim.meaning.flags) {
            let bit = self.flags.iter().position(|known| known == flag);
            record.flags |= bit.map_or(0, |bit| 1 << bit);
        }
        let is_believed = |claim: &&Active| !trusted || claim.meaning.risk == 0;
        let own: Vec<&Active> = own().filter(is_believed).collect();
        let own_service = service.filter(|claim| !claim.baseline);
        let risk = self.risk(&own, own_service);
        if risk <= 0.0 {
            return (record, 0.0);
        }
        let risky = || own.iter().filter(|claim| claim.meaning.risk > 0);
        let groups = risky().map(|claim| claim.meaning.group.as_str());
        let reports: HashSet<&str> =
            groups.filter(|group| *group != NEIGHBORHOOD).collect();
        let strongest = risky()
            .filter(|claim| claim.meaning.threat.is_some())
            .max_by_key(|claim| (is_known_scanner(claim.meaning), claim.meaning.risk));
        let windows = own
            .iter()
            .filter(|claim| claim.meaning.risk > 0 || claim.meaning.service.is_some());
        let percent = (risk.min(self.scoring.risk_cap) * 100.0).round() as u32;
        record.risk = (percent > 0).then_some(percent);
        record.threat = strongest.and_then(|claim| claim.meaning.threat.clone());
        record.reports = (!reports.is_empty()).then_some(reports.len() as u32);
        let window = windows.filter_map(|claim| claim.meaning.window).min();
        record.last_seen_days = window.map(|window| self.snap_days(window));
        (record, risk)
    }

    fn risk(&self, own: &[&Active], service: Option<&Active>) -> f64 {
        let mut groups: BTreeMap<&str, f64> = BTreeMap::new();
        for claim in own {
            let risk = f64::from(claim.meaning.risk) / 1000.0;
            let entry = groups.entry(claim.meaning.group.as_str()).or_default();
            *entry = entry.max(risk);
        }
        let combined = 1.0 - groups.values().map(|risk| 1.0 - risk).product::<f64>();
        combined.max(service.map_or(0.0, |claim| self.service_floor(claim)))
    }

    fn blocklisted(&self, own: &[Active], risk: f64) -> bool {
        !is_shared(&without_yielding(own)) && risk >= self.scoring.blocklist.minimum_risk
    }
}

fn is_shared(claims: &[Active]) -> bool {
    let mut meanings = claims.iter().map(|claim| claim.meaning);
    meanings
        .any(|meaning| meaning.trusted || meaning.shared || meaning.is_online_service())
}

fn is_known_scanner(meaning: &Meaning) -> bool {
    meaning.provider.is_some() && meaning.threat.as_deref() == Some(SCANNER)
}

fn without_yielding<'a>(claims: &[Active<'a>]) -> Vec<Active<'a>> {
    let names = |provider: &String| {
        claims.iter().any(|claim| claim.meaning.provider.as_ref() == Some(provider))
    };
    let yields = |claim: &Active| claim.meaning.yields_to.as_ref().is_some_and(names);
    claims.iter().copied().filter(|claim| !yields(claim)).collect()
}

fn inferred_meaning(scoring: &Scoring, feed: String, service: Option<&str>) -> Meaning {
    Meaning {
        feed,
        service: service.map(str::to_string),
        evidence: service.map(|_| scoring.inference.evidence.clone()),
        quality: per_mille(1.0),
        weak: true,
        ..Meaning::default()
    }
}

type Baselines = (Vec<Meaning>, HashMap<u32, Vec<u32>>);

fn baselines(
    claims: &Claims,
    networks: &Networks,
    text: &Text,
    scoring: &Scoring,
) -> Baselines {
    let inference = &scoring.inference;
    let mut meanings: Vec<Meaning> = claims.meanings.list.clone();
    let mut by_row: HashMap<u32, Vec<u32>> = HashMap::new();
    for &(asn, meaning) in &claims.asns {
        if let Some(&row) = networks.asn_rows.get(&asn) {
            by_row.entry(row).or_default().push(meaning);
        }
    }
    let fold_all =
        |names: &Vec<String>| names.iter().map(|name| text.fold(name)).collect();
    let services: Vec<(&String, &String, Vec<String>)> = inference
        .services
        .iter()
        .flat_map(|(service, brands)| {
            let brands = brands.iter();
            brands.map(move |(brand, names)| (service, brand, fold_all(names)))
        })
        .collect();
    let flags: Vec<(&String, Vec<String>)> =
        inference.flags.iter().map(|(flag, names)| (flag, fold_all(names))).collect();
    for (&asn, &row) in &networks.asn_rows {
        let network = &networks.rows[row as usize];
        let names = [network.handle.as_deref(), network.operator.company.as_deref()];
        let haystack =
            text.fold(&names.into_iter().flatten().collect::<Vec<_>>().join(" | "));
        let matches = |needles: &[String]| {
            needles.iter().any(|needle| text.contains_word(&haystack, needle))
        };
        let mut push = |meaning: Meaning| {
            meanings.push(meaning);
            by_row.entry(row).or_default().push(meanings.len() as u32 - 1);
        };
        for (service, brand, needles) in &services {
            if matches(needles) {
                let feed = format!("inferred:{service}");
                let mut meaning = inferred_meaning(scoring, feed, Some(service));
                meaning.provider = Some(brand.to_string());
                push(meaning);
            }
        }
        for (flag, needles) in &flags {
            let listed =
                inference.flag_asns.get(*flag).is_some_and(|asns| asns.contains(&asn));
            if listed || matches(needles) {
                let mut meaning =
                    inferred_meaning(scoring, format!("inferred:{flag}"), None);
                meaning.flags = vec![flag.to_string()];
                push(meaning);
            }
        }
    }
    (meanings, by_row)
}

fn reverse_claims(networks: &Networks, meanings: &mut Vec<Meaning>) -> Families<u32> {
    let mut ids: HashMap<&str, u32> = HashMap::new();
    networks.reverse_users.each_ref().map(|spans| {
        spans
            .iter()
            .map(|span| {
                let id = *ids.entry(&span.value).or_insert_with(|| {
                    meanings.push(Meaning {
                        feed: format!("reverse:{}", span.value),
                        user: Some(span.value.clone()),
                        quality: per_mille(1.0),
                        weak: true,
                        ..Meaning::default()
                    });
                    meanings.len() as u32 - 1
                });
                span.with(id)
            })
            .collect()
    })
}

fn neighborhoods(
    claims: &Claims,
    meanings: &mut Vec<Meaning>,
    scoring: &Scoring,
) -> Families<u32> {
    let rules = &scoring.hosting.neighborhood;
    let mut tiers: Vec<(u32, u32)> = Vec::new();
    for &(count, risk) in &rules.risk_by_count {
        meanings.push(Meaning {
            feed: NEIGHBORHOOD.to_string(),
            group: NEIGHBORHOOD.to_string(),
            risk: per_mille(risk),
            quality: per_mille(1.0),
            ..Meaning::default()
        });
        tiers.push((count, meanings.len() as u32 - 1));
    }
    std::array::from_fn(|family_slot| {
        let family = [4, 6][family_slot];
        let unit = scoring.unit(family_slot);
        let shift = bits(family) - rules.prefix[&family.to_string()];
        let listed = claims.ranges[family_slot].iter().filter(|span| {
            let meaning = claims.meaning(span.value);
            meaning.risk > 0
                && !meaning.trusted
                && span.first >> unit == span.last >> unit
        });
        let mut units: Vec<(Address, Address)> =
            listed.map(|span| (span.first >> shift, span.first >> unit)).collect();
        units.sort_unstable();
        units.dedup();
        let mut counts: BTreeMap<Address, u32> = BTreeMap::new();
        for (block, _) in units {
            *counts.entry(block).or_default() += 1;
        }
        let blocks = counts.into_iter().filter_map(|(block, count)| {
            let (_, id) = tiers.iter().rev().find(|(minimum, _)| count >= *minimum)?;
            let first = block << shift;
            Some(Span { first, last: first | ((1 << shift) - 1), value: *id })
        });
        blocks.collect()
    })
}

struct Collector<'a> {
    networks: &'a Networks,
    hosting: &'a String,
    records: Interner<Record>,
    spans: Families<u32>,
    hosts: [Vec<(Address, u32)>; 2],
    blocklist: Families<()>,
    reported: [HashMap<u32, f64>; 2],
}

pub fn build(
    claims: &Claims,
    networks: &Networks,
    text: &Text,
    flags: Vec<String>,
) -> Abuse {
    let scoring: Scoring = load_json("scoring.json");
    let rater = Rater { scoring: &scoring, flags };
    let (mut meanings, baseline) = baselines(claims, networks, text, &scoring);
    let claimed = without_guessed_brands(claims, &mut meanings, &scoring.inference);
    let nearby = neighborhoods(claims, &mut meanings, &scoring);
    let reversed = reverse_claims(networks, &mut meanings);
    let mut collector = Collector {
        networks,
        hosting: &scoring.hosting.category,
        records: Interner::default(),
        spans: Default::default(),
        hosts: Default::default(),
        blocklist: Default::default(),
        reported: Default::default(),
    };
    for (family_slot, (named, nearby)) in reversed.into_iter().zip(nearby).enumerate() {
        let claim_spans = [claimed[family_slot].clone(), named, nearby].concat();
        let network_spans = &networks.spans[family_slot];
        let ranges = claim_spans.iter().map(Span::range);
        let ranges: Vec<(Address, Address)> =
            ranges.chain(network_spans.iter().map(Span::range)).collect();
        sweep(&ranges, |first, last, active| {
            let mut own: Vec<Active> = Vec::new();
            let mut network = None;
            let mut is_announced = false;
            for &index in active {
                let Some(span) = claim_spans.get(index) else {
                    let span = &network_spans[index - claim_spans.len()].value;
                    network = Some(span.network);
                    is_announced = span.rpki.is_some();
                    continue;
                };
                let meaning = &meanings[span.value as usize];
                own.push(Active {
                    meaning,
                    size: span.last - span.first,
                    baseline: false,
                });
            }
            let base = network.and_then(|row| baseline.get(&row)).into_iter().flatten();
            // nobody reaches a VPN through addresses without a route
            let base = base
                .filter(|&&id| is_announced || meanings[id as usize].service.is_none());
            let base: Vec<Active> = base
                .map(|&id| Active {
                    meaning: &meanings[id as usize],
                    size: Address::MAX,
                    baseline: true,
                })
                .collect();
            let segment = Segment { family_slot, first, last, network };
            collector.record(&rater, &segment, &own, &base);
        });
    }
    let rules = &scoring.inference.neighbors;
    let brands = meanings.iter().filter(|it| it.service.as_ref() == Some(&rules.service));
    let brands: HashSet<&String> = brands.filter_map(|it| it.provider.as_ref()).collect();
    let Collector { records, spans, hosts, .. } = &mut collector;
    name_by_neighbors(records, &mut spans[0], &mut hosts[0], &brands, rules);
    let network_risk =
        network_risks(claims, networks, &scoring, &collector.reported, &meanings);
    log(&format!(
        "abuse: {} records, spans v4 {} v6 {}, hosts v4 {} v6 {}",
        collector.records.list.len(),
        collector.spans[0].len(),
        collector.spans[1].len(),
        collector.hosts[0].len(),
        collector.hosts[1].len()
    ));
    Abuse {
        records: collector.records.list,
        spans: collector.spans,
        hosts: collector.hosts,
        network_risk,
        blocklist: collector.blocklist,
    }
}

const BLOCK_BITS: u32 = 8;

/// A list of ProtonVPN names whole blocks, which also hold servers of other brands in
/// some data centers. Only the brand of single servers is certain there.
fn without_guessed_brands(
    claims: &Claims,
    meanings: &mut Vec<Meaning>,
    inference: &Inference,
) -> Families<u32> {
    let mut ranges = claims.ranges.clone();
    let spans = &mut ranges[0];
    let brand = |span: &Span<u32>| {
        let meaning = claims.meaning(span.value);
        let is_named = meaning.service.as_ref() == Some(&inference.neighbors.service);
        meaning.provider.as_ref().filter(|_| is_named)
    };
    let is_block = |span: &Span<u32>| span.last - span.first == (1 << BLOCK_BITS) - 1;
    let mut brands: HashMap<Address, HashSet<&String>> = HashMap::new();
    for span in spans.iter().filter(|span| span.last - span.first < 16) {
        let found = brand(span).into_iter();
        found.for_each(|it| {
            _ = brands.entry(span.first >> BLOCK_BITS).or_default().insert(it)
        });
    }
    let mut nameless: HashMap<u32, u32> = HashMap::new();
    for span in spans.iter_mut().filter(|span| is_block(span)) {
        let others = brands.get(&(span.first >> BLOCK_BITS));
        let is_shared = brand(span)
            .is_some_and(|own| others.is_some_and(|all| all.iter().any(|it| *it != own)));
        if is_shared {
            span.value = *nameless.entry(span.value).or_insert_with(|| {
                let meaning = claims.meaning(span.value).clone();
                meanings.push(Meaning { provider: None, ..meaning });
                meanings.len() as u32 - 1
            });
        }
    }
    ranges
}

/// A service without a brand, or only with its hosting provider, has the brand of its
/// neighbours in the /24 if they all share one.
fn name_by_neighbors(
    records: &mut Interner<Record>,
    spans: &mut Vec<Span<u32>>,
    hosts: &mut [(Address, u32)],
    brands: &HashSet<&String>,
    rules: &Neighbors,
) {
    let mut blocks: BTreeMap<Address, (String, u128, bool)> = BTreeMap::new();
    let single = hosts.iter().map(|&(address, id)| (address, address, id));
    let ranges = spans.iter().map(|span| (span.first, span.last, span.value));
    for (first, last, id) in ranges.chain(single) {
        let record = &records.list[id as usize];
        let brand = record.provider.as_ref().filter(|name| brands.contains(name));
        let is_small = last - first < 16;
        let Some(brand) = brand.filter(|_| is_small && rules.fits(record)) else {
            continue;
        };
        let entry = blocks.entry(first >> BLOCK_BITS);
        let entry = entry.or_insert_with(|| (brand.clone(), 0, true));
        entry.1 += last - first + 1;
        entry.2 &= entry.0 == *brand;
    }
    blocks.retain(|_, (_, count, is_one)| *is_one && *count >= rules.minimum);

    let mut named = |id: u32, block: Address| {
        let record = &records.list[id as usize];
        let is_named = |name| brands.contains(name) || record.cloud_region.is_some();
        if record.provider.as_ref().is_some_and(is_named) || !rules.fits(record) {
            return id;
        }
        let Some((brand, ..)) = blocks.get(&block) else { return id };
        let record = Record { provider: Some(brand.clone()), ..record.clone() };
        records.id(&record)
    };
    for (address, id) in hosts {
        *id = named(*id, *address >> BLOCK_BITS);
    }
    let mut output = Vec::with_capacity(spans.len());
    for Span { first, last, value } in spans.drain(..) {
        for block in first >> BLOCK_BITS..=last >> BLOCK_BITS {
            let start = first.max(block << BLOCK_BITS);
            let end = last.min((block << BLOCK_BITS) | 0xff);
            push_merged(&mut output, start, end, named(value, block));
        }
    }
    *spans = output;
}

impl Neighbors {
    fn fits(&self, record: &Record) -> bool {
        record.service.as_ref() == Some(&self.service)
    }
}

struct Segment {
    family_slot: usize,
    first: Address,
    last: Address,
    network: Option<u32>,
}

impl Collector<'_> {
    fn id(&mut self, record: &Record) -> Option<u32> {
        (*record != Record::default()).then(|| self.records.id(record))
    }

    fn record(
        &mut self,
        rater: &Rater,
        segment: &Segment,
        own: &[Active],
        base: &[Active],
    ) {
        let Segment { family_slot, first, last, network } = *segment;
        let nearby = |claim: &Active| claim.meaning.feed == NEIGHBORHOOD;
        let listed = own.iter().any(|claim| {
            !nearby(claim) && (claim.meaning.risk > 0 || claim.meaning.service.is_some())
        });
        let row = network.map(|row| &self.networks.rows[row as usize]);
        let category = row.and_then(|row| row.operator.category.as_ref());
        let hosting = category == Some(self.hosting);
        let filled = hosting && !listed && own.iter().any(nearby);
        let own: Vec<Active> =
            own.iter().copied().filter(|claim| filled || !nearby(claim)).collect();
        let own = own.as_slice();
        let host = first == last && own.iter().any(|claim| claim.size == 0);
        let ranged = own.iter().filter(|claim| claim.size > 0 || !host);
        let range_claims: Vec<Active> = ranged.chain(base).copied().collect();
        let (range_record, mut risk) = rater.rate(&range_claims, category);
        if let Some(id) = self.id(&range_record) {
            push_merged(&mut self.spans[family_slot], first, last, id);
        }
        if host {
            let all: Vec<Active> = own.iter().chain(base).copied().collect();
            let (host_record, host_risk) = rater.rate(&all, category);
            risk = host_risk;
            if host_record != range_record
                && let Some(id) = self.id(&host_record)
            {
                self.hosts[family_slot].push((first, id));
            }
        }
        if rater.blocklisted(own, risk) {
            push_merged(&mut self.blocklist[family_slot], first, last, ());
        }
        if let Some(network) = network.filter(|_| risk > 0.0 && !filled) {
            let size = rater.scoring.size(family_slot, first, last);
            *self.reported[family_slot].entry(network).or_default() += risk * size;
        }
    }
}

fn network_risks(
    claims: &Claims,
    networks: &Networks,
    scoring: &Scoring,
    reported: &[HashMap<u32, f64>; 2],
    meanings: &[Meaning],
) -> HashMap<u32, u32> {
    let mut announced: [HashMap<u32, f64>; 2] = Default::default();
    for (family_slot, family) in networks.spans.iter().enumerate() {
        for span in family.iter().filter(|span| span.value.rpki.is_some()) {
            let size = scoring.size(family_slot, span.first, span.last);
            *announced[family_slot].entry(span.value.network).or_default() += size;
        }
    }
    let mut own_feeds: HashMap<u32, Vec<f64>> = HashMap::new();
    for &(asn, meaning) in &claims.asns {
        let risk = meanings[meaning as usize].risk;
        if let (Some(&row), true) = (networks.asn_rows.get(&asn), risk > 0) {
            own_feeds.entry(row).or_default().push(f64::from(risk) / 1000.0);
        }
    }
    let mut rows: Vec<u32> = own_feeds.keys().copied().collect();
    rows.extend(reported.iter().flat_map(|family| family.keys().copied()));
    rows.sort_unstable();
    rows.dedup();
    let share = |row: u32, family_slot: usize| {
        let total = announced[family_slot].get(&row).copied().unwrap_or(0.0);
        let mass = reported[family_slot].get(&row).copied().unwrap_or(0.0);
        if total > 0.0 { (mass / total).min(1.0).sqrt() } else { 0.0 }
    };
    let mut risks = HashMap::new();
    for row in rows {
        let worst = share(row, 0).max(share(row, 1));
        let feeds = own_feeds.get(&row).into_iter().flatten();
        let risk =
            1.0 - feeds.chain([worst].iter()).map(|risk| 1.0 - risk).product::<f64>();
        if risk >= scoring.network.minimum {
            let percent = (risk.min(scoring.risk_cap) * 100.0).round().max(1.0) as u32;
            risks.insert(row, percent);
        }
    }
    risks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rated(meanings: &[Meaning]) -> Record {
        let claims = meanings.iter();
        rated_claims(claims.map(|meaning| Active { meaning, size: 0, baseline: false }))
    }

    fn rated_claims<'a>(claims: impl Iterator<Item = Active<'a>>) -> Record {
        let scoring = include_str!("../../../data/scoring.json");
        let scoring: Scoring = serde_json::from_str(scoring).unwrap();
        let rater = Rater { scoring: &scoring, flags: Vec::new() };
        rater.rate(&claims.collect::<Vec<_>>(), None).0
    }

    fn named(provider: &str) -> Meaning {
        Meaning { provider: Some(provider.into()), ..Meaning::default() }
    }

    #[test]
    fn inferred_brands_are_named_as_the_feeds_name_them() {
        #[derive(Deserialize)]
        struct Named {
            provider: Option<String>,
        }
        let plain = |name: &str| {
            let letters = name.chars().filter(char::is_ascii_alphanumeric);
            letters.collect::<String>().to_lowercase()
        };
        let scoring = include_str!("../../../data/scoring.json");
        let scoring: Scoring = serde_json::from_str(scoring).unwrap();
        let feeds = include_str!("../../../data/feeds.json");
        let feeds: Vec<Named> = serde_json::from_str(feeds).unwrap();
        let feeds: Vec<String> = feeds.into_iter().filter_map(|it| it.provider).collect();
        for brand in scoring.inference.services.values().flat_map(BTreeMap::keys) {
            let other = feeds.iter().find(|it| plain(it) == plain(brand) && *it != brand);
            assert_eq!(other, None, "{brand}");
        }
    }

    #[test]
    fn a_nameless_service_has_the_brand_all_its_neighbors_share() {
        let vpn = |provider: Option<&str>| Record {
            service: Some("vpn".into()),
            provider: provider.map(String::from),
            ..Record::default()
        };
        let mut records = Interner::default();
        let [nameless, one, two, hosted] =
            [None, Some("One"), Some("Two"), Some("Host")].map(|it| records.id(&vpn(it)));
        let span = |first, last, value| Span { first, last, value };
        // the block 1 has only One, 2 both, 3 too few
        let mut spans = vec![
            span(0x100, 0x102, one),
            span(0x103, 0x1f0, nameless),
            span(0x1f1, 0x1ff, hosted),
            span(0x200, 0x3f0, nameless),
            span(0x3fe, 0x3ff, one),
        ];
        let mut hosts = [(0x204, one), (0x205, one), (0x206, one), (0x207, two)];
        let names = ["One", "Two"].map(String::from);
        let rules = Neighbors { service: "vpn".into(), minimum: 3 };
        name_by_neighbors(
            &mut records,
            &mut spans,
            &mut hosts,
            &names.iter().collect(),
            &rules,
        );
        let found: Vec<_> =
            spans.iter().map(|it| (it.first, it.last, it.value)).collect();
        let expected =
            [(0x100, 0x1ff, one), (0x200, 0x3f0, nameless), (0x3fe, 0x3ff, one)];
        assert_eq!(found, expected);
    }

    #[test]
    fn a_block_shared_by_brands_has_only_the_names_of_its_servers() {
        let vpn = |provider: &str| Meaning {
            service: Some("anonymous_vpn".into()),
            ..named(provider)
        };
        let mut claims = Claims::default();
        let [one, two] = ["One", "Two"].map(|it| claims.meanings.id(&vpn(it)));
        let span = |first, last, value| Span { first, last, value };
        claims.ranges[0] = vec![
            span(0x100, 0x1ff, one),
            span(0x104, 0x104, two),
            span(0x105, 0x105, one),
            span(0x200, 0x2ff, one),
            span(0x204, 0x204, one),
        ];
        let scoring = include_str!("../../../data/scoring.json");
        let scoring: Scoring = serde_json::from_str(scoring).unwrap();
        let mut meanings = claims.meanings.list.clone();
        let found = without_guessed_brands(&claims, &mut meanings, &scoring.inference);
        let brands =
            found[0].iter().map(|it| meanings[it.value as usize].provider.clone());
        let expected = [None, Some("Two"), Some("One"), Some("One"), Some("One")];
        assert_eq!(brands.collect::<Vec<_>>(), expected.map(|it| it.map(String::from)));
    }

    #[test]
    fn a_relay_is_named_before_the_network_it_leaves_from() {
        let akamai = Meaning { trusted: true, ..named("Akamai") };
        let relay = Meaning {
            service: Some("private_relay".into()),
            evidence: Some("published".into()),
            ..named("Relay")
        };
        let provider = rated(&[akamai.clone(), relay]).provider;
        assert_eq!(provider.as_deref(), Some("Relay"));

        let guess = Meaning { evidence: Some("reported".into()), ..named("VPN") };
        let provider = rated(&[akamai, guess]).provider;
        assert_eq!(provider.as_deref(), Some("Akamai"));
    }

    #[test]
    fn online_services_are_neither_blocked_nor_guessed_proxies() {
        let mailer = Meaning { user: Some("business".into()), ..named("Mailer") };
        let proxy = Meaning {
            service: Some("public_proxy".into()),
            evidence: Some("reported".into()),
            ..Meaning::default()
        };
        assert_eq!(rated(&[mailer.clone(), proxy.clone()]).service, None);
        assert!(rated(std::slice::from_ref(&proxy)).service.is_some());
        let scanner = Meaning { threat: Some("scanner".into()), ..named("Scanner") };
        assert_eq!(rated(&[scanner, proxy.clone()]).service, None);
        assert_eq!(rated(&[named(TOR), proxy.clone()]).service, None);

        let active = |meaning| Active { meaning, size: 0, baseline: false };
        assert!(is_shared(&[active(&mailer), active(&proxy)]));
        assert!(!is_shared(&[active(&proxy)]));
    }

    #[test]
    fn a_front_end_of_many_websites_is_no_reported_proxy() {
        let front_end = Meaning { shared: true, ..Meaning::default() };
        let proxy = |evidence: &str| Meaning {
            service: Some("public_proxy".into()),
            evidence: Some(evidence.into()),
            ..Meaning::default()
        };
        assert_eq!(rated(&[front_end.clone(), proxy("reported")]).service, None);
        assert!(rated(&[front_end, proxy("published")]).service.is_some());
    }

    #[test]
    fn harm_in_the_neighbourhood_is_a_risk_but_no_report() {
        let nearby =
            Meaning { group: NEIGHBORHOOD.into(), risk: 300, ..Meaning::default() };
        let spam = Meaning { group: "list".into(), risk: 500, ..Meaning::default() };
        let near = rated(std::slice::from_ref(&nearby));
        assert_eq!((near.risk, near.reports), (Some(30), None));
        assert_eq!(rated(&[nearby, spam]).reports, Some(1));
    }

    #[test]
    fn known_scanners_stay_scanners_whatever_else_is_reported() {
        let threat = |threat: &str, risk| Meaning {
            threat: Some(threat.into()),
            risk,
            group: threat.into(),
            ..Meaning::default()
        };
        let shodan =
            Meaning { provider: Some("Shodan".into()), ..threat("scanner", 100) };
        let spam = threat("spam", 500);

        let known = rated(&[shodan, spam.clone()]);
        assert_eq!(known.threat.as_deref(), Some("scanner"));
        assert_eq!((known.reports, known.risk), (Some(2), Some(55)));
        let unknown = rated(&[threat("scanner", 100), spam]);
        assert_eq!(unknown.threat.as_deref(), Some("spam"));
    }

    #[test]
    fn the_trusted_feed_types_a_range_that_two_feeds_publish() {
        let cloud = Meaning { user: Some("hosting".into()), ..named("Cloud") };
        let edge = Meaning { trusted: true, user: Some("cdn".into()), ..named("Edge") };
        for claims in [[cloud.clone(), edge.clone()], [edge, cloud]] {
            assert_eq!(rated(&claims).user_type.as_deref(), Some("cdn"));
        }
    }

    #[test]
    fn a_crawler_in_a_smaller_range_of_a_cloud_is_no_server() {
        let cloud = Meaning { user: Some("hosting".into()), ..named("Cloud") };
        let crawler = Meaning {
            trusted: true,
            user: Some("search_engine_spider".into()),
            ..named("Crawler")
        };
        let claims = [(&cloud, 255), (&crawler, 8191)];
        let active = |(meaning, size)| Active { meaning, size, baseline: false };
        let record = rated_claims(claims.map(active).into_iter());
        assert_eq!(record.user_type.as_deref(), Some("search_engine_spider"));
    }

    #[test]
    fn a_list_does_not_count_in_the_networks_it_is_wrong_about() {
        let scoring = include_str!("../../../data/scoring.json");
        let scoring: Scoring = serde_json::from_str(scoring).unwrap();
        let rater = Rater { scoring: &scoring, flags: Vec::new() };
        let listed = Meaning {
            user: Some("hosting".into()),
            not_in: Some("residential".into()),
            ..Meaning::default()
        };
        let claims = [Active { meaning: &listed, size: 0, baseline: false }];
        for (category, expected) in
            [("residential", "residential"), ("transit", "hosting")]
        {
            let record = rater.rate(&claims, Some(&category.to_string())).0;
            assert_eq!(record.user_type.as_deref(), Some(expected));
        }
    }

    #[test]
    fn a_service_in_a_cloud_has_its_own_name() {
        let cloud = Meaning { feed: "aws".into(), ..named("Amazon Web Services") };
        let service = Meaning { feed: "uptimerobot".into(), ..named("UptimeRobot") };
        let claims = [(&cloud, 65535), (&service, 0)].map(|(meaning, size)| Active {
            meaning,
            size,
            baseline: false,
        });
        let record = rated_claims(claims.into_iter());
        assert_eq!(record.provider.as_deref(), Some("UptimeRobot"));
    }

    #[test]
    fn a_claim_yields_to_the_provider_that_knows_better() {
        let akamai = Meaning {
            trusted: true,
            user: Some("cdn".into()),
            yields_to: Some("Linode".into()),
            ..named("Akamai")
        };
        let linode = Meaning { user: Some("hosting".into()), ..named("Linode") };
        let spam = Meaning { risk: 500, group: "list".into(), ..Meaning::default() };

        let server = rated(&[akamai.clone(), linode, spam.clone()]);
        assert_eq!(server.provider.as_deref(), Some("Linode"));
        assert_eq!(server.user_type.as_deref(), Some("hosting"));
        assert_eq!(server.risk, Some(50));

        let edge = rated(&[akamai, spam]);
        assert_eq!((edge.provider.as_deref(), edge.risk), (Some("Akamai"), None));
    }
}
