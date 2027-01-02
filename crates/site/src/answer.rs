// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    borrow::Cow,
    hash::{DefaultHasher, Hash, Hasher},
    time::SystemTime,
};

use axum::{
    BoxError, Json,
    body::{Body, Bytes, to_bytes},
    extract::{MatchedPath, Query, Request, rejection::QueryRejection},
    http::{
        Extensions, HeaderMap, HeaderName, HeaderValue, StatusCode,
        header::{
            CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE, ETAG, IF_NONE_MATCH, LINK,
            RETRY_AFTER,
        },
    },
    middleware::Next,
    response::{IntoResponse, Response},
};
use futures_util::{StreamExt, TryStreamExt, stream};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{
    atlas::{Format, PAGE},
    contract::Call,
    table,
};

const NEW_DATA_EVERY: u64 = 3600;
const NEW_DATA_IS_LOADED: u64 = 20 * 60;
const SHORTEST: u64 = 300;
const CSV: HeaderValue = HeaderValue::from_static("text/csv; charset=utf-8");
const TEXT: HeaderValue = HeaderValue::from_static("text/plain; charset=utf-8");
const JSON: HeaderValue = HeaderValue::from_static("application/json");
const LIMIT: &str = "\"requests\";q=1000;w=10";
const WAIT_SECONDS: &str = "60";
const RATE_LIMIT_POLICY: HeaderName = HeaderName::from_static("ratelimit-policy");

pub const OF_VISITOR: &str = "other_address_type";

#[derive(Clone, PartialEq, Debug)]
pub struct Failure {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: Cow<'static, str>,
}

impl Failure {
    pub const fn new(
        status: StatusCode,
        code: &'static str,
        message: &'static str,
    ) -> Self {
        Self { status, code, message: Cow::Borrowed(message) }
    }

