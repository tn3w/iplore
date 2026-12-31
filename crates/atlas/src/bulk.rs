// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    sources::Sources,
    space::{number, parse_range},
};

const PLACE_RULES: &str = include_str!("../../../data/place.json");
const SERVICES_PER_RANGE: usize = 6;

#[derive(Deserialize)]
struct PlaceRules {
    country_fixes: HashMap<String, HashMap<String, String>>,
}

pub struct Fact {
    pub first: u128,
    pub last: u128,
    pub value: Value,
}

#[derive(Default)]
pub struct Transfers {
    pub ranges: Vec<Fact>,
    pub networks: BTreeMap<u32, Vec<Value>>,
}

#[derive(Default, Clone)]
pub struct CountryFacts {
    pub capital: String,
    pub square_kilometers: f64,
    pub population: u64,
    pub top_level_domain: String,
    pub neighbours: Vec<String>,
}

#[derive(Default)]
struct Cloud {
    region: String,
    services: Vec<String>,
}

impl Sources {
    fn json(&self, name: &str) -> io::Result<Value> {
        let path = self.path(name);
        let text = fs::read(&path);
        let text = text.map_err(|error| io::Error::other(format!("{name}: {error}")))?;
        Ok(serde_json::from_slice(&text)?)
    }

    pub fn table<Row: DeserializeOwned>(&self, name: &str) -> io::Result<Vec<Row>> {
        let rows = csv::Reader::from_path(self.path(name))?.into_deserialize();
        rows.map(|row| row.map_err(io::Error::from)).collect()
    }

    pub fn clouds(&self) -> io::Result<Vec<Fact>> {
        let mut ranges = Vec::new();

        let mut amazon = Ranges::default();
        let file = self.json("cloud-aws.json")?;
        for (list, field) in [("prefixes", "ip_prefix"), ("ipv6_prefixes", "ipv6_prefix")]
        {
            for range in items(&file[list]) {
                let service = text(&range["service"]);
                let service = if service == "AMAZON" { "" } else { service };
                amazon.add(text(&range[field]), text(&range["region"]), service);
            }
        }
        ranges.extend(amazon.facts("AWS"));

        let mut google = Ranges::default();
        for range in items(&self.json("cloud-google.json")?["prefixes"]) {
            let prefix = range.get("ipv4Prefix").or(range.get("ipv6Prefix"));
            google.add(prefix.map_or("", text), text(&range["scope"]), "");
        }
        ranges.extend(google.facts("Google Cloud"));

        let mut oracle = Ranges::default();
        for region in items(&self.json("cloud-oracle.json")?["regions"]) {
            for range in items(&region["cidrs"]) {
                for service in items(&range["tags"]) {
                    oracle.add(
                        text(&range["cidr"]),
                        text(&region["region"]),
                        text(service),
                    );
                }
            }
        }
        ranges.extend(oracle.facts("Oracle Cloud"));

        let mut azure = Ranges::default();
        for tag in items(&self.json("cloud-azure.json")?["values"]) {
            let (name, facts) = (text(&tag["name"]), &tag["properties"]);
            let service = name.split('.').next().unwrap_or_default();
            let service = if service == "AzureCloud" { "" } else { service };
            for prefix in items(&facts["addressPrefixes"]) {
                azure.add(text(prefix), text(&facts["region"]), service);
            }
        }
        ranges.extend(azure.facts("Azure"));

        let mut vultr = Ranges::default();
        for range in items(&self.json("cloud-vultr.json")?["subnets"]) {
            vultr.add(text(&range["ip_prefix"]), text(&range["city"]), "");
        }
        ranges.extend(vultr.facts("Vultr"));

        for (file, name) in
            [("cloud-linode.csv", "Linode"), ("cloud-digitalocean.csv", "DigitalOcean")]
        {
            let mut geofeed = Ranges::default();
            for line in self.lines(file)?.filter(|line| !line.starts_with('#')) {
                let fields: Vec<&str> = line.split(',').collect();
                if let [prefix, _, _, city, ..] = fields[..] {
                    geofeed.add(prefix, city, "");
                }
            }
            ranges.extend(geofeed.facts(name));
        }

        let mut github = Ranges::default();
        if let Value::Object(services) = self.json("cloud-github.json")? {
            for (service, prefixes) in &services {
                let prefixes = items(prefixes).map(text);
                prefixes.for_each(|prefix| github.add(prefix, "", service));
            }
        }
        ranges.extend(github.facts("GitHub"));

        let mut atlassian = Ranges::default();
        for range in items(&self.json("cloud-atlassian.json")?["items"]) {
            let region = items(&range["region"]).map(text).next().unwrap_or_default();
            let region = if region == "global" { "" } else { region };
            for product in items(&range["product"]) {
                atlassian.add(text(&range["cidr"]), region, text(product));
            }
        }
        ranges.extend(atlassian.facts("Atlassian"));

        let mut fastly = Ranges::default();
        let file = self.json("cloud-fastly.json")?;
        for list in ["addresses", "ipv6_addresses"] {
            items(&file[list]).for_each(|prefix| fastly.add(text(prefix), "", "CDN"));
        }
        ranges.extend(fastly.facts("Fastly"));

        for (file, name, service) in [
            ("cloud-cloudflare-v4.txt", "Cloudflare", "CDN"),
            ("cloud-cloudflare-v6.txt", "Cloudflare", "CDN"),
            ("cloud-telegram.txt", "Telegram", ""),
        ] {
            let mut listed = Ranges::default();
            self.lines(file)?.for_each(|prefix| listed.add(&prefix, "", service));
            ranges.extend(listed.facts(name));
        }
        Ok(ranges)
    }

