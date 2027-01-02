// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Cursor, Read};
use std::path::Path;
use std::sync::Mutex;

use calamine::{Reader, Xlsx, open_workbook};
use csv::ByteRecord;
use flate2::bufread::MultiGzDecoder;
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

use crate::companies::{Names, Subject, host};
use crate::fetch::{Source, fetch_one, input_path, parallel, report_missing};
use crate::text::{Text, decode_line, mended};
use crate::{Environment, load_json, log, network};

const TABLE: &str = "company_addresses";
const DOWNLOADS: usize = 4;
const PERSON: &str = r"(?i)(\bc/o\b|\bco/|\battn\b|\batt:|\bv/)[^,]*";
const UTF16_MARK: [u8; 2] = [0xff, 0xfe];

#[derive(Deserialize)]
struct Register {
    #[serde(flatten)]
    source: Source,
    #[serde(default)]
    country: String,
    #[serde(default = "comma")]
    delimiter: char,
    #[serde(default)]
    unquoted: bool,
    #[serde(default)]
    is_spreadsheet: bool,
    #[serde(default)]
    is_history: bool,
    #[serde(default)]
    is_licenses: bool,
    names: Vec<String>,
    name_pattern: Option<String>,
    website: Option<String>,
    address: String,
    rewrite: Option<(String, String)>,
    #[serde(default)]
    keep: HashMap<String, String>,
    #[serde(default)]
    drop: HashMap<String, String>,
    seats: Option<Box<Register>>,
    #[serde(default)]
    is_vague: bool,
}

struct Entry {
    names: Vec<String>,
    website: Option<String>,
    address: String,
}

#[derive(Default)]
struct Wanted {
    websites: HashMap<String, Vec<u32>>,
    full_names: HashMap<String, Vec<u32>>,
    short_names: HashMap<String, Vec<u32>>,
}

type Found = HashMap<u32, [BTreeMap<String, String>; 3]>;

#[derive(Clone, Deserialize, serde::Serialize)]
struct Row {
    asn: u32,
    register: String,
    name: String,
    address: String,
    is_vague: bool,
}

pub struct Registered {
    pub address: String,
    pub is_vague: bool,
}

fn comma() -> char {
    ','
}

pub fn run(environment: &Environment) -> io::Result<()> {
    let registers: Vec<Register> = load_json("registers.json");
    let text = Text::load();
    let names = Names::load(&text);
    let subjects = network::subjects(&text);
    let mut wanted: HashMap<&str, Wanted> = HashMap::new();
    for subject in &subjects {
        wanted.entry(&subject.country).or_default().add(subject, &names);
    }
    let known = rows();
    fs::create_dir_all("inputs/registers")?;
    let found = Mutex::new(BTreeMap::new());
    let empty = Mutex::new(BTreeSet::new());
    let numbers: Vec<usize> = (0..registers.len()).collect();
    parallel(&numbers, DOWNLOADS, |&number| {
        let register = &registers[number];
        let name = &register.source.name;
        let Some(wanted) = wanted.get(&*register.country) else { return };
        let rows = register.matches(wanted, &names, environment);
        let rows = rows.unwrap_or_else(|error| {
            log(&format!("{name:<40} FAILED: {error}, keeps its last addresses"));
            known.iter().filter(|row| row.register == *name).cloned().collect()
        });
        log(&format!("{name:<40} {:>13} networks", rows.len()));
        if rows.is_empty() {
            empty.lock().expect("lock").insert(format!("registers/{name}"));
        }
        found.lock().expect("lock").insert(number, rows);
    });
    report_missing(empty.into_inner().expect("lock"))?;
    let found = found.into_inner().expect("lock").into_values().flatten();
    let mut table = csv::Writer::from_path(input_path(TABLE))?;
    for row in confirmed(found.collect(), &text) {
        table.serialize(row)?;
    }
    table.flush()
}