    pub const fn invalid(code: &'static str, message: &'static str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    pub fn naming(code: &'static str, message: String) -> Self {
        Self { status: StatusCode::BAD_REQUEST, code, message: message.into() }
    }

    /// One of many asked at once, the others still have their answers.
    pub fn of_entry(self, query: &str) -> Value {
        json!({ "query": query, "error": self.code, "message": self.message })
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let body = Json(json!({ "error": self.code, "message": self.message }));
        let mut response = (self.status, body).into_response();
        let is_about_path =
            matches!(self.status, StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND)
                && self.code != OF_VISITOR;
        if is_about_path {
            response.headers_mut().extend(Keep::Minutes.header().map(|(name, value)| {
                (name, HeaderValue::from_str(&value).expect("plain text"))
            }));
        }
        if self.status == StatusCode::TOO_MANY_REQUESTS {
            let wait = HeaderValue::from_static(WAIT_SECONDS);
            response.headers_mut().insert(RETRY_AFTER, wait);
        }
        response
    }
}

/// Stays data until `finish` has shaped it, so nothing is written and read twice.
pub struct Answered(pub Value);

impl IntoResponse for Answered {
    fn into_response(self) -> Response {
        let mut response = [(CONTENT_TYPE, JSON)].into_response();
        response.extensions_mut().insert(self.0);
        response
    }
}

#[derive(Clone, Copy)]
pub enum Keep {
    UntilNewData,
    Days,
    Hour,
    Minutes,
    Seconds(u64),
    /// Caches ask each time whether it is still the same.
    Checked,
    Never,
}

impl Keep {
    pub fn header(self) -> [(HeaderName, String); 1] {
        let value = match self {
            Self::UntilNewData => {
                let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
                let seconds = until_new_data(now.unwrap_or_default().as_secs());
                format!("public, max-age={}, s-maxage={seconds}", seconds.min(3600))
            }
            Self::Days => "public, max-age=86400, s-maxage=604800".into(),
            Self::Hour => "public, max-age=3600".into(),
            Self::Minutes => "public, max-age=300".into(),
            Self::Seconds(seconds) => format!("public, max-age={seconds}"),
            Self::Checked => "public, no-cache".into(),
            Self::Never => "no-store".into(),
        };
        [(CACHE_CONTROL, value)]
    }
}

fn until_new_data(now: u64) -> u64 {
    let passed = (now + NEW_DATA_EVERY - NEW_DATA_IS_LOADED) % NEW_DATA_EVERY;
    (NEW_DATA_EVERY - passed).max(SHORTEST)
}

#[derive(Deserialize)]
struct Wanted {
    fields: Option<String>,
    #[serde(default)]
    format: Format,
    page: Option<String>,
    limit: Option<String>,
    lists: Option<bool>,
    nulls: Option<bool>,
}

const NOT_A_LIST: Failure =
    Failure::invalid("not_a_list", "only answers with a list can be CSV or text");

const NO_FIELDS: Failure = Failure::invalid(
    "invalid_request",
    "fields names at least one field, such as network.asn",
);

const NO_SUCH_LIMIT: Failure =
    Failure::invalid("invalid_request", "limit is a whole number from 1 to 50 here");

pub async fn finish(request: Request, next: Next) -> Response {
    let wanted: Result<Query<Wanted>, QueryRejection> =
        Query::try_from_uri(request.uri());
    let Wanted { fields, format, page, limit, lists, nulls } = match wanted {
        Ok(Query(wanted)) => wanted,
        Err(rejection) => return explained(rejection.into_response()).await,
    };
    let is_table = format != Format::Json;
    let is_whole = format == Format::Txt && page.is_none() && limit.is_none();
    let path = request.extensions().get::<MatchedPath>();
    let call = path.and_then(|path| Call::of(path.as_str(), request.method()));
    let query = request.uri().query().unwrap_or_default();
    if let Some(Err(failure)) = call.map(|call| call.check_parameters(query)) {
        return failure.into_response();
    }
    let shown = limit.as_deref().filter(|_| call.is_some_and(Call::is_page_of_lists));
    let Ok(shown) = shown.map(entries_of_lists).transpose() else {
        return NO_SUCH_LIMIT.into_response();
    };
    let known = request.headers().get(IF_NONE_MATCH).cloned();
    let more = is_whole.then(|| (next.clone(), request.extensions().clone()));

    let mut response = next.run(request).await;
    response.headers_mut().insert(RATE_LIMIT_POLICY, HeaderValue::from_static(LIMIT));
    let is_kept =
        response.headers().get(CACHE_CONTROL).is_some_and(|it| it != "no-store");
    if response.status().is_client_error() && !is_json(response.headers()) {
        return explained(response).await;
    }
    let found = response.extensions_mut().remove::<Value>();
    if response.status() != StatusCode::OK || !is_kept && found.is_none() {
        return response;
    }

    let (mut parts, body) = response.into_parts();
    let Ok(mut body) = to_bytes(body, usize::MAX).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let mut next_page = None;
    if let Some(mut found) = found {
        parts.headers.remove(CONTENT_LENGTH);
        next_page = path_of_next(&found);
        if let Some(call) = call.filter(|_| !is_table) {
            call.complete(&mut found);
        }
        if lists == Some(false) {
            remove_lists(&mut found);
        }
        if let Some(shown) = shown {
            shorten_lists(&mut found, shown);
        }
        if let Some(fields) = &fields {
            found = match only(fields, found, call) {
                Ok(picked) => picked,
                Err(failure) => return failure.into_response(),
            };
        }
        if nulls == Some(false) {
            remove_nulls(&mut found);
        }
        let (content, kind) = match format {
            Format::Json => (Some(found.to_string().into()), JSON),
            Format::Txt => (table::lines(&found), TEXT),
            Format::Csv => (table::from_json(&found, fields.as_deref()), CSV),
        };
        let Some(content) = content else {
            return NOT_A_LIST.into_response();
        };
        body = content;
        parts.headers.insert(CONTENT_TYPE, kind);
    }
    if let (Some(path), Some((next, extensions))) = (&next_page, more) {
        let body = with_other_pages(body, path.clone(), next, extensions);
        return Response::from_parts(parts, body);
    }
    let link =
        next_page.map(|path| HeaderValue::from_str(&format!("<{path}>; rel=\"next\"")));
    parts.headers.extend(link.and_then(Result::ok).map(|link| (LINK, link)));
    if !is_kept {
        return Response::from_parts(parts, Body::from(body));
    }

    let tag = tag(&body);
    let is_known = known.is_some_and(|known| {
        known.to_str().is_ok_and(|known| known == "*" || known.contains(&tag))
    });
    parts.headers.extend(HeaderValue::from_str(&tag).map(|tag| (ETAG, tag)));
    if is_known {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(CONTENT_LENGTH);
        return Response::from_parts(parts, Body::empty());
    }
    Response::from_parts(parts, Body::from(body))
}

async fn explained(response: Response) -> Response {
    let (mut parts, body) = response.into_parts();
    let code = match parts.status {
        StatusCode::METHOD_NOT_ALLOWED => "method_not_allowed",
        StatusCode::PAYLOAD_TOO_LARGE => "too_large",
        _ => "invalid_request",
    };
    let body = to_bytes(body, usize::MAX).await.unwrap_or_default();
    let reason = String::from_utf8_lossy(&body);
    let message = message_for(code, reason.trim());
    let body = json!({ "error": code, "message": message }).to_string();
    parts.headers.remove(CONTENT_LENGTH);
    parts.headers.insert(CONTENT_TYPE, JSON);
    Response::from_parts(parts, body.into())
}

/// The parser names types of Rust, which help nobody who asks.
fn message_for(code: &str, reason: &str) -> String {
    let quoted = reason.split('`').nth(1).unwrap_or_default();
    let query = reason.strip_prefix("Failed to deserialize query string: ");
    let parameter = query.and_then(|query| Some(query.split_once(": ")?.0));
    match (code, parameter) {
        ("too_large", _) => "the text is too large, see https://ip.tn3w.dev/docs".into(),
        (_, Some("page")) => "page is a whole number, the first page is 0".into(),
        (_, Some("limit")) => "limit is a whole number from 1 to 1000".into(),
        (_, Some("lists")) => "lists is true or false".into(),
        (_, Some("nulls")) => "nulls is true or false".into(),
        (_, Some("format")) => "format is json, csv or txt".into(),
        _ if reason.contains("unknown field") => format!("there is no option {quoted}"),
        _ if reason.contains("duplicate field") => format!("{quoted} is there twice"),
        (_, Some(parameter)) => format!("{parameter} has a value that is not offered"),
        _ if reason.is_empty() || query.is_some() => {
            "this does not work here, see https://ip.tn3w.dev/docs".into()
        }
        _ => reason.into(),
    }
}

fn is_list(value: &Value) -> bool {
    has(value, "items") && has(value, "total")
}

fn entries_of_lists(limit: &str) -> Result<usize, ()> {
    let limit = limit.parse().map_err(|_| ())?;
    (1..=PAGE).contains(&limit).then_some(limit).ok_or(())
}

fn shorten_lists(value: &mut Value, limit: usize) {
    match value {
        Value::Array(entries) => {
            entries.iter_mut().for_each(|entry| shorten_lists(entry, limit));
        }
        Value::Object(fields) => {
            if let Some(Value::Array(items)) = fields.get_mut("items") {
                return items.truncate(limit);
            }
            fields.values_mut().for_each(|field| shorten_lists(field, limit));
        }
        _ => {}
    }
}

/// Those of addresses and networks are next to their facts and inside of routes.
fn remove_lists(value: &mut Value) {
    match value {
        Value::Array(entries) => entries.iter_mut().for_each(remove_lists),
        Value::Object(fields) => {
            fields.retain(|name, field| name != "lists" && !is_list(field));
            fields.values_mut().for_each(remove_lists);
        }
        _ => {}
    }
}

fn remove_nulls(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(remove_nulls),
        Value::Object(fields) => {
            fields.retain(|_, field| !field.is_null());
            fields.values_mut().for_each(remove_nulls);
        }
        _ => {}
    }
}

