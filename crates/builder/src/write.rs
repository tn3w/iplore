// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::{self, Write};

use jiff::Timestamp;
use liblzma::stream::{Action, Filters, LzmaOptions, Stream};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::assemble::{Dataset, SNAPPED, Table};
use crate::fetch::dates;
use crate::spans::{Address, Families, aligned_blocks, to_ip};
use crate::{ACCURACY, FEEDS, NONCOMMERCIAL, load_json, log};

#[derive(Deserialize, Clone)]
pub struct Snap {
    exact_when: Vec<String>,
    pub prefix: HashMap<String, u32>,
}

#[derive(Deserialize, Serialize, Clone)]
pub struct ColumnSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vocab: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flags: Option<String>,
}

#[derive(Deserialize, Clone)]
struct Format {
    magic: String,
    version: u8,
    blocks: HashMap<String, usize>,
    dictionary: u32,
    preset: u32,
    header_lzma: [u32; 3],
    candidates: Vec<[u32; 3]>,
    sample_blocks: usize,
    natural_order: HashMap<String, Vec<String>>,
}

#[derive(Deserialize, Clone)]
pub struct Schema {
    pub vocabularies: BTreeMap<String, Vec<String>>,
    pub tables: BTreeMap<String, BTreeMap<String, ColumnSpec>>,
    pub snap: Snap,
    format: Format,
}

#[derive(Serialize, Clone)]
pub struct Field {
    pub name: String,
    pub path: Vec<String>,
}

struct Spec {
    columns: BTreeMap<String, ColumnSpec>,
    fields: Vec<Field>,
    exact_when: Vec<String>,
    natural_order: HashMap<String, Vec<String>>,
}

#[derive(Deserialize)]
pub struct Licensed {
    name: String,
    license: String,
    license_url: String,
    #[serde(rename = "use")]
    purpose: Option<String>,
    max_age_hours: Option<u64>,
    #[serde(default)]
    attribution: Option<String>,
}

#[derive(Deserialize)]
struct Listing {
    sources: Vec<Licensed>,
}

#[derive(Deserialize)]
struct Terms {
    commercial_use: String,
    terms: Option<String>,
}

pub struct Origin {
    pub description: &'static str,
    sources: Vec<Licensed>,
    license: Option<&'static str>,
}

impl Origin {
    pub fn open() -> Origin {
        Origin {
            description: "iplore offline IP lookup; data licenses: \
                          https://github.com/tn3w/iplore/blob/master/data/LICENSES",
            sources: licensed().into_iter().flatten().collect(),
            license: None,
        }
    }

    pub fn noncommercial() -> Origin {
        Origin {
            description: "Only for non-commercial use, CC BY-NC-SA 4.0; credits: \
                          https://github.com/tn3w/iplore/blob/master/data/LICENSES",
            sources: load_json(NONCOMMERCIAL),
            license: Some("https://creativecommons.org/licenses/by-nc-sa/4.0/"),
        }
    }

    pub fn is_open(&self) -> bool {
        self.license.is_none()
    }
}

fn terms() -> BTreeMap<String, Terms> {
    load_json("licenses.json")
}

fn licensed() -> [Vec<Licensed>; 4] {
    let sources = load_json::<Listing>("sources.json").sources;
    [sources, load_json(FEEDS), load_json("emails.json"), load_json("registers.json")]
}

pub fn write_sources(path: &str) -> io::Result<()> {
    let [sources, feeds, emails, registers] = licensed();
    let terms = terms();
    let feeds = feeds.into_iter().map(|feed| (format!("feeds/{}", feed.name), feed));
    let sources = sources.into_iter().chain(emails).chain(registers);
    let sources = sources.map(|source| (source.name.clone(), source));
    let described = sources.chain(feeds).map(|(file, source)| {
        let [fetched, published] = dates(&file);
        let is_email_list = source.purpose.is_some();
        let is_daily = source.max_age_hours.is_none_or(|hours| hours <= 24);
        json!({
            "name": source.name,
            "license": source.license,
            "license_url": source.license_url,
            "commercial_use": terms[&source.license].commercial_use,
            "terms": terms[&source.license].terms,
            "published": published,
            "fetched": fetched,
            "is_fetched_daily": is_email_list || fetched.is_some() && is_daily,
        })
    });
    let accuracy = fs::read_to_string(ACCURACY).unwrap_or_default();
    let accuracy: Value = serde_json::from_str(&accuracy).unwrap_or_default();
    let described = json!({
        "built": Timestamp::now().strftime("%Y-%m-%d").to_string(),
        "accuracy": accuracy,
        "sources": described.collect::<Vec<_>>(),
    });
    fs::write(path, described.to_string())
}

