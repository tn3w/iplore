// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::net::IpAddr;
use std::path::Path;

use maxminddb::{Reader, WithinOptions};
use serde::Deserialize;

use crate::companies::without_note;
use crate::fetch::input_path;
use crate::interner::Interner;
use crate::network::{Registration, Route};
use crate::spans::{
    Address, Families, Span, add_vote, from_ip, heaviest, lookup, merged_intervals,
    minus, narrowest, parse_address, prefix_range, push_merged, slot, sweep,
};
use crate::text::{Text, decode_line};
use crate::{load_json, log};

#[derive(Deserialize, Default)]
pub struct PlaceRules {
    snap_radii_km: Vec<f64>,
    snap_fallback_km: f64,
    name_match_km: f64,
    confidence: ConfidenceRules,
    unstated_radius_km: f64,
    // a circle this wide covers a country, not a city
    widest_city_radius_km: u32,
    widest_borrowed_block: u32,
    postal_radius_km: f64,
    postal_codes: HashMap<String, String>,
    city_section: String,
    country_radius_km: f64,
    sharp_radius_km: u32,
    city_radius_km: f64,
    pub holdout_every: usize,
    country_fixes: HashMap<String, HashMap<String, String>>,
    regions_from_districts: Vec<String>,
    region_fixes: HashMap<String, String>,
    pub eu: Vec<String>,
    pub metros: HashMap<String, String>,
}

impl PlaceRules {
    fn has_district_regions(&self, country: &str) -> bool {
        self.regions_from_districts.iter().any(|code| code == country)
    }
}

#[derive(Deserialize, Default)]
struct ConfidenceRules {
    published: u32,
    // the row of an address that lies in none of the narrower rows inside
    published_around: u32,
    by_radius_km: Vec<RadiusConfidence>,
    wider: u32,
    agreed_km: f64,
    without_city: u32,
    // a city only the third source names
    filled: u32,
    // anycast and unused addresses, whose country is only that of the holder
    unplaced: u32,
    country_agrees: u32,
    country_disagrees: u32,
    single_source_country: u32,
    published_country: u32,
    // how often the country is right, by the confidence of the point
    country_by_confidence: BTreeMap<u32, u32>,
}

#[derive(Deserialize)]
struct RadiusConfidence {
    radius: f64,
    agreed: u32,
    disputed: u32,
    borrowed: u32,
}

impl ConfidenceRules {
    fn within(&self, radius: f64, column: fn(&RadiusConfidence) -> u32) -> u32 {
        let row = self.by_radius_km.iter().find(|row| radius <= row.radius);
        row.map_or(self.wider, column)
    }

    fn of_country(&self, point: &Point) -> Option<u32> {
        match point.position {
            Some(_) => self.country_by_confidence.get(&point.confidence).copied(),
            None => Some(point.confidence).filter(|it| *it != self.unplaced),
        }
    }
}

#[derive(Default)]
pub struct City {
    pub geonames_id: u32,
    kind: String,
    pub name: String,
    pub ascii: String,
    pub lat: f64,
    pub lon: f64,
    pub country: String,
    pub region: Option<String>,
    pub district: Option<String>,
    pub population: u64,
    pub timezone: String,
}

pub struct Region {
    pub name: String,
    pub geonames_id: u32,
    pub iso: Option<String>,
}

pub struct Country {
    pub code: String,
    pub name: String,
    pub continent: String,
    pub currency: String,
    pub calling_code: String,
    pub languages: String,
}

type PostalEntry = (String, f64, f64);
#[derive(Default)]
pub struct Geography {
    pub rules: PlaceRules,
    pub cities: Vec<City>,
    city_by_id: HashMap<u32, usize>,
    names: HashMap<(String, String), Vec<usize>>,
    grid: HashMap<(i32, i32), Vec<usize>>,
    pub regions: HashMap<String, Region>,
    region_by_iso: HashMap<String, String>,
    region_by_name: HashMap<(String, String), String>,
    pub districts: HashMap<String, String>,
    pub countries: BTreeMap<String, Country>,
    largest_city: HashMap<String, usize>,
    pub postal: HashMap<usize, String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Position {
    pub lat: i32,
    pub lon: i32,
    pub accuracy: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Point {
    pub position: Option<Position>,
    pub country: u16,
    pub region: Option<u32>,
    pub city: Option<u32>,
    pub confidence: u32,
}

pub struct Places {
    pub points: Vec<Point>,
    pub exact: Families<u32>,
    pub region_keys: Vec<String>,
    pub country_codes: Vec<String>,
    pub metros: HashMap<usize, u16>,
}

#[derive(Default)]
struct Known {
    points: Interner<Point>,
    regions: Interner<String>,
    countries: Interner<String>,
}

impl Known {
    fn country(&mut self, code: &str) -> u16 {
        self.countries.id(code) as u16
    }
}

pub fn distance_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (phi1, phi2) = (lat1.to_radians(), lat2.to_radians());
    let half_phi = (lat2 - lat1).to_radians() / 2.0;
    let half_lambda = (lon2 - lon1).to_radians() / 2.0;
    let chord =
        half_phi.sin().powi(2) + phi1.cos() * phi2.cos() * half_lambda.sin().powi(2);
    12742.0 * chord.sqrt().min(1.0).asin()
}

fn cell(lat: f64, lon: f64) -> (i32, i32) {
    (lat.floor() as i32, lon.floor() as i32)
}

fn tab_columns(name: &str, minimum: usize, mut visit: impl FnMut(&[&str])) {
    let bytes = fs::read(input_path(name)).unwrap_or_default();
    for line in bytes.split(|&byte| byte == b'\n') {
        let line = decode_line(line);
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let columns: Vec<&str> = line.split('\t').map(str::trim).collect();
        if columns.len() >= minimum {
            visit(&columns);
        }
    }
}

impl Geography {
    pub fn load(text: &Text) -> Geography {
        let rules = load_json("place.json");
        let mut geography = Geography { rules, ..Geography::default() };
        geography.load_countries();
        geography.load_regions(text);
        geography.load_cities(text);
        geography.load_postal();
        log(&format!(
            "geonames: {} cities, {} regions, {} districts, {} countries",
            geography.cities.len(),
            geography.regions.len(),
            geography.districts.len(),
            geography.countries.len()
        ));
        geography
    }

    fn load_countries(&mut self) {
        // what is left of them has several codes, so a feed with these tells nothing
        const FORMER: [&str; 2] = ["AN", "CS"];
        let fixes = &self.rules.country_fixes;
        tab_columns("geonames_countries", 16, |columns| {
            if FORMER.contains(&columns[0]) {
                return;
            }
            let fixed = |field: &str, column: usize| {
                let fix = fixes.get(columns[0]).and_then(|fixes| fixes.get(field));
                fix.map_or(columns[column], String::as_str).to_string()
            };
            let country = Country {
                code: columns[0].to_string(),
                name: columns[4].to_string(),
                continent: columns[8].to_string(),
                currency: fixed("currency", 10),
                calling_code: fixed("calling_code", 12),
                languages: fixed("languages", 15),
            };
            self.countries.insert(country.code.clone(), country);
        });
    }