fn with_other_pages(
    first: Bytes,
    path: String,
    next: Next,
    extensions: Extensions,
) -> Body {
    let others = stream::try_unfold(Some(path), move |path| {
        let (next, extensions) = (next.clone(), extensions.clone());
        async move {
            let Some(path) = path else { return Ok(None) };
            let mut request = Request::get(path).body(Body::empty())?;
            *request.extensions_mut() = extensions;
            let found = next.run(request).await.extensions_mut().remove::<Value>();
            let found = found.ok_or("a page is missing")?;
            let lines = table::lines(&found).ok_or("a page is missing")?;
            Ok::<_, BoxError>(Some((lines, path_of_next(&found))))
        }
    });
    Body::from_stream(stream::iter([Ok(first)]).chain(others.into_stream()))
}

fn path_of_next(found: &Value) -> Option<String> {
    found["next"].as_str().map(String::from)
}

fn is_json(headers: &HeaderMap) -> bool {
    headers.get(CONTENT_TYPE).is_some_and(|kind| kind == "application/json")
}

fn tag(body: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    body.hash(&mut hasher);
    format!("\"{:016x}\"", hasher.finish())
}

fn only(fields: &str, value: Value, call: Option<Call>) -> Result<Value, Failure> {
    let fields = fields.split(',').map(str::trim).filter(|field| !field.is_empty());
    let fields: Vec<Vec<&str>> = fields.map(|field| field.split('.').collect()).collect();
    if fields.is_empty() {
        return Err(NO_FIELDS);
    }
    if let Some(call) = call {
        call.check_fields(&fields, &value)?;
    }

    let fields: Vec<Vec<&str>> =
        fields.into_iter().flat_map(|field| with_entries(&value, field)).collect();
    let fields: Vec<&[&str]> = fields.iter().map(Vec::as_slice).collect();
    Ok(pick(value, &fields))
}

