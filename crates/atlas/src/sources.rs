// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

use flate2::read::MultiGzDecoder;
use serde::Deserialize;
use serde_json::Value;

use crate::{space::parse_range, world::item_id};

const REGISTRIES: [&str; 5] = ["afrinic", "apnic", "arin", "lacnic", "ripencc"];
const UNKNOWN_DATES: [&str; 2] = ["00000000", "19700101"];

pub struct Sources {
    pub directory: PathBuf,
}

#[derive(Deserialize)]
struct Measured {
    #[serde(rename = "AS")]
    asn: u32,
    #[serde(rename = "CC")]
    country: String,
    #[serde(rename = "Users")]
    users: u64,
    #[serde(rename = "Percent of CC Pop")]
    country_percent: f64,
    #[serde(rename = "Percent of Internet")]
    world_percent: f64,
}

#[derive(Default)]
pub struct NetworkUsers {
    pub total: u64,
    pub world_percent: f64,
    pub countries: HashMap<String, u64>,
}

#[derive(Default)]
pub struct CountryUsers {
    pub networks: HashMap<u32, u64>,
    percent: f64,
}

#[derive(Default)]
pub struct Users {
    pub networks: HashMap<u32, NetworkUsers>,
    pub countries: HashMap<String, CountryUsers>,
}

impl CountryUsers {
    fn total(&self) -> f64 {
        self.networks.values().sum::<u64>() as f64
    }

    pub fn people(&self) -> u64 {
        (self.total() * 100.0 / self.percent) as u64
    }

    pub fn percent_of(&self, asn: u32) -> Option<f64> {
        let users = *self.networks.get(&asn)?;
        Some(rounded(users as f64 * 100.0 / self.total(), 2))
    }
}

impl Users {
    fn new(measured: Vec<Measured>) -> Self {
        let mut users = Self::default();
        for found in measured.into_iter().filter(|found| found.users > 0) {
            let country = users.countries.entry(found.country.clone()).or_default();
            country.percent += found.country_percent;
            *country.networks.entry(found.asn).or_default() += found.users;

            let network = users.networks.entry(found.asn).or_default();
            network.total += found.users;
            network.world_percent += found.world_percent;
            *network.countries.entry(found.country).or_default() += found.users;
        }
        for network in users.networks.values_mut() {
            network.world_percent = rounded(network.world_percent, 4);
        }
        users
    }

    pub fn country_percent(&self, asn: u32, country: &str) -> Option<f64> {
        self.countries.get(country)?.percent_of(asn)
    }
}

pub struct Registration {
    pub registry: String,
    pub date: String,
    pub status: String,
}

#[derive(Deserialize, Default, Clone)]
pub struct WikidataCompany {
    pub item: String,
    pub website: String,
    pub founded: String,
    #[serde(skip)]
    pub employees: Option<Employees>,
    pub parent: String,
    pub headquarters: String,
    pub description: String,
}

#[derive(Deserialize, Clone)]
pub struct Employees {
    item: String,
    pub year: u32,
    #[serde(rename = "employees")]
    pub count: f64,
}

#[derive(Deserialize)]
pub struct Operated {
    pub network: OperatedNetwork,
    pub company: Option<KnownCompany>,
}

#[derive(Deserialize)]
pub struct OperatedNetwork {
    pub asn: u32,
    pub handle: Option<String>,
    pub users: Option<u64>,
    pub operator: Value,
}

#[derive(Deserialize)]
pub struct KnownCompany {
    pub legal: Option<LegalEntity>,
    pub wikidata: Option<KnownItem>,
}

#[derive(Deserialize)]
pub struct KnownItem {
    pub id: String,
    pub matched_by: String,
}

#[derive(Deserialize)]
pub struct LegalEntity {
    pub lei: String,
}

pub struct Registered {
    pub first: u128,
    pub last: u128,
    pub registry: &'static str,
    pub company: Box<str>,
    pub country: Box<str>,
    pub status: Box<str>,
    pub created: Box<str>,
}

#[derive(Default)]
pub struct Organisations {
    pub names: HashMap<String, (String, String)>,
    pub holders: HashMap<String, String>,
}

impl Organisations {
    pub fn add(&mut self, operator: &Value) -> String {
        let text = |field: &str| operator[field].as_str().unwrap_or_default();
        let (name, country) = (text("company"), text("country"));
        let id = company_id(name, country);
        if !id.is_empty() {
            self.names.entry(id.clone()).or_insert((name.into(), country.into()));
        }
        id
    }
}

