// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use crate::output::Link;

pub const LONGEST: usize = 16;
const SHORTEST: usize = 2;
const RESULTS: usize = 12;
const LONGEST_CODE: usize = 3;
// the rest is for companies and networks, which popular websites and cities would hide
const DOMAINS: usize = 6;
const CITIES: usize = 4;
// weights are logarithms: Roche comes before Rochester, Microsoft before a small Micro Ltd
const WHOLE_WORD: f64 = 12.0;
const CODE: f64 = 6.0;
const START: f64 = 0.0;
const START_OF_OTHER_NAME: f64 = -4.0;

#[derive(Default)]
pub struct Search {
    links: Vec<(f64, Link, Vec<String>)>,
}

impl Search {
    pub fn add(&mut self, link: Link, weight: f64) {
        self.add_named(link, weight, Vec::new());
    }

    pub fn add_named(&mut self, link: Link, weight: f64, other_names: Vec<String>) {
        self.links.push((weight, link, other_names));
    }

    pub fn records(self) -> BTreeMap<String, Vec<u8>> {
        let weights = self.links.iter().map(|link| link.0).enumerate();
        let mut matches: Vec<(f64, usize, f64)> = weights
            .flat_map(|(number, weight)| {
                [WHOLE_WORD, CODE, START, START_OF_OTHER_NAME]
                    .map(|bonus| (weight + bonus, number, bonus))
            })
            .collect();
        matches.sort_by(|left, right| right.0.total_cmp(&left.0));

        let mut best: BTreeMap<String, (usize, usize, Vec<u32>)> = BTreeMap::new();
        for (_, number, bonus) in matches {
            let (_, link, other_names) = &self.links[number];
            let is_domain = link.kind == "domain";
            let is_city = link.kind == "city" && bonus != WHOLE_WORD;
            let starts = starts(link, other_names).into_iter();
            for (start, _) in starts.filter(|(_, own)| *own == bonus) {
                let (domains, cities, found) = best.entry(start).or_default();
                let is_full = found.len() >= RESULTS
                    || (is_domain && *domains >= DOMAINS)
                    || (is_city && *cities >= CITIES);
                if !is_full {
                    *domains += usize::from(is_domain);
                    *cities += usize::from(is_city);
                    found.push(number as u32);
                }
            }
        }
        let records = best.into_iter().map(|(start, (_, _, numbers))| {
            let links: Vec<&Link> =
                numbers.iter().map(|&number| &self.links[number as usize].1).collect();
            (start, serde_json::to_vec(&links).expect("links are plain"))
        });
        records.collect()
    }
}

fn starts(link: &Link, other_names: &[String]) -> BTreeMap<String, f64> {
    let mut texts = vec![normalize(&link.name)];
    match link.kind {
        "asn" => texts.extend([
            normalize(link.text("handle")),
            format!("as{}", link.id),
            link.id.clone(),
        ]),
        "country" | "domain" => texts.push(normalize(&link.id)),
        _ => {}
    }

    let mut starts = BTreeMap::new();
    let mut add = |start: &str, bonus: f64| {
        let known = starts.entry(start.to_string()).or_insert(bonus);
        *known = known.max(bonus);
    };
    for text in &texts {
        let words = text.match_indices(' ').map(|(space, _)| &text[space + 1..]);
        for words in std::iter::once(text.as_str()).chain(words) {
            for start in beginnings(words) {
                let rest = &words[start.len()..];
                let is_whole = rest.is_empty() || rest.starts_with(' ');
                add(start, if is_whole { WHOLE_WORD } else { START });
            }
        }
    }
    // New York was once New Orange, but nobody who asks for Orange means it
    for name in other_names.iter().map(|name| normalize(name)) {
        for start in beginnings(&name) {
            // SAP is the company first, not the airport of San Pedro Sula
            let bonus = match start == name {
                true if name.len() > LONGEST_CODE => WHOLE_WORD,
                true => CODE,
                false => START_OF_OTHER_NAME,
            };
            add(start, bonus);
        }
    }
    starts
}

