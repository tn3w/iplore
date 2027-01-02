// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;

use rayon::prelude::*;
use regex::Regex;
use serde::Deserialize;

use crate::fetch::input_path;
use crate::geo::GeofeedRow;
use crate::interner::Interner;
use crate::spans::{Address, Families, Span, parse_range, prefix_range, slot};
use crate::text::{Patterns, Text, decode_line, mended};
use crate::{load_json, log};

/// The smallest block that networks accept from each other, so it has one owner.
const ROUTED_PREFIX: [u32; 2] = [24, 48];
const GEOFEED_CITY: &str =
    r#"^"?([\da-fA-F.:/]+)"?(?:,[^,\n]*)?(?:,[^,\n]*)?(?:,)?(?<region>[^,\r\n]*)"#;

#[derive(Deserialize, Clone, Default)]
#[serde(default)]
pub struct Feed {
    pub name: String,
    pub regex: Option<String>,
    /// Only the JSON list of this name is read.
    pub section: Option<String>,
    pub format: Option<String>,
    pub scope: Option<String>,
    pub provider: Option<String>,
    pub user: Option<String>,
    pub service: Option<String>,
    pub evidence: Option<String>,
    pub threat: Option<String>,
    pub window: Option<u32>,
    pub quality: Option<String>,
    pub group: Option<String>,
    pub flags: Vec<String>,
    pub weak: bool,
    pub trusted: bool,
    /// Addresses of many owners at once, so reports about them prove little.
    pub shared: bool,
    pub yields_to: Option<String>,
    pub not_in: Option<String>,
    pub suffix: Option<u32>,
    pub geofeed: bool,
    pub announced_by: Vec<u32>,
    pub ranges: Vec<String>,
    pub except: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Hash, Default, Debug)]
pub struct Meaning {
    pub feed: String,
    pub provider: Option<String>,
    pub cloud_region: Option<String>,
    pub user: Option<String>,
    pub service: Option<String>,
    pub evidence: Option<String>,
    pub threat: Option<String>,
    pub risk: u32,
    pub quality: u32,
    pub group: String,
    pub window: Option<u32>,
    pub flags: Vec<String>,
    pub weak: bool,
    pub trusted: bool,
    pub shared: bool,
    pub yields_to: Option<String>,
    pub not_in: Option<String>,
}

#[derive(Default)]
pub struct Claims {
    pub meanings: Interner<Meaning>,
    pub ranges: Families<u32>,
    pub asns: Vec<(u32, u32)>,
    pub matches: Vec<(String, usize)>,
    pub geofeed_rows: Vec<GeofeedRow>,
    pub announced_rows: Vec<(Vec<u32>, Vec<GeofeedRow>)>,
}

#[derive(Deserialize)]
pub struct Ratings {
    threat_risk: HashMap<String, f64>,
    freshness: Vec<(u32, f64)>,
    default_window: u32,
    quality: HashMap<String, f64>,
    default_quality: String,
}

impl Ratings {
    pub fn quality(&self, name: Option<&str>) -> f64 {
        let name = name.unwrap_or(&self.default_quality);
        self.quality
            .get(name)
            .copied()
            .unwrap_or_else(|| panic!("unknown quality {name}"))
    }

    pub fn risk(&self, threat: Option<&str>, window: Option<u32>, quality: f64) -> f64 {
        let Some(base) = threat.map(|threat| self.threat_risk[threat]) else {
            return 0.0;
        };
        let window = window.unwrap_or(self.default_window);
        let fresh = self.freshness.iter().find(|(days, _)| window <= *days);
        let fresh = fresh.or(self.freshness.last()).map_or(1.0, |(_, factor)| *factor);
        base * fresh * quality
    }
}

#[derive(Deserialize)]
struct ScoringFeeds {
    #[serde(flatten)]
    ratings: Ratings,
    widest_feed_prefix: HashMap<String, u32>,
}

pub fn per_mille(value: f64) -> u32 {
    (value * 1000.0).round() as u32
}

fn vocabulary_threat(threat: Option<&String>, ratings: &Ratings) -> Option<String> {
    threat
        .filter(|threat| ratings.threat_risk.contains_key(*threat) && *threat != "abuse")
        .cloned()
}

