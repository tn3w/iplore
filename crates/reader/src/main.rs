// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::ffi::OsString;
use std::fmt::Display;
use std::hint::black_box;
use std::io::{ErrorKind, Write};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::time::Instant;

use iplore::rdns::Database;
use iplore::{Client, Error, Reader, api, parse_address};
use serde_json::json;

const USAGE: &str = "\
usage: iplore <address>, asks ip.tn3w.dev
       iplore download iplore-full.ipl, fetches it if it is new
       iplore <file> <address> | --about | --bench
       iplore --help | --version";

/// Unlike println, a reader that stops early, such as head, is no reason to panic.
fn print(text: impl Display) -> std::io::Result<()> {
    match writeln!(std::io::stdout(), "{text}") {
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        result => result,
    }
}

fn peak_memory_kb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find(|line| line.starts_with("VmHWM:")).unwrap_or_default();
    line.split_whitespace().nth(1).and_then(|value| value.parse().ok()).unwrap_or(0)
}

fn random_addresses(count: usize, seed: u64) -> Vec<String> {
    let mut state = seed;
    let mut address = |index| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        if index % 4 < 3 {
            return Ipv4Addr::from(state as u32).to_string();
        }
        let high = 0x2000_0000_0000_0000u128 | ((state as u128) << 64 >> 4);
        Ipv6Addr::from(high | state as u128).to_string()
    };
    (0..count).map(&mut address).collect()
}

fn benchmark(path: &Path) -> std::io::Result<()> {
    let started = Instant::now();
    let reader = Reader::open(path)?;
    let open = started.elapsed();
    let typed = |address: &String| drop(black_box(reader.lookup(address)));
    let json = |address: &String| drop(black_box(reader.lookup_json(address)));
    let cold_addresses = random_addresses(1000, 0x9e3779b97f4a7c15);
    let started = Instant::now();
    cold_addresses.iter().for_each(typed);
    let cold = started.elapsed() / cold_addresses.len() as u32;
    let warm_addresses = random_addresses(200_000, 0x9e3779b97f4a7c15 ^ 1);
    warm_addresses.iter().for_each(typed);
    let rate = |lookup: &dyn Fn(&String)| {
        let started = Instant::now();
        warm_addresses.iter().for_each(lookup);
        warm_addresses.len() as f64 / started.elapsed().as_secs_f64()
    };
    let (typed, json) = (rate(&typed), rate(&json));
    println!(
        "open {open:.1?}, cold lookup {cold:.1?}, \
         warm {typed:.0} typed / {json:.0} json lookups/s, \
         peak RSS {} KB, file {} KB",
        peak_memory_kb(),
        std::fs::metadata(path)?.len() / 1024
    );
    Ok(())
}

fn print_about(path: &Path) -> std::io::Result<()> {
    let about = Reader::open(path)?.about().clone();
    print(serde_json::to_string_pretty(&about)?)
}

fn print_answer(path: &Path, address: &str) -> std::io::Result<()> {
    match Reader::open(path)?.lookup(address) {
        Ok(answer) => print(serde_json::to_string_pretty(&answer)?),
        Err(Error::InvalidAddress) => {
            eprintln!("invalid address: {address}");
            std::process::exit(2);
        }
        Err(error) => Err(std::io::Error::other(error)),
    }
}

fn ask(address: &str) -> std::io::Result<()> {
    match Client::new().lookup(address) {
        Ok(answer) => print(serde_json::to_string_pretty(&answer)?),
        Err(api::Error::Network(error)) => Err(error),
        Err(error) => Err(std::io::Error::other(error)),
    }
}

fn download(name: &str) -> std::io::Result<()> {
    match Client::new().download(name, name).map_err(std::io::Error::other)? {
        true => println!("{name} is new"),
        false => println!("{name} is already the newest"),
    }
    Ok(())
}

fn finish(result: std::io::Result<()>) {
    if let Err(error) = result {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn print_names(path: &Path, address: &str) -> std::io::Result<()> {
    let Ok(address) = address.parse::<Ipv4Addr>() else {
        eprintln!("invalid IPv4 address: {address}");
        std::process::exit(2);
    };
    let names = Database::open(path)?.lookup(address).map_err(std::io::Error::other)?;
    print(json!({ "ip": address, "ptr": names }))
}

fn main() {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let (path, query) = match arguments.as_slice() {
        [action, name] if action == "download" => {
            return finish(download(&name.to_string_lossy()));
        }
        [option] if option == "--help" || option == "-h" => {
            return finish(print(USAGE));
        }
        [option] if option == "--version" || option == "-V" => {
            return finish(print(concat!("iplore ", env!("CARGO_PKG_VERSION"))));
        }
        [path, query] => (path, query),
        [address] if parse_address(&address.to_string_lossy()).is_some() => {
            return finish(ask(&address.to_string_lossy()));
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    let path = Path::new(path);
    let query = query.to_string_lossy();
    let rdns = path.extension().is_some_and(|extension| extension == "rdns");
    let result = match query.as_ref() {
        address if rdns => print_names(path, address),
        "--bench" => benchmark(path),
        "--about" => print_about(path),
        address => print_answer(path, address),
    };
    finish(result);
}
