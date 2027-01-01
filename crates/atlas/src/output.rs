// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use serde::{Serialize, Serializer};
use serde_json::{Value, json};

pub const PAGE: usize = 50;

#[derive(Serialize, Clone, Default, Debug)]
pub struct Link {
    pub kind: &'static str,
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub country: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 2]>,
    #[serde(flatten, serialize_with = "as_fields")]
    pub facts: Vec<(&'static str, Value)>,
}

impl Link {
    pub fn new(kind: &'static str, id: impl ToString, name: &str, country: &str) -> Self {
        Self {
            kind,
            id: id.to_string(),
            name: name.into(),
            country: country.into(),
            ..Self::default()
        }
    }

    pub fn with(mut self, name: &'static str, value: impl Into<Value>) -> Self {
        let value = value.into();
        if !is_empty(&value) {
            self.facts.push((name, value));
        }
        self
    }

    pub fn text(&self, name: &str) -> &str {
        let fact = self.facts.iter().find(|(known, _)| *known == name);
        fact.and_then(|(_, value)| value.as_str()).unwrap_or_default()
    }

    pub fn at(mut self, latitude: f64, longitude: f64) -> Self {
        let rounded = |degrees: f64| (degrees * 100.0).round() / 100.0;
        self.position = Some([rounded(latitude), rounded(longitude)]);
        self
    }

    pub fn count(mut self, count: u64) -> Self {
        self.count = (count > 0).then_some(count);
        self
    }
}

fn as_fields<Target: Serializer>(
    facts: &[(&'static str, Value)],
    serializer: Target,
) -> Result<Target::Ok, Target::Error> {
    serializer.collect_map(facts.iter().map(|(name, value)| (name, value)))
}

#[derive(Default)]
pub struct List {
    pub links: Vec<Link>,
    pub total: usize,
}

impl From<Vec<Link>> for List {
    fn from(links: Vec<Link>) -> Self {
        Self { total: links.len(), links }
    }
}

impl FromIterator<Link> for List {
    fn from_iter<Links: IntoIterator<Item = Link>>(links: Links) -> Self {
        Vec::from_iter(links).into()
    }
}

pub type Records = BTreeMap<Vec<u8>, Vec<u8>>;

#[derive(Default)]
pub struct Entities {
    pub records: Records,
    pub pages: Records,
}

impl Entities {
    pub fn add(&mut self, kind: &str, id: &str, facts: Value, lists: Vec<(&str, List)>) {
        let mut first_pages = serde_json::Map::new();
        for (name, links) in
            lists.into_iter().filter(|(_, links)| !links.links.is_empty())
        {
            for (number, items) in links.links.chunks(PAGE).enumerate() {
                let total = links.total.max(links.links.len());
                let page = json!({
                    "total": total,
                    "listed": links.links.len(),
                    "items": items,
                });
                if number == 0 {
                    first_pages.insert(name.into(), page);
                    continue;
                }
                let mut key = format!("{kind}/{id}/{name}/").into_bytes();
                key.extend((number as u32).to_be_bytes());
                self.pages.insert(key, page.to_string().into());
            }
        }
        let mut entity = json!({ "kind": kind, "id": id, "facts": clean(facts) });
        entity["lists"] = first_pages.into();
        self.records.insert(format!("{kind}/{id}").into(), entity.to_string().into());
    }
}

pub fn clean(value: Value) -> Value {
    match value {
        Value::Object(fields) => {
            let fields = fields.into_iter().map(|(name, value)| (name, clean(value)));
            fields
                .filter(|(_, value)| !is_empty(value))
                .collect::<serde_json::Map<_, _>>()
                .into()
        }
        Value::Array(items) => items.into_iter().map(clean).collect(),
        value => value,
    }
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}

pub fn largest<Key: Ord + Clone>(
    counts: impl IntoIterator<Item = (Key, u64)>,
    limit: usize,
) -> Vec<(Key, u64)> {
    let mut counts: Vec<(Key, u64)> = counts.into_iter().collect();
    counts.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    counts.truncate(limit);
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lists_are_split_into_pages() {
        let mut entities = Entities::default();
        let links: Vec<Link> = (0..120).map(|id| Link::new("asn", id, "", "")).collect();
        let facts = json!({ "name": "One", "website": "", "founded": null });
        entities.add(
            "asn",
            "1",
            facts,
            vec![("peers", List { links, total: 900 }), ("customers", List::default())],
        );

        let entity: Value =
            serde_json::from_slice(&entities.records[&b"asn/1"[..]]).unwrap();
        assert_eq!(entity["facts"], json!({ "name": "One" }));
        assert_eq!(entity["lists"]["peers"]["total"], 900);
        assert_eq!(entity["lists"]["peers"]["listed"], 120);
        assert_eq!(entity["lists"]["peers"]["items"].as_array().unwrap().len(), PAGE);
        assert!(entity["lists"].get("customers").is_none());
        assert_eq!(entities.pages.len(), 2);

        let link = Link::new("domain", "a.de", "", "").with("rank", 7).with("handle", "");
        assert_eq!(json!(link), json!({ "kind": "domain", "id": "a.de", "rank": 7 }));
    }
}