fn rows() -> Vec<Row> {
    let table = csv::Reader::from_path(input_path(TABLE));
    let rows = table.into_iter().flat_map(|table| table.into_deserialize().flatten());
    // those of a register that cannot be read stay for long
    let rows = rows.map(|row: Row| Row {
        name: mended(&row.name),
        address: mended(&row.address),
        ..row
    });
    rows.collect()
}

// a state lists foreign companies of the same name and offices of agents
fn confirmed(mut rows: Vec<Row>, text: &Text) -> Vec<Row> {
    let town = |row: &Row| {
        let (_, town) = row.address.rsplit_once(", ")?;
        Some((row.asn, text.fold(town)))
    };
    let mut towns: HashMap<_, usize> = HashMap::new();
    for town in rows.iter().filter_map(town) {
        *towns.entry(town).or_default() += 1;
    }
    for row in &mut rows {
        let is_confirmed = town(row).is_some_and(|town| towns[&town] > 1);
        row.is_vague &= !is_confirmed;
    }
    rows.sort_by_key(|row| row.is_vague);
    rows
}

pub fn addresses() -> HashMap<u32, Registered> {
    let mut addresses = HashMap::new();
    for Row { asn, address, is_vague, .. } in rows() {
        addresses.entry(asn).or_insert(Registered { address, is_vague });
    }
    addresses
}

impl Wanted {
    fn add(&mut self, subject: &Subject, names: &Names) {
        let website = subject.website.as_deref().and_then(host).map(str::to_string);
        let telling = subject.names.iter().filter(|name| !names.telling(name).is_empty());
        let (full, short): (HashSet<_>, HashSet<_>) =
            telling.map(|name| (names.full(name), names.short(name))).unzip();
        let lists = [
            (&mut self.websites, website.into_iter().collect()),
            (&mut self.full_names, full),
            (&mut self.short_names, short),
        ];
        for (list, keys) in lists {
            for key in keys {
                list.entry(key).or_default().push(subject.asn);
            }
        }
    }

    fn find(&self, entry: &Entry, names: &Names) -> Vec<(usize, u32, String)> {
        let first = entry.names.first().cloned().unwrap_or_default();
        let website = entry.website.as_ref().and_then(|site| self.websites.get(site));
        let mut found = vec![(0, website, first)];
        for name in &entry.names {
            found.push((1, self.full_names.get(&names.full(name)), name.clone()));
            found.push((2, self.short_names.get(&names.short(name)), name.clone()));
        }
        let found = found.into_iter().flat_map(|(rank, asns, name)| {
            asns.into_iter().flatten().map(move |&asn| (rank, asn, name.clone()))
        });
        found.collect()
    }
}

impl Register {
    fn matches(
        &self,
        wanted: &Wanted,
        names: &Names,
        environment: &Environment,
    ) -> io::Result<Vec<Row>> {
        let mut found = Found::new();
        self.read(names, environment, |entry| {
            for (rank, asn, name) in wanted.find(&entry, names) {
                found.entry(asn).or_default()[rank].insert(entry.address.clone(), name);
            }
        })?;
        let mut seats = None;
        if let Some(register) = &self.seats {
            let keys = found.values().flatten().flat_map(BTreeMap::keys).cloned();
            seats = Some(register.seats(keys.collect(), names, environment)?);
        }
        let mut rows: Vec<Row> = Vec::new();
        for (asn, ranks) in found {
            let only = ranks.into_iter().find(|entries| entries.len() == 1);
            let Some((address, name)) = only.and_then(|mut entry| entry.pop_first())
            else {
                continue;
            };
            let address = match &seats {
                Some(seats) => seats.get(&address).cloned().unwrap_or_default(),
                None => address,
            };
            let address = names.rules.own_seat(address);
            if !address.is_empty() {
                let register = self.source.name.clone();
                rows.push(Row { asn, register, name, address, is_vague: self.is_vague });
            }
        }
        rows.sort_by_key(|row| row.asn);
        Ok(rows)
    }

