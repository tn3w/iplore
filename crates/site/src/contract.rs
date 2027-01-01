// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{iter::once, sync::LazyLock};

use axum::http::Method;
use serde_json::{Map, Value};

use crate::Failure;

static DOCUMENT: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../static/openapi.json")).expect("valid JSON")
});

/// What openapi.json promises about one request. Pages and pictures have no call.
#[derive(Clone, Copy)]
pub struct Call(&'static Value);

impl Call {
    pub fn of(path: &str, method: &Method) -> Option<Self> {
        let method = if method == Method::HEAD { "get" } else { method.as_str() };
        let call = DOCUMENT["paths"].get(path)?.get(method.to_lowercase())?;
        Some(Self(call))
    }

    /// The call that describes one thing of this kind.
    pub fn describing(kind: &str) -> Self {
        let path = match kind {
            "ip" => "/api/ip/{address}",
            "network" => "/api/network/{address}/{length}",
            "domain" => "/api/domain/{name}",
            "overview" => "/api/overview",
            _ => "/api/{kind}/{id}",
        };
        Self(&DOCUMENT["paths"][path]["get"])
    }

    pub fn check_parameters(self, query: &str) -> Result<(), Failure> {
        let known = self.parameters();
        let names = query.split('&').filter_map(|part| part.split('=').next());
        let unknown = names.filter(|it| !it.is_empty()).find(|it| !known.contains(it));
        let Some(unknown) = unknown else { return Ok(()) };
        let known = match known.join(", ") {
            known if known.is_empty() => "it has none".into(),
            known => format!("it has {known}"),
        };
        let message = format!("there is no parameter {unknown} here, {known}");
        Err(Failure::naming("unknown_parameter", message))
    }

    fn parameters(self) -> Vec<&'static str> {
        let all = self.0["parameters"].as_array().into_iter().flatten().map(target);
        let asked = all.filter(|parameter| parameter["in"] == "query");
        asked.filter_map(|parameter| parameter["name"].as_str()).collect()
    }

    /// It shows the start of several lists, which have pages of their own.
    pub fn is_page_of_lists(self) -> bool {
        let known = self.parameters();
        known.contains(&"limit") && !known.contains(&"page")
    }

    fn answered(self) -> &'static Value {
        target(&self.0["responses"]["200"]["content"]["application/json"]["schema"])
    }

    /// Adds every required field that the answer lacks as null.
    pub fn complete(self, answer: &mut Value) {
        fill(self.answered(), answer);
    }

    pub fn check_fields(
        self,
        fields: &[Vec<&str>],
        answer: &Value,
    ) -> Result<(), Failure> {
        let schema = of_kind(self.answered(), &answer["kind"]);
        let is_known = |field: &[&str]| {
            offers(schema, field)
                || offers(schema, &[&["items"], field].concat())
                || has(answer, field)
        };
        let unknown = fields.iter().find(|field| !is_known(field));
        unknown.map_or(Ok(()), |field| Err(unknown_field(schema, field)))
    }
}

fn fill(schema: &'static Value, value: &mut Value) {
    // most values are texts and numbers, which have nothing to fill
    if value.is_object() || value.is_array() {
        fill_shapes(&shapes(schema, &value["kind"]), value);
    }
}

