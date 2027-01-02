// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

mod abuse;
mod assemble;
mod bulk;
mod companies;
mod crawlers;
mod curate;
mod feeds;
mod fetch;
mod geo;
mod interner;
mod mmdb;
mod network;
mod operators;
mod rdns;
mod registers;
mod relations;
mod reverse;
mod spans;
mod template;
mod text;
mod whois;
mod wikimedia;
mod write;

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::time::Instant;

use serde_json::{Value, json};

use crate::spans::{lookup, slot};

const ANYCAST: &str = "anycast";
const NEARBY_KM: f64 = 50.0;
const OPERATORS: &str = "dist/operators.jsonl.zst";
pub // a /16 of IPv4 and a /32 of IPv6, about what one operator holds
const BLOCK_BITS: [u32; 2] = [16, 96];
const WIDER_ROWS_SEARCHED: usize = 1000;
const ACCURACY: &str = "dist/accuracy.json";

pub type Environment = HashMap<String, String>;

pub fn log(message: &str) {
    eprintln!("{message}");
}

pub fn load_json<T: serde::de::DeserializeOwned>(name: &str) -> T {
    let path = format!("data/{name}");
    let text =
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn load_environment() -> Environment {
    let mut environment: Environment = std::env::vars().collect();
    let text = fs::read_to_string(".env").unwrap_or_default();
    for line in text.lines().filter(|line| !line.trim_start().starts_with('#')) {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').trim_matches('\'');
        environment.entry(key.trim().to_string()).or_insert(value.to_string());
    }
    environment.retain(|_, value| !value.is_empty());
    environment
}

struct Inputs {
    text: text::Text,
    geography: geo::Geography,
    claims: feeds::Claims,
    networks: network::Networks,
    geofeeds: Vec<geo::GeofeedRow>,
}

fn load_inputs() -> Inputs {
    let started = Instant::now();
    let text = text::Text::load();
    let (geography, claims) =
        rayon::join(|| geo::Geography::load(&text), || feeds::load(&text));
    log(&format!("loaded geography and feeds in {:.1?}", started.elapsed()));
    let networks = network::build(&text, &claims);
    log(&format!("networks ready after {:.1?}", started.elapsed()));
    let geofeeds = geo::collect_geofeeds(&claims, &networks);
    Inputs { text, geography, claims, networks, geofeeds }
}

fn build_operators() -> io::Result<()> {
    let text = text::Text::load();
    let networks = network::build(&text, &feeds::load(&text));
    fs::create_dir_all("dist")?;
    operators::write(&networks, OPERATORS)
}

fn build(selections: &[String]) -> io::Result<()> {
    let started = Instant::now();
    let inputs = load_inputs();
    let mut unplaced = inputs.claims.flagged(ANYCAST);
    let unannounced = inputs.networks.unannounced();
    unplaced.iter_mut().zip(unannounced).for_each(|(all, ranges)| all.extend(ranges));
    let places = geo::resolve(
        &inputs.geography,
        &inputs.text,
        &inputs.geofeeds,
        &unplaced,
        &inputs.networks.registry,
    );
    log(&format!("places ready after {:.1?}", started.elapsed()));
    let schema = write::Schema::load();
    let abuse =
        abuse::build(&inputs.claims, &inputs.networks, &inputs.text, schema.flag_names());
    log(&format!("abuse ready after {:.1?}", started.elapsed()));
    let dataset =
        assemble::assemble(&inputs.geography, &places, &inputs.networks, &abuse, &schema);
    fs::create_dir_all("dist")?;
    for selection in selections {
        if selection == "operators" {
            operators::write(&inputs.networks, OPERATORS)?;
            continue;
        }
        if selection == "blocklist" {
            write::write_blocklist(&dataset, "dist/blocklist.netset")?;
            continue;
        }
        if selection == "bulk" {
            bulk::write(&inputs, &places, &abuse, &schema)?;
            continue;
        }
        let path = format!("dist/iplore-{selection}.ipl");
        write::write(&dataset, &schema, selection, &path)?;
    }
    let silent = inputs.claims.silent();
    log(&format!("silent feeds ({}): {}", silent.len(), silent.join(", ")));
    log(&format!("build finished in {:.1?}", started.elapsed()));
    Ok(())
}