fn beginnings(words: &str) -> impl Iterator<Item = &str> {
    let ends = words.char_indices().map(|(at, letter)| at + letter.len_utf8());
    ends.take(LONGEST).skip(SHORTEST - 1).map(|end| words[..end].trim_end())
}

fn normalize(text: &str) -> String {
    let text = text.to_lowercase();
    let words = text.split(|letter: char| !letter.is_alphanumeric());
    words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_is_found_by_its_start_and_the_largest_comes_first() {
        let mut search = Search::default();
        search.add(Link::new("company", "small", "Telekom Mini", "AT"), 1.0);
        search.add(
            Link::new("asn", 3320, "Deutsche Telekom AG", "DE").with("handle", "DTAG"),
            9.0,
        );
        let records = search.records();
        let found = |start: &str| String::from_utf8(records[start].clone()).unwrap();

        assert!(found("telek").starts_with(r#"[{"kind":"asn""#));
        assert!(found("telek").contains("small"));
        for start in ["de", "dtag", "as3320", "3320", "deutsche tele"] {
            assert!(found(start).contains("3320"), "{start}");
        }
        assert!(!records.contains_key("t"));
    }

    #[test]
    fn whole_words_come_first_and_cities_leave_room() {
        let mut search = Search::default();
        for number in 0..20 {
            search.add(Link::new("city", number, "Rochester", "US"), 14.0);
        }
        search.add(Link::new("domain", "rochester.edu", "", ""), 20.0);
        search.add(Link::new("domain", "roche.com", "", ""), 12.0);
        search.add(Link::new("company", "roche", "Roche AG", "CH"), 1.0);
        let records = search.records();
        let found = |start: &str| -> Vec<String> {
            let links: Vec<serde_json::Value> =
                serde_json::from_slice(&records[start]).unwrap();
            links.iter().map(|link| link["id"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(found("roche")[..2], ["roche.com", "rochester.edu"]);
        assert!(found("roche").contains(&"roche".to_string()));
        assert_eq!(found("rochester").len(), 12);
    }

    #[test]
    fn a_name_in_another_language_counts_only_as_a_whole() {
        let mut search = Search::default();
        let others = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        let new_york = Link::new("city", "new-york", "New York City", "US");
        search.add_named(new_york, 19.0, others(&["New Orange", "NYC"]));
        let koeln = Link::new("city", "koeln", "Köln", "DE");
        search.add_named(koeln, 16.0, others(&["Cologne"]));
        search.add(Link::new("city", "cologne-us", "Cologne", "US"), 7.0);
        search.add(Link::new("company", "orange", "Orange S.A.", "FR"), 9.0);
        search.add(Link::new("company", "nyc", "NYC Ltd", "GB"), 14.0);
        for number in 0..20 {
            search.add(Link::new("asn", number, "Nycomed", "DE"), 15.0);
        }
        let records = search.records();
        let found = |start: &str| String::from_utf8(records[start].clone()).unwrap();
        assert!(!found("orange").contains("new-york"));
        assert!(found("nyc").find("NYC Ltd") < found("nyc").find("new-york"));
        let nyc: Vec<serde_json::Value> =
            serde_json::from_slice(&records["nyc"]).unwrap();
        assert_eq!(nyc[1]["id"], "new-york");
        assert!(found("cologne").find("koeln") < found("cologne").find("cologne-us"));
    }

    #[test]
    fn cities_have_names_in_many_languages_and_websites_leave_room() {
        let mut search = Search::default();
        for number in 0..20 {
            search.add(Link::new("domain", format!("mun{number}.com"), "", ""), 9.0);
        }
        let munich = Link::new("city", 1, "Munich", "DE");
        search.add_named(munich, 1.0, vec!["München".into()]);
        let records = search.records();
        let found = |start: &str| String::from_utf8(records[start].clone()).unwrap();
        assert!(found("mün").contains("Munich"));
        assert!(found("mun").contains("Munich"));
        assert_eq!(found("mun").matches("domain").count(), 6);
    }
}
