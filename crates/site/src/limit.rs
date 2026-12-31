// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{LazyLock, Mutex},
    time::SystemTime,
};

use axum::{
    extract::Request,
    http::{
        HeaderMap, HeaderName, HeaderValue, StatusCode,
        header::{CACHE_CONTROL, RETRY_AFTER},
    },
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::{
    answer::Failure,
    live::{VISITOR, household},
    visitor_of,
};

// Cloudflare blocks all paths from 1,000 on, in plain text that scripts cannot read
const MOST: usize = 900;
const SECONDS: u64 = 10;
const POLICY: &str = "\"requests\";q=900;w=10";
const TOO_MANY: Failure = Failure::new(
    StatusCode::TOO_MANY_REQUESTS,
    "too_many_requests",
    "at most 900 requests in 10 seconds, wait as long as Retry-After says",
);

#[derive(Default)]
struct Window {
    number: u64,
    asked: HashMap<IpAddr, usize>,
}

impl Window {
    /// How many requests are left, or nothing if this one is too many.
    fn left(&mut self, number: u64, visitor: IpAddr) -> Option<usize> {
        if self.number != number {
            *self = Self { number, ..Self::default() };
        }
        let asked = self.asked.entry(visitor).or_default();
        *asked += 1;
        MOST.checked_sub(*asked)
    }
}

static WINDOW: LazyLock<Mutex<Window>> = LazyLock::new(Mutex::default);

pub async fn count_visitor(request: Request, next: Next) -> Response {
    let Some(visitor) = visitor_of(request.extensions()) else {
        return next.run(request).await;
    };
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.unwrap_or_default().as_secs();
    let left = WINDOW.lock().unwrap().left(now / SECONDS, household(visitor));
    let wait = SECONDS - now % SECONDS;

    let mut response = match left {
        Some(_) => VISITOR.scope(Some(visitor), next.run(request)).await,
        None => TOO_MANY.into_response(),
    };
    let headers = response.headers_mut();
    if left.is_none() {
        headers.insert(RETRY_AFTER, wait.into());
    }
    tell(headers, left.unwrap_or_default(), wait);
    response
}

fn tell(headers: &mut HeaderMap, left: usize, wait: u64) {
    let policy = HeaderName::from_static("ratelimit-policy");
    headers.insert(policy, HeaderValue::from_static(POLICY));
    // a kept answer would tell the next visitor the count of this one
    let is_kept = headers.get(CACHE_CONTROL).is_some_and(|it| it != "no-store");
    if !is_kept {
        let count = format!("\"requests\";r={left};t={wait}");
        let count = HeaderValue::from_str(&count).expect("plain text");
        headers.insert(HeaderName::from_static("ratelimit"), count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_visitor_has_a_count_that_starts_again() {
        let [one, two] = ["192.0.2.1", "192.0.2.2"].map(|it| it.parse().unwrap());
        let mut window = Window::default();
        assert_eq!(window.left(7, one), Some(MOST - 1));
        for _ in 2..MOST {
            window.left(7, one);
        }
        assert_eq!(window.left(7, one), Some(0));
        assert_eq!(window.left(7, one), None);
        assert_eq!(window.left(7, two), Some(MOST - 1));
        assert_eq!(window.left(8, one), Some(MOST - 1));
    }

    #[test]
    fn only_answers_that_nobody_keeps_tell_the_count() {
        for (kept, is_told) in
            [(None, true), (Some("no-store"), true), (Some("public"), false)]
        {
            let mut headers = HeaderMap::new();
            if let Some(kept) = kept {
                headers.insert(CACHE_CONTROL, HeaderValue::from_static(kept));
            }
            tell(&mut headers, 5, 3);
            assert_eq!(headers.contains_key("ratelimit"), is_told, "{kept:?}");
            assert_eq!(headers["ratelimit-policy"], POLICY);
        }
    }
}
