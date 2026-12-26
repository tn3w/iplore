// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::fs;
use std::path::Path;

use crate::spans::{Address, parse_range};
use crate::text::decode_line;

pub struct WhoisObject {
    pub family: usize,
    pub first: Address,
    pub last: Address,
    pub attributes: Vec<(String, String)>,
}

pub fn blocks(path: &Path, mut visit: impl FnMut(Vec<(String, String)>)) {
    let bytes = fs::read(path).unwrap_or_default();
    let mut attributes = Vec::new();
    for line in bytes.split(|&byte| byte == b'\n') {
        if line.iter().all(u8::is_ascii_whitespace) {
            if !attributes.is_empty() {
                visit(std::mem::take(&mut attributes));
            }
            continue;
        }
        let line = decode_line(line);
        if let Some((key, value)) = line.split_once(':') {
            attributes.push((key.trim().to_lowercase(), value.trim().to_string()));
        }
    }
    if !attributes.is_empty() {
        visit(attributes);
    }
}

pub fn range_objects<T>(
    path: &Path,
    mut keep: impl FnMut(WhoisObject) -> Option<T>,
) -> Vec<T> {
    let mut objects = Vec::new();
    blocks(path, |attributes| {
        let Some((_, range)) = attributes.first() else {
            return;
        };
        if !matches!(attributes[0].0.as_str(), "inetnum" | "inet6num") {
            return;
        }
        let Some((family, first, last)) = parse_range(&expand_short_v4(range)) else {
            return;
        };
        objects.extend(keep(WhoisObject { family, first, last, attributes }));
    });
    objects
}

fn expand_short_v4(range: &str) -> String {
    let Some((address, length)) = range.split_once('/') else {
        return range.to_string();
    };
    if address.contains(':') {
        return range.to_string();
    }
    let missing = 3usize.saturating_sub(address.matches('.').count());
    format!("{address}{}/{length}", ".0".repeat(missing))
}