    fn load_regions(&mut self, text: &Text) {
        #[derive(Deserialize)]
        struct IsoRegion {
            code: String,
            name: String,
        }
        #[derive(Deserialize)]
        struct IsoRegions {
            #[serde(rename = "3166-2")]
            regions: Vec<IsoRegion>,
        }
        let iso_text = fs::read_to_string(input_path("iso_3166_2")).unwrap_or_default();
        let iso: Vec<IsoRegion> = serde_json::from_str::<IsoRegions>(&iso_text)
            .map(|iso| iso.regions)
            .unwrap_or_default();
        let iso_codes: HashSet<&str> =
            iso.iter().map(|region| region.code.as_str()).collect();
        let iso_by_name: HashMap<(String, String), &str> = iso
            .iter()
            .map(|region| {
                let country = region.code[..2].to_string();
                ((country, text.fold(&region.name)), region.code.as_str())
            })
            .collect();
        let rules = &self.rules;
        let natural_earth = natural_earth_codes();
        let wikidata = wikidata_codes("wikidata_iso_3166_2");
        let mut add_region = |columns: &[&str], from_districts: bool| {
            let key = columns[0].to_string();
            let country = key.split('.').next().unwrap_or(&key);
            if rules.has_district_regions(country) != from_districts {
                return;
            }
            let folded = text.fold(columns[1]);
            let prefix = format!("{country}-");
            let mut linked = wikidata.get(columns[3].trim()).into_iter().flatten();
            let linked = linked.find(|iso| iso.starts_with(&prefix));
            let candidates = [
                linked.cloned(),
                iso_by_name
                    .get(&(country.to_string(), folded.clone()))
                    .map(|code| code.to_string()),
                natural_earth.get(&key).cloned(),
            ];
            let mut listed = candidates.into_iter().flatten();
            let listed = listed.find(|code| iso_codes.contains(code.as_str()));
            let iso = rules.region_fixes.get(&key).cloned().or(listed);
            let region = Region {
                name: columns[1].to_string(),
                geonames_id: columns[3].trim().parse().unwrap_or(0),
                iso,
            };
            if let Some(iso) = &region.iso {
                self.region_by_iso.insert(iso.clone(), key.clone());
            }
            self.region_by_name.insert((country.to_string(), folded), key.clone());
            let ascii = text.fold(columns[2]);
            self.region_by_name
                .entry((country.to_string(), ascii))
                .or_insert(key.clone());
            self.regions.insert(key, region);
        };
        tab_columns("geonames_admin1", 4, |columns| add_region(columns, false));
        tab_columns("geonames_admin2", 4, |columns| add_region(columns, true));
        tab_columns("geonames_admin2", 2, |columns| {
            self.districts.insert(columns[0].to_string(), columns[1].to_string());
        });
    }

    fn load_cities(&mut self, text: &Text) {
        tab_columns("geonames_cities", 19, |columns| {
            // editors mark double entries in the name until somebody deletes them
            if columns[1].contains("DUPLICATE OF") {
                return;
            }
            let country = columns[8].to_string();
            let area = format!("{country}.{}", columns[10]);
            let district_key = format!("{area}.{}", columns[11]);
            let is_region = self.rules.has_district_regions(&country);
            let region_key = if is_region { district_key.clone() } else { area };
            let city = City {
                geonames_id: columns[0].parse().unwrap_or(0),
                kind: columns[7].to_string(),
                name: columns[1].to_string(),
                ascii: columns[2].to_string(),
                lat: columns[4].parse().unwrap_or(0.0),
                lon: columns[5].parse().unwrap_or(0.0),
                region: self.regions.contains_key(&region_key).then_some(region_key),
                district: (!is_region && self.districts.contains_key(&district_key))
                    .then_some(district_key),
                country,
                population: columns[14].parse().unwrap_or(0),
                timezone: columns[17].to_string(),
            };
            let index = self.cities.len();
            let mut names: HashSet<String> =
                columns[3].split(',').map(|name| text.fold(name)).collect();
            names.insert(text.fold(&city.name));
            names.insert(text.fold(&city.ascii));
            for name in names.into_iter().filter(|name| !name.is_empty()) {
                self.names.entry((city.country.clone(), name)).or_default().push(index);
            }
            self.grid.entry(cell(city.lat, city.lon)).or_default().push(index);
            self.city_by_id.insert(city.geonames_id, index);
            self.cities.push(city);
        });
        let sections = self.merge_sections();
        let mut largest: HashMap<String, usize> = HashMap::new();
        for (index, city) in self.cities.iter().enumerate() {
            if sections.contains_key(&index) {
                continue;
            }
            for key in
                [Some(city.country.clone()), city.region.clone()].into_iter().flatten()
            {
                let entry = largest.entry(key).or_insert(index);
                if self.cities[*entry].population < city.population {
                    *entry = index;
                }
            }
        }
        self.largest_city = largest;
    }

    fn merge_sections(&mut self) -> HashMap<usize, usize> {
        let cities = self.cities.iter().enumerate();
        let sections: HashMap<usize, usize> = cities
            .filter(|(_, city)| city.kind == self.rules.city_section)
            .filter_map(|(index, city)| Some((index, self.city_around(city)?)))
            .collect();

        let named = self.names.values_mut().flatten();
        for index in named.chain(self.city_by_id.values_mut()) {
            *index = sections.get(index).copied().unwrap_or(*index);
        }
        for cell in self.grid.values_mut() {
            cell.retain(|index| !sections.contains_key(index));
        }
        sections
    }

    fn city_around(&self, section: &City) -> Option<usize> {
        let (row, column) = cell(section.lat, section.lon);
        let nearby = neighbours(row, column, 1).into_iter();
        let nearby = nearby.filter_map(|key| self.grid.get(&key)).flatten().copied();
        let larger = nearby.filter(|&index| {
            let city = &self.cities[index];
            city.kind != self.rules.city_section
                && city.region == section.region
                && city.country == section.country
                && city.population > section.population
                && distance_km(section.lat, section.lon, city.lat, city.lon)
                    <= self.rules.city_radius_km
        });
        larger.max_by_key(|&index| {
            let city = &self.cities[index];
            let same_district =
                city.district.is_some() && city.district == section.district;
            (same_district, city.population)
        })
    }

    fn load_postal(&mut self) {
        let mut grid: HashMap<(i32, i32), Vec<PostalEntry>> = HashMap::new();
        tab_columns("geonames_postal", 11, |columns| {
            let (Ok(lat), Ok(lon)) =
                (columns[9].parse::<f64>(), columns[10].parse::<f64>())
            else {
                return;
            };
            let code = format!("{}\t{}", columns[0], columns[1]);
            grid.entry(cell(lat, lon)).or_default().push((code, lat, lon));
        });
        let radius = self.rules.postal_radius_km;
        let wikidata = wikidata_codes("wikidata_postal");
        for (index, city) in self.cities.iter().enumerate() {
            let (row, column) = cell(city.lat, city.lon);
            let mut nearby: Vec<(f64, &str)> = Vec::new();
            for cell_key in neighbours(row, column, 1) {
                for (code, lat, lon) in grid.get(&cell_key).into_iter().flatten() {
                    let (country, code) = code.split_once('\t').unwrap_or_default();
                    let distance = distance_km(city.lat, city.lon, *lat, *lon);
                    if country == city.country && distance <= radius {
                        nearby.push((distance, code));
                    }
                }
            }
            let nearest = nearby.iter().min_by(|a, b| a.0.total_cmp(&b.0));
            let id = city.geonames_id.to_string();
            let code = nearest
                .map(|&(_, code)| code)
                .or_else(|| self.rules.postal_codes.get(&id).map(String::as_str))
                .or_else(|| only_postal_code(wikidata.get(&id)?));
            if let Some(code) = code {
                self.postal.insert(index, code.to_string());
            }
        }
    }