    fn seats(
        &self,
        wanted: HashSet<String>,
        names: &Names,
        environment: &Environment,
    ) -> io::Result<HashMap<String, String>> {
        let mut seats = HashMap::new();
        self.read(names, environment, |entry| {
            if let [key] = &entry.names[..]
                && wanted.contains(key)
            {
                seats.insert(key.clone(), entry.address);
            }
        })?;
        Ok(seats)
    }

    fn read(
        &self,
        names: &Names,
        environment: &Environment,
        mut each: impl FnMut(Entry),
    ) -> io::Result<()> {
        let name = format!("registers/{}", self.source.name);
        let source = Source { name: name.clone(), ..self.source.clone() };
        if !fetch_one(&source, environment) {
            return Err(io::Error::other("no download"));
        }
        let mut archive;
        let content: Box<dyn Read> = if self.is_spreadsheet {
            Box::new(Cursor::new(first_sheet(&input_path(&name))?))
        } else if self.is_history {
            let file = BufReader::new(File::open(input_path(&name))?);
            let lines = BufReader::new(MultiGzDecoder::new(file));
            Box::new(Cursor::new(table_of_current(lines)?))
        } else if self.is_licenses {
            let pages = BufReader::new(File::open(input_path(&name))?);
            Box::new(Cursor::new(table_of_licenses(pages)?))
        } else if source.packed {
            archive = zip::ZipArchive::new(File::open(input_path(&name))?)?;
            Box::new(archive.by_index(0)?)
        } else {
            open(&input_path(&name))?
        };
        let mut reader = csv::ReaderBuilder::new()
            .delimiter(self.delimiter as u8)
            .quoting(!self.unquoted)
            .flexible(true)
            .from_reader(BufReader::with_capacity(1 << 20, content));
        let header = reader.byte_headers()?.clone();
        let layout = Layout::new(self, &header)?;
        let mut record = ByteRecord::new();
        while reader.read_byte_record(&mut record)? {
            if layout.is_kept(&record) {
                each(layout.entry(&record, names));
            }
        }
        Ok(())
    }
}

fn first_sheet(path: &Path) -> io::Result<Vec<u8>> {
    let mut book: Xlsx<_> = open_workbook(path).map_err(io::Error::other)?;
    let sheet = book.worksheet_range_at(0).ok_or_else(|| io::Error::other("no sheet"))?;
    let mut table = csv::Writer::from_writer(Vec::new());
    for row in sheet.map_err(io::Error::other)?.rows() {
        table.write_record(row.iter().map(ToString::to_string))?;
    }
    table.into_inner().map_err(io::Error::other)
}

// Greece gives pages of licenses, each with its company
fn table_of_licenses(pages: impl Read) -> io::Result<Vec<u8>> {
    let mut table = csv::Writer::from_writer(Vec::new());
    table.write_record(["name", "title", "website", "street", "postal", "town"])?;
    for page in serde_json::Deserializer::from_reader(pages).into_iter::<Vec<Value>>() {
        for license in page? {
            let company = &license["company"];
            let seat = &company["address"];
            let fields = [
                &company["name"],
                &company["distinctiveTitle"],
                &license["webSite"],
                &seat["street"],
                &seat["postalCode"],
                &seat["city"],
            ];
            table.write_record(fields.map(|field| field.as_str().unwrap_or_default()))?;
        }
    }
    table.into_inner().map_err(io::Error::other)
}

