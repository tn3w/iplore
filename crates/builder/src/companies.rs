// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufReader};

use csv::StringRecord;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::fetch::input_path;
use crate::registers::Registered;
use crate::text::Text;
use crate::{load_json, log, registers};

const LATIN_END: char = '\u{250}';
const ADDRESSES: usize = 5;
const ACTIVE: &str = "active";
const SMALL_WORDS: [&str; 5] = ["and", "for", "in", "of", "the"];
const SHORTEST_NAME: usize = 3;
const COMPANY: &str = "company";
const TRANSLITERATED: &str = "TransliteratedOtherAddresses.TransliteratedOtherAddress";

#[derive(Deserialize)]
pub struct Rules {
    same_words: HashMap<String, String>,
    same_phrases: HashMap<String, String>,
    legal_forms: HashSet<String>,
    common_words: HashSet<String>,
    excluded_kinds: HashSet<String>,
    outdated_networks: HashMap<String, Vec<u32>>,
    registered_agents: Vec<String>,
    organization_categories: HashMap<String, String>,
}

impl Rules {
    fn is_outdated(&self, asn: u32, item: &str) -> bool {
        self.outdated_networks.get(item).is_some_and(|networks| networks.contains(&asn))
    }

    pub fn own_seat(&self, address: String) -> String {
        let place = letters(&address);
        let is_agent = |agent: &String| place.contains(&letters(agent));
        let is_foreign = self.registered_agents.iter().any(is_agent);
        if is_foreign { String::new() } else { address }
    }
}

#[derive(Default)]
pub struct Subject {
    pub asn: u32,
    pub names: Vec<String>,
    pub country: String,
    pub website: Option<String>,
}

#[derive(Default, Serialize)]
pub struct Company {
    pub wikidata: Option<Item>,
    pub legal: Option<LegalEntity>,
    pub categories: Vec<String>,
    #[serde(skip)]
    pub city: Option<String>,
    #[serde(skip)]
    pub registered: Option<Registered>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Match {
    AsNumber,
    Website,
    Name,
    Group,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub website: Option<String>,
    pub country: String,
    pub address: Option<String>,
    pub matched_by: Match,
}

#[derive(Default, Clone, Debug, PartialEq, Serialize)]
pub struct LegalEntity {
    pub lei: String,
    pub name: String,
    pub registration_number: String,
    pub jurisdiction: String,
    pub address: String,
    pub headquarters: String,
    pub created: String,
    pub parent: Option<Parent>,
    pub ultimate_parent: Option<Parent>,
}

#[derive(Default, Clone, Debug, PartialEq, Serialize)]
pub struct Parent {
    pub lei: String,
    pub name: String,
}

#[derive(Deserialize)]
struct Entry {
    item: String,
    name: String,
    site: String,
    country: String,
}

#[derive(Deserialize)]
struct Network {
    asn: String,
    #[serde(default)]
    alias: String,
    #[serde(flatten)]
    entry: Entry,
}

#[derive(Clone, Deserialize)]
struct Organization {
    id: String,
    status: String,
    types: String,
    domains: String,
    #[serde(rename = "links.type.website")]
    website: String,
    #[serde(rename = "locations.geonames_details.country_code")]
    country: String,
    #[serde(rename = "locations.geonames_details.name")]
    city: String,
}

pub struct Names<'a> {
    pub rules: Rules,
    text: &'a Text,
}

impl Names<'_> {
    pub fn load(text: &Text) -> Names<'_> {
        Names { rules: load_json("companies.json"), text }
    }

    #[cfg(test)]
    pub fn from_rules<'a>(rules: &str, text: &'a Text) -> Names<'a> {
        Names { rules: serde_json::from_str(rules).expect("rules"), text }
    }

    pub fn website(&self, website: &str) -> Option<String> {
        self.text.host(website)
    }
}

