// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

//! Asks the free API of [ip.tn3w.dev](https://ip.tn3w.dev), which needs no key.

mod error;
mod http;
mod models;

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use httpdate::{fmt_http_date, parse_http_date};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use ureq::{Agent, config::AutoHeaderValue};

pub use error::Error;
use http::{Attempt, USER_AGENT, accept, send, send_page};
pub use models::*;

pub type Result<T> = std::result::Result<T, Error>;

const BASE_URL: &str = "https://ip.tn3w.dev";
const MIRROR_URL: &str = "https://github.com/tn3w/iplore/releases/latest/download";
const NOT_MODIFIED: u16 = 304;
const MOST_AT_ONCE: usize = 1000;
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
struct Items<Entry> {
    items: Vec<Entry>,
}

/// What the websites of [`Client::websites`] must have. Several values are separated
/// by commas and all of them must match.
#[derive(Clone, Copy, Debug, Default)]
pub struct Websites<'a> {
    /// Like `ipv6` or `strict_senders`.
    pub category: &'a str,
    /// Services the website proved its domain to, like `openai`.
    pub service: &'a str,
    /// Domain of the company that runs the name servers.
    pub dns: &'a str,
    /// Domain of the company that receives the mail.
    pub mail: &'a str,
    /// Domain of a company that may send mail for the website.
    pub sender: &'a str,
    /// Domain of a certificate authority that may issue for the website.
    pub issuer: &'a str,
    /// AS number of a network the website is in, like `13335`.
    pub network: &'a str,
    /// Categories to leave out.
    pub not: &'a str,
    /// Last part of the name, like `de`.
    pub ending: &'a str,
    /// The first is 0.
    pub page: u32,
    /// Entries of a page, at most 1,000. 0 means 50.
    pub limit: u32,
}

/// What the networks of [`Client::networks`] must have, separated by commas.
#[derive(Clone, Copy, Debug, Default)]
pub struct Networks<'a> {
    /// Like `hosting` or `tier_1`. All of them must match.
    pub category: &'a str,
    /// Two-letter codes. One of them must match.
    pub country: &'a str,
    /// Categories to leave out.
    pub not: &'a str,
    /// The first is 0.
    pub page: u32,
    /// Entries of a page, at most 1,000. 0 means 50.
    pub limit: u32,
}

/// What the companies of [`Client::companies`] must have.
pub type Companies<'a> = Networks<'a>;

/// Asks the API and blocks until it answers. Cheap to clone, and clones share their
/// connections.
#[derive(Clone, Debug)]
pub struct Client {
    agent: Agent,
    base_url: String,
    mirror_url: String,
    retries: u32,
}

impl Default for Client {
    fn default() -> Self {
        Client {
            agent: agent(TIMEOUT, USER_AGENT),
            base_url: BASE_URL.into(),
            mirror_url: MIRROR_URL.into(),
            retries: 2,
        }
    }
}

impl Client {
    /// A client with a timeout of 10 seconds and 2 retries.
    pub fn new() -> Self {
        Client::default()
    }

    pub fn with_base_url(self, base_url: &str) -> Self {
        Client { base_url: base_url.trim_end_matches('/').into(), ..self }
    }

    /// Where [`Client::download`] finds the files if the server fails.
    pub fn with_mirror_url(self, mirror_url: &str) -> Self {
        Client { mirror_url: mirror_url.trim_end_matches('/').into(), ..self }
    }

    /// The time one attempt may take.
    pub fn with_timeout(self, timeout: Duration) -> Self {
        let user_agent = self.agent.config().user_agent().clone();
        Client { agent: agent(timeout, user_agent), ..self }
    }

    /// Name and contact of your program, such as `my-app/1.0 (+https://example.com)`.
    pub fn with_user_agent(self, user_agent: &str) -> Self {
        let timeout = self.agent.config().timeouts().global.unwrap_or(TIMEOUT);
        Client { agent: agent(timeout, user_agent), ..self }
    }

    /// Extra attempts after rate limits, outages and network failures.
    pub fn with_retries(self, retries: u32) -> Self {
        Client { retries, ..self }
    }

    /// Place, network, abuse and reverse DNS names of an address.
    pub fn lookup(&self, address: &str) -> Result<Lookup> {
        self.get(&["lookup", address], &[])
    }