    pub fn upstream_permits(&self) -> io::Result<HashMap<u32, Vec<u32>>> {
        #[derive(Deserialize)]
        struct File {
            aspas: Vec<Permit>,
        }
        #[derive(Deserialize)]
        struct Permit {
            customer_asid: u32,
            providers: Vec<u32>,
        }
        let file: File = serde_json::from_reader(self.reader("rpki.json")?)?;
        let permits = file.aspas.into_iter().map(|mut permit| {
            permit.providers.retain(|upstream| *upstream > 0);
            (permit.customer_asid, permit.providers)
        });
        Ok(permits.collect())
    }

    pub fn endings(&self) -> io::Result<HashMap<String, TopLevelDomain>> {
        let mut years: HashMap<String, u32> = HashMap::new();
        for line in self.lines("ending-dates.tsv")? {
            let (name, date) = line.split_once('\t').unwrap_or_default();
            years.extend(
                date.get(..4).and_then(|it| Some((name.into(), it.parse().ok()?))),
            );
        }

        let file = self.json("endings.json")?;
        let active = items(&file["domains"]).filter(|it| it["status"] == "active");
        let endings = active.map(|ending| {
            let name = text(&ending["name"]).to_lowercase();
            let company = &ending["manager"];
            let facts = TopLevelDomain {
                operator: text(&company["organization"]).into(),
                operator_country: text(&company["address"]["country_iso"]).into(),
                technical_operator: text(&ending["contacts"]["tech"]["organization"])
                    .into(),
                kind: text(&ending["type"]).into(),
                since: years.get(&name).copied(),
            };
            (name, facts)
        });
        Ok(endings.collect())
    }

    pub fn relays(&self) -> io::Result<Vec<Fact>> {
        let file = self.json("relays.json")?;
        let mut relays = Vec::new();
        for relay in items(&file["relays"]) {
            let flags: Vec<&str> = items(&relay["flags"]).map(text).collect();
            let value = json!({
                "nickname": relay["nickname"],
                "fingerprint": relay["fingerprint"],
                "is_exit": flags.contains(&"Exit"),
                "is_guard": flags.contains(&"Guard"),
                "flags": flags,
                "bytes_per_second": relay["advertised_bandwidth"],
                "first_seen": text(&relay["first_seen"]).get(..10),
                "platform": relay["platform"],
            });
            let listening = items(&relay["or_addresses"]).map(text);
            let listening = listening.filter_map(|it| Some(it.rsplit_once(':')?.0));
            let leaving = items(&relay["exit_addresses"]).map(text);
            let mut addresses: Vec<u128> = listening
                .chain(leaving)
                .filter_map(|it| it.trim_matches(['[', ']']).parse().ok().map(number))
                .collect();
            addresses.sort_unstable();
            addresses.dedup();
            relays.extend(addresses.into_iter().map(|address| Fact {
                first: address,
                last: address,
                value: value.clone(),
            }));
        }
        Ok(relays)
    }

