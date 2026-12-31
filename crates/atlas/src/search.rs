// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use crate::output::Link;

pub const LONGEST: usize = 16;
const SHORTEST: usize = 2;
const RESULTS: usize = 12;
// the rest is for companies, networks and places, which popular websites would hide
const DOMAINS: usize = 8;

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

    pub fn records(mut self) -> BTreeMap<String, Vec<u8>> {
        self.links.sort_by(|left, right| right.0.total_cmp(&left.0));
        let mut best: BTreeMap<String, (usize, Vec<u32>)> = BTreeMap::new();
        for (number, (_, link, other_names)) in self.links.iter().enumerate() {
            let is_domain = link.kind == "domain";
            for start in starts(link, other_names) {
                let (domains, found) = best.entry(start).or_default();
                if found.len() < RESULTS && !(is_domain && *domains >= DOMAINS) {
                    *domains += usize::from(is_domain);
                    found.push(number as u32);
                }
            }
        }
        let records = best.into_iter().map(|(start, (_, numbers))| {
            let links: Vec<&Link> =
                numbers.iter().map(|&number| &self.links[number as usize].1).collect();
            (start, serde_json::to_vec(&links).expect("links are plain"))
        });
        records.collect()
    }
}

fn starts(link: &Link, other_names: &[String]) -> Vec<String> {
    let mut texts = vec![normalize(&link.name)];
    texts.extend(other_names.iter().map(|name| normalize(name)));
    match link.kind {
        "asn" => texts.extend([
            normalize(&link.note),
            format!("as{}", link.id),
            link.id.clone(),
        ]),
        "country" | "domain" => texts.push(normalize(&link.id)),
        _ => {}
    }

    let mut starts = Vec::new();
    for text in texts {
        let words = text.match_indices(' ').map(|(space, _)| &text[space + 1..]);
        for words in std::iter::once(text.as_str()).chain(words) {
            let ends = words.char_indices().map(|(at, letter)| at + letter.len_utf8());
            let ends = ends.take(LONGEST).skip(SHORTEST - 1);
            starts.extend(ends.map(|end| words[..end].trim_end().to_string()));
        }
    }
    starts.sort();
    starts.dedup();
    starts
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
        search.add(Link::new("asn", 3320, "Deutsche Telekom AG", "DE").note("DTAG"), 9.0);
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
        assert_eq!(found("mun").matches("domain").count(), 8);
    }
}