impl Meaning {
    pub fn is_online_service(&self) -> bool {
        matches!(
            self.user.as_deref(),
            Some("content" | "business" | "user_triggered_fetcher")
        ) && !self.weak
            && self.threat.is_none()
            && self.provider.is_some()
    }

    pub fn is_crawler(&self) -> bool {
        !self.weak && self.user.as_deref() == Some("search_engine_spider")
    }
}

impl Feed {
    fn names_regions(&self) -> bool {
        self.regex.as_deref().is_some_and(|regex| regex.contains("(?<region>"))
    }

    fn meaning(&self, ratings: &Ratings) -> Meaning {
        let quality = ratings.quality(self.quality.as_deref());
        Meaning {
            feed: self.name.clone(),
            provider: self.provider.clone(),
            user: self.user.clone(),
            service: self.service.clone(),
            evidence: self.evidence.clone(),
            threat: vocabulary_threat(self.threat.as_ref(), ratings),
            risk: per_mille(ratings.risk(self.threat.as_deref(), self.window, quality)),
            quality: per_mille(quality),
            group: self.group.clone().unwrap_or_else(|| self.name.clone()),
            window: self.window,
            flags: self.flags.clone(),
            weak: self.weak,
            trusted: self.trusted,
            shared: self.shared,
            yields_to: self.yields_to.clone(),
            not_in: self.not_in.clone(),
            ..Meaning::default()
        }
    }
}

#[derive(Default)]
struct Parsed {
    meanings: Interner<Meaning>,
    ranges: Vec<(usize, Address, Address, u32)>,
    asns: Vec<(u32, u32)>,
    geofeed_rows: Vec<GeofeedRow>,
}

impl Parsed {
    fn range(&mut self, family: usize, first: Address, last: Address, meaning: &Meaning) {
        let id = self.meanings.id(meaning);
        self.ranges.push((family, first, last, id));
    }

    /// Hosts list most customers of a block and leave gaps between them. Of listed ones
    /// left out as a test, 98% lie where at least 95% of their block does.
    fn spread_regions(&mut self) {
        type Weights = HashMap<u32, Address>;
        let mut blocks: BTreeMap<(usize, Address), Weights> = BTreeMap::new();
        for &(family, first, last, id) in &self.ranges {
            let block = prefix_range(family, first, ROUTED_PREFIX[slot(family)]);
            if last <= block.1 {
                let weights = blocks.entry((family, block.0)).or_default();
                *weights.entry(id).or_default() += last - first + 1;
            }
        }
        blocks.retain(|_, weights| {
            let total: Address = weights.values().sum();
            weights.retain(|&id, weight| {
                let has_region = self.meanings.list[id as usize].cloud_region.is_some();
                has_region && *weight * 100 >= total * 95
            });
            !weights.is_empty()
        });
        let spread = |&(family, first, last, id): &(usize, Address, Address, u32)| {
            let block = prefix_range(family, first, ROUTED_PREFIX[slot(family)]);
            let weights = blocks.get(&(family, block.0));
            last <= block.1 && weights.is_some_and(|weights| weights.contains_key(&id))
        };
        self.ranges.retain(|range| !spread(range));
        for (&(family, first), weights) in &blocks {
            let (first, last) = prefix_range(family, first, ROUTED_PREFIX[slot(family)]);
            self.ranges.extend(weights.keys().map(|&id| (family, first, last, id)));
        }
    }

    fn count(&self) -> usize {
        self.ranges.len() + self.asns.len()
    }
}

impl Claims {
    fn absorb(&mut self, feed: &Feed, parsed: Parsed) {
        self.matches.push((feed.name.clone(), parsed.count()));
        let global: Vec<u32> = parsed
            .meanings
            .list
            .iter()
            .map(|meaning| self.meanings.id(meaning))
            .collect();
        for (family, first, last, local) in parsed.ranges {
            let value = global[local as usize];
            self.ranges[slot(family)].push(Span { first, last, value });
        }
        for (asn, local) in parsed.asns {
            self.asns.push((asn, global[local as usize]));
        }
        if feed.announced_by.is_empty() {
            self.geofeed_rows.extend(parsed.geofeed_rows);
        } else {
            let announced = (feed.announced_by.clone(), parsed.geofeed_rows);
            self.announced_rows.push(announced);
        }
    }

