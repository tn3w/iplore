// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::thread::sleep;
use std::time::Duration;

use serde::Deserialize;
use ureq::Body;
use ureq::http::{Response, StatusCode};

use super::{Error, Result};

pub const USER_AGENT: &str = concat!("iplore-rust/", env!("CARGO_PKG_VERSION"));
const MAX_RETRY_SECONDS: u64 = 30;
const LARGEST_ANSWER: u64 = 1 << 30;

#[derive(Deserialize)]
struct Details {
    error: String,
    message: String,
}

pub struct Failure {
    error: Error,
    is_temporary: bool,
    retry_after: Option<u64>,
}

pub type Attempt<T> = std::result::Result<T, Failure>;

impl From<ureq::Error> for Failure {
    fn from(error: ureq::Error) -> Failure {
        use ureq::Error::{ConnectionFailed, HostNotFound, Io, Timeout};
        let is_temporary =
            matches!(error, Io(_) | Timeout(_) | HostNotFound | ConnectionFailed);
        Failure {
            error: Error::Network(error.into_io()),
            is_temporary,
            retry_after: None,
        }
    }
}

pub type Answer = std::result::Result<Response<Body>, ureq::Error>;

pub fn send(answer: Answer) -> Attempt<String> {
    Ok(text(&mut accept(answer)?)?)
}

pub fn send_page(answer: Answer) -> Attempt<(String, Option<String>)> {
    let mut response = accept(answer)?;
    let link = response.headers().get("link").and_then(|link| link.to_str().ok());
    let next = link.and_then(|link| {
        link.strip_prefix('<')?.strip_suffix(">; rel=\"next\"").map(String::from)
    });
    Ok((text(&mut response)?, next))
}

fn text(response: &mut Response<Body>) -> std::result::Result<String, ureq::Error> {
    response.body_mut().with_config().limit(LARGEST_ANSWER).read_to_string()
}

pub fn accept(answer: Answer) -> Attempt<Response<Body>> {
    let mut response = answer?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = text(&mut response)?;
    let header = response.headers().get("retry-after");
    Err(Failure {
        error: api_error(status, &body),
        is_temporary: matches!(status.as_u16(), 429 | 502..),
        retry_after: header.and_then(|value| value.to_str().ok()?.parse().ok()),
    })
}

pub fn retry<T>(retries: u32, mut attempt: impl FnMut() -> Attempt<T>) -> Result<T> {
    let mut failures = 0;
    loop {
        let failure = match attempt() {
            Ok(value) => return Ok(value),
            Err(failure) => failure,
        };
        if failures >= retries || !failure.is_temporary {
            return Err(failure.error);
        }
        let delay = failure.retry_after.unwrap_or(2_u64.saturating_pow(failures));
        sleep(Duration::from_secs(delay.min(MAX_RETRY_SECONDS)));
        failures += 1;
    }
}

fn api_error(status: StatusCode, body: &str) -> Error {
    let details = serde_json::from_str(body).unwrap_or_else(|_| Details {
        error: "http_error".into(),
        message: status.to_string(),
    });
    Error::Api { status: status.as_u16(), code: details.error, message: details.message }
}
