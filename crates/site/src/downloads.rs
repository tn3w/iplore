// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{collections::HashMap, fs, path::Path, time::UNIX_EPOCH};

use serde::Serialize;

const FILES: &str = include_str!("downloads.tsv");
const ADDRESS: &str = "https://ip.tn3w.dev/downloads";
const CHECKSUMS: &str = "SHA256SUMS";

#[derive(Serialize)]
pub struct Download {
    name: &'static str,
    description: &'static str,
    url: String,
    bytes: u64,
    modified: u64,
    sha256: Option<String>,
}

pub fn list(directory: &Path) -> Vec<Download> {
    let checksums = fs::read_to_string(directory.join(CHECKSUMS)).unwrap_or_default();
    let checksums: HashMap<&str, &str> = checksums
        .lines()
        .filter_map(|line| line.split_once("  "))
        .map(|(checksum, name)| (name, checksum))
        .collect();
    let files = FILES.lines().filter_map(|line| line.split_once('\t'));
    let found = files.filter_map(|(name, description)| {
        let file = fs::metadata(directory.join(name)).ok()?;
        let modified = file.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Download {
            name,
            description,
            url: format!("{ADDRESS}/{name}"),
            bytes: file.len(),
            modified: modified.as_secs(),
            sha256: checksums.get(name).map(|checksum| checksum.to_string()),
        })
    });
    found.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_present_files_are_listed() {
        let directory = std::env::temp_dir().join("iplore-downloads-test");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("tor.netset"), "1.2.3.4\n").unwrap();
        fs::write(directory.join("private.txt"), "secret").unwrap();
        fs::write(directory.join(CHECKSUMS), "abc  tor.netset\n").unwrap();

        let files = list(&directory);

        fs::remove_dir_all(&directory).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!((files[0].name, files[0].bytes), ("tor.netset", 8));
        assert_eq!(files[0].url, "https://ip.tn3w.dev/downloads/tor.netset");
        assert_eq!(files[0].sha256.as_deref(), Some("abc"));
    }

    #[test]
    fn every_file_is_described_once() {
        let rows: Vec<_> = FILES.lines().map(|line| line.split_once('\t')).collect();
        assert!(rows.iter().flatten().all(|(_, description)| !description.is_empty()));
        let names: HashMap<_, _> = rows.iter().flatten().copied().collect();
        assert_eq!(names.len(), rows.len());
    }
}