    pub fn flagged(&self, flag: &str) -> [Vec<(Address, Address)>; 2] {
        self.ranges.each_ref().map(|spans| {
            let has_flag = |span: &&Span<u32>| {
                self.meaning(span.value).flags.iter().any(|it| it == flag)
            };
            spans.iter().filter(has_flag).map(Span::range).collect()
        })
    }

    pub fn meaning(&self, id: u32) -> &Meaning {
        &self.meanings.list[id as usize]
    }

    pub fn silent(&self) -> Vec<&str> {
        let silent = self.matches.iter().filter(|(_, count)| *count == 0);
        silent.map(|(name, _)| name.as_str()).collect()
    }
}

pub fn load(text: &Text) -> Claims {
    let feeds: Vec<Feed> = load_json("feeds.json");
    let scoring: ScoringFeeds = load_json("scoring.json");
    let patterns = &text.patterns();
    let named = feeds.iter().filter(|feed| feed.names_regions());
    let named: HashSet<&Option<String>> = named.map(|feed| &feed.provider).collect();
    let parsed: Vec<Parsed> = feeds
        .par_iter()
        .map(|feed| {
            let is_server = feed.user.as_deref() == Some("hosting");
            let has_cities = feed.geofeed && is_server && !named.contains(&feed.provider);
            parse_feed(feed, has_cities, &scoring, patterns)
        })
        .collect();
    let mut claims = Claims::default();
    for (feed, parsed) in feeds.iter().zip(parsed) {
        claims.absorb(feed, parsed);
    }
    let total: usize = claims.matches.iter().map(|(_, count)| count).sum();
    log(&format!("feeds: {} feeds, {total} matches", claims.matches.len()));
    for (name, count) in &claims.matches {
        log(&format!("  feed {name:<32} {count:>9}"));
    }
    claims
}

fn read_feed(name: &str) -> String {
    let path = input_path(&format!("feeds/{name}"));
    // pages that name hosts also show examples, resolvers and the address of the visitor
    let resolved = fs::read(path.with_extension("resolved"));
    let bytes = resolved.or_else(|_| fs::read(&path)).unwrap_or_default();
    bytes.split(|&byte| byte == b'\n').map(decode_line).collect::<Vec<_>>().join("\n")
}

fn multiline(pattern: &str) -> Regex {
    Regex::new(&format!("(?m){pattern}")).expect("feed regex")
}

fn section<'a>(text: &'a str, name: &str) -> &'a str {
    let list = text.split_once(&format!("\"{name}\":["));
    list.and_then(|(_, list)| list.split(']').next()).unwrap_or_default()
}

fn parse_feed(
    feed: &Feed,
    has_cities: bool,
    scoring: &ScoringFeeds,
    patterns: &Patterns,
) -> Parsed {
    let text = if feed.ranges.is_empty() {
        read_feed(&feed.name)
    } else {
        feed.ranges.join("\n")
    };
    let text = feed.section.as_deref().map_or(text.as_str(), |name| section(&text, name));
    let mut parsed = Parsed::default();
    let mut meaning = feed.meaning(&scoring.ratings);
    let custom = feed.regex.as_deref().map(multiline);
    if feed.scope.as_deref() == Some("asn") {
        let pattern = custom.unwrap_or_else(|| Regex::new(&patterns.asn).expect("regex"));
        let id = parsed.meanings.id(&meaning);
        for captures in pattern.captures_iter(text) {
            if let Some(asn) = captures.get(1).and_then(|asn| asn.as_str().parse().ok()) {
                parsed.asns.push((asn, id));
            }
        }
        return parsed;
    }
    if feed.format.as_deref() == Some("named") {
        return parse_named(text, &meaning);
    }
    if feed.geofeed {
        parsed.geofeed_rows = parse_geofeed(text);
    }
    let default = if has_cities {
        multiline(GEOFEED_CITY)
    } else {
        Regex::new(&patterns.address).expect("address regex")
    };
    for captures in custom.as_ref().unwrap_or(&default).captures_iter(text) {
        if let Some(region) = captures.name("region") {
            let region = mended(region.as_str());
            let region = region.trim_matches(['"', ' ']).to_lowercase();
            meaning.cloud_region = Some(region).filter(|region| !region.is_empty());
        }
        let token = captures.get(1).or(captures.get(0));
        let token = token.map_or("", |token| token.as_str());
        if feed.except.iter().any(|range| range == token) {
            continue;
        }
        let Some((family, mut first, mut last)) = parse_range(token) else {
            continue;
        };
        if let Some(suffix) = feed.suffix.filter(|_| family == 4) {
            (first, last) = prefix_range(family, first, suffix);
        }
        let widest = scoring.widest_feed_prefix[&family.to_string()];
        if prefix_range(family, first, widest).1 < last {
            continue;
        }
        parsed.range(family, first, last, &meaning);
    }
    if has_cities {
        parsed.spread_regions();
    }
    parsed
}