    pub fn observed(&self) -> io::Result<Vec<Fact>> {
        let mut observed = Vec::new();
        for (file, role) in [("abuse.json", "attacker"), ("crawlers.json", "crawler")] {
            let Value::Object(entries) = self.json(file)? else {
                continue;
            };
            for (range, mut value) in entries {
                let single =
                    format!("{range}/{}", if range.contains(':') { 128 } else { 32 });
                let range = if range.contains('/') { &range } else { &single };
                if let Some((first, last)) = parse_range(range) {
                    value["role"] = role.into();
                    observed.push(Fact { first, last, value });
                }
            }
        }
        Ok(observed)
    }

    pub fn transfers(&self) -> io::Result<Transfers> {
        let mut transfers = Transfers::default();
        for registry in ["ripe", "arin", "apnic", "lacnic", "afrinic"] {
            let file = self.json(&format!("transfers-{registry}.json"))?;
            for transfer in items(&file["transfers"]) {
                transfers.add(transfer);
            }
        }
        for history in transfers.networks.values_mut() {
            history.sort_by(|left, right| text(&left["date"]).cmp(text(&right["date"])));
            history.dedup();
        }
        Ok(transfers)
    }

    pub fn country_facts(&self) -> io::Result<BTreeMap<String, CountryFacts>> {
        let fixes = serde_json::from_str::<PlaceRules>(PLACE_RULES)?.country_fixes;
        let rows = self.lines("countries.txt")?.filter(|line| !line.starts_with('#'));
        let facts = rows.filter_map(|row| {
            let fields: Vec<&str> = row.split('\t').map(str::trim).collect();
            let fixes = fixes.get(fields[0]);
            let field = |name: &str, column: usize| {
                let fix = fixes.and_then(|fixes| fixes.get(name)).map(String::as_str);
                fix.or(fields.get(column).copied())
            };
            let facts = CountryFacts {
                capital: field("capital", 5)?.to_string(),
                square_kilometers: field("square_kilometers", 6)?
                    .parse()
                    .unwrap_or_default(),
                population: fields.get(7)?.parse().unwrap_or_default(),
                top_level_domain: fields.get(9)?.trim_start_matches('.').to_string(),
                neighbours: field("neighbours", 17)
                    .into_iter()
                    .flat_map(|codes| codes.split(','))
                    .filter(|code| !code.is_empty())
                    .map(String::from)
                    .collect(),
            };
            Some((fields[0].to_string(), facts))
        });
        Ok(facts.collect())
    }
}

#[derive(Default)]
struct Ranges {
    found: BTreeMap<(u128, u128), Cloud>,
}

impl Ranges {
    fn add(&mut self, prefix: &str, region: &str, service: &str) {
        let Some(range) = parse_range(prefix) else {
            return;
        };
        let cloud = self.found.entry(range).or_default();
        if !region.is_empty() && region != "GLOBAL" {
            cloud.region = region.to_string();
        }
        let is_new = !cloud.services.iter().any(|known| known == service);
        if !service.is_empty() && is_new && cloud.services.len() < SERVICES_PER_RANGE {
            cloud.services.push(service.to_string());
        }
    }

    fn facts(self, provider: &str) -> impl Iterator<Item = Fact> {
        self.found.into_iter().map(move |((first, last), cloud)| Fact {
            first,
            last,
            value: json!({
                "provider": provider,
                "region": cloud.region,
                "services": cloud.services,
            }),
        })
    }
}

fn registry_id(name: &str) -> String {
    let id = name.to_lowercase();
    if id.starts_with("ripe") { "ripencc".into() } else { id }
}

