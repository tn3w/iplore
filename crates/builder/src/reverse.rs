// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;

use rayon::prelude::*;
use reader::rdns::{Database, Run, SEPARATOR};
use serde::Deserialize;

use crate::fetch::input_path;
use crate::log;
use crate::spans::{Address, Families, push_merged};

const NAMES: &str = "rdns_v4";
const BLOCK: u32 = 256;

#[derive(Default, Deserialize)]
pub struct ReverseRules {
    share: f64,
    minimum_names: u32,
    words: HashMap<String, HashSet<String>>,
}

#[derive(Default)]
struct Tally<'a> {
    names: u32,
    users: BTreeMap<&'a str, u32>,
}

pub fn users(rules: &ReverseRules) -> Families<String> {
    let tallies = tallies(rules).unwrap_or_else(|error| {
        log(&format!("reverse names: {error}"));
        BTreeMap::new()
    });
    let mut spans = Families::default();
    for (block, tally) in &tallies {
        if let Some(user) = tally.user(rules) {
            let first = Address::from(block * BLOCK);
            let last = first + Address::from(BLOCK) - 1;
            push_merged(&mut spans[0], first, last, user.to_string());
        }
    }
    log(&format!("reverse names: {} typed ranges", spans[0].len()));
    spans
}

fn tallies(rules: &ReverseRules) -> io::Result<BTreeMap<u32, Tally<'_>>> {
    let names = Database::open(input_path(NAMES))?;
    let blocks = (0..names.block_count()).into_par_iter();
    let runs: Vec<Vec<(u32, u32, Option<&str>)>> = blocks
        .map(|block| {
            let runs = names.block(block).map_err(io::Error::other)?;
            let runs = runs.iter().map(|run| (run.start, run.end, user_of(run, rules)));
            Ok(runs.collect())
        })
        .collect::<io::Result<_>>()?;

    let mut tallies: BTreeMap<u32, Tally> = BTreeMap::new();
    for (start, end, user) in runs.into_iter().flatten() {
        for block in start / BLOCK..=end / BLOCK {
            let first = start.max(block * BLOCK);
            let count = end.min(block * BLOCK + (BLOCK - 1)) - first + 1;
            let tally = tallies.entry(block).or_default();
            tally.names += count;
            if let Some(user) = user {
                *tally.users.entry(user).or_default() += count;
            }
        }
    }
    Ok(tallies)
}

impl<'a> Tally<'a> {
    fn user(&self, rules: &ReverseRules) -> Option<&'a str> {
        let (user, count) = self.users.iter().max_by_key(|(_, count)| **count)?;
        let is_certain = f64::from(*count) >= rules.share * f64::from(self.names)
            && *count >= rules.minimum_names;
        is_certain.then_some(*user)
    }
}

fn user_of<'a>(run: &Run, rules: &'a ReverseRules) -> Option<&'a str> {
    let template = run.template.split(|&byte| byte == SEPARATOR).next()?;
    let name = String::from_utf8_lossy(template).to_lowercase();
    let mut labels = name.rsplitn(3, '.');
    let host = labels.nth(2)?;
    let words: HashSet<&str> =
        host.split(|letter: char| !letter.is_alphabetic()).collect();
    let mut users = rules
        .words
        .iter()
        .filter(|(_, known)| words.iter().any(|word| known.contains(*word)));
    let (user, _) = users.next()?;
    users.next().is_none().then_some(user)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_is_typed_by_most_of_its_names() {
        let words = [("residential", "dsl"), ("hosting", "vps")];
        let words = words.map(|(user, word)| (user.into(), HashSet::from([word.into()])));
        let rules = ReverseRules { share: 0.5, minimum_names: 16, words: words.into() };
        let user = |template: &str| {
            let run = Run { start: 0, end: 9, template: template.into() };
            user_of(&run, &rules)
        };
        assert_eq!(user("p\u{1}.dsl3.example.net"), Some("residential"));
        assert_eq!(user("www.dsl.net"), None);
        assert_eq!(user("vps.dsl.example.net"), None);

        let mixed = Tally { names: 200, users: [("residential", 99)].into() };
        let few = Tally { names: 15, users: [("residential", 15)].into() };
        let clear = Tally { names: 200, users: [("hosting", 120)].into() };
        let found = [mixed, few, clear].map(|tally| tally.user(&rules));
        assert_eq!(found, [None, None, Some("hosting")]);
    }
}