    pub fn city_by_geonames(&self, id: u32) -> Option<usize> {
        self.city_by_id.get(&id).copied()
    }

    pub fn region_by_iso(&self, iso: &str) -> Option<&str> {
        self.region_by_iso.get(iso).map(String::as_str)
    }

    pub fn region_by_name(&self, text: &Text, country: &str, name: &str) -> Option<&str> {
        let key = (country.to_string(), text.fold(name));
        self.region_by_name.get(&key).map(String::as_str)
    }

    pub fn nearest(
        &self,
        lat: f64,
        lon: f64,
        country: Option<&str>,
        max_km: f64,
    ) -> Option<(usize, f64)> {
        let (row, column) = cell(lat, lon);
        let rings = (max_km / 111.0).ceil() as i32 + 1;
        let mut best: Option<(usize, f64)> = None;
        for ring in 0..=rings {
            let stretch = (ring as f64 / lat.to_radians().cos().max(0.05)).ceil() as i32;
            for cell_key in ring_cells(row, column, ring, stretch.min(180)) {
                for &index in self.grid.get(&cell_key).into_iter().flatten() {
                    let city = &self.cities[index];
                    if country.is_some_and(|country| country != city.country) {
                        continue;
                    }
                    let distance = distance_km(lat, lon, city.lat, city.lon);
                    if distance <= max_km && best.is_none_or(|(_, best)| distance < best)
                    {
                        best = Some((index, distance));
                    }
                }
            }
            if best.is_some_and(|(_, distance)| {
                distance < (ring as f64 - 1.0).max(0.0) * 111.0
            }) {
                break;
            }
        }
        best
    }

    pub fn snap(&self, lat: f64, lon: f64, country: &str) -> Option<(usize, f64)> {
        let in_country = self
            .rules
            .snap_radii_km
            .iter()
            .find_map(|&radius| self.nearest(lat, lon, Some(country), radius));
        in_country.or_else(|| self.nearest(lat, lon, None, self.rules.snap_fallback_km))
    }

    pub fn city_by_name(
        &self,
        text: &Text,
        country: &str,
        region: Option<&str>,
        name: &str,
        near: Option<(f64, f64)>,
    ) -> Option<usize> {
        let folded = text.fold(name);
        if folded.is_empty() {
            return None;
        }
        let candidates = self.names.get(&(country.to_string(), folded))?;
        let in_region: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&index| {
                region.is_some() && self.cities[index].region.as_deref() == region
            })
            .collect();
        let pool = if in_region.is_empty() { candidates.clone() } else { in_region };
        let Some((lat, lon)) = near else {
            return pool.into_iter().max_by_key(|&index| self.cities[index].population);
        };
        let distance = |index: &usize| {
            let city = &self.cities[*index];
            distance_km(lat, lon, city.lat, city.lon)
        };
        let closest =
            pool.into_iter().min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
        (distance(&closest) <= self.rules.name_match_km).then_some(closest)
    }

    pub fn largest_city(&self, key: &str) -> Option<usize> {
        self.largest_city.get(key).copied()
    }
}

fn wikidata_codes(name: &str) -> HashMap<String, Vec<String>> {
    let text = fs::read_to_string(input_path(name)).unwrap_or_default();
    let mut codes: HashMap<String, Vec<String>> = HashMap::new();
    for line in text.lines().skip(1) {
        if let Some((geonames, code)) = line.trim().split_once(',') {
            codes.entry(geonames.to_string()).or_default().push(code.to_string());
        }
    }
    codes
}

fn only_postal_code(codes: &[String]) -> Option<&str> {
    let [code] = codes else {
        return None;
    };
    // the others are ranges, notes and names
    let is_plain = |byte: u8| {
        byte.is_ascii_digit() || byte.is_ascii_uppercase() || b" -".contains(&byte)
    };
    let has_digit = code.bytes().any(|byte| byte.is_ascii_digit());
    let fits = (3..=10).contains(&code.len());
    (fits && has_digit && code.bytes().all(is_plain)).then_some(code)
}

fn natural_earth_codes() -> HashMap<String, String> {
    let bytes = fs::read(input_path("naturalearth_admin1")).unwrap_or_default();
    let mut codes = HashMap::new();
    if bytes.len() < 32 {
        return codes;
    }
    let header_length = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
    let record_length = u16::from_le_bytes([bytes[10], bytes[11]]) as usize;
    let mut fields = Vec::new();
    let mut offset = 1;
    for descriptor in
        bytes[32..header_length].chunks(32).take_while(|chunk| chunk[0] != 0x0d)
    {
        let name_end = descriptor[..11].iter().position(|&byte| byte == 0).unwrap_or(11);
        let name = String::from_utf8_lossy(&descriptor[..name_end]).to_string();
        let length = descriptor[16] as usize;
        fields.push((name, offset, length));
        offset += length;
    }
    let field = |name: &str| fields.iter().find(|(field, _, _)| field == name).cloned();
    let (Some(iso), Some(gn)) = (field("iso_3166_2"), field("gn_a1_code")) else {
        return codes;
    };
    for record in bytes[header_length..].chunks(record_length) {
        if record.len() < record_length {
            break;
        }
        let read = |(_, offset, length): &(String, usize, usize)| {
            let field = String::from_utf8_lossy(&record[*offset..offset + length]);
            field.trim_matches(['\0', ' ']).to_string()
        };
        let (iso, gn) = (read(&iso), read(&gn));
        if !gn.is_empty() && iso.len() > 3 && !iso.contains("~") {
            codes.insert(gn, iso);
        }
    }
    codes
}

fn neighbours(row: i32, column: i32, reach: i32) -> Vec<(i32, i32)> {
    let mut cells = Vec::new();
    for dr in -reach..=reach {
        for dc in -reach..=reach {
            cells.push((row + dr, column + dc));
        }
    }
    cells
}

fn ring_cells(row: i32, column: i32, ring: i32, stretch: i32) -> Vec<(i32, i32)> {
    let inner_stretch = if ring == 0 { -1 } else { ((ring - 1) * stretch) / ring.max(1) };
    let mut cells = Vec::new();
    for dr in -ring..=ring {
        for dc in -stretch..=stretch {
            if dr.abs() < ring && dc.abs() <= inner_stretch {
                continue;
            }
            let wrapped = (column + dc + 180).rem_euclid(360) - 180;
            cells.push((row + dr, wrapped));
        }
    }
    cells
}

#[derive(Clone, Copy, PartialEq)]
struct Vote {
    lat: f64,
    lon: f64,
    radius: f64,
    country: u16,
    region: Option<u32>,
    city: Option<u32>,
    is_too_wide: bool,
}

#[derive(Deserialize, Default)]
struct MmdbNames<'a> {
    #[serde(borrow, default)]
    en: Option<&'a str>,
}

#[derive(Deserialize, Default)]
struct MmdbArea<'a> {
    #[serde(default)]
    geoname_id: Option<u32>,
    #[serde(borrow, default)]
    iso_code: Option<&'a str>,
    #[serde(borrow, default)]
    names: MmdbNames<'a>,
}