pub fn write_licenses(path: &str) -> io::Result<()> {
    let entries: Vec<Licensed> = licensed().into_iter().flatten().collect();
    let mut text = String::from(
        "iplore code: MIT, see the LICENSE file.\n\n\
         Every source keeps its own license. Files built by iplore contain data from\n\
         all of them, and every file lists them in its header (\"sources\").\n\n\
         Credits to pass on with the data\n",
    );
    for attribution in entries.iter().filter_map(|entry| entry.attribution.as_deref()) {
        text += &format!("  {attribution}\n");
    }
    for (license, terms) in terms() {
        text += &format!("\n{license} (commercial use: {})\n", terms.commercial_use);
        if let Some(terms) = terms.terms {
            text += &format!("{terms}\n");
        }
        let mut names: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for entry in entries.iter().filter(|entry| entry.license == license) {
            names.entry(&entry.license_url).or_default().push(&entry.name);
        }
        for (url, names) in names {
            text += &format!("  {url}\n    {}\n", names.join(", "));
        }
    }
    text += "\niplore-noncommercial, only for non-commercial use, CC BY-NC-SA 4.0\n  \
             https://creativecommons.org/licenses/by-nc-sa/4.0/\n";
    for entry in load_json::<Vec<Licensed>>(NONCOMMERCIAL) {
        let credit = entry.attribution.expect("a non-commercial source has a credit");
        text += &format!("  {credit}\n    {} {}\n", entry.license, entry.license_url);
    }
    text += "\nAlso included\n  US television markets, no license stated\n    \
             https://github.com/simzou/nielsen-dma\n  \
             Postal codes of Taiwan, Open Government Data License 1.0\n    \
             https://data.gov.tw/license\n  \
             Geofeeds of operators, published by each operator\n";
    fs::write(path, text)
}

impl Schema {
    pub fn load() -> Schema {
        load_json("schema.json")
    }

    pub fn flag_names(&self) -> Vec<String> {
        self.vocabularies["flag"].clone()
    }

    fn spec(&self) -> Spec {
        let mut columns = BTreeMap::new();
        for (table, table_columns) in &self.tables {
            for (column, column_spec) in table_columns {
                columns.insert(column_key(table, column), column_spec.clone());
            }
        }
        let mut fields = Vec::new();
        self.walk("spine", "", &[], &mut fields);
        Spec {
            columns,
            fields,
            exact_when: self.snap.exact_when.clone(),
            natural_order: self.format.natural_order.clone(),
        }
    }

    fn walk(&self, table: &str, prefix: &str, path: &[String], fields: &mut Vec<Field>) {
        for (column, column_spec) in &self.tables[table] {
            let name = if prefix.is_empty() {
                column.clone()
            } else {
                format!("{prefix}.{column}")
            };
            let mut path = path.to_vec();
            path.push(column_key(table, column));
            match &column_spec.link {
                Some(child) => self.walk(child, &name, &path, fields),
                None => fields.push(Field { name, path }),
            }
        }
    }
}

pub fn term_matches(term: &str, field: &str) -> bool {
    term == "full"
        || field == term
        || field.starts_with(&format!("{term}."))
        || field.contains(&format!(".{term}."))
        || field.ends_with(&format!(".{term}"))
}

struct Plan {
    fields: Vec<Field>,
    columns: BTreeMap<String, BTreeSet<String>>,
    narrowed: HashMap<String, HashSet<u64>>,
    snapped: bool,
}