pub fn load(subjects: &[Subject], text: &Text) -> HashMap<u32, Company> {
    let names = Names::load(text);
    let rules = &names.rules;
    let mut items = items(subjects, &names).unwrap_or_else(|error| {
        log(&format!("wikidata companies: {error}"));
        HashMap::new()
    });
    let entities = item_entities().unwrap_or_default();
    let legal = legal_entities(subjects, &items, &entities, &names);
    let legal = legal.unwrap_or_else(|error| {
        log(&format!("legal entities: {error}"));
        HashMap::new()
    });
    part_subsidiaries(subjects, &mut items, &entities, &legal, &names);
    let categories = categories(&items).unwrap_or_default();
    let addresses = addresses(&items).unwrap_or_default();
    let mut registered = registers::addresses();
    let organizations = organizations(subjects, text).unwrap_or_else(|error| {
        log(&format!("research organizations: {error}"));
        HashMap::new()
    });
    log(&format!(
        "companies: {} wikidata, {} legal entities, {} research organizations, \
         {} in registers",
        items.len(),
        legal.len(),
        organizations.len(),
        registered.len()
    ));

    let companies = subjects.iter().map(|subject| {
        let mut wikidata = items.get(&subject.asn).cloned();
        if let Some(item) = &mut wikidata {
            if item.country.is_empty() {
                item.country = subject.country.clone();
            }
            let place = (item.id.clone(), item.country.clone());
            item.address = addresses.get(&place).cloned();
        }
        let categories = wikidata.as_ref().and_then(|item| categories.get(&item.id));
        let mut categories = categories.cloned().unwrap_or_default();
        let organization = organizations.get(&subject.asn);
        if categories.is_empty()
            && let Some(organization) = organization
        {
            categories = organization.categories(rules);
        }
        let company = Company {
            categories,
            city: organization.and_then(Organization::seat),
            registered: registered.remove(&subject.asn),
            legal: legal.get(&subject.asn).cloned(),
            wikidata,
        };
        (subject.asn, company)
    });
    companies.collect()
}

impl Names<'_> {
    fn words(&self, name: &str) -> Vec<String> {
        let phrases = self.rules.same_phrases.iter();
        let folded = phrases.fold(self.text.fold(name), |name, (phrase, short)| {
            if name.contains(phrase) { name.replace(phrase, short) } else { name }
        });
        let words = folded.split(' ').filter(|word| !word.is_empty());
        words
            .map(|word| self.rules.same_words.get(word).map_or(word, String::as_str))
            .map(String::from)
            .collect()
    }

    pub fn full(&self, name: &str) -> String {
        self.words(name).concat()
    }

    pub fn short(&self, name: &str) -> String {
        let words = self.words(name);
        words.into_iter().filter(|word| !self.rules.legal_forms.contains(word)).collect()
    }

    pub fn telling(&self, name: &str) -> Vec<String> {
        let is_telling = |word: &String| {
            word.len() > 2
                && !self.rules.legal_forms.contains(word)
                && !self.rules.common_words.contains(word)
        };
        self.words(name).into_iter().filter(is_telling).collect()
    }

    fn agree(&self, left: &str, right: &str) -> bool {
        let right_words = self.telling(right);
        let shared = self.telling(left).iter().any(|word| right_words.contains(word));
        shared || self.short(left) == self.short(right)
    }

    fn abbreviates(&self, short: &str, long: &str) -> bool {
        let words = self.words(long);
        let words = words.iter().filter(|word| !SMALL_WORDS.contains(&word.as_str()));
        let initials: String = words.filter_map(|word| word.chars().next()).collect();
        initials.len() >= SHORTEST_NAME && self.words(short).contains(&initials)
    }

    fn starts_with(&self, long: &str, short: &str) -> bool {
        let short = self.words(short);
        short.concat().len() >= SHORTEST_NAME && self.words(long).starts_with(&short)
    }

    fn is_same(&self, left: &str, right: &str) -> bool {
        let matches =
            |left, right| self.abbreviates(left, right) || self.starts_with(left, right);
        self.agree(left, right) || matches(left, right) || matches(right, left)
    }

    fn is_itself(&self, subject: &Subject, known: &str) -> bool {
        let own_words = |name: &str| {
            let is_own = |word: &String| {
                !self.rules.legal_forms.contains(word)
                    && !SMALL_WORDS.contains(&word.as_str())
            };
            self.words(name).into_iter().filter(is_own).collect::<Vec<_>>()
        };
        let known_words = own_words(known);
        subject.names.iter().any(|name| {
            let name = without_note(name).unwrap_or_else(|| name.clone());
            let words = own_words(&name);
            let is_covered = words.iter().all(|word| known_words.contains(word));
            !words.is_empty() && is_covered
                || self.abbreviates(known, &name)
                || self.short(&name) == self.short(known)
        })
    }

    fn holds(&self, subject: &Subject, network: &Network) -> bool {
        let known = [&network.entry.name, &network.alias].into_iter();
        let mut known = known.filter(|name| !name.is_empty());
        known.any(|known| subject.names.iter().any(|name| self.is_same(name, known)))
    }
}