/// A field of an answer with a list also means that field of every entry.
fn with_entries<'a>(value: &Value, field: Vec<&'a str>) -> Vec<Vec<&'a str>> {
    let entries = value["items"].as_array();
    let in_entries = entries.is_some_and(|it| it.iter().any(|it| has(it, field[0])));
    let is_own = entries.is_none() || has(value, field[0]);
    let entry = [&["items"], &field[..]].concat();
    let found = [(is_own, field), (entries.is_some() && (in_entries || !is_own), entry)];
    found.into_iter().filter(|(is_there, _)| *is_there).map(|(_, field)| field).collect()
}

fn has(value: &Value, name: &str) -> bool {
    value.get(name).is_some()
}

fn pick(value: Value, fields: &[&[&str]]) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(|it| pick(it, fields)).collect(),
        Value::Object(object) => {
            let picked = object.into_iter().filter_map(|(name, value)| {
                let inside = fields.iter().filter_map(|field| {
                    let (first, rest) = field.split_first()?;
                    (*first == name).then_some(rest)
                });
                let inside: Vec<&[&str]> = inside.collect();
                let is_whole = inside.iter().any(|rest| rest.is_empty());
                let is_wanted = !inside.is_empty();
                is_wanted
                    .then(|| (name, if is_whole { value } else { pick(value, &inside) }))
            });
            picked.collect::<Map<_, _>>().into()
        }
        value => value,
    }
}

#[cfg(test)]
mod tests {
    use axum::{Router, middleware::from_fn, routing::get};
    use std::collections::HashMap;
    use tower::ServiceExt;

    use super::*;

    async fn list(Query(query): Query<HashMap<String, String>>) -> Response {
        let page = query.get("page").map_or("0", String::as_str);
        let next = match page {
            "0" if query.contains_key("broken") => Some("/list?page=missing"),
            "0" => Some("/list?page=1"),
            "1" => Some("/list?page=2"),
            "missing" => return StatusCode::NOT_FOUND.into_response(),
            _ => None,
        };
        let body = json!({ "items": [{ "id": page }], "next": next });
        (Keep::UntilNewData.header(), Answered(body)).into_response()
    }

    #[test]
    fn limits_of_pages_shorten_every_list() {
        let page = |items: &[u32]| {
            let list = json!({ "total": 3, "items": items });
            json!({ "routes": [{ "websites": list }, {}], "lists": { "peers": list } })
        };
        let (mut page, expected) = (page(&[1, 2, 3]), page(&[1, 2]));
        shorten_lists(&mut page, 2);
        assert_eq!(page, expected);
        let is_valid = |limit| entries_of_lists(limit).is_ok();
        assert!(is_valid("1") && is_valid("50"));
        assert!(!is_valid("0") && !is_valid("51") && !is_valid("ten"));
    }

    #[test]
    fn pages_without_lists_have_none_inside_of_routes() {
        let list = json!({ "total": 1, "items": [1] });
        let mut page = json!({
            "routes": [{ "asn": 1, "websites": list }], "names": list, "lists": {}
        });
        remove_lists(&mut page);
        assert_eq!(page, json!({ "routes": [{ "asn": 1 }] }));
    }

