use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::SystemTime,
};

use axum::{
    Json,
    body::{Body, Bytes, to_bytes},
    extract::{Query, Request, rejection::QueryRejection},
    http::{
        HeaderMap, HeaderName, HeaderValue, StatusCode,
        header::{
            CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE, ETAG, IF_NONE_MATCH, LINK,
            RETRY_AFTER,
        },
    },
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{atlas::Format, table};

const NEW_DATA_EVERY: u64 = 6 * 3600;
const NEW_DATA_IS_LOADED: u64 = 5 * 3600 + 30 * 60;
const SHORTEST: u64 = 300;
const CSV: HeaderValue = HeaderValue::from_static("text/csv; charset=utf-8");
const TEXT: HeaderValue = HeaderValue::from_static("text/plain; charset=utf-8");
const JSON: HeaderValue = HeaderValue::from_static("application/json");
const LIMIT: &str = "\"requests\";q=1000;w=10";
const WAIT_SECONDS: &str = "60";
const RATE_LIMIT_POLICY: HeaderName = HeaderName::from_static("ratelimit-policy");

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Failure {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: &'static str,
}

impl Failure {
    pub const fn new(
        status: StatusCode,
        code: &'static str,
        message: &'static str,
    ) -> Self {
        Self { status, code, message }
    }

    pub const fn invalid(code: &'static str, message: &'static str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let body = Json(json!({ "error": self.code, "message": self.message }));
        let mut response = (self.status, body).into_response();
        if self.status == StatusCode::TOO_MANY_REQUESTS {
            let wait = HeaderValue::from_static(WAIT_SECONDS);
            response.headers_mut().insert(RETRY_AFTER, wait);
        }
        response
    }
}

#[derive(Clone, Copy)]
pub enum Keep {
    UntilNewData,
    Hour,
    Minutes,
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
            Self::Hour => "public, max-age=3600".into(),
            Self::Minutes => "public, max-age=300".into(),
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
}

#[derive(Deserialize)]
struct Pages {
    next: Option<String>,
}

const NOT_A_LIST: Failure =
    Failure::invalid("not_a_list", "only answers with a list can be CSV or text");

pub async fn finish(request: Request, next: Next) -> Response {
    let wanted: Result<Query<Wanted>, QueryRejection> =
        Query::try_from_uri(request.uri());
    let Wanted { fields, format } = match wanted {
        Ok(Query(wanted)) => wanted,
        Err(rejection) => return explained(rejection.into_response()).await,
    };
    let is_table = format != Format::Json;
    let known = request.headers().get(IF_NONE_MATCH).cloned();

    let mut response = next.run(request).await;
    response.headers_mut().insert(RATE_LIMIT_POLICY, HeaderValue::from_static(LIMIT));
    let is_kept =
        response.headers().get(CACHE_CONTROL).is_some_and(|it| it != "no-store");
    if response.status().is_client_error() && !is_json(response.headers()) {
        return explained(response).await;
    }
    if response.status() != StatusCode::OK || !is_kept && fields.is_none() && !is_table {
        return response;
    }

    let (mut parts, body) = response.into_parts();
    let Ok(mut body) = to_bytes(body, usize::MAX).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    if is_json(&parts.headers)
        && let Some(next) = next_page(&body)
    {
        parts.headers.insert(LINK, next);
    }
    if let Some(fields) = fields.filter(|_| is_json(&parts.headers)) {
        body = only(&fields, &body);
        parts.headers.remove(CONTENT_LENGTH);
    }
    if is_table && is_json(&parts.headers) {
        let (table, kind) = match format {
            Format::Txt => (table::lines(&body), TEXT),
            _ => (table::from_json(&body), CSV),
        };
        let Some(table) = table else {
            return NOT_A_LIST.into_response();
        };
        body = table;
        parts.headers.insert(CONTENT_TYPE, kind);
        parts.headers.remove(CONTENT_LENGTH);
    }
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
    let message = match reason.trim() {
        "" => "this does not work here, see https://ip.tn3w.dev/docs",
        reason => reason,
    };
    let body = json!({ "error": code, "message": message }).to_string();
    parts.headers.remove(CONTENT_LENGTH);
    parts.headers.insert(CONTENT_TYPE, JSON);
    Response::from_parts(parts, body.into())
}

fn next_page(body: &[u8]) -> Option<HeaderValue> {
    let Pages { next } = serde_json::from_slice(body).ok()?;
    HeaderValue::from_str(&format!("<{}>; rel=\"next\"", next?)).ok()
}

fn is_json(headers: &HeaderMap) -> bool {
    headers.get(CONTENT_TYPE).is_some_and(|kind| kind == "application/json")
}

fn tag(body: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    body.hash(&mut hasher);
    format!("\"{:016x}\"", hasher.finish())
}

fn only(fields: &str, body: &Bytes) -> Bytes {
    let Ok(value) = serde_json::from_slice(body) else {
        return body.clone();
    };
    let fields = fields.split(',').map(|field| field.trim().split('.').collect());
    let fields: Vec<Vec<&str>> = fields.collect();
    let fields: Vec<&[&str]> = fields.iter().map(Vec::as_slice).collect();
    pick(value, &fields).to_string().into()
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
    use super::*;

    #[test]
    fn only_wanted_fields_are_left() {
        let value =
            json!([{ "a": { "b": 1, "c": 2 }, "d": [{ "e": 3, "f": 4 }], "g": 5 }]);
        let body = Bytes::from(value.to_string());
        assert_eq!(only("a.b, d.e,missing", &body), r#"[{"a":{"b":1},"d":[{"e":3}]}]"#);
        assert_eq!(only("a.b,a", &body), r#"[{"a":{"b":1,"c":2}}]"#);
    }

    #[test]
    fn answers_are_kept_until_the_next_data() {
        assert_eq!(until_new_data(0), NEW_DATA_IS_LOADED);
        assert_eq!(until_new_data(NEW_DATA_IS_LOADED), NEW_DATA_EVERY);
        let last_second = 10 * NEW_DATA_EVERY + NEW_DATA_IS_LOADED - 1;
        assert_eq!(until_new_data(last_second), SHORTEST);
    }
}
