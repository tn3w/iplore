use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::spans::{Address, parse_range};
use crate::text::decode_line;

pub struct WhoisObject {
    pub family: usize,
    pub first: Address,
    pub last: Address,
    pub attributes: Vec<(String, String)>,
}

impl WhoisObject {
    pub fn get(&self, key: &str) -> Option<&str> {
        value(&self.attributes, key)
    }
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

fn value<'a>(attributes: &'a [(String, String)], key: &str) -> Option<&'a str> {
    let found = attributes.iter().find(|(name, _)| name == key);
    found.map(|(_, value)| value.as_str()).filter(|value| !value.is_empty())
}

pub fn organisations(paths: &[PathBuf]) -> HashMap<String, String> {
    attribute_of_organisations(paths, "org-name")
}

pub fn registration_numbers(paths: &[PathBuf]) -> HashMap<String, String> {
    attribute_of_organisations(paths, "reg-nr")
}

fn attribute_of_organisations(paths: &[PathBuf], key: &str) -> HashMap<String, String> {
    let mut values = HashMap::new();
    for path in paths {
        blocks(path, |attributes| {
            if let (Some(id), Some(value)) =
                (value(&attributes, "organisation"), value(&attributes, key))
            {
                values.insert(id.to_string(), value.to_string());
            }
        });
    }
    values
}

pub fn abuse_mailboxes(
    roles: &Path,
    organisations: &[PathBuf],
) -> HashMap<String, String> {
    let mut handles: HashMap<String, String> = HashMap::new();
    blocks(roles, |attributes| {
        if let (Some(handle), Some(mailbox)) =
            (value(&attributes, "nic-hdl"), value(&attributes, "abuse-mailbox"))
        {
            handles.insert(handle.to_string(), mailbox.to_string());
        }
    });
    let mut by_organisation = HashMap::new();
    for path in organisations {
        blocks(path, |attributes| {
            let mailbox =
                value(&attributes, "abuse-c").and_then(|handle| handles.get(handle));
            if let (Some(id), Some(mailbox)) =
                (value(&attributes, "organisation"), mailbox)
            {
                by_organisation.insert(id.to_string(), mailbox.clone());
            }
        });
    }
    by_organisation
}
