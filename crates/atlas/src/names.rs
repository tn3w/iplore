// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{collections::HashMap, io, path::Path};

use rayon::prelude::*;
use reader::rdns::{BASE36, Database, Run, SELECTORS, SEPARATOR, render};
use store::registrable;

const SAMPLES: usize = 100;
const PATTERN_SAMPLES_PER_BLOCK: usize = 5;
const BLOCKS_AT_ONCE: usize = 64;
const LAST_CODE: u8 = BASE36 + SELECTORS - 1;

#[derive(Default)]
pub struct ReverseNames {
    pub domains: Vec<String>,
    pub ranges: Vec<(u32, u32, u32)>,
    pub samples: Vec<Vec<(u32, String)>>,
}

#[derive(Default)]
struct Found {
    numbers: HashMap<String, u32>,
    names: ReverseNames,
}

pub fn load(path: &Path) -> io::Result<ReverseNames> {
    let database = Database::open(path)?;
    let mut found = Found::default();
    let blocks: Vec<usize> = (0..database.block_count()).collect();

    for blocks in blocks.chunks(BLOCKS_AT_ONCE) {
        let parts: Vec<Found> = blocks
            .par_iter()
            .map(|&block| {
                let mut part = Found::default();
                let runs = database.block(block).expect("readable reverse DNS");
                runs.iter().for_each(|run| part.add_run(run));
                part.names.ranges.sort_unstable();
                part.names.ranges = joined(part.names.ranges);
                part
            })
            .collect();
        parts.into_iter().for_each(|part| found.merge(part));
    }

    let mut names = found.names;
    names.ranges.par_sort_unstable();
    names.ranges = joined(names.ranges);
    Ok(names)
}

fn joined(ranges: Vec<(u32, u32, u32)>) -> Vec<(u32, u32, u32)> {
    let mut joined: Vec<(u32, u32, u32)> = Vec::with_capacity(ranges.len());
    for (domain, first, last) in ranges {
        match joined.last_mut() {
            Some(previous)
                if previous.0 == domain
                    && u64::from(first) <= u64::from(previous.2) + 1 =>
            {
                previous.2 = previous.2.max(last);
            }
            _ => joined.push((domain, first, last)),
        }
    }
    joined
}

impl Found {
    fn add_run(&mut self, run: &Run) {
        for template in run.template.split(|&byte| byte == SEPARATOR) {
            let is_literal = template.iter().all(|&byte| byte > LAST_CODE);
            let (first, last) = (host(template, run.start), host(template, run.end));
            if registrable(&first) == registrable(&last) {
                self.add(&first, run.start, run.end, is_literal);
                continue;
            }
            for address in run.start..=run.end {
                self.add(&host(template, address), address, address, is_literal);
            }
        }
    }

    fn add(&mut self, host: &str, first: u32, last: u32, is_literal: bool) {
        let Some(domain) = registrable(host) else {
            return;
        };
        let number = self.number(domain);
        self.names.ranges.push((number, first, last));

        let samples = &mut self.names.samples[number as usize];
        let limit = if is_literal { SAMPLES } else { PATTERN_SAMPLES_PER_BLOCK };
        if samples.len() < limit {
            samples.push((first, host.to_string()));
        }
    }

    fn number(&mut self, domain: &str) -> u32 {
        if let Some(&number) = self.numbers.get(domain) {
            return number;
        }
        let number = self.names.domains.len() as u32;
        self.numbers.insert(domain.to_string(), number);
        self.names.domains.push(domain.to_string());
        self.names.samples.push(Vec::new());
        number
    }

    fn merge(&mut self, part: Found) {
        let numbers: Vec<u32> =
            part.names.domains.iter().map(|domain| self.number(domain)).collect();
        for (&number, samples) in numbers.iter().zip(part.names.samples) {
            let known = &mut self.names.samples[number as usize];
            known.extend(samples.into_iter().take(SAMPLES.saturating_sub(known.len())));
        }
        let ranges = part.names.ranges.into_iter();
        let ranges =
            ranges.map(|(number, first, last)| (numbers[number as usize], first, last));
        self.names.ranges.extend(ranges);
    }
}

fn host(template: &[u8], address: u32) -> String {
    let mut host = Vec::new();
    render(template, address, &mut host);
    String::from_utf8_lossy(&host).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_belongs_to_the_domain_of_its_names() {
        let mut found = Found::default();
        let template = b"host-\x04.dyn.example.co.uk\x1fmail.other.com".to_vec();
        found.add_run(&Run { start: 256, end: 258, template });
        assert_eq!(found.names.domains, ["example.co.uk", "other.com"]);
        assert_eq!(found.names.ranges, [(0, 256, 258), (1, 256, 258)]);
        assert_eq!(found.names.samples[0], [(256, "host-0.dyn.example.co.uk".into())]);
    }

    #[test]
    fn neighbouring_ranges_are_joined() {
        let ranges = vec![(0, 1, 2), (0, 3, 4), (0, 6, 6), (1, 7, 7)];
        assert_eq!(joined(ranges), [(0, 1, 4), (0, 6, 6), (1, 7, 7)]);
    }
}