    #[tokio::test]
    async fn nulls_can_be_left_out() {
        let mut found = json!({ "a": null, "b": [{ "c": null, "d": 0 }], "e": "" });
        remove_nulls(&mut found);
        assert_eq!(found, json!({ "b": [{ "d": 0 }], "e": "" }));
        let body = to_bytes(ask("page=2&nulls=false").await.into_body(), 99).await;
        assert_eq!(body.unwrap(), r#"{"items":[{"id":"2"}]}"#);
        assert_eq!(ask("nulls=no").await.status(), StatusCode::BAD_REQUEST);
    }

    async fn ask(query: &str) -> Response {
        let router = Router::new().route("/list", get(list)).layer(from_fn(finish));
        let request = Request::get(format!("/list?{query}")).body(Body::empty());
        router.oneshot(request.unwrap()).await.unwrap()
    }

    #[tokio::test]
    async fn text_holds_every_page() {
        let response = ask("format=txt").await;
        assert!(!response.headers().contains_key(LINK));
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(body, "0\n1\n2\n");
    }

    #[tokio::test]
    async fn single_pages_name_the_next_one() {
        for query in ["format=txt&page=0", "format=csv", ""] {
            assert_eq!(ask(query).await.headers()[LINK], "</list?page=1>; rel=\"next\"");
        }
    }

    #[tokio::test]
    async fn text_breaks_off_if_a_page_is_missing() {
        let body = ask("format=txt&broken=1").await.into_body();
        assert!(to_bytes(body, usize::MAX).await.is_err());
    }

    #[test]
    fn only_wanted_fields_are_left() {
        let value =
            json!([{ "a": { "b": 1, "c": 2 }, "d": [{ "e": 3, "f": 4 }], "g": 5 }]);
        let left = |fields| only(fields, value.clone(), None).unwrap().to_string();
        assert_eq!(left("a.b, d.e,network.asn"), r#"[{"a":{"b":1},"d":[{"e":3}]}]"#);
        assert_eq!(left("a.b,a,"), r#"[{"a":{"b":1,"c":2}}]"#);
        assert_eq!(only(" ,", value.clone(), None), Err(NO_FIELDS));
    }

    #[test]
    fn fields_of_a_list_are_those_of_its_entries() {
        let entry = json!({ "id": "a", "network": { "id": "1", "name": "One" } });
        let list = json!({ "id": "x", "total": 1, "items": [entry] });
        let left = |fields| only(fields, list.clone(), None).unwrap().to_string();
        assert_eq!(left("network.id"), r#"{"items":[{"network":{"id":"1"}}]}"#);
        assert_eq!(left("items.id"), r#"{"items":[{"id":"a"}]}"#);
        assert_eq!(left("id"), r#"{"id":"x","items":[{"id":"a"}]}"#);
        assert_eq!(left("total"), r#"{"total":1}"#);
        let empty = only("name", json!({ "total": 0, "items": [] }), None).unwrap();
        assert_eq!(empty, json!({ "items": [] }));
    }

    #[test]
    fn mistakes_are_explained_without_the_parser() {
        let start = "Failed to deserialize query string: ";
        for (reason, message) in [
            ("page: invalid digit found", "page is a whole number, the first page is 0"),
            ("format: unknown variant `xml`", "format is json, csv or txt"),
            ("style: unknown variant `x`", "style has a value that is not offered"),
            ("unknown field `x`, expected `q`", "there is no option x"),
            ("duplicate field `q`", "q is there twice"),
        ] {
            let reason = format!("{start}{reason}");
            assert_eq!(message_for("invalid_request", &reason), message);
        }
    }

    #[test]
    fn answers_are_kept_until_the_next_data() {
        assert_eq!(until_new_data(0), NEW_DATA_IS_LOADED);
        assert_eq!(until_new_data(NEW_DATA_IS_LOADED), NEW_DATA_EVERY);
        let last_second = 10 * NEW_DATA_EVERY + NEW_DATA_IS_LOADED - 1;
        assert_eq!(until_new_data(last_second), SHORTEST);
    }

    #[test]
    fn only_errors_about_the_path_are_cached() {
        for (status, code, is_cached) in [
            (StatusCode::NOT_FOUND, "unknown", true),
            (StatusCode::BAD_REQUEST, "invalid_address", true),
            (StatusCode::NOT_FOUND, OF_VISITOR, false),
            (StatusCode::SERVICE_UNAVAILABLE, "no_answer", false),
            (StatusCode::TOO_MANY_REQUESTS, "too_many_live_questions", false),
        ] {
            let response = Failure::new(status, code, "").into_response();
            let cached = response.headers().contains_key(CACHE_CONTROL);
            assert_eq!(cached, is_cached, "{status} {code}");
        }
    }
}