fn plan(selection: &str, spec: &Spec, dataset: &Dataset) -> Plan {
    let terms: Vec<(&str, Option<Vec<&str>>)> = selection
        .split('+')
        .map(|term| match term.split_once('=') {
            Some((field, values)) => (field, Some(values.split(',').collect())),
            None => (term, None),
        })
        .collect();
    let matching =
        |field: &Field| terms.iter().find(|(term, _)| term_matches(term, &field.name));
    let chosen: Vec<(Field, Option<Vec<&str>>)> = spec
        .fields
        .iter()
        .filter_map(|field| {
            matching(field).map(|(_, values)| (field.clone(), values.clone()))
        })
        .collect();
    let fields: Vec<Field> = chosen.iter().map(|(field, _)| field.clone()).collect();
    let mut columns: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut narrow_values: HashMap<String, HashSet<u64>> = HashMap::new();
    let mut unnarrowed: HashSet<String> = HashSet::new();
    for (field, values) in &chosen {
        for (position, column) in field.path.iter().enumerate() {
            let (table, name) = column.split_once('.').expect("table.column");
            columns.entry(table.to_string()).or_default().insert(name.to_string());
            if table == "spine" && name == "abuse" {
                columns
                    .entry("hosts".to_string())
                    .or_default()
                    .insert("abuse".to_string());
            }
            let last = position + 1 == field.path.len();
            let Some(values) = values.as_ref().filter(|_| last) else {
                unnarrowed.insert(column.clone());
                continue;
            };
            let vocabulary =
                spec.columns[column].vocab.as_ref().expect("only vocabularies narrow");
            let members = &dataset.vocabularies[vocabulary];
            let encoded = values
                .iter()
                .filter_map(|value| members.iter().position(|member| member == *value));
            narrow_values
                .entry(column.clone())
                .or_default()
                .extend(encoded.map(|index| index as u64 + 1));
        }
    }
    narrow_values.retain(|column, _| !unnarrowed.contains(column));
    let snapped = !fields
        .iter()
        .any(|field| field.path.iter().any(|column| spec.exact_when.contains(column)));
    Plan { fields, columns, narrowed: narrow_values, snapped }
}

fn table_order(spec: &Spec) -> Vec<String> {
    let mut children: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (column, column_spec) in &spec.columns {
        let table = column.split_once('.').expect("table.column").0.to_string();
        let entry = children.entry(table).or_default();
        if let Some(link) = &column_spec.link {
            entry.insert(link.clone());
        }
    }
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    fn visit(
        table: &str,
        children: &BTreeMap<String, BTreeSet<String>>,
        seen: &mut HashSet<String>,
        order: &mut Vec<String>,
    ) {
        if !seen.insert(table.to_string()) {
            return;
        }
        for child in children.get(table).into_iter().flatten() {
            visit(child, children, seen, order);
        }
        order.push(table.to_string());
    }
    for table in children.keys() {
        visit(table, &children, &mut seen, &mut order);
    }
    order
}

type KeyedRows = BTreeMap<String, (Vec<Address>, Vec<Vec<u64>>)>;

struct Rebuilt {
    columns: Vec<String>,
    canonical: Table,
    old_to_canonical: Vec<u64>,
}

pub struct Output {
    pub tables: BTreeMap<String, (Vec<String>, Vec<Vec<u64>>)>,
    pub keys: BTreeMap<String, Vec<Address>>,
    pub strings: Vec<String>,
}

fn column_key(table: &str, column: &str) -> String {
    format!("{table}.{column}")
}