fn benchmark_places() -> io::Result<()> {
    let inputs = load_inputs();
    let every = inputs.geography.rules.holdout_every;
    let (held, kept): (Vec<_>, Vec<_>) = inputs
        .geofeeds
        .iter()
        .cloned()
        .enumerate()
        .partition(|(index, _)| index % every == 0);
    let mut kept: Vec<geo::GeofeedRow> = kept.into_iter().map(|(_, row)| row).collect();
    let expected = |(_, row): (usize, geo::GeofeedRow)| {
        let place = geo::place_geofeed_row(&inputs.geography, &inputs.text, &row)?;
        Some((row, place.0?))
    };
    let held: Vec<(geo::GeofeedRow, usize)> =
        held.into_iter().filter_map(expected).collect();
    kept.sort_by_key(|row| (row.family, row.first, std::cmp::Reverse(row.last)));
    let places = geo::resolve(
        &inputs.geography,
        &inputs.text,
        &kept,
        &Default::default(),
        &inputs.networks.registry,
    );
    let mut accuracy = score_places(&inputs.geography, &places, &held);
    // rows inside a wider one that stayed are the hardest case, few are like them
    let (covered, apart): (Vec<_>, Vec<_>) =
        held.iter().cloned().partition(|(row, _)| is_covered(&kept, row));
    accuracy["inside_a_wider_row"] = score_places(&inputs.geography, &places, &covered);
    accuracy["apart_from_other_rows"] = score_places(&inputs.geography, &places, &apart);
    let others = geo::free_databases(&inputs.geography, &inputs.text);
    accuracy["others"] = others
        .iter()
        .map(|(name, places)| {
            (name.to_string(), score_places(&inputs.geography, places, &held))
        })
        .collect();
    log(&accuracy.to_string());
    fs::create_dir_all("dist")?;
    fs::write(ACCURACY, accuracy.to_string())
}

fn is_covered(sorted: &[geo::GeofeedRow], row: &geo::GeofeedRow) -> bool {
    let before =
        sorted.partition_point(|it| (it.family, it.first) <= (row.family, row.first));
    let near = sorted[..before].iter().rev().take(WIDER_ROWS_SEARCHED);
    let mut wider = near.take_while(|it| it.family == row.family);
    wider.any(|it| it.last >= row.last)
}

fn score_places(
    geography: &geo::Geography,
    places: &geo::Places,
    held: &[(geo::GeofeedRow, usize)],
) -> Value {
    let mut tallies: [PlaceTally; 2] = Default::default();
    for (row, expected) in held {
        let family_slot = slot(row.family);
        let tally = &mut tallies[family_slot];
        tally.total += 1;
        let block = tally.blocks.entry(row.first >> BLOCK_BITS[family_slot]).or_default();
        block[0] += 1;
        let Some(&point) = lookup(&places.exact[family_slot], row.first) else {
            continue;
        };
        let point = &places.points[point as usize];
        let city = &geography.cities[*expected];
        let is_city = point.city == Some(*expected as u32);
        let is_country = places.country_codes[point.country as usize] == city.country;
        tally.cities += usize::from(is_city);
        tally.countries += usize::from(is_country);
        block[1] += usize::from(is_city);
        block[3] += usize::from(is_country);
        if let [_, Some(confidence)] = geo::confidences(geography, point) {
            let blocks = tally.by_country_confidence.entry(confidence).or_default();
            let share = blocks.entry(row.first >> BLOCK_BITS[family_slot]).or_default();
            share[0] += usize::from(is_country);
            share[1] += 1;
        }
        let Some(position) = point.position else {
            continue;
        };
        let (lat, lon) = (f64::from(position.lat) / 1e4, f64::from(position.lon) / 1e4);
        let error = geo::distance_km(lat, lon, city.lat, city.lon);
        let blocks = tally.by_confidence.entry(point.confidence).or_default();
        let share = blocks.entry(row.first >> BLOCK_BITS[family_slot]).or_default();
        share[0] += usize::from(error <= NEARBY_KM);
        share[1] += 1;
        tally.covered += usize::from(error <= f64::from(position.accuracy));
        tally.nearby += usize::from(error <= NEARBY_KM);
        block[2] += usize::from(error <= NEARBY_KM);
        tally.errors.push(error);
    }
    let [v4, v6] = tallies.map(PlaceTally::summary);
    json!({ "ipv4": v4, "ipv6": v6 })
}

