// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::time::Duration;
use std::{fs, io, thread};

use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;

use crate::fetch::{input_path, project_agent};
use crate::log;
use crate::spans::parse_range;

const BLOCKS: &str = "https://meta.wikimedia.org/w/api.php?action=query&list=globalblocks\
                      &bglimit=500&bgprop=target%7Creason&format=json&formatversion=2";
const PROXIES: &str = "feeds/wikimedia_proxies";
const ABUSE: &str = "feeds/wikimedia_abuse";
const YEAR: SignedDuration = SignedDuration::from_hours(365 * 24);
const PAUSE: Duration = Duration::from_millis(500);
const WAIT: Duration = Duration::from_secs(60);
const TOO_MANY_REQUESTS: u16 = 429;
const WIDEST: [(usize, u32); 2] = [(4, 8), (6, 80)];

#[derive(Deserialize)]
struct Page {
    #[serde(rename = "continue")]
    next: Option<Next>,
    query: Query,
}

#[derive(Deserialize)]
struct Next {
    bgstart: String,
}

#[derive(Deserialize)]
struct Query {
    globalblocks: Vec<Block>,
}

#[derive(Deserialize)]
struct Block {
    #[serde(default)]
    target: String,
    reason: String,
}

pub fn run() -> io::Result<()> {
    let blocks = blocks()?;
    let narrow: Vec<&Block> = blocks.iter().filter(|block| is_narrow(block)).collect();
    let is_proxy = |block: &&&Block| block.reason.to_lowercase().contains("proxy");
    let is_server = |block: &&&Block| block.reason.to_lowercase().contains("webhost");
    let users = narrow.iter().filter(|block| !is_server(block));
    let (proxies, abuse): (Vec<_>, Vec<_>) = users.partition(is_proxy);
    log(&format!(
        "wikimedia: {} blocks, {} proxies, {} for abuse",
        blocks.len(),
        proxies.len(),
        abuse.len()
    ));
    let listing = |blocks: Vec<&&Block>| {
        blocks.iter().map(|block| format!("{}\n", block.target)).collect::<String>()
    };
    fs::write(input_path(PROXIES), listing(proxies))?;
    fs::write(input_path(ABUSE), listing(abuse))
}

fn blocks() -> io::Result<Vec<Block>> {
    let agent = project_agent();
    let oldest = (Timestamp::now() - YEAR).strftime("%Y-%m-%dT%H:%M:%SZ");
    let first = format!("{BLOCKS}&bgend={oldest}");
    let mut url = first.clone();
    let mut blocks = Vec::new();
    loop {
        let answer = match agent.get(&url).call() {
            Err(ureq::Error::StatusCode(TOO_MANY_REQUESTS)) => {
                thread::sleep(WAIT);
                continue;
            }
            answer => answer.map_err(io::Error::other)?,
        };
        let page: Page = serde_json::from_reader(answer.into_body().into_reader())?;
        blocks.extend(page.query.globalblocks);
        let Some(next) = page.next else {
            return Ok(blocks);
        };
        url = format!("{first}&bgstart={}", next.bgstart);
        thread::sleep(PAUSE);
    }
}

fn is_narrow(block: &Block) -> bool {
    parse_range(&block.target).is_some_and(|(family, first, last)| {
        WIDEST.iter().any(|&(of, bits)| of == family && last - first < 1 << bits)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_narrow_ranges_are_taken() {
        let is_narrow = |target: &str| {
            is_narrow(&Block { target: target.into(), reason: String::new() })
        };
        assert!(is_narrow("192.0.2.1") && is_narrow("192.0.2.0/24"));
        assert!(is_narrow("2001:db8:0:1::/64") && is_narrow("2001:db8::/48"));
        assert!(!is_narrow("198.18.0.0/15") && !is_narrow("2001:db8::/32"));
        assert!(!is_narrow("Example user"));
    }
}