#[derive(Deserialize, Default)]
struct MmdbLocation {
    #[serde(default)]
    latitude: Option<f64>,
    #[serde(default)]
    longitude: Option<f64>,
    #[serde(default)]
    accuracy_radius: Option<u16>,
    #[serde(default)]
    metro_code: Option<u16>,
}

#[derive(Deserialize, Default)]
struct MmdbPlace<'a> {
    #[serde(borrow, default)]
    city: MmdbArea<'a>,
    #[serde(borrow, default)]
    country: MmdbArea<'a>,
    #[serde(borrow, default)]
    registered_country: MmdbArea<'a>,
    #[serde(default)]
    location: MmdbLocation,
    #[serde(borrow, default)]
    subdivisions: Vec<MmdbArea<'a>>,
}

pub fn walk_mmdb(
    path: &Path,
    mut visit: impl FnMut(usize, Address, Address, &maxminddb::LookupResult<'_, Vec<u8>>),
) {
    let Ok(reader) = Reader::open_readfile(path) else {
        log(&format!("{}: missing", path.display()));
        return;
    };
    let Ok(networks) = reader.networks(WithinOptions::default()) else {
        return;
    };
    for result in networks.flatten() {
        let Ok(network) = result.network() else {
            continue;
        };
        let (family, address) = from_ip(network.network());
        let length = u32::from(network.prefix());
        let ipv4_in_ipv6 = match network.network() {
            IpAddr::V6(v6) => u128::from(v6) <= u128::from(u32::MAX),
            IpAddr::V4(_) => false,
        };
        let (family, length) = match (family, network.network()) {
            (4, IpAddr::V6(_)) => continue,
            (6, _) if ipv4_in_ipv6 => (4, length.saturating_sub(96)),
            _ => (family, length),
        };
        let (first, last) = prefix_range(family, address, length);
        visit(family, first, last, &result);
    }
}

#[derive(Default)]
struct VoteSource {
    spans: Families<u32>,
    votes: Vec<Vote>,
}

impl VoteSource {
    // no town has that many neighbouring addresses, it is the seat of their holder
    fn mark_too_wide(&mut self, widest: u32) {
        for span in &self.spans[slot(4)] {
            if span.last - span.first >= 1 << (32 - widest) {
                self.votes[span.value as usize].is_too_wide = true;
            }
        }
    }

    fn push(&mut self, family: usize, first: Address, last: Address, vote: Vote) {
        let reuse = self.votes.last().is_some_and(|previous| *previous == vote);
        if !reuse {
            self.votes.push(vote);
        }
        let id = self.votes.len() as u32 - 1;
        push_merged(&mut self.spans[slot(family)], first, last, id);
    }
}

pub fn resolve(
    geography: &Geography,
    text: &Text,
    geofeeds: &[GeofeedRow],
    unplaced: &[Vec<(Address, Address)>; 2],
    registry: &Families<Registration>,
) -> Places {
    let mut known = Known::default();
    let mut metro_mass: HashMap<(usize, u16), u128> = HashMap::new();
    let maxmind = maxmind_votes(geography, text, &mut known, &mut metro_mass);
    let dbip =
        dbip_votes(geography, text, &mut known, geography.rules.unstated_radius_km);
    let filler = ip2region_votes(geography, text, &mut known);
    let count = |source: &VoteSource| source.spans[0].len() + source.spans[1].len();
    log(&format!(
        "place votes: maxmind {} dbip {} ip2region {}",
        count(&maxmind),
        count(&dbip),
        count(&filler)
    ));
    let arbiter = ipinfo_countries(&mut known);
    let sources = [&maxmind, &dbip];
    let mut exact: Families<u32> = [0, 1].map(|family_slot| {
        let arbiter = &arbiter[family_slot];
        let voted = vote_family(geography, &mut known, sources, arbiter, family_slot);
        fill_gaps(geography, &mut known, &voted, &filler, family_slot)
    });
    let geofeed_spans = geofeed_points(geography, text, geofeeds, &mut known);
    for family_slot in 0..2 {
        let voted = exact[family_slot].iter().map(|span| span.with((1, span.value)));
        let published =
            geofeed_spans[family_slot].iter().map(|span| span.with((0, span.value)));
        let combined: Vec<Span<(u8, u32)>> = voted.chain(published).collect();
        let mut ranges: Vec<(Address, Address)> =
            combined.iter().map(Span::range).collect();
        ranges.extend(&unplaced[family_slot]);
        let mut output = Vec::new();
        sweep(&ranges, |first, last, active| {
            let placed: Vec<Span<(u8, u32)>> =
                active.iter().filter_map(|&index| combined.get(index)).cloned().collect();
            let size = |span: &Span<(u8, u32)>| span.last - span.first;
            let key = |span: &&Span<(u8, u32)>| (span.value.0, size(span));
            let Some(winner) = placed.iter().min_by_key(key).map(|span| span.value)
            else {
                return;
            };
            let point = |id: u32| &known.points.list[id as usize];
            let is_unplaced = placed.len() < active.len();
            let is_published = winner.0 == 0 && point(winner.1).city.is_some();
            if is_unplaced && !is_published {
                let registered = lookup(&registry[family_slot], first)
                    .map(|registration| String::from_utf8_lossy(&registration.country))
                    .filter(|code| geography.countries.contains_key(&**code));
                let mut country = country_only(geography, point(winner.1));
                if let Some(code) = registered {
                    country.country = known.country(&code);
                }
                return push_merged(&mut output, first, last, known.points.id(&country));
            }
            let voted = placed.iter().map(|span| span.value).find(|it| it.0 == 1);
            let row_size = placed.iter().filter(|span| span.value.0 == 0).map(size).min();
            let is_sharper = voted.zip(row_size).is_some_and(|((_, vote), row_size)| {
                let spans = &maxmind.spans[family_slot];
                let at = spans.partition_point(|span| span.first <= first);
                let is_narrower = at.checked_sub(1).is_some_and(|at| {
                    let span = &spans[at];
                    span.last >= first && span.last - span.first < row_size
                });
                let radius = geography.rules.sharp_radius_km;
                winner.0 == 0
                    && is_narrower
                    && beats(point(vote), point(winner.1), radius)
            });
            let refined = voted
                .filter(|&(_, vote)| is_sharper || refines(point(winner.1), point(vote)));
            push_merged(&mut output, first, last, refined.unwrap_or(winner).1);
        });
        exact[family_slot] = output;
    }
    Places {
        points: known.points.list,
        exact,
        region_keys: known.regions.list,
        country_codes: known.countries.list,
        metros: majority_metros(metro_mass),
    }
}

pub fn free_databases(geography: &Geography, text: &Text) -> [(&'static str, Places); 3] {
    let mut known = Known::default();
    let maxmind = maxmind_votes(geography, text, &mut known, &mut HashMap::new());
    let dbip = dbip_votes(geography, text, &mut known, 0.0);
    let ipinfo = ipinfo_countries(&mut known);
    let codes = known.countries.list;
    let countries = (0..codes.len() as u16).map(|country| Point {
        position: None,
        country,
        region: None,
        city: None,
        confidence: 0,
    });
    let places = |points, exact| Places {
        points,
        exact,
        region_keys: Vec::new(),
        country_codes: codes.clone(),
        metros: HashMap::new(),
    };
    [
        ("maxmind_geolite", places(vote_points(&maxmind), maxmind.spans)),
        ("dbip_lite", places(vote_points(&dbip), dbip.spans)),
        ("ipinfo_lite", places(countries.collect(), ipinfo)),
    ]
}

fn vote_points(source: &VoteSource) -> Vec<Point> {
    let point = |vote: &Vote| Point {
        position: Some(position(vote.lat, vote.lon, vote.radius)),
        country: vote.country,
        region: vote.region,
        city: vote.city,
        confidence: 0,
    };
    source.votes.iter().map(point).collect()
}

fn vote_family(
    geography: &Geography,
    known: &mut Known,
    sources: [&VoteSource; 2],
    arbiter: &[Span<u32>],
    family_slot: usize,
) -> Vec<Span<u32>> {
    let layers = sources.map(|source| &source.spans[family_slot]);
    let mut leaders: Vec<(usize, Span<u32>)> =
        layers[0].iter().map(|span| (0, span.clone())).collect();
    leaders.extend(minus(layers[1], layers[0]).into_iter().map(|span| (1, span)));
    leaders.sort_by_key(|(_, span)| span.first);
    let mut cursors = [0usize; 3];
    let mut voted = Vec::new();
    for (leader, span) in leaders {
        let follower = 1 - leader;
        let second =
            majority(layers[follower], &mut cursors[follower], span.first, span.last);
        let winner = sources[leader].votes[span.value as usize];
        let other = second.map(|vote| sources[follower].votes[vote as usize]);
        let point = known.points.id(&combine(geography, &winner, other.as_ref()));
        let overlapping = layers[follower][cursors[follower]..]
            .iter()
            .take_while(|piece| piece.first <= span.last);
        let mut next = Some(span.first);
        for piece in overlapping {
            let (first, last) = (piece.first.max(span.first), piece.last.min(span.last));
            let challenger = sources[follower].votes[piece.value as usize];
            let arbiter_country = majority(arbiter, &mut cursors[2], first, last);
            let (leading, second) = if overruled(&winner, &challenger, arbiter_country) {
                (&challenger, &winner)
            } else if lends_city(&winner, &challenger) {
                (&winner, &challenger)
            } else {
                continue;
            };
            if let Some(start) = next.filter(|&start| start < first) {
                push_merged(&mut voted, start, first - 1, point);
            }
            let refined = combine(geography, leading, Some(second));
            push_merged(&mut voted, first, last, known.points.id(&refined));
            next = last.checked_add(1);
        }
        if let Some(start) = next.filter(|&start| start <= span.last) {
            push_merged(&mut voted, start, span.last, point);
        }
    }
    voted
}

/// A source that is wrong more often than the others only names cities they do not.
fn fill_gaps(
    geography: &Geography,
    known: &mut Known,
    voted: &[Span<u32>],
    filler: &VoteSource,
    family_slot: usize,
) -> Vec<Span<u32>> {
    let fillers = &filler.spans[family_slot];
    let ranges: Vec<_> = voted.iter().chain(fillers).map(Span::range).collect();
    let mut filled = Vec::new();
    sweep(&ranges, |first, last, active| {
        let Some(mut id) = active.iter().find_map(|&at| voted.get(at)).map(|it| it.value)
        else {
            return;
        };
        let point = known.points.list[id as usize];
        let mut others = active.iter().filter_map(|at| at.checked_sub(voted.len()));
        let lender = others.next().map(|at| filler.votes[fillers[at].value as usize]);
        let lender = lender.filter(|lender| lender.country == point.country);
        if let Some(lender) = lender.filter(|_| point.city.is_none()) {
            let confidence = geography.rules.confidence.filled;
            let filled = Point { confidence, ..decide(geography, &lender, None) };
            id = known.points.id(&filled);
        }
        push_merged(&mut filled, first, last, id);
    });
    filled
}

fn combine(geography: &Geography, winner: &Vote, other: Option<&Vote>) -> Point {
    let point = match other.filter(|other| lends_city(winner, other)) {
        Some(lender) => borrow_city(geography, winner, lender),
        None => decide(geography, winner, other),
    };
    let widest = geography.rules.widest_city_radius_km;
    if point.position.is_none_or(|position| position.accuracy < widest) {
        return point;
    }
    let confidence = geography.rules.confidence.without_city;
    Point { region: None, city: None, confidence, ..point }
}

fn refines(geofeed: &Point, vote: &Point) -> bool {
    geofeed.city.is_none()
        && granularity(vote) < granularity(geofeed)
        && vote.country == geofeed.country
        && geofeed.region.is_none_or(|region| vote.region == Some(region))
}

/// A wide row of a geofeed names one city for many, a sharp range knows its own.
fn beats(vote: &Point, geofeed: &Point, sharp_radius_km: u32) -> bool {
    let is_sharp = vote.position.is_some_and(|it| it.accuracy <= sharp_radius_km);
    is_sharp && vote.city.is_some() && vote.country == geofeed.country
}

fn overruled(winner: &Vote, other: &Vote, arbiter_country: Option<u32>) -> bool {
    winner.country != other.country && arbiter_country == Some(u32::from(other.country))
}

fn ipinfo_countries(known: &mut Known) -> Families<u32> {
    #[derive(Deserialize)]
    struct Ipinfo<'a> {
        #[serde(borrow, default)]
        country_code: Option<&'a str>,
    }
    let mut spans = Families::default();
    walk_mmdb(&input_path("ipinfo_lite"), |family, first, last, result| {
        let Ok(Some(Ipinfo { country_code: Some(code) })) = result.decode::<Ipinfo>()
        else {
            return;
        };
        let country = u32::from(known.country(code));
        push_merged(&mut spans[slot(family)], first, last, country);
    });
    spans
}

fn majority(
    spans: &[Span<u32>],
    cursor: &mut usize,
    first: Address,
    last: Address,
) -> Option<u32> {
    while *cursor < spans.len() && spans[*cursor].last < first {
        *cursor += 1;
    }
    let mut votes: Vec<(u32, Address)> = Vec::new();
    for span in spans[*cursor..].iter().take_while(|span| span.first <= last) {
        let mass = span.last.min(last) - span.first.max(first);
        add_vote(&mut votes, span.value, mass);
    }
    heaviest(&votes)
}

/// How sure the point is and how sure the country is, null where nothing was measured.
pub fn confidences(geography: &Geography, point: &Point) -> [Option<u32>; 2] {
    let of_point = point.position.map(|_| point.confidence);
    [of_point, geography.rules.confidence.of_country(point)]
}

fn country_only(geography: &Geography, point: &Point) -> Point {
    Point {
        position: None,
        region: None,
        city: None,
        confidence: geography.rules.confidence.unplaced,
        ..*point
    }
}

fn position(lat: f64, lon: f64, accuracy: f64) -> Position {
    Position {
        lat: (lat * 1e4).round() as i32,
        lon: (lon * 1e4).round() as i32,
        accuracy: accuracy.round() as u32,
    }
}

pub fn granularity(point: &Point) -> usize {
    match (point.city, point.region) {
        (Some(_), _) => 0,
        (None, Some(_)) => 1,
        _ => 2,
    }
}

fn majority_metros(mass: HashMap<(usize, u16), u128>) -> HashMap<usize, u16> {
    let mut best: HashMap<usize, (u128, u16)> = HashMap::new();
    for ((city, metro), weight) in mass {
        let entry = best.entry(city).or_insert((0, metro));
        if weight > entry.0 || (weight == entry.0 && metro < entry.1) {
            *entry = (weight, metro);
        }
    }
    best.into_iter().map(|(city, (_, metro))| (city, metro)).collect()
}

fn vote_city<'a>(geography: &'a Geography, vote: &Vote) -> Option<&'a City> {
    vote.city.map(|city| &geography.cities[city as usize])
}