impl Transfers {
    fn add(&mut self, transfer: &Value) {
        let [from, to] = ["source_organization", "recipient_organization"]
            .map(|side| text(&transfer[side]["name"]).trim());
        let [from_registry, to_registry] = ["source_rir", "recipient_rir"]
            .map(|side| registry_id(text(&transfer[side])));
        // a new entry of the same holder in the same registry
        if from == to && from_registry == to_registry {
            return;
        }
        let value = json!({
            "date": text(&transfer["transfer_date"]).get(..10),
            "from": from,
            "to": to,
            "from_registry": from_registry,
            "to_registry": to_registry,
            "is_merger": text(&transfer["type"]).contains("MERGER"),
        });

        for family in ["ip4nets", "ip6nets"] {
            for range in transferred(&transfer[family]) {
                let [first, last] = ["start_address", "end_address"]
                    .map(|end| unpadded(text(&range[end])).parse().ok().map(number));
                let (Some(first), Some(last)) = (first, last) else {
                    continue;
                };
                if first <= last {
                    self.ranges.push(Fact { first, last, value: value.clone() });
                }
            }
        }
        for range in transferred(&transfer["asns"]) {
            let [first, last] = ["start", "end"].map(|end| range[end].as_u64());
            let (Some(first), Some(last)) = (first, last) else {
                continue;
            };
            for asn in first..=last.min(first + 1000) {
                self.networks.entry(asn as u32).or_default().push(value.clone());
            }
        }
    }
}

// ARIN writes 064.111.092.000
fn unpadded(address: &str) -> String {
    if address.contains(':') {
        return address.into();
    }
    let numbers = address.split('.').map(|number| match number.trim_start_matches('0') {
        "" => "0",
        number => number,
    });
    numbers.collect::<Vec<_>>().join(".")
}

fn transferred(resources: &Value) -> Vec<&Value> {
    let groups = match resources {
        Value::Array(groups) => groups.iter().collect(),
        group => vec![group],
    };
    groups.into_iter().flat_map(|group| items(&group["transfer_set"])).collect()
}

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

#[derive(Deserialize)]
pub struct Relation {
    pub item: String,
    pub relation: String,
    #[serde(alias = "valueLabel")]
    pub value: String,
}

#[derive(Deserialize)]
pub struct Ticker {
    pub item: String,
    pub ticker: String,
}

pub struct TopLevelDomain {
    pub operator: String,
    pub operator_country: String,
    pub technical_operator: String,
    pub kind: String,
    pub since: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_and_services_of_one_range_are_merged() {
        let mut ranges = Ranges::default();
        ranges.add("3.0.0.0/15", "ap-southeast-1", "");
        ranges.add("3.0.0.0/15", "", "EC2");
        ranges.add("3.0.0.0/15", "GLOBAL", "EC2");
        let facts: Vec<Fact> = ranges.facts("AWS").collect();
        let expected =
            json!({ "provider": "AWS", "region": "ap-southeast-1", "services": ["EC2"] });
        assert_eq!((facts.len(), &facts[0].value), (1, &expected));
    }

    #[test]
    fn transfers_are_read_as_one_group_or_many() {
        let range =
            json!({ "start_address": "001.000.010.000", "end_address": "1.0.10.255" });
        let group = json!({ "transfer_set": [range] });
        let mut transfers = Transfers::default();
        for ranges in [group.clone(), json!([group])] {
            transfers.add(&json!({
                "ip4nets": ranges,
                "asns": { "transfer_set": [{ "start": 7, "end": 8 }] },
                "transfer_date": "2020-01-02T00:00:00Z",
                "source_organization": { "name": "A" },
                "recipient_organization": { "name": "B" },
            }));
        }
        assert_eq!((transfers.ranges.len(), transfers.networks.len()), (2, 2));
        assert_eq!(transfers.ranges[0].value["date"], "2020-01-02");
        let first = "1.0.10.0".parse().map(number);
        assert_eq!(Ok(transfers.ranges[0].first), first);
    }
}
