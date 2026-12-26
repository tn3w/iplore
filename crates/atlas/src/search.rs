// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use crate::output::Link;

pub const LONGEST: usize = 16;
const SHORTEST: usize = 2;
const RESULTS: usize = 12;

#[derive(Default)]
pub struct Search {
    links: Vec<(f64, Link)>,
}

impl Search {
    pub fn add(&mut self, link: Link, weight: f64) {
        self.links.push((weight, link));
    }

    pub fn records(mut self) -> BTreeMap<String, Vec<u8>> {
        self.links.sort_by(|left, right| right.0.total_cmp(&left.0));
        let mut best: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for (number, (_, link)) in self.links.iter().enumerate() {
            for start in starts(link) {
                let found = best.entry(start).or_default();
                if found.len() < RESULTS && found.last() != Some(&(number as u32)) {
                    found.push(number as u32);
                }
            }
        }
        let records = best.into_iter().map(|(start, numbers)| {
            let links: Vec<&Link> =
                numbers.iter().map(|&number| &self.links[number as usize].1).collect();
            (start, serde_json::to_vec(&links).expect("links are plain"))
        });
        records.collect()
    }
}

fn starts(link: &Link) -> Vec<String> {
    let mut texts = vec![normalize(&link.name)];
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
}