    /// What [`Client::lookup`] tells about the address this client connects from.
    pub fn my_lookup(&self) -> Result<Lookup> {
        self.get(&["lookup"], &[])
    }

    /// Two-letter country code of an address, empty if it is unknown.
    pub fn country(&self, address: &str) -> Result<String> {
        self.text(&["country", address])
    }

    /// Reverse DNS names of an address.
    pub fn ptr(&self, address: &str) -> Result<Vec<String>> {
        self.lines(&["ptr", address])
    }

    /// The address this client connects from.
    pub fn my_address(&self) -> Result<String> {
        self.text(&["ip"])
    }

    /// Finds networks, companies, places, services and websites by their name. An
    /// address, AS number, domain, URL or email address is recognized and comes first.
    pub fn search(&self, name: &str) -> Result<Vec<Link>> {
        let found: Items<Link> = self.get(&["api", "search"], &[("q", name)])?;
        Ok(found.items)
    }

    /// Main facts of any number of things of any kind, in the same order, sent 1,000 at a
    /// time.
    pub fn batch(&self, things: &[&str]) -> Result<Vec<BatchEntry>> {
        let mut answers = Vec::with_capacity(things.len());
        for part in things.chunks(MOST_AT_ONCE) {
            let answer: Items<BatchEntry> =
                self.post(&["api", "batch"], &json!(part).to_string())?;
            answers.extend(answer.items);
        }
        Ok(answers)
    }

    /// What 2 to 10 things have in common.
    pub fn shared(&self, things: &[&str]) -> Result<Shared> {
        self.get(&["api", "shared"], &[("q", &things.join(","))])
    }

    /// Websites that match all filters, the most popular first.
    pub fn websites(&self, filters: Websites<'_>) -> Result<ListPage> {
        let limit = given(filters.limit);
        let query = [
            ("category", filters.category),
            ("service", filters.service),
            ("dns", filters.dns),
            ("mail", filters.mail),
            ("sender", filters.sender),
            ("issuer", filters.issuer),
            ("network", filters.network),
            ("not", filters.not),
            ("ending", filters.ending),
            ("page", &filters.page.to_string()),
            ("limit", &limit),
        ];
        self.get(&["api", "websites"], &query)
    }

    /// Networks that match all filters, the largest first.
    pub fn networks(&self, filters: Networks<'_>) -> Result<ListPage> {
        self.members("networks", filters)
    }

    /// Companies that match all filters, those with the most addresses first.
    pub fn companies(&self, filters: Companies<'_>) -> Result<ListPage> {
        self.members("companies", filters)
    }

    fn members(&self, kind: &str, filters: Networks<'_>) -> Result<ListPage> {
        let limit = given(filters.limit);
        let query = [
            ("category", filters.category),
            ("country", filters.country),
            ("not", filters.not),
            ("page", &filters.page.to_string()),
            ("limit", &limit),
        ];
        self.get(&["api", kind], &query)
    }

    /// Estimates how data gets from one network to another.
    pub fn path(&self, from: &str, to: &str) -> Result<NetworkPath> {
        self.get(&["api", "path"], &[("q", &format!("{from},{to}"))])
    }

    /// Sums up who the addresses in a text of up to 1 MB are, such as a server log.
    pub fn summary(&self, text: &str) -> Result<Summary> {
        self.post(&["api", "summary"], text)
    }

    /// Where to report a phishing, scam or malware website.
    pub fn report(&self, website: &str) -> Result<Report> {
        self.get(&["api", "report"], &[("q", website)])
    }

    /// Counts and rankings of all data.
    pub fn overview(&self) -> Result<Page> {
        self.get(&["api", "overview"], &[])
    }

    /// Age, license and accuracy of the data.
    pub fn sources(&self) -> Result<Sources> {
        self.get(&["api", "sources"], &[])
    }

    /// An address with its routes, registrations, clouds, relays and websites.
    pub fn address(&self, address: &str) -> Result<AddressPage> {
        self.get(&["api", "ip", address], &[])
    }

    /// Which public blocklists list an IPv4 address right now.
    pub fn listings(&self, address: &str) -> Result<Listings> {
        self.get(&["api", "ip", address, "detection"], &[])
    }

    /// A block of addresses, such as `1.1.1.0` with the length 24.
    pub fn network(&self, address: &str, length: u8) -> Result<NetworkPage> {
        self.get(&["api", "network", address, &length.to_string()], &[])
    }

