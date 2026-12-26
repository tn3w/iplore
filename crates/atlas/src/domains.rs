// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    collections::HashSet,
    fs::File,
    io::{self, BufWriter, Write},
};

use crate::sources::Sources;

pub fn run(inputs: &str, output: &str) -> io::Result<()> {
    let sources = Sources { directory: inputs.into() };
    let popular = sources.ranking("tranco.zip")?.into_iter();
    let linked = sources.lines("commoncrawl.tsv.zst")?.skip(1).filter_map(|line| {
        let name = line.split('\t').nth(2)?;
        Some(name.rsplit('.').collect::<Vec<_>>().join("."))
    });

    let mut output = BufWriter::new(File::create(output)?);
    let mut seen = HashSet::new();
    for name in popular.chain(linked).map(|name| name.to_lowercase()) {
        if is_domain(&name) && !seen.contains(&name) {
            writeln!(output, "{name}")?;
            seen.insert(name);
        }
    }
    output.flush()
}

pub fn is_domain(name: &str) -> bool {
    let is_label = |label: &str| {
        let is_known =
            |letter: u8| letter.is_ascii_alphanumeric() || b"-_".contains(&letter);
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(is_known)
    };
    let Some((_, ending)) = name.rsplit_once('.') else {
        return false;
    };
    let is_ending = ending.len() > 1 && ending.starts_with(|it: char| it.is_alphabetic());
    name.len() <= 253 && is_ending && name.split('.').all(is_label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_that_can_be_asked_are_kept() {
        for name in ["a.com", "xn--bcher-kva.example", "1.co.uk", "a.xn--p1ai"] {
            assert!(is_domain(name), "{name}");
        }
        for name in ["com", "1.2.3.4", "-a.com", "a..com", "a b.com", "a.c", ""] {
            assert!(!is_domain(name), "{name}");
        }
    }
}
