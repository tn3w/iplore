// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

mod operators;

use std::{
    cmp::Ordering,
    collections::HashMap,
    fs::File,
    io::{self, BufWriter, ErrorKind, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    ops::Range,
    path::Path,
};

use memmap2::Mmap;

pub use operators::{operator, operator_name};

const LONGEST_HOST: usize = 253;
const LONGEST_LABEL: usize = 63;
const MAGIC: &[u8; 8] = b"ATLAS\0\0\x01";
const WORD: usize = 8;
const KEY_LENGTH: usize = 2;
pub const MAPPED: u128 = 0xffff << 32;

pub struct Writer {
    file: BufWriter<File>,
    position: u64,
    directory: Vec<u8>,
}

pub struct Store {
    bytes: Mmap,
    tables: HashMap<String, Positions>,
}

struct Positions {
    index: usize,
    count: usize,
}

#[derive(Clone, Copy)]
pub struct Table<'a> {
    bytes: &'a [u8],
    index: usize,
    count: usize,
}

impl Writer {
    pub fn create(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut file = BufWriter::new(File::create(path)?);
        file.write_all(MAGIC)?;
        Ok(Self { file, position: MAGIC.len() as u64, directory: Vec::new() })
    }

    pub fn table<Key: AsRef<[u8]>, Value: AsRef<[u8]>>(
        &mut self,
        name: &str,
        records: impl IntoIterator<Item = (Key, Value)>,
    ) -> io::Result<usize> {
        let mut index = vec![self.position];
        let mut previous: Option<Vec<u8>> = None;
        for (key, value) in records {
            let (key, value) = (key.as_ref(), value.as_ref());
            let is_sorted = previous.as_deref().is_none_or(|previous| previous < key);
            assert!(is_sorted, "{name} has unsorted or double keys at {key:?}");

            self.file.write_all(&(key.len() as u16).to_le_bytes())?;
            self.file.write_all(key)?;
            self.file.write_all(value)?;
            self.position += (KEY_LENGTH + key.len() + value.len()) as u64;
            index.push(self.position);
            previous = Some(key.to_vec());
        }

        let words = [name.len() as u64, self.position, index.len() as u64 - 1];
        words.iter().for_each(|word| self.directory.extend(word.to_le_bytes()));
        self.directory.extend(name.as_bytes());
        for offset in &index {
            self.file.write_all(&offset.to_le_bytes())?;
        }
        self.position += (index.len() * WORD) as u64;
        Ok(index.len() - 1)
    }

    pub fn finish(mut self) -> io::Result<()> {
        self.file.write_all(&self.directory)?;
        self.file.write_all(&self.position.to_le_bytes())?;
        self.file.flush()
    }
}

impl Store {
    #[allow(unsafe_code)]
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        // SAFETY: published files are only ever replaced by rename, never changed.
        let bytes = unsafe { Mmap::map(&File::open(path)?)? };
        let tables = read_directory(&bytes).ok_or(ErrorKind::InvalidData)?;
        Ok(Self { bytes, tables })
    }

    pub fn table(&self, name: &str) -> Table<'_> {
        let positions = self.tables.get(name);
        let (index, count) = positions.map_or((0, 0), |table| (table.index, table.count));
        Table { bytes: &self.bytes, index, count }
    }
}

fn read_directory(bytes: &[u8]) -> Option<HashMap<String, Positions>> {
    let end = bytes.len().checked_sub(WORD)?;
    let mut position = word(bytes, end)? as usize;
    if !bytes.starts_with(MAGIC) {
        return None;
    }

    let mut tables = HashMap::new();
    while position < end {
        let [length, index, count] =
            [0, 1, 2].map(|field| word(bytes, position + field * WORD));
        let (name, index, count) =
            (position + 3 * WORD, index? as usize, count? as usize);
        position = name.checked_add(length? as usize)?;
        let index_end = count.checked_add(1)?.checked_mul(WORD)?.checked_add(index)?;
        if index_end > end {
            return None;
        }
        let name = String::from_utf8(bytes.get(name..position)?.to_vec()).ok()?;
        tables.insert(name, Positions { index, count });
    }
    Some(tables)
}