fn items(subjects: &[Subject], names: &Names) -> io::Result<HashMap<u32, Item>> {
    let networks = networks(subjects, names)?;
    let mut hosts: HashMap<String, Vec<Item>> = HashMap::new();
    let mut named: HashMap<(String, String), Vec<Item>> = HashMap::new();
    for subject in subjects {
        for host in subject.website.iter().filter_map(|website| host(website)) {
            hosts.entry(host.to_string()).or_default();
        }
        for name in subject.names.iter().filter(|name| !names.telling(name).is_empty()) {
            named.entry((subject.country.clone(), names.short(name))).or_default();
        }
    }
    for entry in rows::<Entry>("wikidata_companies")? {
        let entry = entry?;
        let website = names.text.website(&entry.site);
        if let Some(known) =
            website.as_deref().and_then(host).and_then(|host| hosts.get_mut(host))
        {
            known.push(entry.item(Match::Website, names.text));
        }
        let key = (entry.country.clone(), names.short(&entry.name));
        if let Some(known) = named.get_mut(&key) {
            known.push(entry.item(Match::Name, names.text));
        }
    }

    let find = |subject: &Subject| {
        if let Some(item) = networks.get(&subject.asn) {
            return Some(item.clone());
        }
        let at_hosts = subject.website.iter().filter_map(|website| {
            item_at_host(hosts.get(host(website)?)?, subject, names)
        });
        let by_names = subject.names.iter().filter_map(|name| {
            only(named.get(&(subject.country.clone(), names.short(name)))?.iter())
        });
        at_hosts.chain(by_names).min_by_key(|item| item.matched_by)
    };
    Ok(subjects
        .iter()
        .filter_map(|subject| Some((subject.asn, find(subject)?)))
        .collect())
}

fn item_at_host(items: &[Item], subject: &Subject, names: &Names) -> Option<Item> {
    let is_named = |item: &&Item| {
        (subject.country.is_empty() || item.country == subject.country)
            && subject.names.iter().any(|name| names.agree(name, &item.name))
    };
    if let Some(item) = only(items.iter().filter(is_named)) {
        return Some(item);
    }
    let item = only(items.iter())?;
    (item.country == subject.country).then_some(Item { matched_by: Match::Group, ..item })
}

fn only<'a>(mut items: impl Iterator<Item = &'a Item>) -> Option<Item> {
    let first = items.next()?;
    items.all(|item| item.id == first.id).then(|| first.clone())
}

fn networks(subjects: &[Subject], names: &Names) -> io::Result<HashMap<u32, Item>> {
    let subjects: HashMap<u32, &Subject> =
        subjects.iter().map(|subject| (subject.asn, subject)).collect();
    let mut found: HashMap<u32, Vec<Item>> = HashMap::new();
    for network in rows::<Network>("wikidata_as_numbers")? {
        let network = network?;
        let Ok(asn) = network.asn.parse() else { continue };
        let Some(subject) = subjects.get(&asn) else { continue };
        let is_outdated = names.rules.is_outdated(asn, &network.entry.name);
        // Wikidata keeps a number at its former holder after a registry gives it away
        if !is_outdated && names.holds(subject, &network) {
            let item = network.entry.item(Match::AsNumber, names.text);
            found.entry(asn).or_default().push(item);
        }
    }
    let found = found.into_iter();
    Ok(found.filter_map(|(asn, items)| Some((asn, only(items.iter())?))).collect())
}

fn categories(items: &HashMap<u32, Item>) -> io::Result<HashMap<String, Vec<String>>> {
    let mut categories: HashMap<String, Vec<String>> =
        items.values().map(|item| (item.id.clone(), Vec::new())).collect();
    for row in rows::<(String, String)>("wikidata_categories")? {
        let (item, category) = row?;
        if let Some(known) = categories.get_mut(id(&item)) {
            known.push(category);
        }
    }
    Ok(categories)
}

type Place = (String, String);

