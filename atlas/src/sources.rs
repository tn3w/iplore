use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

use flate2::read::MultiGzDecoder;
use serde::Deserialize;
use serde_json::Value;

use crate::space::parse_range;

pub struct Sources {
    pub directory: PathBuf,
}

#[derive(Deserialize)]
pub struct Users {
    #[serde(rename = "AS")]
    pub asn: u32,
    #[serde(rename = "Users")]
    pub users: u64,
    #[serde(rename = "Percent of CC Pop")]
    pub country_percent: f64,
    #[serde(rename = "Percent of Internet")]
    pub world_percent: f64,
}

pub struct Registration {
    pub registry: String,
    pub date: String,
    pub status: String,
}

#[derive(Deserialize, Default, Clone)]
pub struct WikidataCompany {
    pub asn: String,
    pub item: String,
    pub website: String,
    pub founded: String,
    pub employees: String,
    pub parent: String,
    pub headquarters: String,
    pub description: String,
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

    pub fn users(&self) -> io::Result<HashMap<u32, Users>> {
        #[derive(Deserialize)]
        struct Answer {
            #[serde(rename = "Data")]
            data: Vec<Users>,
        }
        let answer: Answer =
            serde_json::from_reader(BufReader::new(self.open("aspop.json")?))?;
        let mut networks: HashMap<u32, Users> = HashMap::new();
        for found in answer.data {
            let Some(known) = networks.get_mut(&found.asn) else {
                networks.insert(found.asn, found);
                continue;
            };
            known.users += found.users;
            known.world_percent += found.world_percent;
            known.country_percent = known.country_percent.max(found.country_percent);
        }
        Ok(networks)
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
            if !matches!(status, "allocated" | "assigned") || date.len() != 8 {
                continue;
            }
            for asn in start..start.saturating_add(count) {
                registrations.insert(
                    asn,
                    Registration {
                        registry: registry.to_uppercase(),
                        date: [&date[..4], &date[4..6], &date[6..]].join("-"),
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

    pub fn wikidata(&self) -> io::Result<HashMap<u32, WikidataCompany>> {
        let mut companies = HashMap::new();
        for row in csv::Reader::from_reader(self.open("wikidata.csv")?).deserialize() {
            let company: WikidataCompany = row?;
            if let Ok(asn) = company.asn.parse() {
                companies.entry(asn).or_insert(company);
            }
        }
        Ok(companies)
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

fn delegation(line: &str, holders: &HashMap<String, String>) -> Option<Registered> {
    let fields: Vec<&str> = line.split('|').collect();
    let &[registry, country, family, start, size, date, status, holder, ..] = &fields[..]
    else {
        return None;
    };
    let registry = match registry {
        "afrinic" => "AFRINIC",
        "apnic" => "APNIC",
        "arin" => "ARIN",
        "lacnic" => "LACNIC",
        "ripencc" => "RIPE",
        _ => return None,
    };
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
    let created = [date.get(..4)?, date.get(4..6)?, date.get(6..8)?].join("-");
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
        created: created.into(),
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
        assert_eq!((&*range.company, range.registry), ("one", "RIPE"));
        assert_eq!((range.last - range.first, &*range.created), (2047, "2011-12-07"));
    }
}