fn word(bytes: &[u8], position: usize) -> Option<u64> {
    let word = bytes.get(position..position.checked_add(WORD)?)?;
    Some(u64::from_le_bytes(word.try_into().ok()?))
}

impl<'a> Table<'a> {
    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn record(&self, number: usize) -> Option<(&'a [u8], &'a [u8])> {
        if number >= self.count {
            return None;
        }
        let start = word(self.bytes, self.index + number * WORD)? as usize;
        let end = word(self.bytes, self.index + (number + 1) * WORD)? as usize;
        let record = self.bytes.get(start..end)?;
        let (length, record) = record.split_first_chunk::<KEY_LENGTH>()?;
        record.split_at_checked(u16::from_le_bytes(*length) as usize)
    }

    pub fn get(&self, key: impl AsRef<[u8]>) -> Option<&'a [u8]> {
        let key = key.as_ref();
        let (found, value) = self.record(self.position(key))?;
        (found == key).then_some(value)
    }

    pub fn position(&self, key: &[u8]) -> usize {
        let mut open = Range { start: 0, end: self.count };
        while !open.is_empty() {
            let middle = open.start + open.len() / 2;
            let found = self.record(middle).map_or(&[][..], |(found, _)| found);
            match found.cmp(key) {
                Ordering::Less => open.start = middle + 1,
                _ => open.end = middle,
            }
        }
        open.start
    }

    pub fn starting_at(
        self,
        key: &[u8],
    ) -> impl Iterator<Item = (&'a [u8], &'a [u8])> + use<'a> {
        (self.position(key)..self.count).map_while(move |number| self.record(number))
    }
}

/// "Cloudflare DNS" and "cloudflare-dns" are the same
pub fn slug(name: &str) -> String {
    let words = name.split(|letter: char| !letter.is_alphanumeric());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    words.join("-").to_lowercase()
}

// "München.de." is asked in DNS as "xn--mnchen-3ya.de"
pub fn host_name(text: &str) -> String {
    let name = text.trim().trim_end_matches('.').to_lowercase();
    if name.is_ascii() { name } else { idna::domain_to_ascii(&name).unwrap_or(name) }
}

/// The domain that somebody registered, or nothing if DNS cannot have such a name.
pub fn registrable(host: &str) -> Option<&str> {
    let is_plain = host.bytes().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_.".contains(&byte)
    });
    let is_label = |label: &str| (1..=LONGEST_LABEL).contains(&label.len());
    let is_possible = host.len() <= LONGEST_HOST && host.split('.').all(is_label);
    if !is_plain || !is_possible || !psl::suffix(host.as_bytes())?.is_known() {
        return None;
    }

    let mut name = host;
    while psl::suffix(name.as_bytes())?.typ() == Some(psl::Type::Private) {
        let (_, parent) = name.split_once('.')?;
        if psl::domain_str(parent).is_none() && !is_private(parent) {
            return Some(name);
        }
        name = parent;
    }
    // gov.uk is an ending and a website, com only an ending
    let is_ending = psl::suffix(name.as_bytes())?.as_bytes() == name.as_bytes();
    psl::domain_str(name).or((is_ending && name.contains('.')).then_some(name))
}

/// An ending under which anyone can register, such as `co.id`, and not a company's own.
pub fn is_official_suffix(name: &str) -> bool {
    psl::suffix(name.as_bytes()).is_some_and(|suffix| {
        suffix.typ() == Some(psl::Type::Icann) && suffix.as_bytes() == name.as_bytes()
    })
}