    /// Hosting, DNS, mail, services and popularity of a domain.
    pub fn domain(&self, name: &str) -> Result<Page> {
        self.page("domain", name)
    }

    /// Who registered a domain, asked right now.
    pub fn registration(&self, name: &str) -> Result<Registration> {
        self.get(&["api", "domain", name, "registration"], &[])
    }

    /// How many security filters block a domain right now.
    pub fn detection(&self, name: &str) -> Result<Detection> {
        self.get(&["api", "domain", name, "detection"], &[])
    }

    /// Existing names that can be mistaken for a domain.
    pub fn similar(&self, name: &str) -> Result<SimilarDomains> {
        self.get(&["api", "domain", name, "similar"], &[])
    }

    /// Checks the DNS and mail settings of a domain right now.
    pub fn check(&self, name: &str) -> Result<DomainCheck> {
        self.get(&["api", "domain", name, "check"], &[])
    }

    /// Whether an email domain is disposable, with its mail servers, SPF and DMARC asked
    /// right now. Of an address only the part after the @ is sent.
    pub fn check_email(&self, address: &str) -> Result<EmailCheck> {
        self.get(&["api", "email", domain_of(address)], &[])
    }

    /// Whether any number of email domains or addresses are disposable, in the same order
    /// and without asking DNS. Only the parts after the @ are sent, 1,000 at a time.
    pub fn check_emails(&self, addresses: &[&str]) -> Result<Vec<EmailDomain>> {
        let mut answers = Vec::with_capacity(addresses.len());
        for part in addresses.chunks(MOST_AT_ONCE) {
            let domains: Vec<&str> = part.iter().map(|it| domain_of(it)).collect();
            let answer: Items<EmailDomain> =
                self.post(&["api", "email"], &json!(domains).to_string())?;
            answers.extend(answer.items);
        }
        Ok(answers)
    }

    /// DNS records of a host name, asked right now.
    pub fn dns(&self, host: &str) -> Result<DnsRecords> {
        self.get(&["api", "dns", host], &[])
    }

    /// Anything a [`Link`] leads to, by its `kind` and `id`.
    pub fn page(&self, kind: &str, id: &str) -> Result<Page> {
        self.get(&["api", kind, id], &[])
    }

    /// Entries of a list of a [`Page`], at most 1,000. The first page is 0, and a limit
    /// of 0 means 50.
    pub fn entries(
        &self,
        kind: &str,
        id: &str,
        list: &str,
        page: u32,
        limit: u32,
    ) -> Result<ListPage> {
        let query = [("page", &page.to_string()[..]), ("limit", &given(limit))];
        self.get(&["api", kind, id, list], &query)
    }

    /// Ids of all entries of a list, such as all `prefixes` of the kind `asn`, all
    /// `addresses` of a `domain` or all `websites` of a `network` like `1.1.1.0/24`.
    pub fn entry_ids(&self, kind: &str, id: &str, list: &str) -> Result<Vec<String>> {
        let path = match id.split_once('/') {
            Some((address, length)) if kind == "network" => {
                self.address_of(&["api", kind, address, length, list])
            }
            _ => self.address_of(&["api", kind, id, list]),
        };

        let mut ids = Vec::new();
        let mut next = Some(format!("{path}?format=txt"));
        while let Some(address) = next {
            let request = || send_page(self.agent.get(&address).call());
            let (text, following) = http::retry(self.retries, request)?;
            ids.extend(text.lines().map(String::from));
            next = following.map(|path| format!("{}{path}", self.base_url));
        }
        Ok(ids)
    }