pub fn parse_geofeed(text: &str) -> Vec<GeofeedRow> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let unquoted = |column: &str| mended(column).trim_matches(['"', ' ']).to_string();
        let columns: Vec<String> = line.split(',').map(unquoted).collect();
        if columns.len() < 4 {
            continue;
        }
        let Some((family, first, last)) = parse_range(&columns[0]) else {
            continue;
        };
        let (country, region) = country_and_region(&columns[1], &columns[2]);
        if country.len() != 2 {
            continue;
        }
        rows.push(GeofeedRow {
            family,
            first,
            last,
            country,
            region,
            city: columns[3].clone(),
        });
    }
    rows
}

fn country_and_region(country: &str, region: &str) -> (String, String) {
    let (country, region) = (country.to_uppercase(), region.to_uppercase());
    // ISO 3166 has codes of their own for these regions of China, as GeoNames does
    if let ("CN", "CN-HK" | "CN-MO" | "CN-TW") = (country.as_str(), region.as_str()) {
        return (region[3..].to_string(), region);
    }
    // the code of the internet for the United Kingdom, ISO 3166 only reserves it
    let country = if country == "UK" { "GB".to_string() } else { country };
    let is_bare = !region.is_empty() && !region.contains(['-', '_']);
    let region = if is_bare { format!("{country}-{region}") } else { region };
    (country, region)
}

