use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

use flate2::read::MultiGzDecoder;
use serde::{Deserialize, de::DeserializeOwned};

use crate::space::parse_range;

pub struct Sources {
    pub directory: PathBuf,
}

#[derive(Deserialize, Clone)]
pub struct PeeringNetwork {
    pub id: u32,
    pub asn: u32,
    pub name: String,
    pub website: String,
    pub looking_glass: String,
    pub irr_as_set: String,
    pub info_type: String,
    pub info_traffic: String,
    pub info_ratio: String,
    pub info_scope: String,
    pub policy_general: String,
    pub policy_url: Option<String>,
    pub aka: Option<String>,
    pub status_dashboard: Option<String>,
}

#[derive(Deserialize)]
pub struct Exchange {
    pub id: u32,
    pub name: String,
    pub name_long: String,
    pub city: String,
    pub country: String,
    pub website: String,
}

#[derive(Deserialize)]
pub struct Facility {
    pub id: u32,
    pub org_name: String,
    pub name: String,
    pub address1: String,
    pub city: String,
    pub country: String,
    pub website: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

#[derive(Deserialize)]
pub struct Port {
    pub ix_id: u32,
    pub asn: u32,
    pub speed: u64,
    pub ipaddr4: Option<String>,
    pub ipaddr6: Option<String>,
}

#[derive(Deserialize)]
pub struct Presence {
    pub fac_id: u32,
    pub local_asn: u32,
}

#[derive(Deserialize)]
pub struct ExchangePrefix {
    pub ixlan_id: u32,
    pub prefix: String,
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

#[derive(Deserialize)]
pub struct ExchangeFacility {
    pub ix_id: u32,
    pub fac_id: u32,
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

pub struct Registered {
    pub first: u128,
    pub last: u128,
    pub registry: &'static str,
    pub name: Box<str>,
    pub description: Box<str>,
    pub company: Box<str>,
    pub country: Box<str>,
    pub status: Box<str>,
    pub created: Box<str>,
    pub abuse_email: Option<Arc<str>>,
    pub geofeed: Option<Box<str>>,
}

#[derive(Default)]
pub struct Organisations {
    pub names: HashMap<String, (String, String)>,
    pub networks: HashMap<u32, (String, String)>,
    pub holders: HashMap<String, String>,
    pub abuse_contacts: HashMap<String, Arc<str>>,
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

    pub fn peering<T: DeserializeOwned>(&self, object: &str) -> io::Result<Vec<T>> {
        #[derive(Deserialize)]
        struct Answer<T> {
            data: Vec<T>,
        }
        let file = BufReader::new(self.open(&format!("pdb_{object}.json"))?);
        Ok(serde_json::from_reader::<_, Answer<T>>(file)?.data)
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

    pub fn organisations(&self) -> io::Result<Organisations> {
        let abuse_contacts = self.abuse_contacts()?;
        let mut found = Organisations { abuse_contacts, ..Organisations::default() };
        let mut is_network = false;
        for line in self.lines("as2org.gz")? {
            if let Some(format) = line.strip_prefix("# format:") {
                is_network = format.starts_with("aut|");
                continue;
            }
            let fields: Vec<&str> = line.split('|').collect();
            match fields[..] {
                [asn, _, handle, company, holder, _] if is_network => {
                    let Ok(asn) = asn.parse() else {
                        continue;
                    };
                    found.networks.insert(asn, (handle.into(), company.into()));
                    if let Some((holder, _)) = holder.rsplit_once('_') {
                        found.holders.insert(holder.into(), company.into());
                    }
                }
                [company, _, name, country, _] if !is_network => {
                    found.names.insert(company.into(), (name.into(), country.into()));
                }
                _ => {}
            }
        }

        for file in
            ["ripe.db.organisation.gz", "apnic.db.organisation.gz", "afrinic.db.gz"]
        {
            self.objects(file, |object| {
                let Some(("organisation", company)) = object.first() else {
                    return;
                };
                let company = company.to_uppercase();
                let name = object.get("org-name").to_string();
                let country = object.get("country").to_uppercase();
                if let Some(email) = object.abuse_email(&found.abuse_contacts) {
                    found.abuse_contacts.insert(company.clone(), email);
                }
                found.names.entry(company).or_insert((name, country));
            })?;
        }
        Ok(found)
    }

    fn abuse_contacts(&self) -> io::Result<HashMap<String, Arc<str>>> {
        let mut contacts = HashMap::new();
        for file in ["ripe.db.role.gz", "afrinic.db.gz"] {
            self.objects(file, |object| {
                let email = object.get("abuse-mailbox");
                let id = match object.first() {
                    Some(("irt", id)) => id,
                    _ => object.get("nic-hdl"),
                };
                if email.contains('@') && !id.is_empty() {
                    contacts.insert(id.to_uppercase(), email.to_lowercase().into());
                }
            })?;
        }
        Ok(contacts)
    }

    pub fn registered(
        &self,
        organisations: &Organisations,
    ) -> io::Result<Vec<Registered>> {
        let files = [
            ("ripe.db.inetnum.gz", "RIPE"),
            ("ripe.db.inet6num.gz", "RIPE"),
            ("apnic.db.inetnum.gz", "APNIC"),
            ("apnic.db.inet6num.gz", "APNIC"),
            ("afrinic.db.gz", "AFRINIC"),
        ];
        let mut networks = Vec::new();
        for (file, registry) in files {
            self.objects(file, |object| {
                let mut network = registration(&object, registry);
                if let Some(network) = &mut network {
                    network.abuse_email =
                        object.abuse_email(&organisations.abuse_contacts);
                }
                networks.extend(network)
            })?;
        }
        for line in self.lines("delegated.txt")? {
            networks.extend(delegation(&line, &organisations.holders));
        }
        Ok(networks)
    }

    pub fn objects(&self, file: &str, mut visit: impl FnMut(Object)) -> io::Result<()> {
        let mut object = Object::default();
        for line in self.lines(file)? {
            if line.is_empty() {
                visit(std::mem::take(&mut object));
                continue;
            }
            if let Some((key, value)) = line.split_once(':')
                && !line.starts_with(['#', '%', ' ', '+'])
            {
                object.attributes.push((key.into(), value.trim().into()));
            }
        }
        visit(object);
        Ok(())
    }
}

#[derive(Default)]
pub struct Object {
    attributes: Vec<(String, String)>,
}

impl Object {
    pub fn first(&self) -> Option<(&str, &str)> {
        self.attributes.first().map(|(key, value)| (key.as_str(), value.as_str()))
    }