fn decide(geography: &Geography, winner: &Vote, other: Option<&Vote>) -> Point {
    Point {
        position: is_located(geography, winner)
            .then(|| position(winner.lat, winner.lon, winner.radius)),
        country: winner.country,
        region: winner.region,
        city: winner.city,
        confidence: confidence(geography, winner, other),
    }
}

fn lends_city(winner: &Vote, other: &Vote) -> bool {
    let region_agrees = winner.region.is_none() || winner.region == other.region;
    winner.city.is_none()
        && other.city.is_some()
        && !other.is_too_wide
        && winner.country == other.country
        && region_agrees
}

fn borrow_city(geography: &Geography, winner: &Vote, lender: &Vote) -> Point {
    let distance = distance_km(winner.lat, winner.lon, lender.lat, lender.lon);
    // where only the country is known, its middle is far from any city
    let radius = winner.radius.max(distance.min(geography.rules.unstated_radius_km));
    Point {
        position: Some(position(lender.lat, lender.lon, radius)),
        country: winner.country,
        region: lender.region,
        city: lender.city,
        confidence: geography.rules.confidence.within(radius, |row| row.borrowed),
    }
}

/// The measured chance that a place is within 50 km, or without a position in the country.
/// The radius a source states tells more about it than whether another source agrees.
fn confidence(geography: &Geography, winner: &Vote, other: Option<&Vote>) -> u32 {
    let rules = &geography.rules.confidence;
    let Some(city) = vote_city(geography, winner) else {
        return if is_located(geography, winner) {
            rules.without_city
        } else {
            other.map_or(rules.single_source_country, |other| {
                let agrees = winner.country == other.country;
                if agrees { rules.country_agrees } else { rules.country_disagrees }
            })
        };
    };
    let is_agreed =
        other.and_then(|other| vote_city(geography, other)).is_some_and(|it| {
            distance_km(city.lat, city.lon, it.lat, it.lon) <= rules.agreed_km
        });
    let column = |row: &RadiusConfidence| row.agreed;
    rules.within(winner.radius, if is_agreed { column } else { |row| row.disputed })
}