fn parse_named(text: &str, meaning: &Meaning) -> Parsed {
    let mut parsed = Parsed::default();
    for (range, provider) in text.lines().filter_map(|line| line.split_once('\t')) {
        if let Some((family, first, last)) = parse_range(range) {
            let provider = Some(provider.to_string());
            parsed.range(family, first, last, &Meaning { provider, ..meaning.clone() });
        }
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cloud_region_holds_until_the_next_one() {
        let scoring = serde_json::from_str(include_str!("../../../data/scoring.json"));
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let lines = [
            r#""region": "eu-one-1""#,
            r#""cidr": "192.0.2.0/24""#,
            r#""cidr": "198.51.100.0/24""#,
            r#""region": "US-two-1""#,
            r#""cidr": "203.0.113.0/24""#,
        ];
        let feed = Feed {
            regex: Some(r#""cidr": "([^"]+)"|"region": "(?<region>[^"]+)""#.into()),
            ranges: lines.map(String::from).to_vec(),
            ..Feed::default()
        };

        let parsed = parse_feed(&feed, false, &scoring.unwrap(), text.patterns());

        let region = |id: u32| parsed.meanings.list[id as usize].cloud_region.as_deref();
        let regions: Vec<_> = parsed.ranges.iter().map(|range| region(range.3)).collect();
        assert_eq!(regions, [Some("eu-one-1"), Some("eu-one-1"), Some("us-two-1")]);
    }

    #[test]
    fn ranges_a_feed_is_wrong_about_are_left_out() {
        let scoring = serde_json::from_str(include_str!("../../../data/scoring.json"));
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let feed = Feed {
            ranges: ["192.0.2.0/24", "198.51.100.0/24"].map(String::from).to_vec(),
            except: vec!["192.0.2.0/24".into()],
            ..Feed::default()
        };
        let parsed = parse_feed(&feed, false, &scoring.unwrap(), text.patterns());
        assert_eq!(parsed.ranges.len(), 1);
    }

    #[test]
    fn every_feed_has_a_file_of_its_own() {
        let feeds = serde_json::from_str(include_str!("../../../data/feeds.json"));
        let feeds: Vec<Feed> = feeds.expect("feeds");
        let names: HashSet<_> = feeds.iter().map(|feed| &feed.name).collect();
        assert_eq!(names.len(), feeds.len());
    }

    #[test]
    fn a_section_is_the_first_list_of_its_name() {
        let text =
            r#"{"cdn":{"one":["192.0.2.0/24"],"two":["a","b"]},"all":{"two":["c"]}}"#;
        assert_eq!(section(text, "two"), r#""a","b""#);
        assert_eq!(section(text, "three"), "");
    }

    #[test]
    fn networks_in_the_configuration_have_a_length() {
        let feeds = serde_json::from_str(include_str!("../../../data/feeds.json"));
        let feeds: Vec<Feed> = feeds.expect("feeds");
        // resolvers really answer at the first address of their network
        let others =
            feeds.iter().filter(|it| it.user.as_deref() != Some("infrastructure"));
        let ranges = others.flat_map(|feed| &feed.ranges);
        let bare: Vec<_> = ranges.filter(|range| range.ends_with("::")).collect();
        assert!(bare.is_empty(), "{bare:?}");
    }

    #[test]
    fn regions_of_geofeeds_get_their_country() {
        let read = |country, region| {
            let (country, region) = country_and_region(country, region);
            format!("{country} {region}")
        };
        assert_eq!(read("US", "IL"), "US US-IL");
        assert_eq!(read("us", "us-il"), "US US-IL");
        assert_eq!(read("CN", "CN-HK"), "HK CN-HK");
        assert_eq!(read("CN", "CN-JS"), "CN CN-JS");
        assert_eq!(read("LT", ""), "LT ");
        assert_eq!(read("uk", ""), "GB ");
    }

    #[test]
    fn quotes_around_geofeed_columns_and_lines_are_dropped() {
        for line in [
            "\"192.0.2.0/24,US,US-MO,Columbia,\"",
            "\"192.0.2.0/24\",US,US-MO,\"Columbia\",",
        ] {
            let rows = parse_geofeed(line);
            assert_eq!((rows.len(), rows[0].city.as_str()), (1, "Columbia"));
        }
    }

    #[test]
    fn servers_in_geofeeds_have_their_city_as_region() {
        let scoring = serde_json::from_str(include_str!("../../../data/scoring.json"));
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let lines = [
            "192.0.2.0/24,DE,DE-SN,Falkenstein,",
            "2001:db8::/32,US,US-NJ,\"North Bergen\",07047",
            "\"198.51.100.0/24\",\"NL\",\"\",\"\"",
            "198.51.101.0/24,US,US-CA,\u{a0},",
            "2001:db9::/64,DE,DE-SN,Falkenstein,",
            "203.0.113.0/26,FI,FI-18,Helsinki,",
            "203.0.113.128/26,DE,DE-SN,Falkenstein,",
        ];
        let feed = Feed {
            geofeed: true,
            ranges: lines.map(String::from).to_vec(),
            ..Feed::default()
        };

        let parsed = parse_feed(&feed, true, &scoring.unwrap(), text.patterns());

        let region = |id: u32| parsed.meanings.list[id as usize].cloud_region.as_deref();
        let regions: Vec<_> =
            parsed.ranges.iter().map(|range| (range.0, region(range.3))).collect();
        let expected = [
            (6, Some("north bergen")),
            (4, None),
            (4, None),
            (4, Some("helsinki")),
            (4, Some("falkenstein")),
            (4, Some("falkenstein")),
            (6, Some("falkenstein")),
        ];
        assert_eq!(regions, expected);
        let (_, first, last, _) = parsed.ranges[6];
        assert_eq!(last - first, (1 << 80) - 1, "the rest of a /48 is there too");
    }

    #[test]
    fn few_addresses_do_not_name_a_whole_block() {
        let mut parsed = Parsed::default();
        for (first, region) in [(0, "tampere"), (8, "oulu")] {
            let cloud_region = Some(region.to_string());
            let meaning = Meaning { cloud_region, ..Meaning::default() };
            parsed.range(4, first, first + 7, &meaning);
        }

        parsed.spread_regions();

        assert_eq!(parsed.ranges, [(4, 0, 7, 0), (4, 8, 15, 1)]);
    }
}
