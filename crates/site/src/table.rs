// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use axum::body::Bytes;
use serde_json::Value;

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

pub fn from_json(body: &[u8]) -> Option<Bytes> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let rows = rows(&value)?;
    let rows: Vec<Vec<(String, String)>> = rows
        .iter()
        .map(|row| {
            let mut cells = Vec::new();
            flatten("", row, &mut cells);
            cells
        })
        .collect();

    let mut columns: Vec<&String> = Vec::new();
    for (name, _) in rows.iter().flatten() {
        if !columns.contains(&name) {
            columns.push(name);
        }
    }
    let header = line(columns.iter().map(|name| name.as_str()));
    let lines = rows.iter().map(|row| {
        line(columns.iter().map(|column| {
            let cell = row.iter().find(|(name, _)| name == *column);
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
        let expected = "id,network.id,network.name,tags,count\r\n\
            a,1,\"One, \"\"Inc\"\"\",,\r\n\
            '=1+1,,,x; 2,3\r\n";
        assert_eq!(from_json(list.to_string().as_bytes()).unwrap(), expected);
        assert!(from_json(b"{}").is_none());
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
