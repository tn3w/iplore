// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;
use serde_json::{Value, json};
use store::{Store, operator, read_varint};

use crate::{
    Failure, LOADING, TOO_MANY, atlas,
    atlas::{Format, Page, has_entity, known_id, unpack_ranks},
};

const MOST_VALUES: usize = 10;
const NO_FILTER: Failure = Failure::invalid(
    "missing_filter",
    "name at least one filter: category, service, dns, mail, sender, issuer, network or \
     ending for websites, category or country for networks and companies",
);

#[derive(Deserialize, JsonSchema, Default)]
#[serde(default)]
pub struct Websites {
    #[schemars(description = "Categories all of them have, like signed_dns,government")]
    category: String,
    #[schemars(description = "Services all of them use, like slack,openai")]
    service: String,
    #[schemars(description = "Domain of their DNS operator, like cloudflare.com")]
    dns: String,
    #[schemars(description = "Domain of their mail operator, like google.com")]
    mail: String,
    #[schemars(description = "Domain that may send mail for them, like sendgrid.net")]
    sender: String,
    #[schemars(description = "Domain that may issue their certificates")]
    issuer: String,
    #[schemars(description = "AS number of a network that hosts them, like 13335")]
    network: String,
    #[schemars(description = "Categories none of them has, like ipv6")]
    not: String,
    #[schemars(
        description = "Endings of their names, one of which they have, like de,com"
    )]
    ending: String,
    #[schemars(description = "Page of 50 websites, the first is 0")]
    page: usize,
    #[schemars(skip)]
    #[serde(deserialize_with = "atlas::limit")]
    limit: Option<usize>,
    #[schemars(skip)]
    format: Format,
}

impl Websites {
    pub fn page(&self) -> Page {
        Page { page: self.page, limit: self.limit, format: self.format }
    }
}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(default)]
pub struct Members {
    #[schemars(description = "Categories all of them have, like hosting,ipv6")]
    category: String,
    #[schemars(description = "Codes of countries, one of which they are in, like DE,AT")]
    country: String,
    #[schemars(description = "Categories none of them has, like fully_signed")]
    not: String,
    #[schemars(description = "Page of 50 entries, the first is 0")]
    page: usize,
    #[schemars(skip)]
    #[serde(deserialize_with = "atlas::limit")]
    limit: Option<usize>,
    #[schemars(skip)]
    format: Format,
}

impl Members {
    pub fn page(&self) -> Page {
        Page { page: self.page, limit: self.limit, format: self.format }
    }
}

pub fn websites(store: &Store, filters: &Websites) -> Result<Value, Failure> {
    let category = |id: &str| known_id("category", id);
    let domain = |name: &str| {
        let name = name.to_lowercase();
        operator(&name).unwrap_or(&name).to_string()
    };
    let wanted = [
        ("category_users", values(&filters.category, category)),
        ("service_users", values(&filters.service, |id| known_id("service", id))),
        ("dns_users", values(&filters.dns, domain)),
        ("mail_users", values(&filters.mail, domain)),
        ("sender_users", values(&filters.sender, domain)),
        ("issuer_users", values(&filters.issuer, domain)),
        ("asn_users", values(&filters.network, |id| known_id("asn", id))),
    ];
    let endings = values(&filters.ending, |id| known_id("tld", id));
    let unwanted = values(&filters.not, category);
    let count = wanted.iter().map(|(_, values)| values.len()).sum::<usize>();
    let count = count + endings.len();
    check(count, count + unwanted.len())?;

    let found_in = |table: &str, id: &str| store.table(table).get(id).is_some();
    refuse("category", wanted[0].1.iter().chain(&unwanted), |id| {
        found_in("category_users", id)
    })?;
    refuse("service", wanted[1].1.iter(), |id| found_in("service_users", id))?;
    refuse("ending", endings.iter(), |id| found_in("tld_users", id))?;
    let named = wanted[2..].iter();
    let named = named.flat_map(|(table, ids)| ids.iter().map(move |id| (table, id)));
    let unknown = named.filter(|(table, id)| !found_in(table, id));
    let unknown: Vec<&String> = unknown.map(|(_, id)| id).collect();

    let users = |table: &str, id: &str| store.table(table).get(id).unwrap_or(&[0]);
    let mut lists: Vec<&[u8]> = wanted
        .iter()
        .flat_map(|(table, ids)| ids.iter().map(|id| users(table, id)))
        .collect();
    lists.sort_by_key(|list| count_of(list));
    let with_ending = endings.iter().flat_map(|id| ranks_of(users("tld_users", id)));
    let mut with_ending: Vec<u32> = with_ending.collect();
    with_ending.sort_unstable();
    with_ending.dedup();

    let mut lists = lists.into_iter();
    let mut ranks = match lists.next() {
        Some(list) => ranks_of(list).collect(),
        None => with_ending.clone(),
    };
    lists.for_each(|list| keep(&mut ranks, ranks_of(list), true));
    if !endings.is_empty() {
        keep(&mut ranks, with_ending.into_iter(), true);
    }
    for id in &unwanted {
        keep(&mut ranks, ranks_of(users("category_users", id)), false);
    }

    let total = ranks.len();
    let mut found = atlas::websites(store, total, filters.page().of(ranks.into_iter()));
    found["unknown"] = json!(unknown);
    Ok(found)
}