fn rebuild(dataset: &Dataset, spec: &Spec, plan: &Plan) -> Output {
    let order = table_order(spec);
    let mut rebuilt: HashMap<String, Rebuilt> = HashMap::new();
    for table in order.iter().filter(|table| !matches!(table.as_str(), "spine" | "hosts"))
    {
        let Some(kept) = plan.columns.get(table) else {
            continue;
        };
        let source = &dataset.tables[table];
        let columns: Vec<String> = kept.iter().cloned().collect();
        let mut canonical =
            Table::new(&columns.iter().map(String::as_str).collect::<Vec<_>>());
        let mut old_to_canonical = Vec::with_capacity(source.rows());
        for index in 0..source.rows() {
            let row =
                project(source.row(index), source, table, &columns, spec, plan, &rebuilt);
            old_to_canonical.push(canonical.intern(row));
        }
        rebuilt.insert(table.clone(), Rebuilt { columns, canonical, old_to_canonical });
    }
    let kept_columns = |table: &str| -> Vec<String> {
        plan.columns.get(table).into_iter().flatten().cloned().collect()
    };
    let mut spines: KeyedRows = BTreeMap::new();
    let mut hosts: KeyedRows = BTreeMap::new();
    let spine_columns = kept_columns("spine");
    let host_columns = kept_columns("hosts");
    for family in [4, 6] {
        let name = format!("spine{family}");
        let source = &dataset.tables[&name];
        let mut keys = Vec::new();
        let mut rows: Vec<Vec<u64>> = Vec::new();
        for (index, &key) in dataset.keys[&name].iter().enumerate() {
            let row = project(
                source.row(index),
                source,
                "spine",
                &spine_columns,
                spec,
                plan,
                &rebuilt,
            );
            let repeats = rows.last().is_some_and(|previous| *previous == row);
            let leading_empty = rows.is_empty() && row.iter().all(|&value| value == 0);
            if repeats || leading_empty {
                continue;
            }
            keys.push(key);
            rows.push(row);
        }
        spines.insert(name.clone(), (keys, rows));
        if host_columns.is_empty() {
            continue;
        }
        let host_name = format!("hosts{family}");
        let source = &dataset.tables[&host_name];
        let (spine_keys, spine_rows) = &spines[&name];
        let abuse_position = spine_columns.iter().position(|column| column == "abuse");
        let mut host_keys = Vec::new();
        let mut host_rows = Vec::new();
        for (index, &key) in dataset.keys[&host_name].iter().enumerate() {
            let row = project(
                source.row(index),
                source,
                "hosts",
                &host_columns,
                spec,
                plan,
                &rebuilt,
            );
            let spine_index =
                spine_keys.partition_point(|&start| start <= key).checked_sub(1);
            let range_value = spine_index
                .zip(abuse_position)
                .map_or(0, |(spine, column)| spine_rows[spine][column]);
            if row[0] == range_value {
                continue;
            }
            host_keys.push(key);
            host_rows.push(row);
        }
        hosts.insert(host_name, (host_keys, host_rows));
    }
    finalize(dataset, spec, rebuilt, spines, hosts, spine_columns, host_columns)
}

fn project(
    row: &[u64],
    source: &Table,
    table: &str,
    columns: &[String],
    spec: &Spec,
    plan: &Plan,
    rebuilt: &HashMap<String, Rebuilt>,
) -> Vec<u64> {
    columns
        .iter()
        .map(|column| {
            let source_column = if table == "spine" && column == "place" && plan.snapped {
                SNAPPED
            } else {
                column.as_str()
            };
            let value = row[source.column(source_column).expect("column")];
            let key = column_key(table, column);
            if plan.narrowed.get(&key).is_some_and(|allowed| !allowed.contains(&value)) {
                return 0;
            }
            match &spec.columns[&key].link {
                Some(child) if value > 0 => {
                    rebuilt[child].old_to_canonical[value as usize - 1]
                }
                _ => value,
            }
        })
        .collect()
}