    /// Every entry of a list, asking for its next pages when they are needed.
    pub fn items(&self, first: ListPage) -> impl Iterator<Item = Result<Link>> + '_ {
        let ListPage { items, mut next, .. } = first;
        let mut items = items.into_iter();
        std::iter::from_fn(move || {
            loop {
                if let Some(item) = items.next() {
                    return Some(Ok(item));
                }
                match self.page_at(&next.take()?) {
                    Ok(page) => (items, next) = (page.items.into_iter(), page.next),
                    Err(error) => return Some(Err(error)),
                }
            }
        })
    }

    fn page_at(&self, address: &str) -> Result<ListPage> {
        let address = format!("{}{address}", self.base_url);
        decode(&self.retried(|| send(self.agent.get(&address).call()))?)
    }

    /// Databases and lists for offline use.
    pub fn downloads(&self) -> Result<Vec<Download>> {
        let found: Items<Download> = self.get(&["api", "downloads"], &[])?;
        Ok(found.items)
    }

    /// Fetches a file of [`Client::downloads`] if it is missing at the path or older,
    /// and tells whether it did. If the server fails, the file comes from the releases
    /// on GitHub.
    pub fn download(&self, name: &str, path: impl AsRef<Path>) -> Result<bool> {
        let path = path.as_ref();
        let own = self.address_of(&["downloads", name]);
        let mirrored = format!("{}/{}", self.mirror_url, segment(name));
        self.fetch(&own, path).or_else(|error| match error {
            Error::File(_) => Err(error),
            _ => self.fetch(&mirrored, path).map_err(|_| error),
        })
    }

    fn fetch(&self, address: &str, path: &Path) -> Result<bool> {
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        let part = Path::new(&part);
        let present = path.metadata().and_then(|file| file.modified()).ok();
        let saved = self
            .save(address, part, present)
            .and_then(|()| fs::rename(part, path).map_err(Error::File));
        if saved.is_err() {
            let _ = fs::remove_file(part);
        }
        match saved {
            Err(Error::Api { status: NOT_MODIFIED, .. }) => Ok(false),
            saved => saved.map(|()| true),
        }
    }

    fn save(
        &self,
        address: &str,
        path: &Path,
        present: Option<SystemTime>,
    ) -> Result<()> {
        let mut response = http::retry(self.retries, || {
            let mut request = self.agent.get(address);
            if let Some(present) = present {
                request = request.header("If-Modified-Since", fmt_http_date(present));
            }
            accept(request.config().timeout_global(None).build().call())
        })?;
        let modified = response.headers().get("last-modified");
        let modified =
            modified.and_then(|date| parse_http_date(date.to_str().ok()?).ok());

        let mut file = File::create(path).map_err(Error::File)?;
        io::copy(&mut response.body_mut().as_reader(), &mut file)
            .map_err(Error::Network)?;
        file.set_modified(modified.unwrap_or_else(SystemTime::now)).map_err(Error::File)
    }

    fn address_of(&self, path: &[&str]) -> String {
        let path: Vec<String> = path.iter().map(|part| segment(part)).collect();
        format!("{}/{}", self.base_url, path.join("/"))
    }

    fn get<T: DeserializeOwned>(
        &self,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<T> {
        let query = query.iter().copied().filter(|(_, value)| !value.is_empty());
        let request = || {
            send(self.agent.get(self.address_of(path)).query_pairs(query.clone()).call())
        };
        decode(&self.retried(request)?)
    }

    fn post<T: DeserializeOwned>(&self, path: &[&str], text: &str) -> Result<T> {
        let request = || {
            let request = self.agent.post(self.address_of(path));
            send(request.content_type("text/plain").send(text))
        };
        decode(&self.retried(request)?)
    }

    fn text(&self, path: &[&str]) -> Result<String> {
        let text = self.retried(|| send(self.agent.get(self.address_of(path)).call()))?;
        Ok(text.trim_end().into())
    }

    fn lines(&self, path: &[&str]) -> Result<Vec<String>> {
        Ok(self.text(path)?.lines().map(String::from).collect())
    }

    fn retried(&self, attempt: impl FnMut() -> Attempt<String>) -> Result<String> {
        http::retry(self.retries, attempt)
    }
}

fn given(limit: u32) -> String {
    if limit == 0 { String::new() } else { limit.to_string() }
}

fn agent(timeout: Duration, user_agent: impl Into<AutoHeaderValue>) -> Agent {
    let config = Agent::config_builder()
        .user_agent(user_agent)
        .timeout_global(Some(timeout))
        .http_status_as_error(false);
    config.build().into()
}

fn decode<T: DeserializeOwned>(body: &str) -> Result<T> {
    serde_json::from_str(body).map_err(Error::Decode)
}

fn domain_of(address: &str) -> &str {
    address.rsplit('@').next().unwrap_or_default()
}

fn segment(text: &str) -> String {
    let encode = |byte: u8| match byte {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
            char::from(byte).to_string()
        }
        _ => format!("%{byte:02X}"),
    };
    let text = if text.is_empty() { " " } else { text };
    text.bytes().map(encode).collect()
}
