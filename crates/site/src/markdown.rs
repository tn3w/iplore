// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use axum::http::{HeaderMap, header::ACCEPT};
use serde_json::{Map, Value};

use crate::encoded;

const HOME: &str = "https://ip.tn3w.dev";

pub fn is_wanted(headers: &HeaderMap) -> bool {
    let accepted = headers.get(ACCEPT).and_then(|value| value.to_str().ok());
    accepted.is_some_and(|accepted| accepted.contains("text/markdown"))
}

pub fn page(title: &str, kind: &str, id: &str, mut found: Value) -> String {
    let path = path(kind, id);
    let summary = found["summary"].take();
    // only the old name of the anonymizer, which is there as well
    found["abuse"].as_object_mut().and_then(|abuse| abuse.remove("service"));
    let summary = summary.as_str().map(|summary| format!("{summary}\n\n"));
    let mut text = format!("# {title}\n\n{}", summary.unwrap_or_default());
    for (name, value) in found.as_object().into_iter().flatten() {
        write(&mut text, name, value, 0);
    }
    text + &format!(
        "\nLists show their first 10 entries. Everything as JSON: {HOME}/api/{path}\n\n\
         What the fields mean: {HOME}/glossary.json. All requests: {HOME}/llms.txt\n"
    )
}

fn write(text: &mut String, name: &str, value: &Value, depth: usize) {
    if is_empty(value) {
        return;
    }
    let start = format!("{}- {}:", "  ".repeat(depth), name.replace('_', " "));
    if let Some(value) = in_one_line(value) {
        *text += &format!("{start} {value}\n");
        return;
    }
    *text += &format!("{start}\n");
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                write(text, name, value, depth + 1);
            }
        }
        Value::Array(items) => {
            for (item, position) in items.iter().zip(1..) {
                write(text, &position.to_string(), item, depth + 1);
            }
        }
        _ => {}
    }
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.values().all(is_empty),
        _ => false,
    }
}

fn in_one_line(value: &Value) -> Option<String> {
    match value {
        Value::Object(fields) => link(fields),
        Value::Array(items) => {
            let items: Option<Vec<String>> = items.iter().map(in_one_line).collect();
            items.map(|items| items.join(", "))
        }
        Value::String(text) => {
            Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
        }
        value => Some(value.to_string()),
    }
}

fn link(fields: &Map<String, Value>) -> Option<String> {
    let kind = fields.get("kind")?.as_str()?;
    let id = fields.get("id")?.as_str()?;
    let name = fields.get("name").and_then(Value::as_str).unwrap_or(id);
    let folder = if kind == "country" { "place" } else { kind };
    let link = format!("[{name}]({HOME}/{})", path(folder, id));

    let details = fields.iter().filter(|(field, value)| {
        !["kind", "id", "name"].contains(&field.as_str()) && !is_empty(value)
    });
    let details: Option<Vec<String>> = details
        .map(|(field, value)| {
            Some(format!("{} {}", field.replace('_', " "), in_one_line(value)?))
        })
        .collect();
    let details = details?;
    if details.is_empty() {
        return Some(link);
    }
    Some(format!("{link} ({})", details.join(", ")))
}

fn path(kind: &str, id: &str) -> String {
    let id = if kind == "network" { id.into() } else { encoded(id) };
    format!("{kind}/{id}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn facts_become_nested_lists_with_links() {
        let found = json!({
            "summary": "1.1.1.1 belongs to Cloudflare.",
            "ip": "1.1.1.1",
            "special": null,
            "place": { "city": null },
            "network": { "abuse_email": "a@b.c", "flags": ["anycast", "cdn"] },
            "country": { "kind": "country", "id": "AU", "name": "Australia" },
            "routes": [{ "prefix": "1.1.1.0/24", "origins": [
                { "kind": "asn", "id": "13335", "name": "Cloudflare", "count": 2 }
            ] }],
        });
        let page = page("1.1.1.1: Cloudflare", "ip", "1.1.1.1", found);
        let expected = "# 1.1.1.1: Cloudflare\n\n1.1.1.1 belongs to Cloudflare.\n\n\
            - ip: 1.1.1.1\n\
            - network:\n  - abuse email: a@b.c\n  - flags: anycast, cdn\n\
            - country: [Australia](https://ip.tn3w.dev/place/AU)\n\
            - routes:\n  - 1:\n    - prefix: 1.1.1.0/24\n    \
            - origins: [Cloudflare](https://ip.tn3w.dev/asn/13335) (count 2)\n\n";
        assert!(page.starts_with(expected), "{page}");
        assert!(page.contains("JSON: https://ip.tn3w.dev/api/ip/1.1.1.1\n"));
    }

    #[test]
    fn only_programs_that_name_markdown_get_it() {
        let accepts = |value: &str| {
            is_wanted(&HeaderMap::from_iter([(ACCEPT, value.parse().unwrap())]))
        };
        assert!(accepts("text/markdown, text/html, */*"));
        assert!(!accepts("text/html,application/xhtml+xml,*/*;q=0.8"));
        assert!(!is_wanted(&HeaderMap::new()));
    }
}