fn finalize(
    dataset: &Dataset,
    spec: &Spec,
    rebuilt: HashMap<String, Rebuilt>,
    spines: KeyedRows,
    hosts: KeyedRows,
    spine_columns: Vec<String>,
    host_columns: Vec<String>,
) -> Output {
    let mut counts: HashMap<String, Vec<u64>> = rebuilt
        .iter()
        .map(|(table, rebuilt)| (table.clone(), vec![0u64; rebuilt.canonical.rows() + 1]))
        .collect();
    let add_references =
        |table: &str,
         columns: &[String],
         row: &[u64],
         weight: u64,
         counts: &mut HashMap<String, Vec<u64>>| {
            for (column, &value) in columns.iter().zip(row) {
                if let Some(child) = &spec.columns[&column_key(table, column)].link
                    && value > 0
                {
                    counts.get_mut(child).expect("child")[value as usize] += weight;
                }
            }
        };
    let keyed = [("spine", spine_columns, spines), ("hosts", host_columns, hosts)];
    for (table, columns, families) in &keyed {
        for row in families.values().flat_map(|(_, rows)| rows) {
            add_references(table, columns, row, 1, &mut counts);
        }
    }
    let mut order = table_order(spec);
    order.reverse();
    for table in order.iter().filter(|table| rebuilt.contains_key(*table)) {
        let entry = &rebuilt[table];
        for id in 1..=entry.canonical.rows() {
            let weight = counts[table][id];
            if weight > 0 {
                let row = entry.canonical.row(id - 1).to_vec();
                add_references(table, &entry.columns, &row, weight, &mut counts);
            }
        }
    }
    let natural_orders = &spec.natural_order;
    let mut final_ids: HashMap<String, Vec<u64>> = HashMap::new();
    let mut ranked: HashMap<String, Vec<usize>> = HashMap::new();
    for (table, table_counts) in &counts {
        let mut ids: Vec<usize> =
            (1..table_counts.len()).filter(|&id| table_counts[id] > 0).collect();
        let entry = &rebuilt[table];
        let natural: Vec<usize> = natural_orders
            .get(table)
            .into_iter()
            .flatten()
            .filter_map(|column| entry.columns.iter().position(|kept| kept == column))
            .collect();
        ids.sort_by_cached_key(|&id| {
            let row = entry.canonical.row(id - 1);
            let key: Vec<u64> = natural.iter().map(|&column| row[column]).collect();
            (key, std::cmp::Reverse(table_counts[id]), id)
        });
        let mut map = vec![0u64; table_counts.len()];
        for (position, &id) in ids.iter().enumerate() {
            map[id] = position as u64 + 1;
        }
        final_ids.insert(table.clone(), map);
        ranked.insert(table.clone(), ids);
    }
    let mut string_ids: BTreeSet<&str> = BTreeSet::new();
    let is_string = |table: &str, column: &str| {
        spec.columns[&column_key(table, column)].kind.as_deref() == Some("string")
    };
    let relink = |table: &str, columns: &[String], row: &[u64]| -> Vec<u64> {
        columns
            .iter()
            .zip(row)
            .map(|(column, &value)| {
                match &spec.columns[&column_key(table, column)].link {
                    Some(child) if value > 0 => final_ids[child][value as usize],
                    _ => value,
                }
            })
            .collect()
    };
    let mut tables: BTreeMap<String, (Vec<String>, Vec<Vec<u64>>)> = BTreeMap::new();
    for (table, entry) in &rebuilt {
        let rows: Vec<Vec<u64>> = ranked[table]
            .iter()
            .map(|&id| relink(table, &entry.columns, entry.canonical.row(id - 1)))
            .collect();
        tables.insert(table.clone(), (entry.columns.clone(), rows));
    }
    let mut keys = BTreeMap::new();
    for (table, columns, families) in keyed {
        for (name, (table_keys, rows)) in families {
            let rows = rows.iter().map(|row| relink(table, &columns, row)).collect();
            keys.insert(name.clone(), table_keys);
            tables.insert(name, (columns.clone(), rows));
        }
    }
    let logical = |name: &str| name.trim_end_matches(['4', '6']).to_string();
    for (name, (columns, rows)) in &tables {
        for (index, column) in columns.iter().enumerate() {
            if is_string(&logical(name), column) {
                string_ids.extend(
                    rows.iter()
                        .filter(|row| row[index] > 0)
                        .map(|row| dataset.strings[row[index] as usize - 1].as_str()),
                );
            }
        }
    }
    let strings: Vec<String> = string_ids.into_iter().map(str::to_string).collect();
    let positions: HashMap<&str, u64> = strings
        .iter()
        .enumerate()
        .map(|(index, text)| (text.as_str(), index as u64 + 1))
        .collect();
    for (name, (columns, rows)) in tables.iter_mut() {
        for (index, column) in columns.iter().enumerate() {
            if !is_string(&logical(name), column) {
                continue;
            }
            for row in rows.iter_mut().filter(|row| row[index] > 0) {
                row[index] = positions[dataset.strings[row[index] as usize - 1].as_str()];
            }
        }
    }
    Output { tables, keys, strings }
}

fn compress(data: &[u8], settings: [u32; 3], format: &Format) -> Vec<u8> {
    lzma(data, settings, format.preset, format.dictionary)
}

pub fn lzma(data: &[u8], settings: [u32; 3], preset: u32, dictionary: u32) -> Vec<u8> {
    let mut options = LzmaOptions::new_preset(preset).expect("preset");
    options
        .dict_size(dictionary)
        .literal_context_bits(settings[0])
        .literal_position_bits(settings[1])
        .position_bits(settings[2]);
    let mut filters = Filters::new();
    filters.lzma1(&options);
    let mut stream = Stream::new_raw_encoder(&filters).expect("encoder");
    let mut output = Vec::with_capacity(data.len() / 2 + 64);
    let mut input = data;
    loop {
        if output.capacity() - output.len() < 4096 {
            output.reserve(output.capacity().max(4096));
        }
        let before = stream.total_in();
        let status =
            stream.process_vec(input, &mut output, Action::Finish).expect("compress");
        input = &input[(stream.total_in() - before) as usize..];
        if status == liblzma::stream::Status::StreamEnd {
            return output;
        }
    }
}