fn addresses(items: &HashMap<u32, Item>) -> io::Result<HashMap<Place, String>> {
    #[derive(Deserialize)]
    struct Seat {
        item: String,
        street: String,
        postal: String,
        city: String,
        country: String,
    }
    let wanted: HashSet<&str> = items.values().map(|item| item.id.as_str()).collect();
    let mut addresses: HashMap<Place, String> = HashMap::new();
    for seat in rows::<Seat>("wikidata_addresses")? {
        let seat = seat?;
        let id = id(&seat.item);
        if !wanted.contains(id) {
            continue;
        }
        let address = with_place(&seat.street, &seat.postal, &seat.city);
        let known = addresses.entry((id.to_string(), seat.country)).or_default();
        if address.len() > known.len() {
            *known = address;
        }
    }
    Ok(addresses)
}

impl Organization {
    fn seat(&self) -> Option<String> {
        let is_company = self.types.split("; ").any(|kind| kind == COMPANY);
        (!is_company).then(|| self.city.clone())
    }

    fn categories(&self, rules: &Rules) -> Vec<String> {
        let types = self.types.split("; ");
        types
            .filter_map(|kind| rules.organization_categories.get(kind))
            .cloned()
            .collect()
    }
}

fn organizations(
    subjects: &[Subject],
    text: &Text,
) -> io::Result<HashMap<u32, Organization>> {
    let mut known: HashMap<Place, HashMap<String, Organization>> = HashMap::new();
    let place = |subject: &Subject| {
        Some((subject.country.clone(), host(subject.website.as_deref()?)?.to_string()))
    };
    for place in subjects.iter().filter_map(place) {
        known.entry(place).or_default();
    }
    for organization in rows::<Organization>("research_organizations")? {
        let organization = organization?;
        if organization.status != ACTIVE {
            continue;
        }
        let sites = organization.domains.split("; ").chain([&*organization.website]);
        for site in sites.filter_map(|site| text.website(site)) {
            let place = (organization.country.clone(), site);
            if let Some(known) = known.get_mut(&place) {
                known.insert(organization.id.clone(), organization.clone());
            }
        }
    }
    let only = |subject: &Subject| {
        let mut found = known.get(&place(subject)?)?.values();
        let organization = found.next().filter(|_| found.next().is_none())?;
        Some((subject.asn, organization.clone()))
    };
    Ok(subjects.iter().filter_map(only).collect())
}

fn letters(text: &str) -> String {
    text.to_lowercase().chars().filter(|letter| letter.is_alphanumeric()).collect()
}

fn with_place(street: &str, postal: &str, city: &str) -> String {
    let is_known =
        |part: &&str| !part.is_empty() && !letters(street).contains(&letters(part));
    let place: Vec<&str> = [postal, city].into_iter().filter(is_known).collect();
    joined(&[street, &place.join(" ")])
}

fn joined(parts: &[&str]) -> String {
    let parts = parts.iter().map(|part| part.trim()).filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(", ")
}

impl Entry {
    fn item(&self, matched_by: Match, text: &Text) -> Item {
        Item {
            id: id(&self.item).to_string(),
            name: self.name.clone(),
            website: text.website(&self.site),
            country: self.country.clone(),
            address: None,
            matched_by,
        }
    }
}

fn rows<Row: DeserializeOwned>(
    name: &str,
) -> io::Result<csv::DeserializeRecordsIntoIter<File, Row>> {
    Ok(csv::Reader::from_path(input_path(name))?.into_deserialize())
}

pub fn without_note(name: &str) -> Option<String> {
    let (name, _) = name.strip_suffix(')')?.rsplit_once(" (")?;
    Some(name.to_string())
}

fn id(item: &str) -> &str {
    item.rsplit('/').next().unwrap_or(item)
}

pub fn host(website: &str) -> Option<&str> {
    (!website.contains('/')).then_some(website)
}

struct Columns<'a>(&'a StringRecord);

