use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io,
};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::sources::Sources;

const RELATIONS: [&str; 10] = [
    "parent",
    "subsidiary",
    "headquarters",
    "owner",
    "chief_executive",
    "industry",
    "legal_form",
    "founder",
    "isin",
    "lei",
];
const VALUES_PER_RELATION: usize = 30;

#[derive(Deserialize)]
pub struct Known {
    pub network: Operated,
    #[serde(default)]
    pub rank: Value,
    #[serde(default)]
    pub company: Option<Company>,
}

#[derive(Deserialize)]
pub struct Operated {
    pub asn: u32,
    pub handle: Option<String>,
    pub users: Option<u64>,
    pub operator: Value,
}

#[derive(Deserialize)]
pub struct Company {
    pub wikidata: Option<Item>,
    pub legal: Option<Value>,
}

#[derive(Deserialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub website: Option<String>,
    pub matched_by: Match,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Match {
    AsNumber,
    Website,
    Name,
    Group,
}

#[derive(Default)]
pub struct Article {
    description: String,
    founded: Option<u32>,
    employees: Option<u64>,
    relations: BTreeMap<String, Vec<String>>,
}

impl Known {
    pub fn item(&self) -> Option<&Item> {
        self.company.as_ref()?.wikidata.as_ref()
    }

    pub fn legal(&self) -> Option<&Value> {
        self.company.as_ref()?.legal.as_ref()
    }
}

impl Match {
    pub fn text(self) -> &'static str {
        match self {
            Self::AsNumber => "as_number",
            Self::Website => "website",
            Self::Name => "name",
            Self::Group => "group",
        }
    }
}

impl Article {
    pub fn facts(&self) -> Value {
        let relations = self.relations.iter().map(|(relation, values)| {
            let values = &values[..values.len().min(VALUES_PER_RELATION)];
            (relation.clone(), json!(values))
        });
        let mut facts = Value::Object(relations.collect());
        for relation in ["parent", "headquarters"] {
            facts[relation] = json!(self.relations.get(relation).map(|it| &it[0]));
        }
        facts["description"] = json!(self.description);
        facts["founded"] = json!(self.founded);
        facts["employees"] = json!(self.employees);
        facts
    }

    fn add(&mut self, relation: &str, value: String) {
        let values = self.relations.entry(relation.into()).or_default();
        if !values.contains(&value) {
            values.push(value);
        }
    }
}

impl Sources {
    pub fn operators(&self) -> io::Result<HashMap<u32, Known>> {
        let lines = self.lines("operators.jsonl.zst")?;
        let known = lines.map(|line| {
            let known: Known = serde_json::from_str(&line)?;
            Ok((known.network.asn, known))
        });
        known.collect()
    }

    pub fn articles(
        &self,
        wanted: HashSet<&str>,
    ) -> io::Result<HashMap<String, Article>> {
        #[derive(Deserialize)]
        struct Description {
            item: String,
            description: String,
            founded: String,
        }
        #[derive(Deserialize)]
        struct Statement {
            item: String,
            value: String,
        }
        #[derive(Deserialize)]
        struct Share {
            item: String,
            exchange: String,
            ticker: String,
        }
        #[derive(Deserialize)]
        struct Staff {
            item: String,
            value: f64,
            date: String,
        }

        let articles = wanted.into_iter().map(|id| (id.to_string(), Article::default()));
        let mut articles: HashMap<String, Article> = articles.collect();
        self.each("wikidata-companies.csv", |row: Description| {
            if let Some(article) = articles.get_mut(id(&row.item)) {
                let founded = row.founded.get(..4).and_then(|year| year.parse().ok());
                article.founded = article.founded.into_iter().chain(founded).min();
                article.description = row.description;
            }
        })?;
        for relation in RELATIONS {
            self.each(&format!("wikidata-{relation}.csv"), |row: Statement| {
                if let Some(article) = articles.get_mut(id(&row.item)) {
                    article.add(relation, row.value);
                }
            })?;
        }
        self.each("wikidata-shares.csv", |row: Share| {
            let Some(article) = articles.get_mut(id(&row.item)) else {
                return;
            };
            if !row.ticker.is_empty() {
                article.add("ticker", format!("{}: {}", row.exchange, row.ticker));
            }
            article.add("exchange", row.exchange);
        })?;
        let mut latest: HashMap<String, String> = HashMap::new();
        self.each("wikidata-employees.csv", |row: Staff| {
            let Some(article) = articles.get_mut(id(&row.item)) else {
                return;
            };
            let known = latest.entry(row.item).or_default();
            if row.date >= *known {
                *known = row.date;
                article.employees = Some(row.value as u64);
            }
        })?;
        Ok(articles)
    }

    fn each<Row: DeserializeOwned>(
        &self,
        file: &str,
        mut visit: impl FnMut(Row),
    ) -> io::Result<()> {
        for row in csv::Reader::from_reader(self.reader(file)?).into_deserialize() {
            visit(row?);
        }
        Ok(())
    }
}

fn id(item: &str) -> &str {
    item.rsplit('/').next().unwrap_or(item)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticker_names_its_exchange_and_facts_keep_their_shape() {
        let mut article = Article { employees: Some(5), ..Article::default() };
        for (relation, value) in [
            ("ticker", "Nasdaq: CSCO"),
            ("ticker", "Nasdaq: CSCO"),
            ("headquarters", "San Jose"),
            ("headquarters", "San Francisco"),
        ] {
            article.add(relation, value.into());
        }
        let facts = article.facts();
        assert_eq!(facts["ticker"], json!(["Nasdaq: CSCO"]));
        assert_eq!(facts["headquarters"], json!("San Jose"));
        assert_eq!((&facts["employees"], &facts["parent"]), (&json!(5), &Value::Null));
    }

    #[test]
    fn operators_are_read_as_the_builder_writes_them() {
        let line = r#"{"network": {"asn": 1, "handle": "ONE", "users": null,
            "operator": {"company": "One"}}, "rank": {"cone_rank": 7}, "company":
            {"wikidata": {"id": "Q1", "name": "One", "website": "one.example",
            "country": "DE", "address": null, "matched_by": "as_number"},
            "legal": null, "categories": []}}"#;
        let known: Known = serde_json::from_str(line).unwrap();
        let item = known.item().unwrap();
        assert_eq!((item.matched_by, known.legal()), (Match::AsNumber, None));
        assert!(Match::AsNumber < Match::Website && Match::Name < Match::Group);
    }
}