impl Sources {
    fn open(&self, name: &str) -> io::Result<File> {
        let path = self.directory.join(name);
        File::open(&path)
            .map_err(|error| io::Error::other(format!("{}: {error}", path.display())))
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.directory.join(name)
    }

    pub fn reader(&self, name: &str) -> io::Result<BufReader<Box<dyn Read>>> {
        let file = self.open(name)?;
        let input: Box<dyn Read> = match Path::new(name).extension() {
            Some(kind) if kind == "gz" => Box::new(MultiGzDecoder::new(file)),
            Some(kind) if kind == "zst" => Box::new(zstd::Decoder::new(file)?),
            Some(kind) if kind == "bz2" => {
                Box::new(bzip2::read::MultiBzDecoder::new(file))
            }
            _ => Box::new(file),
        };
        Ok(BufReader::with_capacity(1 << 20, input))
    }

    pub fn lines(&self, name: &str) -> io::Result<impl Iterator<Item = String>> {
        let lines = self.reader(name)?.split(b'\n');
        Ok(lines
            .map(|line| line.expect("readable source"))
            .map(|line| text(&line).trim_end().to_string()))
    }

    pub fn users(&self) -> io::Result<Users> {
        #[derive(Deserialize)]
        struct Answer {
            #[serde(rename = "Data")]
            data: Vec<Measured>,
        }
        let answer: Answer =
            serde_json::from_reader(BufReader::new(self.open("aspop.json")?))?;
        Ok(Users::new(answer.data))
    }

    pub fn registrations(&self) -> io::Result<HashMap<u32, Registration>> {
        let mut registrations = HashMap::new();
        for line in self.lines("delegated.txt")? {
            let fields: Vec<&str> = line.split('|').collect();
            let &[registry, _, "asn", start, count, date, status, ..] = &fields[..]
            else {
                continue;
            };
            let (Ok(start), Ok(count)) = (start.parse::<u32>(), count.parse::<u32>())
            else {
                continue;
            };
            if !matches!(status, "allocated" | "assigned") {
                continue;
            }
            for asn in start..start.saturating_add(count) {
                registrations.insert(
                    asn,
                    Registration {
                        registry: registry.to_string(),
                        date: day(date),
                        status: status.to_string(),
                    },
                );
            }
        }
        Ok(registrations)
    }

    pub fn ranking(&self, name: &str) -> io::Result<Vec<String>> {
        let mut archive = zip::ZipArchive::new(self.open(name)?)?;
        let rows = io::read_to_string(archive.by_index(0)?)?;
        let names = rows.lines().filter_map(|row| row.split_once(','));
        Ok(names.map(|(_, name)| name.trim().to_string()).collect())
    }

    pub fn wikidata(&self) -> io::Result<HashMap<String, WikidataCompany>> {
        // sorted by year, so the newest count stays
        let counted = self.table::<Employees>("wikidata-employees.csv")?.into_iter();
        let mut counted: HashMap<String, Employees> =
            counted.map(|stated| (item_id(&stated.item).into(), stated)).collect();
        let rows = self.table::<WikidataCompany>("wikidata.csv")?.into_iter();
        let companies = rows.map(|mut company| {
            let id = item_id(&company.item).to_string();
            company.employees = counted.remove(&id);
            (id, company)
        });
        Ok(companies.collect())
    }

    pub fn operators(&self) -> io::Result<Vec<Operated>> {
        let lines = self.lines("operators.jsonl.zst")?;
        lines.map(|line| serde_json::from_str(&line).map_err(io::Error::from)).collect()
    }

    pub fn holders(
        &self,
        companies: &HashMap<u32, String>,
    ) -> io::Result<HashMap<String, String>> {
        let mut holders: HashMap<String, Vec<&String>> = HashMap::new();
        for line in self.lines("delegated.txt")? {
            let fields: Vec<&str> = line.split('|').collect();
            let &[registry, _, "asn", asn, _, _, _, holder, ..] = &fields[..] else {
                continue;
            };
            let company = asn.parse().ok().and_then(|asn| companies.get(&asn));
            holders
                .entry(format!("{registry}/{holder}"))
                .or_default()
                .extend(company.filter(|company| !company.is_empty()));
        }
        let named = holders.into_iter().filter_map(|(holder, companies)| {
            let company = shared_by_most(&companies)?.clone();
            Some((holder, company))
        });
        Ok(named.collect())
    }