// Slovakia lists all former names and seats of a company, one company per line
fn table_of_current(lines: impl BufRead) -> io::Result<Vec<u8>> {
    let mut table = csv::Writer::from_writer(Vec::new());
    table.write_record(["name", "form", "street", "numbers", "postal", "town"])?;
    for line in lines.lines() {
        let line = line?;
        let Ok(company) = serde_json::from_str::<Value>(line.trim_matches(',')) else {
            continue;
        };
        let current = |list: &str| {
            let mut entries = company[list].as_array()?.iter();
            entries.find(|entry| entry["validTo"].is_null())
        };
        let (Some(name), Some(seat)) = (current("fullNames"), current("addresses"))
        else {
            continue;
        };
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        let land = seat["regNumber"].as_u64().filter(|number| *number > 0);
        let land = land.map(|number| number.to_string()).unwrap_or_default();
        table.write_record([
            text(&name["value"]),
            current("legalForms")
                .map(|form| text(&form["value"]["value"]))
                .unwrap_or_default(),
            text(&seat["street"]),
            format!("{land}/{}", text(&seat["buildingNumber"])),
            text(&seat["postalCodes"][0]),
            text(&seat["municipality"]["value"]),
        ])?;
    }
    table.into_inner().map_err(io::Error::other)
}