fn is_located(geography: &Geography, vote: &Vote) -> bool {
    let is_near = vote.radius > 0.0 && vote.radius <= geography.rules.country_radius_km;
    vote.city.is_some() || vote.region.is_some() || is_near
}

fn make_vote(
    geography: &Geography,
    known: &mut Known,
    country: &str,
    region: Option<&str>,
    city: Option<usize>,
    coordinates: (f64, f64),
    radius: f64,
) -> Vote {
    let city_index = city.filter(|&index| geography.cities[index].country == country);
    let (lat, lon, radius) = match city_index {
        Some(index) => {
            let city = &geography.cities[index];
            let distance = distance_km(coordinates.0, coordinates.1, city.lat, city.lon);
            (city.lat, city.lon, radius.max(distance))
        }
        None => (coordinates.0, coordinates.1, radius),
    };
    let region = city_index
        .and_then(|index| geography.cities[index].region.as_deref())
        .or(region)
        .map(|key| known.regions.id(key));
    Vote {
        lat,
        lon,
        radius,
        country: known.country(country),
        region,
        city: city_index.map(|index| index as u32),
        is_too_wide: false,
    }
}

fn locate(
    geography: &Geography,
    text: &Text,
    country: &str,
    region: Option<&str>,
    name: Option<&str>,
    coordinates: (f64, f64),
    snap_cache: &mut HashMap<(i64, i64, String), Option<usize>>,
) -> Option<usize> {
    let name = name.filter(|name| !name.is_empty())?;
    let named = |name: &str| {
        geography.city_by_name(text, country, region, name, Some(coordinates))
    };
    // DB-IP names the district too: "Bonn (Beuel)"
    let found = named(name).or_else(|| named(&without_note(name)?));
    if found.is_some() {
        return found;
    }
    let key =
        ((coordinates.0 * 1e4) as i64, (coordinates.1 * 1e4) as i64, country.to_string());
    *snap_cache.entry(key).or_insert_with(|| {
        let (index, _) = geography.snap(coordinates.0, coordinates.1, country)?;
        (geography.cities[index].country == country).then_some(index)
    })
}

fn maxmind_votes(
    geography: &Geography,
    text: &Text,
    known: &mut Known,
    metro_mass: &mut HashMap<(usize, u16), u128>,
) -> VoteSource {
    let mut source = VoteSource::default();
    let mut cache = HashMap::new();
    walk_mmdb(&input_path("geolite2_city"), |family, first, last, result| {
        let Ok(Some(place)) = result.decode::<MmdbPlace>() else {
            return;
        };
        let country_area = if place.country.iso_code.is_some() {
            &place.country
        } else {
            &place.registered_country
        };
        let Some(country) = country_area.iso_code else {
            return;
        };
        // copied from registries, no company is there
        if country == "AQ" && place.registered_country.iso_code == Some(country) {
            return;
        }
        let (Some(lat), Some(lon)) = (place.location.latitude, place.location.longitude)
        else {
            return;
        };
        if lat == 0.0 && lon == 0.0 {
            return;
        }
        let region = place
            .subdivisions
            .first()
            .and_then(|area| area.iso_code)
            .and_then(|code| geography.region_by_iso(&format!("{country}-{code}")));
        let country_only = place.country.iso_code.is_none();
        let name = place.city.names.en;
        let city = place.city.geoname_id.and_then(|id| geography.city_by_geonames(id));
        let city = city.or_else(|| {
            locate(geography, text, country, region, name, (lat, lon), &mut cache)
        });
        let city = city.filter(|_| !country_only);
        let region = region.filter(|_| !country_only);
        let radius = f64::from(place.location.accuracy_radius.unwrap_or(0));
        let vote = make_vote(geography, known, country, region, city, (lat, lon), radius);
        if let (Some(city), Some(metro)) = (city, place.location.metro_code) {
            *metro_mass.entry((city, metro)).or_default() += last - first + 1;
        }
        source.push(family, first, last, vote);
    });
    source
}

fn dbip_votes(
    geography: &Geography,
    text: &Text,
    known: &mut Known,
    radius: f64,
) -> VoteSource {
    let mut source = VoteSource::default();
    let mut cache = HashMap::new();
    walk_mmdb(&input_path("dbip_city"), |family, first, last, result| {
        let Ok(Some(place)) = result.decode::<MmdbPlace>() else {
            return;
        };
        let (Some(country), Some(lat), Some(lon)) =
            (place.country.iso_code, place.location.latitude, place.location.longitude)
        else {
            return;
        };
        let region_name = place.subdivisions.first().and_then(|area| area.names.en);
        let region =
            region_name.and_then(|name| geography.region_by_name(text, country, name));
        let name = place.city.names.en;
        let city = locate(geography, text, country, region, name, (lat, lon), &mut cache);
        let vote = make_vote(geography, known, country, region, city, (lat, lon), radius);
        source.push(family, first, last, vote);
    });
    source.mark_too_wide(geography.rules.widest_borrowed_block);
    source
}

