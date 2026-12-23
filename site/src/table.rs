use axum::body::Bytes;
use serde_json::Value;

const FORMULA_STARTS: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

pub fn from_json(body: &[u8]) -> Option<Bytes> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let rows = value.as_array().or_else(|| value["items"].as_array())?;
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
}
