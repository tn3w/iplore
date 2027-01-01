// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use axum::body::Bytes;
use serde_json::Value;

const FIRST_COLUMNS: [&str; 6] = ["query", "kind", "id", "name", "country", "count"];
const LINK_COLUMNS: [&str; 13] = [
    "rank",
    "cone",
    "rpki",
    "purpose",
    "handle",
    "region",
    "distance_km",
    "date",
    "from",
    "to",
    "country_share_percent",
    "is_exit",
    "bytes_per_second",
];
const FORMULA_STARTS: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

pub fn lines(body: &[u8]) -> Option<Bytes> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let rows = rows(&value)?;
    let lines: String = rows.iter().filter_map(name).map(|name| name + "\n").collect();
    (rows.is_empty() || !lines.is_empty()).then(|| lines.into())
}

fn name(row: &Value) -> Option<String> {
    let id =
        ["id", "range", "prefix"].into_iter().find_map(|field| row[field].as_str())?;
    let last = row["name"].as_str().and_then(|name| name.strip_prefix(id));
    let last = last.and_then(|last| last.trim_start().strip_prefix('-'));
    let last = last.filter(|_| row["kind"] == "ip").map(str::trim);
    Some(last.map_or(id.replace(" - ", "-"), |last| format!("{id}-{last}")))
}

fn rows(value: &Value) -> Option<&Vec<Value>> {
    value.as_array().or_else(|| value["items"].as_array())
}

/// Links have the same columns in every table, even if no row fills them.
pub fn from_json(body: &[u8], fields: Option<&str>) -> Option<Bytes> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let rows = rows(&value)?;
    let is_link = |row: &Value| {
        let mut names = row.as_object().into_iter().flat_map(|row| row.keys());
        row["id"].is_string()
            && names.all(|name| {
                let known = [&FIRST_COLUMNS[1..], &LINK_COLUMNS[..]];
                known.iter().any(|known| known.contains(&&name[..]))
            })
    };
    let kept: Vec<&str> = match fields {
        Some(fields) => {
            let fields = fields.split(',').map(str::trim);
            let fields = fields.map(|field| field.trim_start_matches("items."));
            fields.filter(|it| !it.is_empty() && value.get(*it).is_none()).collect()
        }
        None if rows.iter().all(is_link) => FIRST_COLUMNS[1..].to_vec(),
        None => Vec::new(),
    };
    let rows: Vec<Vec<(String, String)>> = rows
        .iter()
        .map(|row| {
            let mut cells = Vec::new();
            flatten("", row, &mut cells);
            cells
        })
        .collect();

    let found = || rows.iter().flatten().map(|(name, _)| &name[..]);
    let is_there = |name: &&str| kept.contains(name) || found().any(|it| it == *name);
    let first = FIRST_COLUMNS.into_iter().filter(is_there);
    let mut columns: Vec<&str> = Vec::new();
    for name in first.chain(kept.iter().copied()).chain(found()) {
        if !columns.contains(&name) {
            columns.push(name);
        }
    }
    let names = columns.clone();
    let is_split = |name: &str| {
        let mut others = names.iter().filter_map(|other| other.strip_prefix(name));
        others.any(|rest| rest.starts_with('.'))
    };
    columns.retain(|name| !is_split(name));
    let header = line(columns.iter().copied());
    let lines = rows.iter().map(|row| {
        line(columns.iter().map(|column| {
            let cell = row.iter().find(|(name, _)| name == column);
            cell.map_or("", |(_, value)| value.as_str())
        }))
    });
    Some([header].into_iter().chain(lines).collect::<String>().into())
}

fn flatten(name: &str, value: &Value, cells: &mut Vec<(String, String)>) {
    let Value::Object(fields) = value else {
        let name = if name.is_empty() { "value" } else { name };
        return cells.push((name.into(), text(value)));
    };
    for (field, value) in fields {
        let name = if name.is_empty() { field } else { &format!("{name}.{field}") };
        flatten(name, value, cells);
    }
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) if text.starts_with(FORMULA_STARTS) => format!("'{text}"),
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().map(text).collect::<Vec<_>>().join("; "),
        Value::Object(fields) if fields.contains_key("id") => text(&fields["id"]),
        value => value.to_string(),
    }
}

fn line<'a>(cells: impl Iterator<Item = &'a str>) -> String {
    let cells = cells.map(|cell| match cell.contains([',', '"', '\n', '\r']) {
        true => format!("\"{}\"", cell.replace('"', "\"\"")),
        false => cell.to_string(),
    });
    cells.collect::<Vec<_>>().join(",") + "\r\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lists_become_tables() {
        let list = json!({ "total": 2, "items": [
            { "id": "a", "network": { "id": "1", "name": "One, \"Inc\"" } },
            { "id": "=1+1", "tags": ["x", { "kind": "asn", "id": "2" }], "count": 3 },
        ] });
        let expected = "id,count,network.id,network.name,tags\r\n\
            a,,1,\"One, \"\"Inc\"\"\",\r\n\
            '=1+1,3,,,x; 2\r\n";
        assert_eq!(from_json(list.to_string().as_bytes(), None).unwrap(), expected);
        assert!(from_json(b"{}", None).is_none());
    }

    #[test]
    fn links_always_have_the_same_columns() {
        let table = |list: &str, fields| from_json(list.as_bytes(), fields).unwrap();
        let all = "kind,id,name,country,count\r\n";
        assert_eq!(table(r#"{"items":[]}"#, None), all);
        assert_eq!(
            table(r#"[{"rank":1,"id":"a.de","kind":"domain"}]"#, None),
            "kind,id,name,country,count,rank\r\ndomain,a.de,,,,1\r\n"
        );
        assert_eq!(table(r#"[{"id":"a"}]"#, Some("name, items.id")), "id,name\r\na,\r\n");
        let list = r#"[{"id":"a","network":null},{"id":"b","network":{"id":"1"}}]"#;
        let expected = "id,network.id\r\na,\r\nb,1\r\n";
        assert_eq!(table(list, Some("id,network")), expected);
    }

    #[test]
    fn lists_become_lines() {
        let list = json!([
            { "kind": "asn", "id": "1", "name": "1-800" },
            { "kind": "ip", "id": "1.0.0.1", "name": "1.0.0.1-1.0.0.9" },
            { "kind": "ip", "id": "1.0.0.1", "name": "1.0.0.1 - 1.0.0.9" },
            { "kind": "ip", "id": "1.0.0.3", "name": "1.0.0.3" },
            { "range": "1.0.0.0/24" },
        ]);
        let expected = "1\n1.0.0.1-1.0.0.9\n1.0.0.1-1.0.0.9\n1.0.0.3\n1.0.0.0/24\n";
        assert_eq!(lines(list.to_string().as_bytes()).unwrap(), expected);
        assert_eq!(lines(b"[]").unwrap(), "");
        assert!(lines(br#"[{ "count": 1 }]"#).is_none());
    }
}