impl Columns<'_> {
    fn position(&self, name: &str) -> io::Result<usize> {
        let position = self.0.iter().position(|known| known == name);
        position.ok_or_else(|| io::Error::other(format!("no column {name}")))
    }

    fn translated_headquarters(&self) -> io::Result<Vec<(usize, [usize; 5])>> {
        let kinds = ["OtherAddresses.OtherAddress", TRANSLITERATED];
        let kinds = kinds.iter().flat_map(|kind| {
            (1..=ADDRESSES).map(move |number| format!("{kind}.{number}"))
        });
        let columns = kinds.map(|kind| {
            Ok((self.position(&format!("Entity.{kind}.type"))?, self.address(&kind)?))
        });
        columns.collect()
    }

    fn aliases(&self) -> Vec<usize> {
        let is_alias = |name: &str| {
            name.contains("OtherEntityName.")
                && name.ends_with(|last: char| last.is_ascii_digit())
        };
        let columns = self.0.iter().enumerate();
        columns.filter(|(_, name)| is_alias(name)).map(|(index, _)| index).collect()
    }

    fn address(&self, kind: &str) -> io::Result<[usize; 5]> {
        let position = |part| self.position(&format!("Entity.{kind}.{part}"));
        Ok([
            position("FirstAddressLine")?,
            position("AdditionalAddressLine.1")?,
            position("PostalCode")?,
            position("City")?,
            position("Country")?,
        ])
    }
}

#[derive(Default)]
struct Wanted {
    entities: HashMap<String, Vec<u32>>,
    names: HashMap<(String, String), Vec<u32>>,
    short_names: HashMap<(String, String), Vec<u32>>,
}

#[derive(Default)]
struct Found([Vec<LegalEntity>; 4]);

impl Found {
    fn best(self) -> Option<LegalEntity> {
        self.0.into_iter().find(|entities| entities.len() == 1)?.pop()
    }
}

/// Allianz Technology is on the website of Allianz, but has neither its employees nor
/// its shares: a company whose name says more than that of the item is only of its group
/// if another company is the item or a register knows it by itself.
fn part_subsidiaries(
    subjects: &[Subject],
    items: &mut HashMap<u32, Item>,
    entities: &HashMap<String, String>,
    legal: &HashMap<u32, LegalEntity>,
    names: &Names,
) {
    let certain = items.values().filter(|item| item.matched_by != Match::Group);
    let by_entity: HashMap<String, Item> = certain
        .filter_map(|item| Some((entities.get(&item.id)?.clone(), item.clone())))
        .collect();
    let is_named = |subject: &Subject, item: &Item| {
        let short = names.short(&item.name);
        subject.names.iter().any(|name| names.short(name) == short)
    };
    let found = subjects.iter().filter_map(|it| Some((it, items.get(&it.asn)?)));
    let named = found.filter(|(subject, item)| is_named(subject, item));
    let named: HashSet<String> = named.map(|(_, item)| item.id.clone()).collect();

    for subject in subjects {
        let Some(item) = items.get_mut(&subject.asn) else { continue };
        let entity = legal.get(&subject.asn).map(|legal| &legal.lei);
        let stated = entities.get(&item.id);
        if stated.is_none()
            && let Some(own) = entity.and_then(|entity| by_entity.get(entity))
        {
            *item = own.clone();
        } else if (stated.is_none() || stated != entity)
            && !names.is_itself(subject, &item.name)
            && (stated.is_some() || named.contains(&item.id))
        {
            item.matched_by = Match::Group;
        }
    }
}

fn item_entities() -> io::Result<HashMap<String, String>> {
    let mut entities = HashMap::new();
    for row in rows::<(String, String)>("wikidata_entities")? {
        let (item, lei) = row?;
        entities.insert(id(&item).to_string(), lei);
    }
    Ok(entities)
}