pub fn members(store: &Store, table: &str, filters: &Members) -> Result<Value, Failure> {
    let wanted = values(&filters.category, |id| known_id("category", id));
    let unwanted = values(&filters.not, |id| known_id("category", id));
    let countries = values(&filters.country, |id| known_id("country", id));
    let count = wanted.len() + countries.len();
    check(count, count + unwanted.len())?;
    let members = store.table(table);
    if members.is_empty() {
        return Err(LOADING);
    }
    refuse("category", wanted.iter().chain(&unwanted), |id| {
        let category = atlas::entity(store, "category", id);
        category.is_some_and(|category| category["facts"][table].is_number())
    })?;
    refuse("country", countries.iter(), |id| has_entity(store, "country", id))?;

    let quoted = |ids: &[String]| -> Vec<String> {
        ids.iter().map(|id| format!("\"{id}\"")).collect()
    };
    let (every, any) = (quoted(&wanted), quoted(&countries));
    let found = members.starting_at(&[]).filter_map(|(_, member)| {
        // parsing every row costs ten times as much as looking for the wanted ids
        let text = std::str::from_utf8(member).ok()?;
        let may_match = every.iter().all(|id| text.contains(id))
            && (any.is_empty() || any.iter().any(|id| text.contains(id)));
        if !may_match {
            return None;
        }
        let mut member: Value = serde_json::from_slice(member).ok()?;
        let categories = member.as_object_mut()?.remove("categories")?;
        let has = |id: &String| crate::items(&categories).any(|it| it == id);
        let is_there =
            countries.is_empty() || countries.iter().any(|it| member["country"] == *it);
        (is_there && wanted.iter().all(has) && !unwanted.iter().any(has))
            .then_some(member)
    });
    let found: Vec<Value> = found.collect();
    let items: Vec<&Value> = filters.page().of(found.iter()).collect();
    Ok(json!({ "total": found.len(), "items": items }))
}

fn refuse<'a>(
    filter: &str,
    mut values: impl Iterator<Item = &'a String>,
    is_known: impl Fn(&str) -> bool,
) -> Result<(), Failure> {
    let Some(unknown) = values.find(|id| !is_known(id)) else { return Ok(()) };
    let message = format!("nothing here has the {filter} {unknown}");
    Err(Failure::naming("unknown_value", message))
}

fn values(list: &str, clean: impl Fn(&str) -> String) -> Vec<String> {
    let values = list.split(',').map(str::trim).filter(|value| !value.is_empty());
    values.map(clean).collect()
}

fn check(wanted: usize, all: usize) -> Result<(), Failure> {
    match (wanted, all) {
        (0, _) => Err(NO_FILTER),
        (_, all) if all > MOST_VALUES => Err(TOO_MANY),
        _ => Ok(()),
    }
}

fn count_of(mut list: &[u8]) -> u64 {
    read_varint(&mut list).unwrap_or(0)
}

fn ranks_of(mut list: &[u8]) -> impl Iterator<Item = u32> {
    read_varint(&mut list);
    unpack_ranks(list)
}