    pub fn get(&self, key: &str) -> &str {
        let found = self.attributes.iter().find(|(name, _)| name == key);
        found.map_or("", |(_, value)| value.split(" #").next().unwrap_or_default())
    }

    fn abuse_email(&self, contacts: &HashMap<String, Arc<str>>) -> Option<Arc<str>> {
        let mut ids = ["abuse-c", "mnt-irt", "org"].map(|key| self.get(key)).into_iter();
        ids.find_map(|id| contacts.get(&id.to_uppercase()).cloned())
    }

    fn geofeed(&self) -> Option<Box<str>> {
        let remarks = self.attributes.iter().filter(|(key, _)| key == "remarks");
        let mut remarks = remarks.filter_map(|(_, text)| {
            let (key, address) = text.split_once(char::is_whitespace)?;
            key.eq_ignore_ascii_case("geofeed").then_some(address.trim())
        });
        let address = Some(self.get("geofeed")).filter(|address| !address.is_empty());
        let address = address.or_else(|| remarks.next())?;
        address.starts_with("https://").then(|| address.into())
    }
}

fn text(line: &[u8]) -> String {
    match std::str::from_utf8(line) {
        Ok(line) => line.to_string(),
        Err(_) => line.iter().map(|&byte| byte as char).collect(),
    }
}

fn registration(object: &Object, registry: &'static str) -> Option<Registered> {
    const PLACEHOLDERS: [&str; 5] =
        ["NON-RIPE-NCC", "IANA-", "ERX-NETBLOCK", "STUB-", "AFRINIC-CIDR"];
    const LARGEST_V4: u128 = 1 << 24;
    const LARGEST_V6: u128 = 1 << 112;

    let (kind, range) = object.first()?;
    if !matches!(kind, "inetnum" | "inet6num") {
        return None;
    }
    let (first, last) = parse_range(range)?;
    let largest = if kind == "inetnum" { LARGEST_V4 } else { LARGEST_V6 };
    let is_too_large = last.checked_sub(first)? >= largest;
    let name = object.get("netname");
    let is_placeholder = PLACEHOLDERS.iter().any(|start| name.starts_with(start));
    if is_too_large || is_placeholder || object.get("status").contains("UNSPECIFIED") {
        return None;
    }
    Some(Registered {
        first,
        last,
        registry,
        name: name.into(),
        description: object.get("descr").chars().take(100).collect(),
        company: object.get("org").to_uppercase().into(),
        country: object.get("country").get(..2).unwrap_or_default().to_uppercase().into(),
        status: object.get("status").to_lowercase().into(),
        created: object.get("created").chars().take(10).collect(),
        abuse_email: None,
        geofeed: object.geofeed(),
    })
}

fn delegation(line: &str, holders: &HashMap<String, String>) -> Option<Registered> {
    let fields: Vec<&str> = line.split('|').collect();
    let &[registry, country, family, start, size, date, status, holder, ..] = &fields[..]
    else {
        return None;
    };
    let registry = match registry {
        "arin" => "ARIN",
        "lacnic" => "LACNIC",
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
        name: "".into(),
        description: "".into(),
        company: holders.get(holder).map_or("", |company| company).into(),
        country: country.into(),
        status: status.into(),
        created: created.into(),
        abuse_email: None,
        geofeed: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_has_its_own_contact_or_that_of_its_company() {
        let object = |attributes: &[(&str, &str)]| Object {
            attributes: attributes
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        };
        let contacts = ["AR1-RIPE", "ORG-A1-RIPE"].map(|id| (id.to_string(), id.into()));
        let contacts = HashMap::from(contacts);
        let contact = |attributes| object(attributes).abuse_email(&contacts);

        let own = contact(&[("org", "ORG-A1-RIPE"), ("abuse-c", "ar1-ripe")]);
        assert_eq!(own.as_deref(), Some("AR1-RIPE"));
        assert_eq!(contact(&[("org", "ORG-A1-RIPE")]).as_deref(), Some("ORG-A1-RIPE"));
        assert!(contact(&[("netname", "A")]).is_none());

        let remark = object(&[("remarks", "Geofeed https://a.com/geo.csv")]);
        assert_eq!(remark.geofeed().as_deref(), Some("https://a.com/geo.csv"));
    }
}