fn ip2region_votes(geography: &Geography, text: &Text, known: &mut Known) -> VoteSource {
    let mut source = VoteSource::default();
    let radius = geography.rules.unstated_radius_km;
    let file = fs::read_to_string(input_path("ip2region")).unwrap_or_default();
    for line in file.lines() {
        let columns: Vec<&str> = line.split('|').collect();
        let [first, last, _, _, name, _, "CN"] = columns[..] else {
            continue;
        };
        // without the ending of a city the same name is a town elsewhere too
        let city = Some(name).filter(|name| name.ends_with('市'));
        let city =
            city.and_then(|name| geography.city_by_name(text, "CN", None, name, None));
        let range = parse_address(first).zip(parse_address(last));
        let Some((index, ((family, first), (_, last)))) = city.zip(range) else {
            continue;
        };
        let center = (geography.cities[index].lat, geography.cities[index].lon);
        let vote = make_vote(geography, known, "CN", None, city, center, radius);
        source.push(family, first, last, vote);
    }
    source
}

#[derive(Clone)]
pub struct GeofeedRow {
    pub family: usize,
    pub first: Address,
    pub last: Address,
    pub country: String,
    pub region: String,
    pub city: String,
}

fn geofeed_points(
    geography: &Geography,
    text: &Text,
    rows: &[GeofeedRow],
    known: &mut Known,
) -> Families<u32> {
    let mut spans = Families::default();
    let mut rows: Vec<&GeofeedRow> = rows.iter().collect();
    rows.sort_by_key(|row| (row.family, row.first, std::cmp::Reverse(row.last)));
    let is_around = |row: &GeofeedRow, next: &&GeofeedRow| {
        next.family == row.family && next.first <= row.last && next.last != row.last
    };
    for (index, row) in rows.iter().enumerate() {
        let Some((city, region)) = place_geofeed_row(geography, text, row) else {
            continue;
        };
        let anchor = city.or_else(|| geography.largest_city(region?));
        let anchor = anchor.map(|index| &geography.cities[index]);
        let rules = &geography.rules;
        let radius =
            if city.is_some() { rules.city_radius_km } else { rules.unstated_radius_km };
        let point = Point {
            position: anchor.map(|anchor| position(anchor.lat, anchor.lon, radius)),
            country: known.country(&row.country),
            region: region.map(|key| known.regions.id(key)),
            city: city.map(|index| index as u32),
            confidence: if anchor.is_none() {
                rules.confidence.published_country
            } else if city.is_none() {
                rules.confidence.without_city
            } else if rows.get(index + 1).is_some_and(|next| is_around(row, next)) {
                rules.confidence.published_around
            } else {
                rules.confidence.published
            },
        };
        let value = known.points.id(&point);
        spans[slot(row.family)].push(Span { first: row.first, last: row.last, value });
    }
    spans.map(|mut family: Vec<Span<u32>>| {
        family.sort_by_key(|span| (span.first, std::cmp::Reverse(span.last)));
        narrowest(&family)
    })
}

pub fn place_geofeed_row<'a>(
    geography: &'a Geography,
    text: &Text,
    row: &GeofeedRow,
) -> Option<(Option<usize>, Option<&'a str>)> {
    if !geography.countries.contains_key(&row.country) {
        return None;
    }
    let region = geography.region_by_iso(&row.region);
    let city = geography.city_by_name(text, &row.country, region, &row.city, None);
    let region =
        city.and_then(|index| geography.cities[index].region.as_deref()).or(region);
    Some((city, region))
}

fn vouched(allowed: &[(usize, Address, Address)], row: &GeofeedRow) -> bool {
    let index = allowed.partition_point(|&(family, first, _)| {
        (family, first) <= (row.family, row.first)
    });
    index > 0 && {
        let (family, _, last) = allowed[index - 1];
        family == row.family && last >= row.last
    }
}

fn announced_by(
    asns: &[u32],
    announced: &Families<Route>,
) -> Vec<(usize, Address, Address)> {
    let ranges = [4, 6].into_iter().flat_map(|family| {
        let spans = announced[slot(family)].iter();
        let own = spans.filter(|span| asns.contains(&span.value.asn));
        own.map(move |span| (family, span.first, span.last))
    });
    ranges.collect()
}