pub fn platform(host: &str) -> Option<&str> {
    let suffix = psl::suffix(host.as_bytes())?;
    let suffix = std::str::from_utf8(suffix.as_bytes()).ok()?;
    is_private(host).then_some(suffix)
}

fn is_private(name: &str) -> bool {
    let suffix = psl::suffix(name.as_bytes());
    suffix.and_then(|suffix| suffix.typ()) == Some(psl::Type::Private)
}

pub fn is_v4(number: u128) -> bool {
    number >> 32 == MAPPED >> 32
}

pub fn number(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(address) => MAPPED | u128::from(u32::from(address)),
        IpAddr::V6(address) => address.into(),
    }
}

pub fn address(number: u128) -> IpAddr {
    if is_v4(number) {
        return Ipv4Addr::from(number as u32).into();
    }
    Ipv6Addr::from(number).into()
}

pub fn push_varint(output: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        output.push(value as u8 | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}

pub fn read_varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(byte & 0x7F) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

pub fn pack_ranges(ranges: &[(u32, u32)]) -> Vec<u8> {
    let mut output = Vec::new();
    let mut next = 0;
    for &(first, last) in ranges {
        push_varint(&mut output, u64::from(first) - next);
        push_varint(&mut output, u64::from(last - first));
        next = u64::from(last) + 1;
    }
    output
}

pub fn unpack_ranges(mut bytes: &[u8]) -> impl Iterator<Item = (u32, u32)> {
    let mut next = 0;
    std::iter::from_fn(move || {
        let first = read_varint(&mut bytes)?.checked_add(next)?;
        let last = read_varint(&mut bytes)?.checked_add(first)?;
        next = last.checked_add(1)?;
        Some((first.try_into().ok()?, last.try_into().ok()?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_spelled_as_dns_knows_them() {
        assert_eq!(host_name(" München.de. "), "xn--mnchen-3ya.de");
        assert_eq!(host_name("рф"), "xn--p1ai");
        assert_eq!(host_name("_dmarc.Example.com"), "_dmarc.example.com");
    }

    #[test]
    fn records_are_found_by_key_and_in_order() {
        let path = std::env::temp_dir().join(format!("store-{}", std::process::id()));
        let mut writer = Writer::create(&path).unwrap();
        writer.table("letters", [("a", "1"), ("ab", "2"), ("c", "")]).unwrap();
        writer.table("empty", Vec::<(&str, &str)>::new()).unwrap();
        writer.finish().unwrap();

        let store = Store::open(&path).unwrap();
        let letters = store.table("letters");
        assert_eq!(letters.get("ab"), Some(&b"2"[..]));
        assert_eq!(letters.get("c"), Some(&b""[..]));
        assert_eq!(letters.get("b"), None);
        assert_eq!(letters.get("z"), None);
        assert_eq!(letters.starting_at(b"aa").count(), 2);
        assert!(store.table("empty").get("a").is_none());
        assert!(store.table("missing").is_empty());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn domains_of_cloud_hosts_belong_to_the_cloud() {
        for (host, domain) in [
            ("a.b.example.com", "example.com"),
            ("a.example.co.uk", "example.co.uk"),
            ("ec2-1-2-3-4.ap-southeast-1.compute.amazonaws.com", "amazonaws.com"),
            ("someone.github.io", "github.io"),
            ("github.io", "github.io"),
            ("gov.uk", "gov.uk"),
        ] {
            assert_eq!(registrable(host), Some(domain), "{host}");
        }
        for host in [
            "foo..bar",
            ".com",
            "a..github.com",
            "com",
            ".co.uk",
            "localhost",
            "router.lan",
            "bad\\032name.com",
        ] {
            assert_eq!(registrable(host), None, "{host}");
        }
    }

    #[test]
    fn ranges_survive_packing() {
        let ranges = [(0, 0), (1, 5), (300, 70_000), (u32::MAX, u32::MAX)];
        assert!(unpack_ranges(&pack_ranges(&ranges)).eq(ranges));
    }
}