fn open(path: &Path) -> io::Result<Box<dyn Read>> {
    let mut file = File::open(path)?;
    let mut mark = [0; 2];
    file.read_exact(&mut mark)?;
    if mark != UTF16_MARK {
        return Ok(Box::new(Cursor::new(mark).chain(file)));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let units = bytes.as_chunks().0.iter().map(|pair| u16::from_le_bytes(*pair));
    let text: String = char::decode_utf16(units).filter_map(Result::ok).collect();
    if text.contains("<?xml") {
        return Ok(Box::new(Cursor::new(table_of_attributes(&text)?)));
    }
    Ok(Box::new(Cursor::new(text)))
}

fn table_of_attributes(xml: &str) -> io::Result<Vec<u8>> {
    let attribute = Regex::new(r#"(\w+)="([^"]*)""#).map_err(io::Error::other)?;
    let mut table = csv::WriterBuilder::new().flexible(true).from_writer(Vec::new());
    for (number, element) in xml.split("<c ").skip(1).enumerate() {
        let (names, values): (Vec<_>, Vec<_>) = attribute
            .captures_iter(element)
            .map(|found| found.extract())
            .map(|(_, [name, value])| (name, value))
            .unzip();
        if number == 0 {
            table.write_record(names)?;
        }
        table.write_record(values)?;
    }
    table.into_inner().map_err(io::Error::other)
}

struct Layout {
    names: Vec<usize>,
    name_pattern: Option<Regex>,
    website: Option<usize>,
    address: Vec<(String, Option<usize>)>,
    rewrite: Option<(Regex, String)>,
    person: Regex,
    keep: Vec<(usize, Regex)>,
    drop: Vec<(usize, Regex)>,
}

impl Layout {
    fn new(register: &Register, header: &ByteRecord) -> io::Result<Layout> {
        let columns = header.iter().map(decode_line);
        let columns: Vec<String> = columns
            .map(|name| name.trim_start_matches('\u{feff}').trim().to_string())
            .collect();
        let position = |name: &str| {
            let position = columns.iter().position(|column| column == name.trim());
            position.ok_or_else(|| io::Error::other(format!("no column {name}")))
        };
        let pattern = |pattern: &str| Regex::new(pattern).map_err(io::Error::other);
        let conditions = |conditions: &HashMap<String, String>| {
            let conditions = conditions
                .iter()
                .map(|(column, value)| Ok((position(column)?, pattern(value)?)));
            conditions.collect::<io::Result<Vec<_>>>()
        };
        let mut address = Vec::new();
        for part in register.address.split_inclusive('}') {
            let (text, column) = part.split_once('{').unwrap_or((part, ""));
            let column = column.strip_suffix('}').map(position).transpose()?;
            address.push((text.to_string(), column));
        }
        let rewrite = register.rewrite.as_ref();
        Ok(Layout {
            names: register
                .names
                .iter()
                .map(|name| position(name))
                .collect::<io::Result<_>>()?,
            name_pattern: register.name_pattern.as_deref().map(pattern).transpose()?,
            website: register.website.as_deref().map(position).transpose()?,
            address,
            rewrite: rewrite
                .map(|(from, to)| Ok::<_, io::Error>((pattern(from)?, to.clone())))
                .transpose()?,
            person: pattern(PERSON)?,
            keep: conditions(&register.keep)?,
            drop: conditions(&register.drop)?,
        })
    }

    fn is_kept(&self, record: &ByteRecord) -> bool {
        let agrees = |(column, pattern): &(usize, Regex)| {
            pattern.is_match(&value(record, *column))
        };
        self.keep.iter().all(agrees) && !self.drop.iter().any(agrees)
    }

    fn entry(&self, record: &ByteRecord, names: &Names) -> Entry {
        let mut address = String::new();
        for (text, column) in &self.address {
            address += text;
            address += &column.map(|column| value(record, column)).unwrap_or_default();
        }
        if let Some((from, to)) = &self.rewrite {
            address = from.replace_all(&address, to).into_owned();
        }
        let website = self.website.map(|column| value(record, column));
        Entry {
            names: self.names(record),
            website: website.and_then(|website| names.website(&website)),
            address: tidy(&self.person.replace_all(&address, "")),
        }
    }

    fn names(&self, record: &ByteRecord) -> Vec<String> {
        let whole = self.names.iter().map(|&column| value(record, column));
        let names: Vec<String> = match &self.name_pattern {
            None => whole.collect(),
            Some(pattern) => whole
                .flat_map(|name| {
                    let names = pattern.captures_iter(&name);
                    names.map(|found| found[1].to_string()).collect::<Vec<_>>()
                })
                .collect(),
        };
        names.into_iter().filter(|name| !name.is_empty()).collect()
    }
}

fn value(record: &ByteRecord, column: usize) -> String {
    mended(&decode_line(record.get(column).unwrap_or_default()))
}

fn tidy(address: &str) -> String {
    let parts = address.split(',').map(|part| {
        let words = part.split_whitespace().map(|word| word.trim_matches('/'));
        words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
    });
    let mut known = HashSet::new();
    let parts = parts.filter(|part| {
        part.contains(char::is_alphanumeric) && known.insert(part.to_lowercase())
    });
    parts.collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(
        rules: serde_json::Value,
        header: &[&str],
        rows: &[&[&str]],
    ) -> Vec<Entry> {
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let rules_of_names = include_str!("../../../data/companies.json");
        let names = Names::from_rules(rules_of_names, &text);
        let register: Register = serde_json::from_value(rules).expect("register");
        let header = ByteRecord::from(header.to_vec());
        let layout = Layout::new(&register, &header).expect("layout");
        let rows = rows.iter().map(|row| ByteRecord::from(row.to_vec()));
        let kept = rows.filter(|row| layout.is_kept(row));
        kept.map(|row| layout.entry(&row, &names)).collect()
    }

    #[test]
    fn a_register_names_its_active_companies() {
        let rules = serde_json::json!({
            "name": "example", "names": ["Name"], "website": "Site",
            "address": "{Street} {Number}, {More}, {Postal} {City}",
            "keep": {"Status": "^Active"}, "drop": {"Form": "^Sole"},
        });
        let header =
            ["\u{feff}Name", " Site", "Street", "Number", "More", "Postal", "City"];
        let header = [&header[..], &["Status", "Form"]].concat();
        let site = "https://www.one-network.net/";
        let found = entries(
            rules,
            &header,
            &[
                &["One", site, "Main St", "1", "", "10115", "Berlin", "Active", "Ltd"],
                &["Two", "", "Side St", "2", "", "10115", "Berlin", "Closed", "Ltd"],
                &["Three", "", "Side St", "3", "", "10115", "Berlin", "Active", "Sole"],
                &["Four", "", "PO Box 1 C/O JO DOE", "", "x", "1", "Y", "Active", ""],
            ],
        );
        let [one, four] = &found[..] else { panic!("{} companies", found.len()) };
        assert_eq!(one.names, ["One"]);
        assert_eq!(one.website.as_deref(), Some("one-network.net"));
        assert_eq!(one.address, "Main St 1, 10115 Berlin");
        assert_eq!(four.address, "PO Box 1, x, 1 Y");
    }

    #[test]
    fn attributes_of_xml_become_a_table() {
        let xml = r#"<?xml version="1.0"?><Root><c Name="A &amp; B" City="X"/>
            <c Name="C, D" City="Y"/></Root>"#;
        let table = table_of_attributes(xml).expect("table");
        let table = String::from_utf8(table).expect("text");
        assert_eq!(table, "Name,City\nA &amp; B,X\n\"C, D\",Y\n");
    }

    #[test]
    fn only_the_current_name_and_seat_of_a_company_count() {
        let company = |end: &str| {
            format!(
                r#"{{"fullNames":[{{"value":"New"{end}}},
                {{"value":"Old","validTo":"2020-01-01"}}],
                "legalForms":[{{"value":{{"value":"Ltd"}}}}],"addresses":[
                {{"street":"A","validTo":"2020-01-01"}},{{"street":"B","regNumber":7,
                "buildingNumber":"5","postalCodes":["811"],"municipality":{{"value":"C"}}
                {end}}}]}}"#
            )
            .replace('\n', "")
        };
        let [open, closed] = ["", r#","validTo":"2021-01-01""#].map(company);
        let lines = format!("{{\"results\":[\n{open}\n,{closed}\n]}}");
        let table = table_of_current(lines.as_bytes()).expect("table");
        let table = String::from_utf8(table).expect("text");
        assert_eq!(table, "name,form,street,numbers,postal,town\nNew,Ltd,B,7/5,811,C\n");
    }

    #[test]
    fn pages_of_licenses_become_a_table() {
        let page = r#"[{"webSite":null,"company":{"name":"A","distinctiveTitle":"B",
            "address":{"street":"C 1","city":"D","postalCode":"2"}}}]"#;
        let pages = page.repeat(2);
        let table = table_of_licenses(pages.as_bytes()).expect("table");
        let table = String::from_utf8(table).expect("text");
        let row = "A,B,,C 1,2,D\n";
        assert_eq!(table, format!("name,title,website,street,postal,town\n{row}{row}"));
    }

    #[test]
    fn packed_columns_are_taken_apart() {
        let rules = serde_json::json!({
            "name": "example", "names": ["names"], "address": "{address}",
            "name_pattern": r"(?:^|\|)([^$|]+)",
            "rewrite": [r"^([^$]*)\$[^$]*\$([^$]*)\$([^$]*).*", "$1, $3 $2"],
        });
        let row = ["One AB$NAME$1993|Two$NAME$1994", "Box 149$$KARLSKRONA$37122$SE"];
        let found = entries(rules, &["names", "address"], &[&row]);
        assert_eq!(found[0].names, ["One AB", "Two"]);
        assert_eq!(found[0].address, "Box 149, 37122 KARLSKRONA");
    }

    #[test]
    fn two_registers_confirm_a_vague_address() {
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let row = |asn, address: &str| Row {
            asn,
            register: String::new(),
            name: String::new(),
            address: address.into(),
            is_vague: true,
        };
        let rows = vec![
            row(1, "1 Main St, 80202 Denver"),
            row(2, "1 Main St, 80202 Denver"),
            row(2, "Floor 2, 1 MAIN STREET, 80202 DENVER"),
        ];
        let rows = confirmed(rows, &text);
        let vague: Vec<_> = rows.iter().map(|row| (row.asn, row.is_vague)).collect();
        assert_eq!(vague, [(2, false), (2, false), (1, true)]);
    }
}
