// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    fs,
    io::{self, ErrorKind},
    net::IpAddr,
    path::Path,
};

use store::number;
use zstd::zstd_safe::find_frame_compressed_size;

const NETWORKS_PER_PART: u8 = 8;
const MOST_LISTED: usize = 1000;

pub fn scanned(directory: &Path, address: IpAddr) -> Option<Vec<String>> {
    let records = read(directory, address).unwrap_or_default();
    let own = format!("{address}\t");
    let names = records
        .lines()
        .skip_while(|record| !record.starts_with(&own))
        .map_while(|record| record.strip_prefix(&own))
        .filter(|name| is_name(name));
    let names: Vec<String> = names.map(String::from).collect();
    // servers that refused the scan leave their whole block without names
    let is_scanned = address.is_ipv4() && {
        let text = address.to_string();
        let block = &text[..=text.rfind('.').unwrap_or_default()];
        records.lines().any(|record| record.starts_with(block))
    };
    (!names.is_empty() || is_scanned).then_some(names)
}

pub fn of_network(directory: &Path, start: IpAddr, length: u8) -> Vec<[String; 2]> {
    let (largest, bits) = if start.is_ipv4() { (24, 32) } else { (32, 128) };
    if length < largest {
        return Vec::new();
    }
    let network = |address| number(address) >> (bits - length);
    let records = read(directory, start).unwrap_or_default();

    let names = records.lines().filter_map(|record| {
        let (address, name) = record.split_once('\t')?;
        let is_inside = network(address.parse().ok()?) == network(start);
        (is_inside && is_name(name)).then(|| [address.into(), name.into()])
    });
    names.take(MOST_LISTED).collect()
}

fn is_name(name: &str) -> bool {
    !matches!(name, "" | ".")
}

fn read(directory: &Path, address: IpAddr) -> io::Result<String> {
    match address {
        IpAddr::V4(address) => {
            let [first, second, third, _] = address.octets();
            let network = directory.join(format!("v4/{first}/{second}.tsv.zst"));
            unpacked(part_with(&fs::read(network)?, third)?)
        }
        IpAddr::V6(address) => {
            let [first, second, ..] = address.segments();
            let block = directory.join(format!("v6/{first:04x}/{second:04x}.tsv.zst"));
            unpacked(&fs::read(block)?)
        }
    }
}

fn unpacked(records: &[u8]) -> io::Result<String> {
    Ok(String::from_utf8_lossy(&zstd::decode_all(records)?).into_owned())
}

fn part_with(mut file: &[u8], third: u8) -> io::Result<&[u8]> {
    for _ in 0..third / NETWORKS_PER_PART {
        file = &file[first_part_size(file)?..];
    }
    Ok(&file[..first_part_size(file)?])
}

fn first_part_size(file: &[u8]) -> io::Result<usize> {
    find_frame_compressed_size(file).map_err(|_| ErrorKind::InvalidData.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_of_parts(text: impl Fn(u8) -> String) -> Vec<u8> {
        let parts = (0..32).map(|part| zstd::encode_all(text(part).as_bytes(), 3));
        parts.map(Result::unwrap).collect::<Vec<_>>().concat()
    }

    #[test]
    fn only_the_part_with_the_address_is_read() {
        let file = file_of_parts(|part| part.to_string());
        for (third, part) in [(0, "0"), (7, "0"), (8, "1"), (255, "31")] {
            let content = zstd::decode_all(part_with(&file, third).unwrap()).unwrap();
            assert_eq!(content, part.as_bytes());
        }
        assert!(part_with(&[], 0).is_err());
        assert!(part_with(&file[..file.len() - 1], 255).is_err());
    }

    #[test]
    fn every_name_of_exactly_this_address_is_found() {
        let directory = std::env::temp_dir().join("iplore-site-names");
        fs::create_dir_all(directory.join("v4/8")).unwrap();
        let records =
            "8.8.8.7\t\n8.8.8.8\tdns.google\n8.8.8.8\tsecond\n8.8.8.80\tother\n";
        let file = file_of_parts(|part| match part {
            1 => records.into(),
            _ => String::new(),
        });
        fs::write(directory.join("v4/8/8.tsv.zst"), file).unwrap();

        let names = |address: &str| scanned(&directory, address.parse().unwrap());
        assert_eq!(names("8.8.8.8").unwrap(), ["dns.google", "second"]);
        assert_eq!(names("8.8.8.80").unwrap(), ["other"]);
        for unnamed in ["8.8.8.0", "8.8.8.7", "8.8.8.9"] {
            assert!(names(unnamed).unwrap().is_empty(), "{unnamed}");
        }
        for unknown in ["8.8.9.8", "9.9.9.9", "2001:db8::1"] {
            assert_eq!(names(unknown), None, "{unknown}");
        }

        let in_network = |start: &str, length| {
            let names = of_network(&directory, start.parse().unwrap(), length);
            names.into_iter().map(|[address, _]| address).collect::<Vec<_>>()
        };
        assert_eq!(in_network("8.8.8.0", 24), ["8.8.8.8", "8.8.8.8", "8.8.8.80"]);
        assert_eq!(in_network("8.8.8.80", 32), ["8.8.8.80"]);
        assert!(in_network("8.8.0.0", 16).is_empty());

        fs::create_dir_all(directory.join("v6/2001")).unwrap();
        let records = "2001:db8::1\tone\n2001:db8::1:0:0:0:2\ttwo\n";
        let file = zstd::encode_all(records.as_bytes(), 3).unwrap();
        fs::write(directory.join("v6/2001/0db8.tsv.zst"), file).unwrap();
        assert_eq!(names("2001:db8::1").unwrap(), ["one"]);
        assert_eq!(in_network("2001:db8::", 64), ["2001:db8::1"]);
        assert_eq!(in_network("2001:db8::", 32).len(), 2);
        fs::remove_dir_all(directory).unwrap();
    }
}