type Shares = BTreeMap<u32, HashMap<spans::Address, [usize; 2]>>;

#[derive(Default)]
struct PlaceTally {
    total: usize,
    cities: usize,
    countries: usize,
    covered: usize,
    nearby: usize,
    errors: Vec<f64>,
    /// rows within 50 km and all rows of every block: one operator with thousands of
    /// rows would decide alone otherwise
    by_confidence: Shares,
    /// the same for rows in the right country
    by_country_confidence: Shares,
    /// rows, right cities, rows within 50 km and right countries of every block
    blocks: HashMap<spans::Address, [usize; 4]>,
}

impl PlaceTally {
    fn summary(mut self) -> Value {
        let percent = |count: usize, total: usize| {
            let share = count as f64 * 100.0 / total.max(1) as f64;
            (share * 10.0).round() / 10.0
        };
        let located = self.errors.len();
        self.errors.sort_by(f64::total_cmp);
        let error = |rank: usize| {
            let index = self.errors.len().saturating_sub(1) * rank / 100;
            self.errors.get(index).map(|error| error.round())
        };
        let measured = |shares: &Shares| -> BTreeMap<String, f64> {
            let shares = shares.iter().map(|(confidence, blocks)| {
                let shares =
                    blocks.values().map(|[right, all]| *right as f64 / *all as f64);
                let share = shares.sum::<f64>() * 1000.0 / blocks.len() as f64;
                (confidence.to_string(), share.round() / 10.0)
            });
            shares.collect()
        };
        let tested: BTreeMap<String, usize> = self
            .by_confidence
            .iter()
            .map(|(confidence, blocks)| (confidence.to_string(), blocks.len()))
            .collect();
        let each_block_once = |column: usize| {
            let shares = self.blocks.values();
            let sum: f64 = shares.map(|it| it[column] as f64 / it[0] as f64).sum();
            (sum * 1000.0 / self.blocks.len().max(1) as f64).round() / 10.0
        };
        json!({
            "tested_blocks": self.blocks.len(),
            "tested_by_confidence": tested,
            "each_block_once": {
                "right_city_percent": each_block_once(1),
                "within_50_km_percent": each_block_once(2),
                "right_country_percent": each_block_once(3),
            },
            "tested_ranges": self.total,
            "right_country_percent": percent(self.countries, self.total),
            "right_city_percent": percent(self.cities, self.total),
            "within_50_km_percent": percent(self.nearby, self.total),
            "with_coordinates_percent": percent(located, self.total),
            "within_accuracy_percent": percent(self.covered, located),
            "within_50_km_percent_by_confidence": measured(&self.by_confidence),
            "right_country_percent_by_confidence": measured(&self.by_country_confidence),
            "median_error_km": error(50),
            "error_km_of_90_percent": error(90),
        })
    }
}