    pub fn registered(
        &self,
        holders: &HashMap<String, String>,
    ) -> io::Result<Vec<Registered>> {
        let lines = self.lines("delegated.txt")?;
        Ok(lines.filter_map(|line| delegation(&line, holders)).collect())
    }
}

fn shared_by_most<'a>(companies: &[&'a String]) -> Option<&'a String> {
    let mut counts: HashMap<&String, usize> = HashMap::new();
    for company in companies {
        *counts.entry(company).or_default() += 1;
    }
    let most = counts.into_iter().find(|(_, count)| count * 2 > companies.len());
    most.map(|(company, _)| company)
}

fn company_id(name: &str, country: &str) -> String {
    let words = name.split(|letter: char| !letter.is_alphanumeric());
    let words = words.chain([country]).filter(|word| !word.is_empty());
    if name.is_empty() {
        return String::new();
    }
    words.collect::<Vec<_>>().join("-").to_lowercase()
}

fn text(line: &[u8]) -> String {
    match std::str::from_utf8(line) {
        Ok(line) => line.to_string(),
        Err(_) => line.iter().map(|&byte| byte as char).collect(),
    }
}

fn day(date: &str) -> String {
    if date.len() != 8 || UNKNOWN_DATES.contains(&date) {
        return String::new();
    }
    [&date[..4], &date[4..6], &date[6..]].join("-")
}

fn rounded(number: f64, digits: i32) -> f64 {
    let scale = 10_f64.powi(digits);
    (number * scale).round() / scale
}

fn delegation(line: &str, holders: &HashMap<String, String>) -> Option<Registered> {
    let fields: Vec<&str> = line.split('|').collect();
    let &[registry, country, family, start, size, date, status, holder, ..] = &fields[..]
    else {
        return None;
    };
    let registry = REGISTRIES.into_iter().find(|known| *known == registry)?;
    if !matches!(status, "allocated" | "assigned") {
        return None;
    }
    let (first, last) = match family {
        "ipv4" => {
            let (first, _) = parse_range(&format!("{start}/32"))?;
            (first, first + size.parse::<u128>().ok()? - 1)
        }
        "ipv6" => parse_range(&format!("{start}/{size}"))?,
        _ => return None,
    };
    Some(Registered {
        first,
        last,
        registry,
        company: holders
            .get(&format!("{}/{holder}", fields[0]))
            .map_or("", |company| company)
            .into(),
        country: country.into(),
        status: status.into(),
        created: day(date).into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_company_is_named_by_its_name_and_country() {
        assert_eq!(company_id("Google LLC", "US"), "google-llc-us");
        assert_eq!(company_id("A.B. & Söhne", "DE"), "a-b-söhne-de");
        assert_eq!(company_id("", "DE"), "");
    }

    #[test]
    fn a_holder_is_the_company_of_most_of_its_networks() {
        let [one, two] = ["one", "two"].map(String::from);
        assert_eq!(shared_by_most(&[&one, &one, &two]), Some(&one));
        assert_eq!(shared_by_most(&[&one, &two]), None);

        let holders = HashMap::from([("ripencc/x".to_string(), one)]);
        let line = "ripencc|NL|ipv4|37.0.8.0|2048|20111207|assigned|x|e-stats";
        let range = delegation(line, &holders).unwrap();
        assert_eq!((&*range.company, range.registry), ("one", "ripencc"));
        assert_eq!((range.last - range.first, &*range.created), (2047, "2011-12-07"));
    }

    #[test]
    fn placeholders_are_no_dates() {
        assert_eq!(day("20111207"), "2011-12-07");
        for unknown in ["", "00000000", "19700101"] {
            assert_eq!(day(unknown), "");
        }
    }

    #[test]
    fn users_are_counted_in_the_country_where_they_are() {
        let measured = |asn, country: &str, users, country_percent| Measured {
            asn,
            country: country.into(),
            users,
            country_percent,
            world_percent: 0.0295,
        };
        let users = Users::new(vec![
            measured(1, "US", 60, 90.0),
            measured(1, "YE", 500, 50.0),
            measured(2, "US", 20, 30.0),
        ]);
        assert_eq!(users.networks[&1].total, 560);
        assert_eq!(users.networks[&1].world_percent, 0.059);
        assert_eq!(users.countries["US"].people(), 66);
        assert_eq!(users.country_percent(1, "US"), Some(75.0));
        assert_eq!(users.country_percent(2, "YE"), None);
    }
}
