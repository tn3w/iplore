// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::sync::Mutex;
use std::{fs, io};

use rayon::prelude::*;
use reader::rdns::{Database, Run, SEPARATOR, names};
use serde::Deserialize;

use crate::fetch::{input_path, parallel};
use crate::spans::{Span, push_merged};
use crate::{load_json, log};

const NAMES: &str = "rdns_v4";
const FEED: &str = "feeds/verified_crawlers";
const LOOKUPS_AT_ONCE: usize = 64;

#[derive(Deserialize)]
struct Crawler {
    provider: String,
    suffix: String,
}

#[derive(Clone)]
struct Candidate {
    address: u32,
    host: String,
    crawler: usize,
}

pub fn run() -> io::Result<()> {
    let crawlers: Vec<Crawler> = load_json("crawlers.json");
    let names = Database::open(input_path(NAMES))?;
    let found = (0..names.block_count()).into_par_iter().map(|block| {
        let runs = names.block(block)?;
        Ok(runs.iter().flat_map(|run| candidates(run, &crawlers)).collect())
    });
    let found: Result<Vec<Vec<Candidate>>, reader::Error> = found.collect();
    let candidates = found.map_err(io::Error::other)?.concat();
    log(&format!("crawlers: {} names to check", candidates.len()));

    let verified = Mutex::new(Vec::new());
    parallel(&candidates, LOOKUPS_AT_ONCE, |candidate| {
        if leads_back(candidate) {
            let found = (candidate.address, candidate.crawler);
            verified.lock().expect("lock").push(found);
        }
    });
    let mut verified = verified.into_inner().expect("lock");
    verified.sort_unstable();
    log(&format!("crawlers: {} of {} verified", verified.len(), candidates.len()));
    fs::write(input_path(FEED), listing(&verified, &crawlers))
}

fn candidates(run: &Run, crawlers: &[Crawler]) -> Vec<Candidate> {
    let mut templates = run.template.split(|&byte| byte == SEPARATOR);
    let is_crawler = templates.any(|template| crawler_of(template, crawlers).is_some());
    let addresses = is_crawler.then_some(run.start..=run.end).into_iter().flatten();
    let named = addresses.flat_map(|address| {
        let hosts = names(&run.template, address).into_iter();
        hosts.filter_map(move |host| {
            let crawler = crawler_of(host.as_bytes(), crawlers)?;
            Some(Candidate { address, host, crawler })
        })
    });
    named.collect()
}

fn crawler_of(host: &[u8], crawlers: &[Crawler]) -> Option<usize> {
    let host = host.to_ascii_lowercase();
    crawlers.iter().position(|crawler| host.ends_with(crawler.suffix.as_bytes()))
}

fn leads_back(candidate: &Candidate) -> bool {
    let address = IpAddr::from(Ipv4Addr::from(candidate.address));
    let found = (candidate.host.as_str(), 0).to_socket_addrs();
    found.is_ok_and(|mut found| found.any(|found| found.ip() == address))
}

fn listing(verified: &[(u32, usize)], crawlers: &[Crawler]) -> String {
    let mut ranges: Vec<Span<usize>> = Vec::new();
    for &(address, crawler) in verified {
        push_merged(&mut ranges, address.into(), address.into(), crawler);
    }
    let lines = ranges.iter().map(|range| {
        let [first, last] =
            [range.first, range.last].map(|end| Ipv4Addr::from(end as u32));
        format!("{first}-{last}\t{}\n", crawlers[range.value].provider)
    });
    lines.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_below_a_documented_suffix_are_asked() {
        let crawlers: Vec<Crawler> =
            serde_json::from_str(include_str!("../../../data/crawlers.json")).unwrap();
        let hosts = |template: &[u8]| {
            let run = Run { start: 256, end: 257, template: template.to_vec() };
            let found = candidates(&run, &crawlers).into_iter();
            found.map(|it| (it.host, it.crawler)).collect::<Vec<_>>()
        };
        assert_eq!(
            hosts(b"other.net\x1fmsnbot-\x04.search.msn.com"),
            [
                ("msnbot-0.search.msn.com".into(), 0),
                ("msnbot-1.search.msn.com".into(), 0)
            ]
        );
        assert!(hosts(b"msnbot-\x04.search.msn.com.example.org").is_empty());
        assert!(hosts(b"fakesearch.msn.com").is_empty());
    }

    #[test]
    fn neighbours_of_one_crawler_share_a_line() {
        let crawler =
            |provider: &str| Crawler { provider: provider.into(), suffix: String::new() };
        let crawlers = [crawler("A"), crawler("B c")];
        assert_eq!(
            listing(&[(1, 0), (2, 0), (3, 1), (9, 1)], &crawlers),
            "0.0.0.1-0.0.0.2\tA\n0.0.0.3-0.0.0.3\tB c\n0.0.0.9-0.0.0.9\tB c\n"
        );
    }
}