fn keep(ranks: &mut Vec<u32>, listed: impl Iterator<Item = u32>, is_wanted: bool) {
    let mut listed = listed.peekable();
    ranks.retain(|rank| {
        while listed.next_if(|other| other < rank).is_some() {}
        (listed.peek() == Some(rank)) == is_wanted
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use store::{Writer, push_varint};

    fn packed(ranks: &[u32]) -> Vec<u8> {
        let mut output = Vec::new();
        push_varint(&mut output, ranks.len() as u64);
        let mut previous = 0;
        for &rank in ranks {
            push_varint(&mut output, u64::from(rank - previous));
            previous = rank;
        }
        output
    }

    fn with_store(test: impl Fn(&Store)) {
        let path = std::env::temp_dir().join(format!("filter-{}", std::process::id()));
        let mut writer = Writer::create(&path).unwrap();
        let names = ["a.de", "b.com", "c.de", "d.de"];
        let names = names.iter().zip(0u32..).map(|(name, it)| (it.to_be_bytes(), name));
        writer.table("asn_users", [("7", packed(&[1, 3]))]).unwrap();
        writer.table("ranks", names).unwrap();
        let endings = [("com", packed(&[1])), ("de", packed(&[0, 2, 3]))];
        writer.table("tld_users", endings).unwrap();
        let categories = [("ipv6", packed(&[0, 1, 2])), ("no_mail_server", packed(&[2]))];
        writer.table("category_users", categories).unwrap();
        writer.table("dns_users", [("x.com", packed(&[0, 2, 3]))]).unwrap();
        let entities = [
            ("category/banking", r#"{"facts":{"companies":1}}"#),
            ("category/hosting", r#"{"facts":{"networks":2}}"#),
            ("category/ipv6", r#"{"facts":{"networks":1}}"#),
            ("country/DE", "{}"),
        ];
        writer.table("entities", entities).unwrap();
        let networks = [
            r#"{"kind":"asn","id":"1","country":"DE","categories":["hosting","ipv6"]}"#,
            r#"{"kind":"asn","id":"2","country":"FR","categories":["hosting"]}"#,
        ];
        let networks = networks.iter().zip(0u32..).map(|(it, at)| (at.to_be_bytes(), it));
        writer.table("networks", networks).unwrap();
        writer.finish().unwrap();
        test(&Store::open(&path).unwrap());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn only_entries_that_match_every_filter_are_found() {
        with_store(|store| {
            let found = |filters: &str| {
                let filters = serde_json::from_str(filters).unwrap();
                let found = websites(store, &filters).unwrap();
                let names = crate::items(&found["items"]).map(|it| it["id"].clone());
                Value::Array(names.collect())
            };
            assert_eq!(found(r#"{"category":"ipv6"}"#), json!(["a.de", "b.com", "c.de"]));
            assert_eq!(
                found(r#"{"category":"ipv6","ending":".de"}"#),
                json!(["a.de", "c.de"])
            );
            assert_eq!(
                found(r#"{"dns":"ns1.x.com","not":"no_mail_server"}"#),
                json!(["a.de", "d.de"])
            );
            assert_eq!(
                found(r#"{"category":"IPV6","dns":"x.com"}"#),
                json!(["a.de", "c.de"])
            );
            assert_eq!(found(r#"{"ending":"de"}"#), json!(["a.de", "c.de", "d.de"]));
            let either = found(r#"{"ending":"de,com"}"#);
            assert_eq!(either, json!(["a.de", "b.com", "c.de", "d.de"]));
            assert_eq!(
                found(
                    r#"{"category":"ipv6","ending":"com,de,de","not":"no_mail_server"}"#
                ),
                json!(["a.de", "b.com"])
            );
            assert_eq!(found(r#"{"network":"AS7","ending":"de"}"#), json!(["d.de"]));

            let refused = |filters: &str| {
                let failure = websites(store, &serde_json::from_str(filters).unwrap());
                failure.unwrap_err().message.into_owned()
            };
            let nothing = |what: &str| format!("nothing here has the {what}");
            let category = nothing("category ipv5");
            assert_eq!(refused(r#"{"category":"ipv6,ipv5"}"#), category);
            assert_eq!(refused(r#"{"category":"ipv6","not":"ipv5"}"#), category);
            assert_eq!(refused(r#"{"service":"slak"}"#), nothing("service slak"));
            assert_eq!(refused(r#"{"ending":"de,xx"}"#), nothing("ending xx"));
            let rare = serde_json::from_str(r#"{"category":"ipv6","dns":"y.com"}"#);
            let answer = websites(store, &rare.unwrap()).unwrap();
            assert_eq!(answer["unknown"], json!(["y.com"]));

            let filters = |category: &str, country: &str, not: &str| Members {
                category: category.into(),
                country: country.into(),
                not: not.into(),
                ..Members::default()
            };
            let networks = |filters| members(store, "networks", &filters);
            let total = |filters| networks(filters).unwrap()["total"].clone();
            assert_eq!(total(filters("hosting", "", "")), 2);
            assert_eq!(total(filters("hosting", "de", "")), 1);
            assert_eq!(total(filters("hosting", "", "ipv6")), 1);
            assert_eq!(networks(filters("", "", "ipv6")), Err(NO_FILTER));
            let refused = |filters| networks(filters).unwrap_err().message.into_owned();
            let no_bank = filters("hosting,banking", "", "");
            assert_eq!(refused(no_bank), nothing("category banking"));
            assert_eq!(refused(filters("", "de,xx", "")), nothing("country XX"));
        });
    }
}
