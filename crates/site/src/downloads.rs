// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{collections::HashMap, fs, path::Path, time::UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const FILES: &str = include_str!("downloads.tsv");
const ADDRESS: &str = "https://ip.tn3w.dev/downloads";
const CHECKSUMS: &str = "SHA256SUMS";
// the largest files are only at GitHub, where their address redirects to
const RELEASE: &str = ".release.json";

#[derive(Serialize)]
pub struct Download {
    name: &'static str,
    description: &'static str,
    url: String,
    bytes: u64,
    modified: u64,
    sha256: Option<String>,
}

#[derive(Deserialize, Default)]
struct Release {
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

pub fn list(directory: &Path) -> Vec<Download> {
    let checksums = fs::read_to_string(directory.join(CHECKSUMS)).unwrap_or_default();
    let checksums: HashMap<&str, &str> = checksums
        .lines()
        .filter_map(|line| line.split_once("  "))
        .map(|(checksum, name)| (name, checksum))
        .collect();
    let release = fs::read(directory.join(RELEASE)).unwrap_or_default();
    let release: Release = serde_json::from_slice(&release).unwrap_or_default();
    let files = FILES.lines().filter_map(|line| line.split_once('\t'));
    let found = files.filter_map(|(name, description)| {
        let asset = release.assets.iter().find(|asset| asset.name == name);
        let (bytes, modified) = size_and_time(&directory.join(name)).or_else(|| {
            let (_, modified) = size_and_time(&directory.join(RELEASE))?;
            Some((asset?.size, modified))
        })?;
        let digest =
            asset.and_then(|asset| asset.digest.as_deref()?.strip_prefix("sha256:"));
        Some(Download {
            name,
            description,
            url: format!("{ADDRESS}/{name}"),
            bytes,
            modified,
            sha256: checksums.get(name).copied().or(digest).map(str::to_string),
        })
    });
    found.collect()
}

fn size_and_time(path: &Path) -> Option<(u64, u64)> {
    let file = fs::metadata(path).ok()?;
    let modified = file.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((file.len(), modified.as_secs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_present_and_released_files_are_listed() {
        let directory = std::env::temp_dir().join("iplore-downloads-test");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("tor.netset"), "1.2.3.4\n").unwrap();
        fs::write(directory.join("private.txt"), "secret").unwrap();
        fs::write(directory.join(CHECKSUMS), "abc  tor.netset\n").unwrap();
        let release = r#"{"assets":[
            {"name":"rdns-v4.tsv.xz","size":9,"digest":"sha256:def"},
            {"name":"notes.txt","size":1,"digest":null}
        ]}"#;
        fs::write(directory.join(RELEASE), release).unwrap();

        let files = list(&directory);

        fs::remove_dir_all(&directory).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!((files[0].name, files[0].bytes), ("tor.netset", 8));
        assert_eq!(files[0].url, "https://ip.tn3w.dev/downloads/tor.netset");
        assert_eq!(files[0].sha256.as_deref(), Some("abc"));
        assert_eq!((files[1].name, files[1].bytes), ("rdns-v4.tsv.xz", 9));
        assert_eq!(files[1].sha256.as_deref(), Some("def"));
    }

    #[test]
    fn every_file_is_described_once() {
        let rows: Vec<_> = FILES.lines().map(|line| line.split_once('\t')).collect();
        assert!(rows.iter().flatten().all(|(_, description)| !description.is_empty()));
        let names: HashMap<_, _> = rows.iter().flatten().copied().collect();
        assert_eq!(names.len(), rows.len());
    }
}