fn legal_entities(
    subjects: &[Subject],
    items: &HashMap<u32, Item>,
    entities: &HashMap<String, String>,
    names: &Names,
) -> io::Result<HashMap<u32, LegalEntity>> {
    let wanted = wanted(subjects, items, entities, names);
    let holders: HashMap<u32, &Subject> =
        subjects.iter().map(|subject| (subject.asn, subject)).collect();
    let relations = relations()?;
    let mut parents: HashMap<String, String> = relations
        .iter()
        .flat_map(HashMap::values)
        .map(|lei| (lei.clone(), String::new()))
        .collect();
    let mut found: HashMap<u32, Found> = HashMap::new();

    register("gleif_entities", |columns, records| {
        let lei = columns.position("LEI")?;
        let name = columns.position("Entity.LegalName")?;
        let status = columns.position("Entity.EntityStatus")?;
        let kind = columns.position("Entity.EntityCategory")?;
        let number = columns
            .position("Entity.RegistrationAuthority.RegistrationAuthorityEntityID")?;
        let jurisdiction = columns.position("Entity.LegalJurisdiction")?;
        let created = columns.position("Entity.EntityCreationDate")?;
        let aliases = columns.aliases();
        let legal_address = columns.address("LegalAddress")?;
        let headquarters = columns.address("HeadquartersAddress")?;
        let translated = columns.translated_headquarters()?;

        for record in records {
            let row = record?;
            if let Some(parent) = parents.get_mut(&row[lei]) {
                *parent = row[name].into();
            }
            if &row[status] != "ACTIVE" || names.rules.excluded_kinds.contains(&row[kind])
            {
                continue;
            }
            let country = &row[legal_address[4]];
            let is_itself = |asn: &&u32| {
                let known = [&items[*asn].name, &row[name]];
                known.into_iter().any(|name| names.is_itself(holders[*asn], name))
            };
            let same_entity = wanted.entities.get(&row[lei]);
            let same_entity: Option<Vec<u32>> = same_entity
                .map(|asns| asns.iter().filter(is_itself).copied().collect())
                .filter(|asns: &Vec<u32>| !asns.is_empty());
            let same_name = wanted.names.get(&(country.into(), names.full(&row[name])));
            let same_alias = aliases.iter().map(|&alias| &row[alias]).find_map(|alias| {
                let is_known = !alias.is_empty();
                is_known
                    .then(|| wanted.names.get(&(country.into(), names.full(alias))))?
            });
            let short_name = (country.into(), names.short(&row[name]));
            let same_short_name = wanted.short_names.get(&short_name);
            let matches = [same_entity.as_ref(), same_name, same_alias, same_short_name];
            if matches.iter().all(Option::is_none) {
                continue;
            }
            let entity = LegalEntity {
                lei: row[lei].into(),
                name: row[name].into(),
                registration_number: row[number].into(),
                jurisdiction: row[jurisdiction].into(),
                address: address(&row, legal_address),
                headquarters: names.rules.own_seat(latin_address(
                    &row,
                    headquarters,
                    &translated,
                )),
                created: row[created].chars().take(10).collect(),
                ..LegalEntity::default()
            };
            for (rank, asns) in matches.into_iter().enumerate() {
                for &asn in asns.into_iter().flatten() {
                    found.entry(asn).or_default().0[rank].push(entity.clone());
                }
            }
        }
        Ok(())
    })?;

    let entities = found.into_iter().filter_map(|(asn, found)| {
        let mut entity = found.best()?;
        [entity.parent, entity.ultimate_parent] = relations.each_ref().map(|relation| {
            let lei = relation.get(&entity.lei)?;
            Some(Parent { lei: lei.clone(), name: parents.get(lei)?.clone() })
        });
        Some((asn, entity))
    });
    Ok(entities.collect())
}

fn wanted(
    subjects: &[Subject],
    items: &HashMap<u32, Item>,
    entities: &HashMap<String, String>,
    names: &Names,
) -> Wanted {
    let mut wanted = Wanted::default();
    for subject in subjects {
        let item = items.get(&subject.asn).filter(|item| item.matched_by != Match::Group);
        if let Some(lei) = item.and_then(|item| entities.get(&item.id)) {
            wanted.entities.entry(lei.clone()).or_default().push(subject.asn);
        }
        let full: HashSet<String> =
            subject.names.iter().map(|name| names.full(name)).collect();
        for name in full.into_iter().filter(|name| !name.is_empty()) {
            let key = (subject.country.clone(), name);
            wanted.names.entry(key).or_default().push(subject.asn);
        }
        let telling = subject.names.iter().filter(|name| !names.telling(name).is_empty());
        let short: HashSet<String> = telling.map(|name| names.short(name)).collect();
        for name in short {
            let key = (subject.country.clone(), name);
            wanted.short_names.entry(key).or_default().push(subject.asn);
        }
    }
    wanted
}