fn benchmark_categories() -> io::Result<()> {
    let inputs = load_inputs();
    let networks = &inputs.networks;
    let text = &inputs.text;
    let mut tallies: HashMap<String, [usize; 2]> = HashMap::new();
    for (asn, listed) in &networks.list_categories {
        let row = &networks.rows[networks.asn_rows[asn] as usize];
        let operator = &row.operator;
        let categories = &networks.rules.categories;
        let mailbox = operator.abuse_email.as_deref();
        let rules = [
            (
                "domain",
                network::domain_category(
                    operator.website.as_deref(),
                    mailbox,
                    categories,
                ),
            ),
            ("name", network::keyword_category(&row.names, categories, text)),
            ("users", network::users_category(row, categories, text)),
        ];
        for (rule, said) in rules {
            let Some(said) = said else {
                continue;
            };
            let tally = tallies.entry(format!("{rule}:{said}")).or_default();
            tally[0] += 1;
            if &said == listed {
                tally[1] += 1;
            }
        }
    }
    let mut rows: Vec<_> = tallies.into_iter().collect();
    rows.sort();
    for (rule, [total, agreeing]) in rows {
        let share = agreeing as f64 * 100.0 / total.max(1) as f64;
        log(&format!("{rule:<28} {agreeing:>6}/{total:<6} {share:.1}% agree with lists"));
    }
    Ok(())
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let environment = load_environment();
    let usage = "usage: builder fetch | curate | crawlers | relations | wikimedia | registers | rdns \
                 | licenses | sources | bench-place | bench-category | operators | check <a> <b> \
                 | <selection>... (full, blocklist, bulk, ...)";
    let result = match arguments.first().map(String::as_str) {
        Some("fetch") => fetch::run(&environment),
        Some("curate") => curate::run(),
        Some("crawlers") => crawlers::run(),
        Some("rdns") => rdns::run(),
        Some("registers") => registers::run(&environment),
        Some("relations") => relations::run(),
        Some("wikimedia") => wikimedia::run(),
        Some("bench-place") => benchmark_places(),
        Some("bench-category") => benchmark_categories(),
        Some("licenses") => write::write_licenses("data/LICENSES"),
        Some("sources") => write::write_sources("dist/sources.json"),
        Some("check") if arguments.len() == 3 => {
            check_union(&arguments[1], &arguments[2])
        }
        Some("operators") if arguments.len() == 1 => build_operators(),
        Some(_) => build(&arguments),
        None => Err(io::Error::other(usage)),
    };
    if let Err(error) = result {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn flatten(prefix: &str, value: &Value, output: &mut HashMap<String, String>) {
    let Value::Object(map) = value else {
        output.insert(prefix.to_string(), value.to_string());
        return;
    };
    for (key, child) in map {
        let name =
            if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
        flatten(&name, child, output);
    }
}

fn field_names(reader: &reader::Reader) -> Vec<String> {
    let fields = reader.about()["fields"].as_array().cloned().unwrap_or_default();
    fields.iter().filter_map(|field| field["name"].as_str().map(str::to_string)).collect()
}

fn check_union(left: &str, right: &str) -> io::Result<()> {
    let (left, right) = (reader::Reader::open(left)?, reader::Reader::open(right)?);
    let right_fields = field_names(&right);
    let common: Vec<String> = field_names(&left)
        .into_iter()
        .filter(|field| right_fields.contains(field) && field != "place.time")
        .collect();
    let mut mismatches: HashMap<String, usize> = HashMap::new();
    let mut state = 0x9e3779b97f4a7c15u64;
    let samples = 100_000;
    for _ in 0..samples {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let address = std::net::Ipv4Addr::from(state as u32).to_string();
        let mut answers = [HashMap::new(), HashMap::new()];
        for (reader, answer) in [&left, &right].into_iter().zip(answers.iter_mut()) {
            flatten("", &reader.lookup_json(&address).unwrap_or_default(), answer);
        }
        for field in
            common.iter().filter(|field| answers[0].get(*field) != answers[1].get(*field))
        {
            *mismatches.entry(field.clone()).or_default() += 1;
        }
    }
    log(&format!("{} common fields, {samples} random addresses", common.len()));
    for (field, count) in &mismatches {
        log(&format!("  mismatch {field}: {count}"));
    }
    log(&format!("fields with mismatches: {}", mismatches.len()));
    match mismatches.is_empty() {
        true => Ok(()),
        false => Err(io::Error::other("the files disagree")),
    }
}