fn fill_shapes(shapes: &[&'static Value], value: &mut Value) {
    match value {
        Value::Array(entries) => {
            if let Some(inner) = shapes.iter().find_map(|shape| shape.get("items")) {
                fill_entries(inner, entries);
            }
            share_fields(entries);
        }
        Value::Object(fields) => {
            let required = shapes.iter().filter_map(|shape| shape["required"].as_array());
            for name in required.flatten().filter_map(Value::as_str) {
                fields.entry(name).or_insert(Value::Null);
            }
            for (name, value) in fields {
                let inner = shapes.iter().filter_map(|shape| {
                    let own = shape["properties"].get(name);
                    own.or_else(|| shape.get("additionalProperties"))
                });
                inner.for_each(|inner| fill(inner, value));
            }
        }
        _ => {}
    }
}

/// Neighbours are mostly of one kind, so their shapes are looked up once.
fn fill_entries(schema: &'static Value, entries: &mut [Value]) {
    for entries in entries.chunk_by_mut(|one, other| one["kind"] == other["kind"]) {
        let shapes = shapes(schema, &entries[0]["kind"]);
        entries.iter_mut().for_each(|entry| fill_shapes(&shapes, entry));
    }
}

/// Entries of one list have the same fields, as the columns of a table.
fn share_fields(entries: &mut [Value]) {
    let has_same = |pair: &[Value]| {
        let names = [&pair[0], &pair[1]].map(|entry| entry.as_object().map(Map::keys));
        let [one, other] = names.map(|names| names.into_iter().flatten());
        one.eq(other)
    };
    if entries.windows(2).all(has_same) {
        return;
    }
    let fields = entries.iter().filter_map(Value::as_object).flat_map(Map::keys);
    let fields: Map<String, Value> =
        fields.map(|name| (name.clone(), Value::Null)).collect();
    for entry in entries.iter_mut().filter_map(Value::as_object_mut) {
        for (name, missing) in &fields {
            entry.entry(name).or_insert(missing.clone());
        }
    }
}

/// All schemas that a value of this kind follows at once.
fn shapes(schema: &'static Value, kind: &Value) -> Vec<&'static Value> {
    let is_of_kind = |shape: &&Value| {
        let only = &shape["properties"]["kind"]["const"];
        only.is_null() || only == kind
    };
    let others = parts(schema).map(target).filter(is_of_kind);
    once(schema).chain(others.flat_map(|other| shapes(other, kind))).collect()
}

fn unknown_field(schema: &'static Value, field: &[&str]) -> Failure {
    let outer = properties(schema);
    let inner = outer.iter().find(|name| offers(schema, &[&[&name[..]], field].concat()));
    let field = field.join(".");
    let hint = match inner {
        Some(name) => format!("did you mean {name}.{field}?"),
        None => "see https://ip.tn3w.dev/docs".into(),
    };
    Failure::naming("unknown_field", format!("this answer has no field {field}, {hint}"))
}

/// Pages of different kinds share a path, only the schema of the answered kind counts.
fn of_kind(schema: &'static Value, kind: &Value) -> &'static Value {
    let pages = schema["anyOf"].as_array().into_iter().flatten().map(target);
    let mut pages = pages.filter(|page| page["properties"]["kind"]["const"] == *kind);
    pages.next().unwrap_or(schema)
}

fn target(value: &'static Value) -> &'static Value {
    let path = value["$ref"].as_str().and_then(|path| path.strip_prefix('#'));
    path.and_then(|path| DOCUMENT.pointer(path)).unwrap_or(value)
}

fn parts(schema: &'static Value) -> impl Iterator<Item = &'static Value> {
    let referred = once(target(schema)).filter(|_| schema.get("$ref").is_some());
    let choices =
        ["anyOf", "allOf"].into_iter().filter_map(|name| schema[name].as_array());
    referred.chain(choices.flatten())
}

fn offers(schema: &'static Value, field: &[&str]) -> bool {
    let Some((name, rest)) = field.split_first() else { return true };
    let property = schema["properties"].get(name);
    let other = schema.get("additionalProperties").filter(|other| other.is_object());
    let is_open = schema["type"] == "object"
        && schema.get("properties").is_none()
        && other.is_none();
    is_open
        || property.or(other).is_some_and(|inner| offers(inner, rest))
        || parts(schema).chain(schema.get("items")).any(|part| offers(part, field))
}

fn properties(schema: &'static Value) -> Vec<&'static String> {
    let own = schema["properties"].as_object().into_iter().flat_map(Map::keys);
    let inner = parts(schema).chain(schema.get("items"));
    own.chain(inner.flat_map(properties)).collect()
}

fn has(value: &Value, field: &[&str]) -> bool {
    let Some((name, rest)) = field.split_first() else { return true };
    match value {
        Value::Array(items) => items.iter().any(|item| has(item, field)),
        value => value.get(name).is_some_and(|inner| has(inner, rest)),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn call(path: &str) -> Call {
        Call::of(path, &Method::GET).unwrap()
    }

    #[test]
    fn parameters_that_do_nothing_are_refused() {
        let message = |path, query| {
            let failure = call(path).check_parameters(query).err();
            failure.map(|failure| failure.message.into_owned())
        };
        assert_eq!(message("/api/websites", "fields=id&page=1&&not=vpn&q"), Some(
            "there is no parameter q here, it has category, service, dns, mail, sender, \
             issuer, network, not, ending, page, limit, format, fields, nulls".into()
        ));
        assert_eq!(message("/api/search", "q=a%20b&kind=asn"), None);
        let none = "there is no parameter now here, it has none";
        assert_eq!(message("/ip", "now=1"), Some(none.into()));
        assert!(call("/api/{kind}/{id}").is_page_of_lists());
        assert!(!call("/api/{kind}/{id}/{list}").is_page_of_lists());
        assert!(Call::of("/ipv4", &Method::GET).is_none());
        assert!(Call::of("/ip", &Method::POST).is_none());
    }

    #[test]
    fn unknown_values_are_null_and_never_missing() {
        let mut found = json!({ "ip": "192.0.2.1", "place": { "country": {} } });
        call("/lookup/{address}").complete(&mut found);
        assert!(found.as_object().unwrap().contains_key("network"));
        assert!(found["place"].as_object().unwrap().contains_key("country_confidence"));
        assert!(found["place"]["country"].as_object().unwrap().contains_key("code"));

        let mut page = json!({ "kind": "asn", "id": "1", "facts": {}, "lists": {
            "websites": { "total": 2, "items": [{ "rank": 1 }, { "id": "a.de" }] },
        } });
        call("/api/{kind}/{id}").complete(&mut page);
        assert!(page["facts"].as_object().unwrap().contains_key("registry"));
        assert!(!page["facts"].as_object().unwrap().contains_key("registrar"));
        assert_eq!(page["lists"].as_object().unwrap().len(), 1);
        let empty = json!({
            "kind": null, "id": "a.de", "name": null, "country": null, "count": null,
            "rank": null,
        });
        assert_eq!(page["lists"]["websites"]["items"][1], empty);
    }

    #[test]
    fn every_kind_has_its_fields_filled() {
        for (kind, outer, field) in [
            ("asn", "facts", "risk"),
            ("company", "facts", "website"),
            ("domain", "facts", "rank"),
            ("overview", "facts", "built"),
            ("ip", "network", "asn"),
        ] {
            let mut page = json!({ "kind": kind, outer: {} });
            Call::describing(kind).complete(&mut page);
            assert_eq!(page[outer].get(field), Some(&Value::Null), "{kind}");
        }
        let mut network = json!({ "kind": "network" });
        Call::describing("network").complete(&mut network);
        assert_eq!(network.get("routes"), Some(&Value::Null));
    }

    #[test]
    fn fields_that_an_answer_never_has_are_refused() {
        let message = |path: &str, kind: &str, field: &str| {
            let field: Vec<&str> = field.split('.').collect();
            let answer = json!({ "kind": kind, "new": [{ "one": 1 }] });
            let failure = call(path).check_fields(&[field], &answer).err();
            failure.map(|failure| failure.message.into_owned())
        };
        let page = "/api/{kind}/{id}";
        for (path, kind, field) in [
            (page, "asn", "facts.name"),
            (page, "asn", "facts.company.id"),
            (page, "asn", "lists.websites.items.id"),
            (page, "asn", "new.one"),
            ("/lookup/{address}", "", "place.country.code"),
            ("/api/search", "", "id"),
            ("/api/shared", "", "items.shared_by.thing"),
            ("/api/network/{address}/{length}/{list}", "", "provider"),
        ] {
            assert_eq!(message(path, kind, field), None, "{path} {field}");
        }
        for (path, kind, field, hint) in [
            (page, "asn", "name", "name, did you mean facts.name?"),
            (page, "asn", "facts.founded", "facts.founded, see https://ip.tn3w.dev/docs"),
            ("/lookup/{address}", "", "asn", "asn, did you mean network.asn?"),
            ("/api/search", "", "bogus", "bogus, see https://ip.tn3w.dev/docs"),
        ] {
            let expected = format!("this answer has no field {hint}");
            assert_eq!(message(path, kind, field), Some(expected), "{path} {field}");
        }
    }
}