fn varint(output: &mut Vec<u8>, mut value: u128) {
    while value >= 0x80 {
        output.push((value as u8) | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}

fn encode_ints(values: &[u64], delta: bool) -> Vec<u8> {
    let coded: Vec<u64> = if delta {
        let mut previous = 0u64;
        values
            .iter()
            .map(|&value| {
                let difference = value.wrapping_sub(previous) as i64;
                previous = value;
                ((difference << 1) ^ (difference >> 63)) as u64
            })
            .collect()
    } else {
        values.to_vec()
    };
    let maximum = coded.iter().copied().max().unwrap_or(0);
    let width: usize = match maximum {
        0..=0xff => 1,
        0x100..=0xffff => 2,
        0x10000..=0xffff_ffff => 4,
        _ => 8,
    };
    let mut output = vec![width as u8 | if delta { 0x80 } else { 0 }];
    for value in coded {
        output.extend_from_slice(&value.to_le_bytes()[..width]);
    }
    output
}

fn encode_keys(keys: &[Address], family: usize) -> Vec<u8> {
    let mut output = Vec::new();
    let mut previous = keys.first().copied().unwrap_or(0);
    for &key in keys {
        if family == 4 {
            varint(&mut output, key - previous);
        } else {
            let high_gap = (key >> 64) - (previous >> 64);
            varint(&mut output, high_gap);
            let low = key as u64 as u128;
            varint(
                &mut output,
                if high_gap == 0 { low - (previous as u64 as u128) } else { low },
            );
        }
        previous = key;
    }
    output
}

fn encode_strings(strings: &[String]) -> Vec<u8> {
    let mut output = Vec::new();
    let mut previous: &[u8] = &[];
    for text in strings {
        let bytes = text.as_bytes();
        let shared = previous.iter().zip(bytes).take_while(|(a, b)| a == b).count();
        varint(&mut output, shared as u128);
        varint(&mut output, (bytes.len() - shared) as u128);
        output.extend_from_slice(&bytes[shared..]);
        previous = bytes;
    }
    output
}

#[derive(Default)]
struct Section {
    name: String,
    encoding: &'static str,
    count: usize,
    block: usize,
    settings: [u32; 3],
    family: Option<usize>,
    firsts: Vec<String>,
    blocks: Vec<Vec<u8>>,
}

fn best_settings(blocks: &[Vec<u8>], format: &Format) -> ([u32; 3], usize) {
    let sample: Vec<u8> =
        blocks.iter().take(format.sample_blocks).flatten().copied().collect();
    format
        .candidates
        .par_iter()
        .map(|&settings| (settings, compress(&sample, settings, format).len()))
        .min_by_key(|&(settings, size)| (size, settings))
        .expect("candidates")
}

fn int_section(name: String, values: &[u64], format: &Format) -> Section {
    let too_wide = values.iter().any(|&value| value > u64::from(u32::MAX));
    assert!(!too_wide, "{name}: value exceeds 32 bits");
    let block = format.blocks["ints"];
    let chunks: Vec<&[u64]> = values.chunks(block).collect();
    let plain: Vec<Vec<u8>> =
        chunks.iter().map(|chunk| encode_ints(chunk, false)).collect();
    let delta: Vec<Vec<u8>> =
        chunks.iter().map(|chunk| encode_ints(chunk, true)).collect();
    let (plain_settings, plain_size) = best_settings(&plain, format);
    let (delta_settings, delta_size) = best_settings(&delta, format);
    let (blocks, settings) = if delta_size < plain_size {
        (delta, delta_settings)
    } else {
        (plain, plain_settings)
    };
    Section {
        name,
        encoding: "ints",
        count: values.len(),
        block,
        settings,
        blocks,
        ..Section::default()
    }
}

fn key_section(
    name: String,
    keys: &[Address],
    family: usize,
    format: &Format,
) -> Section {
    let block = format.blocks["keys"];
    let blocks: Vec<Vec<u8>> =
        keys.chunks(block).map(|chunk| encode_keys(chunk, family)).collect();
    let firsts = keys.chunks(block).map(|chunk| chunk[0].to_string()).collect();
    let (settings, _) = best_settings(&blocks, format);
    Section {
        name,
        encoding: "keys",
        count: keys.len(),
        block,
        settings,
        family: Some(family),
        firsts,
        blocks,
    }
}

fn string_section(strings: &[String], format: &Format) -> Section {
    let block = format.blocks["strings"];
    let blocks: Vec<Vec<u8>> = strings.chunks(block).map(encode_strings).collect();
    let (settings, _) = best_settings(&blocks, format);
    Section {
        name: "strings".to_string(),
        encoding: "strings",
        count: strings.len(),
        block,
        settings,
        blocks,
        ..Section::default()
    }
}

pub fn write(
    dataset: &Dataset,
    schema: &Schema,
    selection: &str,
    path: &str,
    origin: &Origin,
) -> io::Result<()> {
    let spec = schema.spec();
    let format = &schema.format;
    let plan = plan(selection, &spec, dataset);
    if plan.fields.is_empty() || selection.contains('/') {
        return Err(io::Error::other(format!("selection {selection} matches no field")));
    }
    let output = rebuild(dataset, &spec, &plan);
    let mmdb = path.replace(".ipl", ".mmdb");
    let vocabularies = &dataset.vocabularies;
    crate::mmdb::write(&output, &spec.columns, vocabularies, selection, &mmdb, origin)?;
    let mut sections: Vec<Section> = Vec::new();
    let mut tables_header = serde_json::Map::new();
    for (name, (columns, rows)) in &output.tables {
        let logical = name.trim_end_matches(['4', '6']);
        let mut table_header = serde_json::Map::new();
        table_header.insert("rows".into(), json!(rows.len()));
        if let Some(keys) = output.keys.get(name) {
            let family = if name.ends_with('4') { 4 } else { 6 };
            table_header.insert("keys".into(), json!(sections.len()));
            sections.push(key_section(format!("{name}.keys"), keys, family, format));
        }
        let mut columns_header = serde_json::Map::new();
        for (index, column) in columns.iter().enumerate() {
            let values: Vec<u64> = rows.iter().map(|row| row[index]).collect();
            let mut column_spec =
                serde_json::to_value(&spec.columns[&column_key(logical, column)])
                    .expect("spec");
            column_spec["section"] = json!(sections.len());
            columns_header.insert(column.clone(), column_spec);
            sections.push(int_section(format!("{name}.{column}"), &values, format));
        }
        table_header.insert("columns".into(), columns_header.into());
        tables_header.insert(name.clone(), table_header.into());
    }
    sections.push(string_section(&output.strings, format));
    let compressed: Vec<Vec<Vec<u8>>> = sections
        .par_iter()
        .map(|section| {
            section
                .blocks
                .par_iter()
                .map(|block| compress(block, section.settings, format))
                .collect()
        })
        .collect();
    let mut data = Vec::new();
    let mut sections_header = Vec::new();
    log(&format!("{selection}: section breakdown"));
    log(&format!(
        "  {:<28} {:>9} {:>11} {:>11} {:>8}",
        "section", "count", "raw", "stored", "B/entry"
    ));
    let mut stored_total = 0usize;
    for (section, blocks) in sections.iter().zip(&compressed) {
        let mut offsets = Vec::new();
        let start = data.len();
        for block in blocks {
            offsets.push(data.len());
            data.extend_from_slice(block);
        }
        offsets.push(data.len());
        let stored = data.len() - start;
        stored_total += stored;
        let raw: usize = section.blocks.iter().map(Vec::len).sum();
        let per_entry = stored as f64 / section.count.max(1) as f64;
        log(&format!(
            "  {:<28} {:>9} {:>11} {:>11} {:>8.3}",
            section.name, section.count, raw, stored, per_entry
        ));
        let mut header = json!({
            "name": section.name,
            "encoding": section.encoding,
            "count": section.count,
            "block": section.block,
            "lzma": section.settings,
            "offsets": offsets,
        });
        if let Some(family) = section.family {
            header["family"] = json!(family);
            header["firsts"] = json!(section.firsts);
        }
        sections_header.push(header);
    }
    let sources: BTreeMap<&str, String> = origin
        .sources
        .iter()
        .map(|entry| (&*entry.name, format!("{} {}", entry.license, entry.license_url)))
        .collect();
    let mut header = json!({
        "format": format.version,
        "selection": selection,
        "built": now(),
        "dictionary": format.dictionary,
        "fields": plan.fields,
        "vocabularies": dataset.vocabularies,
        "tables": tables_header,
        "sections": sections_header,
        "sources": sources,
    });
    if let Some(license) = origin.license {
        let credits = origin.sources.iter().filter_map(|it| it.attribution.as_deref());
        header["license"] = json!(license);
        header["description"] = json!(origin.description);
        header["credits"] = credits.collect();
        header["combine"] = json!({
            "abuse.risk": "higher",
            "address_risk": "higher",
            "abuse.threat": "of the higher risk",
            "abuse.reports": "sum",
            "abuse.last_seen_days": "lower",
            "abuse.flags": "union",
            "other fields": "iplore-full",
        });
    }
    let header = compress(&serde_json::to_vec(&header)?, format.header_lzma, format);
    let mut file = fs::File::create(path)?;
    file.write_all(format.magic.as_bytes())?;
    file.write_all(&[0, format.version])?;
    file.write_all(&(header.len() as u32).to_le_bytes())?;
    file.write_all(&header)?;
    file.write_all(&data)?;
    let total = format.magic.len() + 6 + header.len() + data.len();
    log(&format!("  {:<28} {:>9} {:>11} {:>11}", "header", "", "", header.len()));
    log(&format!("{path}: {total} bytes ({stored_total} data)"));
    Ok(())
}

fn now() -> String {
    Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn write_blocklist(dataset: &Dataset, path: &str) -> io::Result<()> {
    let description = "Addresses reported at risk >= 0.40 by their own claims and\n\
                       anonymising services named by current published or \
                       measured lists.";
    write_netset(path, "blocklist", description, &dataset.blocklist)
}

pub fn write_netset(
    path: &str,
    title: &str,
    description: &str,
    blocks: &Families<()>,
) -> io::Result<()> {
    let text = netset(title, description, blocks);
    let count = text.lines().filter(|line| !line.starts_with('#')).count();
    fs::write(path, text)?;
    log(&format!("{path}: {count} CIDRs"));
    Ok(())
}

pub fn netset(title: &str, description: &str, blocks: &Families<()>) -> String {
    let mut lines = Vec::new();
    let mut addresses = [0u128; 2];
    for (family_slot, family) in [4usize, 6].into_iter().enumerate() {
        for span in &blocks[family_slot] {
            addresses[family_slot] += span.last - span.first + 1;
            for (start, length) in aligned_blocks(family, span.first, span.last) {
                lines.push(format!("{}/{length}", to_ip(family, start)));
            }
        }
    }
    let header = format!(
        "#\n# iplore {title}\n#\n# {}\n#\n\
         # Generated: {}\n# Entries: {}\n\
         # IPv4 addresses: {}\n# IPv6 addresses: {}\n#\n",
        description.replace('\n', "\n# "),
        now(),
        lines.len(),
        addresses[0],
        addresses[1]
    );
    header + &lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{Licensed, NONCOMMERCIAL, licensed, load_json, terms};

    #[test]
    fn describes_every_license() {
        std::env::set_current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
        let terms = terms();
        for entry in licensed().into_iter().flatten() {
            assert!(terms.contains_key(&entry.license), "{}", entry.name);
            assert!(entry.license_url.starts_with("http"), "{}", entry.name);
        }
    }

    #[test]
    fn keeps_noncommercial_sources_apart() {
        std::env::set_current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
        let open: Vec<Licensed> = licensed().into_iter().flatten().collect();
        assert!(open.iter().all(|entry| !entry.license.contains("-NC")));
        let names: HashSet<_> = open.iter().map(|entry| &entry.name).collect();
        for entry in &load_json::<Vec<Licensed>>(NONCOMMERCIAL) {
            assert!(entry.license.starts_with("CC-BY-NC-SA-"), "{}", entry.name);
            assert!(entry.attribution.is_some(), "{}", entry.name);
            assert!(!names.contains(&entry.name), "{}", entry.name);
        }
    }
}