fn relations() -> io::Result<[HashMap<String, String>; 2]> {
    let mut relations: [HashMap<String, String>; 2] = Default::default();
    register("gleif_parents", |columns, records| {
        let child = columns.position("Relationship.StartNode.NodeID")?;
        let parent = columns.position("Relationship.EndNode.NodeID")?;
        let kind = columns.position("Relationship.RelationshipType")?;
        let status = columns.position("Relationship.RelationshipStatus")?;
        for record in records {
            let row = record?;
            let relation = match &row[kind] {
                "IS_DIRECTLY_CONSOLIDATED_BY" => 0,
                "IS_ULTIMATELY_CONSOLIDATED_BY" => 1,
                _ => continue,
            };
            if &row[status] == "ACTIVE" {
                relations[relation].insert(row[child].into(), row[parent].into());
            }
        }
        Ok(())
    })?;
    Ok(relations)
}

fn register(
    name: &str,
    read: impl FnOnce(
        &Columns,
        &mut dyn Iterator<Item = csv::Result<StringRecord>>,
    ) -> io::Result<()>,
) -> io::Result<()> {
    let mut archive = zip::ZipArchive::new(File::open(input_path(name))?)?;
    let content = BufReader::with_capacity(1 << 20, archive.by_index(0)?);
    let mut reader = csv::Reader::from_reader(content);
    let columns = reader.headers()?.clone();
    read(&Columns(&columns), &mut reader.records())
}

fn latin_address(
    row: &StringRecord,
    own: [usize; 5],
    translated: &[(usize, [usize; 5])],
) -> String {
    let own = address(row, own);
    let is_latin = |text: &str| {
        text.chars().all(|letter| !letter.is_alphabetic() || letter < LATIN_END)
    };
    if is_latin(&own) {
        return own;
    }
    let mut translated = translated
        .iter()
        .filter(|(kind, _)| row[*kind].ends_with("HEADQUARTERS_ADDRESS"))
        .map(|(_, columns)| address(row, *columns));
    translated.find(|address| is_latin(address)).unwrap_or(own)
}