pub fn collect_geofeeds(
    claims: &crate::feeds::Claims,
    networks: &crate::network::Networks,
) -> Vec<GeofeedRow> {
    let mut rows = claims.geofeed_rows.clone();
    let mut by_url: BTreeMap<&str, Vec<(usize, Address, Address)>> = BTreeMap::new();
    for reference in &networks.whois_geofeeds {
        let range = (reference.family, reference.first, reference.last);
        by_url.entry(reference.url.as_str()).or_default().push(range);
    }
    let (mut accepted, mut rejected) = (0usize, 0usize);
    let mut vouch = |allowed, published: Vec<GeofeedRow>| {
        let allowed = merged_intervals(allowed);
        let total = published.len();
        let before = rows.len();
        rows.extend(published.into_iter().filter(|row| vouched(&allowed, row)));
        accepted += rows.len() - before;
        rejected += total - (rows.len() - before);
    };
    for (asns, published) in &claims.announced_rows {
        vouch(announced_by(asns, &networks.announced), published.clone());
    }
    for (url, allowed) in by_url {
        let bytes = fs::read(crate::fetch::geofeed_file(url)).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        vouch(allowed, crate::feeds::parse_geofeed(&text));
    }
    log(&format!(
        "geofeeds: {} published rows, {accepted} vouched rows, {rejected} rejected",
        claims.geofeed_rows.len()
    ));
    let mut known = HashSet::new();
    rows.retain(|row| known.insert((row.family, row.first, row.last)));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_count_only_where_their_operator_announces_the_range() {
        let route = |asn, first, last| {
            let value = Route { asn, prefix: 24, rpki: 0 };
            Span { first, last, value }
        };
        let announced =
            [vec![route(1, 0, 255), route(2, 256, 511), route(3, 512, 767)], vec![]];
        let allowed = merged_intervals(announced_by(&[1, 2], &announced));

        let row = |first, last| GeofeedRow {
            family: 4,
            first,
            last,
            country: String::new(),
            region: String::new(),
            city: String::new(),
        };
        assert!(vouched(&allowed, &row(16, 31)));
        assert!(vouched(&allowed, &row(0, 511)));
        assert!(!vouched(&allowed, &row(256, 767)));
        assert!(!vouched(&allowed, &row(512, 527)));
    }

    #[test]
    fn only_a_sharp_range_of_the_same_country_beats_a_wide_geofeed_row() {
        let point = |country, city, accuracy| Point {
            position: Some(position(0.0, 0.0, accuracy)),
            country,
            region: None,
            city,
            confidence: 0,
        };
        let row = point(1, Some(7), 25.0);
        assert!(beats(&point(1, Some(8), 20.0), &row, 20));
        for vote in [point(1, Some(8), 50.0), point(1, None, 5.0), point(2, Some(8), 5.0)]
        {
            assert!(!beats(&vote, &row, 20));
        }
    }

    #[test]
    fn only_a_single_plain_postal_code_counts() {
        let read = |codes: &[&str]| {
            let codes: Vec<String> = codes.iter().map(|code| code.to_string()).collect();
            only_postal_code(&codes).map(String::from)
        };
        assert_eq!(read(&["050000"]).as_deref(), Some("050000"));
        assert_eq!(read(&["AD100"]).as_deref(), Some("AD100"));
        assert_eq!(read(&["11511\u{2013}11668"]), None);
        assert_eq!(read(&["100001", "100002"]), None);
        assert_eq!(read(&["CEDEX"]), None);
    }

    #[test]
    fn the_radius_is_that_of_the_source_whatever_others_say() {
        let mut geography = Geography::default();
        geography.rules.country_radius_km = 100.0;
        geography.rules.unstated_radius_km = 500.0;
        let vote = |lat, radius, city| Vote {
            lat,
            lon: 0.0,
            radius,
            country: 0,
            region: None,
            city,
            is_too_wide: false,
        };
        let accuracy = |point: Point| point.position.map(|position| position.accuracy);
        let far = vote(5.0, 500.0, Some(2));
        let known =
            decide(&geography, &vote(0.0, 50.0, None), Some(&vote(5.0, 500.0, None)));
        assert_eq!(accuracy(known), Some(50));
        let borrowed = borrow_city(&geography, &vote(30.0, 1000.0, None), &far);
        assert_eq!(accuracy(borrowed), Some(1000));
        let borrowed = borrow_city(&geography, &vote(0.0, 50.0, None), &far);
        assert_eq!(accuracy(borrowed), Some(500));
    }

    #[test]
    fn a_range_without_city_borrows_every_city_of_the_other_source() {
        let mut geography = Geography::default();
        geography.rules.widest_city_radius_km = 1000;
        let vote = |city, lat| Vote {
            lat,
            lon: 0.0,
            radius: 0.0,
            country: 0,
            region: None,
            city,
            is_too_wide: false,
        };
        let source = |votes: Vec<(Address, Address, Vote)>| {
            let mut source = VoteSource::default();
            votes
                .into_iter()
                .for_each(|(first, last, vote)| source.push(4, first, last, vote));
            source
        };
        let leader = source(vec![(0, 99, vote(None, 9.0))]);
        let lender =
            source(vec![(0, 69, vote(Some(1), 1.0)), (70, 99, vote(Some(2), 2.0))]);

        let mut known = Known::default();
        let voted = vote_family(&geography, &mut known, [&leader, &lender], &[], 0);

        let cities: Vec<_> = voted
            .iter()
            .map(|span| (span.range(), known.points.list[span.value as usize].city))
            .collect();
        assert_eq!(cities, [((0, 69), Some(1)), ((70, 99), Some(2))]);
    }

    #[test]
    fn the_third_source_only_names_cities_where_the_others_name_none() {
        let rules = serde_json::from_str(include_str!("../../../data/place.json"));
        let geography = Geography {
            rules: rules.unwrap(),
            cities: vec![City::default(), City::default(), City::default()],
            ..Geography::default()
        };
        let vote = |country, city| Vote {
            lat: 1.0,
            lon: 0.0,
            radius: 0.0,
            country,
            region: None,
            city,
            is_too_wide: false,
        };
        let mut known = Known::default();
        let mut id = |country, city| {
            let point = decide(&geography, &vote(country, city), None);
            known.points.id(&point)
        };
        let span = |first, last, value| Span { first, last, value };
        let voted = [
            span(0, 9, id(0, None)),
            span(10, 19, id(0, Some(1))),
            span(20, 29, id(1, None)),
        ];
        let mut filler = VoteSource::default();
        filler.push(4, 5, 40, vote(0, Some(2)));

        let filled = fill_gaps(&geography, &mut known, &voted, &filler, 0);

        let cities: Vec<_> = filled
            .iter()
            .map(|span| (span.range(), known.points.list[span.value as usize].city))
            .collect();
        let expected =
            [((0, 4), None), ((5, 9), Some(2)), ((10, 19), Some(1)), ((20, 29), None)];
        assert_eq!(cities, expected);
    }

    #[test]
    fn a_circle_as_wide_as_a_country_names_no_city() {
        let rules = serde_json::from_str(include_str!("../../../data/place.json"));
        let geography = Geography { rules: rules.unwrap(), ..Geography::default() };
        let vote = Vote {
            lat: 0.0,
            lon: 0.0,
            radius: 1000.0,
            country: 0,
            region: Some(3),
            city: None,
            is_too_wide: false,
        };
        let point = combine(&geography, &vote, None);
        assert_eq!((point.city, point.region), (None, None));
    }

    #[test]
    fn confidence_follows_the_radius_first() {
        let rules = serde_json::from_str(include_str!("../../../data/place.json"));
        let city = |lat| City { lat, ..City::default() };
        let geography = Geography {
            rules: rules.unwrap(),
            cities: vec![city(0.0), city(0.1), city(5.0)],
            ..Geography::default()
        };
        let vote = |city, radius| Vote {
            lat: 0.0,
            lon: 0.0,
            radius,
            country: 0,
            region: None,
            city,
            is_too_wide: false,
        };
        let score = |radius, other: Option<u32>| {
            let other = other.map(|city| vote(Some(city), 500.0));
            confidence(&geography, &vote(Some(0), radius), other.as_ref())
        };
        assert_eq!(score(5.0, Some(1)), 94);
        assert_eq!(score(5.0, Some(2)), 82);
        assert_eq!(score(200.0, Some(0)), 59);
        assert_eq!(score(200.0, None), 24);
        assert_eq!(score(1000.0, Some(2)), 58);
        assert_eq!(confidence(&geography, &vote(None, 1000.0), None), 55);

        let point = |is_located: bool, confidence| Point {
            position: is_located.then(|| position(0.0, 0.0, 5.0)),
            country: 0,
            region: None,
            city: None,
            confidence,
        };
        let both = |is_located, score| confidences(&geography, &point(is_located, score));
        assert_eq!(both(true, 24), [Some(24), Some(99)]);
        assert_eq!(both(false, 55), [None, Some(55)]);
        assert_eq!(both(false, geography.rules.confidence.unplaced), [None, None]);
        let rules = &geography.rules.confidence;
        let by_radius = rules.by_radius_km.iter();
        let used = by_radius.flat_map(|row| [row.agreed, row.disputed, row.borrowed]);
        let others = [
            rules.published,
            rules.published_around,
            rules.wider,
            rules.without_city,
            rules.filled,
        ];
        for score in used.chain(others) {
            assert!(both(true, score)[1].is_some(), "{score} has no country");
        }
    }

    #[test]
    fn a_block_too_wide_for_a_town_lends_no_city() {
        let empty = Vote {
            lat: 1.0,
            lon: 0.0,
            radius: 0.0,
            country: 0,
            region: None,
            city: None,
            is_too_wide: false,
        };
        let town = |city| Vote { city: Some(city), ..empty };
        let mut lender = VoteSource::default();
        lender.push(4, 0, (1 << 17) - 1, town(1));
        lender.push(4, 1 << 17, 1 << 19, town(2));
        lender.mark_too_wide(15);
        assert!(lends_city(&empty, &lender.votes[0]));
        assert!(!lends_city(&empty, &lender.votes[1]));
    }
}