fn address(
    row: &StringRecord,
    [street, more, postal, city, country]: [usize; 5],
) -> String {
    let street = joined(&[&row[street], &row[more]]);
    joined(&[&with_place(&street, &row[postal], &row[city]), &row[country]])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Rules {
        serde_json::from_str(include_str!("../../../data/companies.json")).expect("rules")
    }

    fn text() -> Text {
        Text::from_rules(include_str!("../../../data/text.json"))
    }

    fn item(id: &str, name: &str, country: &str) -> Item {
        Item {
            id: id.into(),
            name: name.into(),
            website: None,
            country: country.into(),
            address: None,
            matched_by: Match::Website,
        }
    }

    #[test]
    fn names_agree_by_their_telling_words() {
        let text = text();
        let names = Names { rules: rules(), text: &text };
        assert!(names.agree("Systemair AB", "Systemair Aktiebolag"));
        assert!(names.agree("Müller Telekom GmbH", "Muller"));
        assert!(!names.agree("questnet GmbH", "Theaterkunst GmbH"));
        assert!(!names.agree("R7 Telecom", "Metro Telecom"));
        assert_eq!(names.full("Example Limited"), names.full("EXAMPLE LTD."));
        assert_ne!(names.full("Example Limited"), names.full("Example LLP"));
        assert_eq!(without_note("Department (DoD)").as_deref(), Some("Department"));
    }

    #[test]
    fn a_subsidiary_only_belongs_to_the_group() {
        let text = text();
        let names = Names { rules: rules(), text: &text };
        let subject = |asn, name: &str| Subject {
            asn,
            names: vec![name.into()],
            country: "DE".into(),
            website: None,
        };
        let subjects = [
            subject(1, "Allianz SE"),
            subject(2, "Allianz Technology SE"),
            subject(3, "Volkswagen AG"),
            subject(4, "Volkswagen AG"),
            subject(5, "Dialog Axiata PLC"),
            subject(6, "BMW AG"),
            subject(7, "Bayerische Motoren Werke Aktiengesellschaft"),
        ];
        let mut items: HashMap<u32, Item> = [
            (1, item("Q1", "Allianz SE", "DE")),
            (2, item("Q1", "Allianz SE", "DE")),
            (3, item("Q2", "Volkswagen Group", "DE")),
            (4, item("Q3", "Volkswagen", "DE")),
            (5, item("Q4", "Dialog", "LK")),
            (6, item("Q5", "BMW", "DE")),
            (7, item("Q5", "BMW", "DE")),
        ]
        .into();
        let entity =
            |lei: &str| LegalEntity { lei: lei.into(), ..LegalEntity::default() };
        let legal = [(1, "A"), (3, "V"), (4, "V"), (7, "B")];
        let legal = legal.map(|(asn, lei)| (asn, entity(lei))).into();
        let entities = [("Q1", "A"), ("Q2", "V"), ("Q5", "B")];
        let entities = entities.map(|(id, lei)| (id.into(), lei.into())).into();
        part_subsidiaries(&subjects, &mut items, &entities, &legal, &names);
        assert_eq!(items[&1].matched_by, Match::Website);
        assert_eq!(items[&2].matched_by, Match::Group);
        assert_eq!((&*items[&3].id, &*items[&4].id), ("Q2", "Q2"));
        for asn in 5..=7 {
            assert_eq!(items[&asn].matched_by, Match::Website);
        }
    }

    #[test]
    fn a_network_leaves_the_item_of_its_former_holder() {
        assert!(rules().is_outdated(232, "Merit Network"));
        assert!(!rules().is_outdated(237, "Merit Network"));
        assert!(!rules().is_outdated(232, "OpenAI"));
    }

    #[test]
    fn a_stated_network_needs_a_name_of_its_holder() {
        let text = text();
        let names = Names { rules: rules(), text: &text };
        for (own, known) in [
            ("Unisys Corporation", "Unisys"),
            ("National Aeronautics and Space Administration", "NASA"),
            ("TDS TELECOM", "Telephone and Data Systems"),
            ("AT&T Enterprises, LLC", "AT&T"),
        ] {
            assert!(names.is_same(own, known), "{own}");
        }
        for (own, known) in [
            ("Coosada 911 Communications District", "NCsoft"),
            ("Boldyn Networks Higher Ed LLC", "PopCap Games"),
            ("NC Networks", "NC"),
        ] {
            assert!(!names.is_same(own, known), "{own}");
        }
    }

    #[test]
    fn an_item_needs_the_country_and_one_owner_of_the_website() {
        let text = text();
        let names = Names { rules: rules(), text: &text };
        let subject = Subject {
            names: vec!["Example Telecom GmbH".into()],
            country: "DE".into(),
            ..Subject::default()
        };
        let found = |items: &[Item]| {
            let item = item_at_host(items, &subject, &names)?;
            Some((item.id, item.matched_by))
        };
        let (named, other) = (item("Q1", "Example", "DE"), item("Q2", "Brand", "DE"));
        let both = [named.clone(), other.clone()];
        assert_eq!(found(&both), Some(("Q1".into(), Match::Website)));
        assert_eq!(
            found(std::slice::from_ref(&other)),
            Some(("Q2".into(), Match::Group))
        );
        assert_eq!(found(&[other, item("Q3", "Else", "DE")]), None);
        assert_eq!(found(&[item("Q1", "Example", "AT")]), None);
    }

    #[test]
    fn a_street_that_names_its_city_is_not_given_it_twice() {
        assert_eq!(with_place("Main St 1", "10115", "Berlin"), "Main St 1, 10115 Berlin");
        assert_eq!(
            with_place("E St, Washington DC", "", "Washington, D.C."),
            "E St, Washington DC"
        );
        assert_eq!(with_place("", "", "Berlin"), "Berlin");
    }

    #[test]
    fn the_address_of_a_registered_agent_is_no_seat() {
        let seat = |address: &str| rules().own_seat(address.into());
        assert_eq!(seat("251 LITTLE FALLS DRIVE, 19808 WILMINGTON, US"), "");
        assert_eq!(seat("C/O The Corporation Trust Company, Wilmington, US"), "");
        assert_eq!(seat("2595 Interstate Drive, 17101 Harrisburg, US"), "");
        assert_eq!(
            seat("Hansestr. 111, 51149 Köln, DE"),
            "Hansestr. 111, 51149 Köln, DE"
        );
    }

    #[test]
    fn a_shared_name_matches_nothing() {
        let entity =
            |lei: &str| LegalEntity { lei: lei.into(), ..LegalEntity::default() };
        let (a, b) = (entity("A"), entity("B"));
        assert_eq!(
            Found([vec![], vec![a.clone(), b.clone()], vec![], vec![]]).best(),
            None
        );
        assert_eq!(
            Found([vec![], vec![a], vec![b.clone(), b], vec![]]).best(),
            Some(entity("A"))
        );
    }
}
