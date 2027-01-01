// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

mod answer;
mod atlas;
mod badge;
mod check;
mod contract;
mod downloads;
mod draw;
mod emails;
mod explore;
mod filter;
mod live;
mod markdown;
mod mcp;
mod names;
mod pages;
mod path;
mod prompts;
mod report;
mod sentence;
mod similar;
mod summary;
mod table;

use answer::{Answered, Failure, Keep, finish};
use atlas::Page;
use axum::{
    Router,
    body::Bytes,
    extract::{ConnectInfo, DefaultBodyLimit, Path, Query, RawQuery, Request, State},
    http::{Extensions, HeaderMap, HeaderName, StatusCode, header::CONTENT_TYPE},
    middleware::{Next, from_fn},
    response::Response,
    routing::{get, post},
};
use explore::Thing;
use live::{Live, VISITOR};
use reader::{Answer, Reader, Special, parse_address};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, json};
use std::{
    fs, io,
    net::{IpAddr, SocketAddr},
    path::{Path as FilePath, PathBuf},
    sync::{Arc, RwLock},
    time::{Duration, SystemTime},
};
use store::{Store, host_name, registrable};
use tokio::{
    sync::Semaphore,
    task::spawn_blocking,
    time::{sleep, timeout},
};

const DESCRIBED_AT_ONCE: usize = 4;
const LISTED_AT_ONCE: usize = 2;
const MOST_THINGS: usize = 50;
const MOST_POSTED: usize = 1000;
const LONGEST_WAIT: Duration = Duration::from_millis(100);
const FROM_REVERSE_NAMES: [&str; 2] = ["ptr", "categories"];
const MOST_COMPARED: usize = 10;
const DESCRIBED: [&str; 2] = ["asn", "company"];
const LONGEST_TEXT: usize = 1 << 20;
const CHECK_INTERVAL: Duration = Duration::from_secs(60);
const SOURCES: &str = "sources.json";
const EMAILS: &str = "emails.db";
type Loaded<T> = Arc<RwLock<Option<Arc<T>>>>;
type Database = Loaded<Reader>;
type Visitor = ConnectInfo<SocketAddr>;

const NOT_AN_ADDRESS: Failure = Failure::invalid("invalid_address", "not an IP address");
const NOT_A_NETWORK: Failure = Failure::invalid(
    "invalid_network",
    "not a network like 1.1.1.0/24, from /8 for IPv4 and from /16 for IPv6",
);
const NOT_A_DOMAIN: Failure = Failure::invalid("invalid_domain", "not a domain name");
const NOT_AN_ASN: Failure = Failure::invalid("invalid_asn", "not an AS number");
const UNKNOWN_KIND: Failure = Failure::invalid(
    "unknown_kind",
    "the kinds are ip, network, asn, company, domain, country, city, \
     provider, tld, service and category",
);
const NOTHING_ASKED: Failure = Failure::invalid("missing_query", "q is empty");
const TOO_SHORT: Failure =
    Failure::invalid("too_short", "names are found by at least 2 letters");
const NOT_TEXTS: Failure = Failure::invalid(
    "not_a_list_of_texts",
    "JSON must be a list of texts, [\"1.1.1.1\"]",
);
const NOTHING_TO_COMPARE: Failure =
    Failure::invalid("not_two_things", "name 2 to 10 things to compare");
const TOO_MANY: Failure = Failure::invalid(
    "too_many_things",
    "at most 50 things at once, 1,000 with POST, 10 to compare",
);
const OTHER_TYPE: Failure = Failure::new(
    StatusCode::NOT_FOUND,
    answer::OF_VISITOR,
    "you are connected with the other type",
);
const UNKNOWN: Failure =
    Failure::new(StatusCode::NOT_FOUND, "unknown", "nothing known about this");
const NO_SUCH_PATH: Failure =
    Failure::new(StatusCode::NOT_FOUND, "unknown_path", "see https://ip.tn3w.dev/docs");
const FAILED: Failure =
    Failure::new(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "this went wrong");
const LOADING: Failure = Failure::new(
    StatusCode::SERVICE_UNAVAILABLE,
    "not_loaded",
    "the database is not loaded yet",
);

#[derive(Clone)]
struct Data {
    database: Database,
    atlas: Loaded<Store>,
    sitemaps: Loaded<pages::Sitemaps>,
    sources: Loaded<Value>,
    emails: Loaded<Store>,
    live: Live,
    names: PathBuf,
    downloads: PathBuf,
    places: Arc<Semaphore>,
    list_places: Arc<Semaphore>,
}

impl Data {
    async fn in_background<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Self) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        self.with_place(&self.places, work).await
    }

    /// Lists and batches take long and wait for places of their own, so that
    /// single answers never wait behind them.
    async fn in_turn<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Self) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        self.with_place(&self.list_places, work).await
    }

    async fn with_place<T: Send + 'static>(
        &self,
        places: &Semaphore,
        work: impl FnOnce(&Self) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        let _place = places.acquire().await.map_err(|_| FAILED)?;
        let data = self.clone();
        spawn_blocking(move || work(&data)).await.unwrap_or(Err(FAILED))
    }
}

#[derive(Serialize)]
struct Lookup {
    ip: IpAddr,
    #[serde(flatten)]
    answer: Answer,
    ptr: Option<Vec<String>>,
}

type Kept<T> = ([(HeaderName, String); 1], T);

pub async fn router(
    database: impl Into<PathBuf>,
    atlas: impl Into<PathBuf>,
    names: impl Into<PathBuf>,
) -> Router {
    let database = database.into();
    let sources = database.with_file_name(SOURCES);
    let emails = database.with_file_name(EMAILS);
    let downloads = database.with_file_name("");
    let atlas = atlas.into();
    let (database, sitemaps, atlas, sources, emails) = tokio::join!(
        keep_loaded(database, |path| Reader::open(path)),
        keep_loaded(atlas.clone(), pages::sitemaps),
        keep_loaded(atlas, |path| Store::open(path)),
        keep_loaded(sources, |path| Ok(serde_json::from_slice(&fs::read(path)?)?)),
        keep_loaded(emails, |path| Store::open(path)),
    );
    routes(Data {
        database,
        atlas,
        sitemaps,
        sources,
        emails,
        live: Live::default(),
        names: names.into(),
        downloads,
        places: Arc::new(Semaphore::new(DESCRIBED_AT_ONCE)),
        list_places: Arc::new(Semaphore::new(LISTED_AT_ONCE)),
    })
}

pub async fn trust_local_proxy(
    ConnectInfo(peer): Visitor,
    mut request: Request,
) -> Request {
    let address = request.headers().get("x-real-ip");
    let address = address.and_then(|address| address.to_str().ok()?.parse().ok());
    if let Some(address) = address
        && peer.ip().is_loopback()
    {
        let visitor = SocketAddr::new(address, 0);
        request.extensions_mut().insert(ConnectInfo(visitor));
    }
    request
}

fn routes(data: Data) -> Router {
    Router::new()
        .route("/ip", get(|visitor| own_address(visitor, |_| true)))
        .route("/ipv4", get(|visitor| own_address(visitor, IpAddr::is_ipv4)))
        .route("/ipv6", get(|visitor| own_address(visitor, IpAddr::is_ipv6)))
        .route("/country", get(own_country))
        .route("/country/{address}", get(country))
        .route("/lookup", get(own_lookup))
        .route("/lookup/{address}", get(lookup))
        .route("/ptr/{address}", get(ptr))
        .route("/api/search", get(search))
        .route("/api/batch", get(batch).post(batch_posted))
        .route("/api/shared", get(shared))
        .route("/api/overview", get(overview))
        .route("/api/websites", get(find_websites))
        .route("/api/networks", get(|data, asked| find_members("networks", data, asked)))
        .route(
            "/api/companies",
            get(|data, asked| find_members("companies", data, asked)),
        )
        .route("/api/path", get(find_path))
        .route("/api/summary", post(summarize).layer(DefaultBodyLimit::max(LONGEST_TEXT)))
        .route("/api/dns/{host}", get(dns_records))
        .route("/api/sources", get(sources))
        .route("/api/downloads", get(list_downloads))
        .route("/api/ip/{address}", get(explore_address))
        .route("/api/ip/{address}/detection", get(address_detection))
        .route("/api/network/{address}/{length}", get(explore_network))
        .route("/api/network/{address}/{length}/{list}", get(explore_network_list))
        .route("/api/report", get(where_to_report))
        .route("/api/domain/{name}", get(explore_domain))
        .route("/api/domain/{name}/registration", get(domain_registration))
        .route("/api/domain/{name}/detection", get(domain_detection))
        .route("/api/domain/{name}/similar", get(similar_domains))
        .route("/api/domain/{name}/check", get(domain_check))
        .route("/api/email", get(NOT_A_DOMAIN).post(check_emails))
        .route("/api/email/{address}", get(check_email))
        .route("/api/{kind}/{id}", get(explore))
        .route("/api/{kind}/{id}/{list}", get(explore_list))
        .route("/badge/me.svg", get(badge::own_badge))
        .route("/badge/{*path}", get(badge::badge))
        .route("/sitemap/{file}", get(pages::sitemap))
        .route("/network/{address}/{length}", get(pages::network_page))
        .route("/{kind}/{id}", get(pages::page))
        .route("/lookup/", get(NOT_AN_ADDRESS))
        .route("/country/", get(NOT_AN_ADDRESS))
        .route("/ptr/", get(NOT_AN_ADDRESS))
        .route("/api", get(NO_SUCH_PATH))
        .route("/api/", get(NO_SUCH_PATH))
        .route("/api/ip", get(NOT_AN_ADDRESS))
        .route("/api/domain", get(NOT_A_DOMAIN))
        .route("/api/dns", get(NOT_A_DOMAIN))
        .route("/lookup/{address}/{*rest}", get(NO_SUCH_PATH))
        .route("/country/{address}/{*rest}", get(NO_SUCH_PATH))
        .route("/ptr/{address}/{*rest}", get(NO_SUCH_PATH))
        .route("/api/{path}", get(NO_SUCH_PATH))
        .route("/api/{kind}/{id}/{list}/{*rest}", get(NO_SUCH_PATH))
        .layer(from_fn(finish))
        .route_service("/mcp", mcp::service(data.clone()))
        .layer(from_fn(remember_visitor))
        .with_state(data)
}

async fn remember_visitor(request: Request, next: Next) -> Response {
    let visitor = visitor_of(request.extensions());
    VISITOR.scope(visitor, next.run(request)).await
}

fn visitor_of(extensions: &Extensions) -> Option<IpAddr> {
    extensions.get::<Visitor>().map(|ConnectInfo(visitor)| visitor.ip())
}

async fn keep_loaded<T: Send + Sync + 'static>(
    path: PathBuf,
    open: fn(&FilePath) -> io::Result<T>,
) -> Loaded<T> {
    let loaded = Loaded::default();
    let mut version = update(&path, &loaded, open, None).await;
    let current = loaded.clone();
    tokio::spawn(async move {
        loop {
            sleep(CHECK_INTERVAL).await;
            version = update(&path, &loaded, open, version).await;
        }
    });
    current
}

async fn update<T: Send + Sync + 'static>(
    path: &FilePath,
    loaded: &Loaded<T>,
    open: fn(&FilePath) -> io::Result<T>,
    version: Option<SystemTime>,
) -> Option<SystemTime> {
    let modified = fs::metadata(path).and_then(|file| file.modified()).ok();
    if modified.is_none() || modified == version {
        return version;
    }
    let file = path.to_path_buf();
    let opened = spawn_blocking(move || open(&file)).await;
    match opened.map_err(io::Error::other).flatten() {
        Ok(opened) => *loaded.write().unwrap() = Some(Arc::new(opened)),
        Err(error) => eprintln!("cannot load {}: {error}", path.display()),
    }
    modified
}

async fn own_address(
    ConnectInfo(visitor): Visitor,
    is_wanted: impl Fn(&IpAddr) -> bool,
) -> Result<Kept<String>, Failure> {
    let address = visitor.ip().to_canonical();
    if !is_wanted(&address) {
        return Err(OTHER_TYPE);
    }
    Ok((Keep::Never.header(), format!("{address}\n")))
}

async fn own_country(
    State(data): State<Data>,
    ConnectInfo(visitor): Visitor,
) -> Result<Kept<String>, Failure> {
    Ok((Keep::Never.header(), find_country(&data.database, visitor.ip())?))
}

async fn own_lookup(
    State(data): State<Data>,
    Query(selection): Query<Selection>,
    ConnectInfo(visitor): Visitor,
) -> Found {
    let address = visitor.ip().to_canonical();
    let (names, _) = names_to_keep(&data, address, &selection).await;
    as_json(find_everything(&data, address, names)?, Keep::Never)
}

async fn country(
    State(data): State<Data>,
    Path(address): Path<String>,
) -> Result<Kept<String>, Failure> {
    let country = find_country(&data.database, address_in(&address)?)?;
    Ok((Keep::UntilNewData.header(), country))
}

#[derive(Deserialize, Default)]
struct Selection {
    fields: Option<String>,
}

impl Selection {
    fn needs_names(&self) -> bool {
        self.fields.as_ref().is_none_or(|fields| {
            let mut names = fields.split([',', '.']).map(str::trim);
            names.any(|name| FROM_REVERSE_NAMES.contains(&name))
        })
    }
}

async fn names_to_keep(
    data: &Data,
    address: IpAddr,
    selection: &Selection,
) -> (Option<Vec<String>>, Keep) {
    if !selection.needs_names() {
        return (None, Keep::UntilNewData);
    }
    match timeout(LONGEST_WAIT, find_names(data, address)).await {
        Ok(Ok(names)) => (Some(names), Keep::UntilNewData),
        _ => (None, Keep::Minutes),
    }
}

async fn lookup(
    State(data): State<Data>,
    Path(address): Path<String>,
    Query(selection): Query<Selection>,
) -> Found {
    let address = address_in(&address)?;
    let (names, keep) = names_to_keep(&data, address, &selection).await;
    as_json(find_everything(&data, address, names)?, keep)
}

async fn ptr(
    State(data): State<Data>,
    Path(address): Path<String>,
) -> Result<Kept<String>, Failure> {
    let names = find_names(&data, address_in(&address)?).await?;
    let names: String = names.iter().map(|name| format!("{name}\n")).collect();
    Ok((Keep::UntilNewData.header(), names))
}

#[derive(Deserialize)]
struct Search {
    #[serde(default)]
    q: String,
    #[serde(default)]
    kind: String,
}

impl Search {
    fn asked(&self) -> Result<&str, Failure> {
        Some(self.q.trim()).filter(|text| !text.is_empty()).ok_or(NOTHING_ASKED)
    }
}

type Found = Result<Kept<Answered>, Failure>;

fn as_json(found: Value, keep: Keep) -> Found {
    Ok((keep.header(), Answered(found)))
}

async fn search(State(data): State<Data>, Query(search): Query<Search>) -> Found {
    let store = current(&data.atlas)?;
    let found = explore::search(&store, search.asked()?, &search.kind)?;
    as_json(atlas::listed(found.len(), found.into_iter()), Keep::UntilNewData)
}

/// The texts of a JSON list, or nothing for plain text.
fn posted_list(headers: &HeaderMap, body: &str) -> Result<Option<Vec<String>>, Failure> {
    let content = headers.get(CONTENT_TYPE).and_then(|kind| kind.to_str().ok());
    let start: String = body.split_whitespace().flat_map(str::chars).take(2).collect();
    // many send JSON as text, but "[2001:db8::1]" is an address and not broken JSON
    let is_json = content.is_some_and(|kind| kind.starts_with("application/json"))
        || start.starts_with('{')
        || ["[\"", "[]"].contains(&&start[..])
        || serde_json::from_str::<Vec<IgnoredAny>>(body).is_ok();
    let read = || serde_json::from_str(body).map(Some).map_err(|_| NOT_TEXTS);
    if is_json { read() } else { Ok(None) }
}

async fn batch(State(data): State<Data>, Query(search): Query<Search>) -> Found {
    let things = explore::things(&search.q, MOST_THINGS)?;
    describe_batch(data, things, Keep::UntilNewData).await
}

async fn batch_posted(
    State(data): State<Data>,
    headers: HeaderMap,
    body: String,
) -> Found {
    let things = match posted_list(&headers, &body)? {
        Some(things) => explore::counted(things, MOST_POSTED)?,
        None => explore::things(&body, MOST_POSTED)?,
    };
    describe_batch(data, things, Keep::Never).await
}

async fn describe_batch(data: Data, things: Vec<String>, keep: Keep) -> Found {
    let found = data.in_turn(move |data| explore::batch(data, &things));
    as_json(found.await?, keep)
}

async fn shared(State(data): State<Data>, Query(search): Query<Search>) -> Found {
    let things = explore::things(&search.q, MOST_COMPARED)?;
    as_json(explore::shared(&data, &things).await?, Keep::Hour)
}

async fn sources(State(data): State<Data>) -> Found {
    as_json(Value::clone(&*current(&data.sources)?), Keep::UntilNewData)
}

async fn list_downloads(State(data): State<Data>) -> Found {
    let files = data.in_background(|data| Ok(downloads::list(&data.downloads)));
    let files = files.await?;
    as_json(atlas::listed(files.len(), files.iter().map(|it| json!(it))), Keep::Checked)
}

async fn overview(State(data): State<Data>) -> Found {
    as_json(describe_entity(&data, "overview", "all")?, Keep::UntilNewData)
}

async fn explore_address(
    State(data): State<Data>,
    Path(address): Path<String>,
    Query(selection): Query<Selection>,
) -> Found {
    let address = address_in(&address)?;
    let (names, keep) = names_to_keep(&data, address, &selection).await;
    let found = data.in_background(move |data| describe_address(data, address, names));
    as_json(found.await?, keep)
}

async fn explore_network(
    State(data): State<Data>,
    Path((address, length)): Path<(String, String)>,
) -> Found {
    let (address, length) = network_in(&address, &length)?;
    let found = data.in_background(move |data| inspect_network(data, address, length));
    as_json(found.await?, Keep::UntilNewData)
}

async fn explore(
    State(data): State<Data>,
    Path((kind, id)): Path<(String, String)>,
) -> Found {
    explore::check(&kind, &id)?;
    let found = data.in_background(move |data| describe_entity(data, &kind, &id));
    as_json(found.await?, Keep::UntilNewData)
}

async fn explore_list(
    State(data): State<Data>,
    Path((kind, id, list)): Path<(String, String, String)>,
    Query(page): Query<Page>,
    RawQuery(query): RawQuery,
) -> Found {
    explore::check(&kind, &id)?;
    let query = query.unwrap_or_default();
    let found = list_page(&data, Thing { kind, id }, list, page, query).await?;
    as_json(found, Keep::UntilNewData)
}

async fn explore_network_list(
    State(data): State<Data>,
    Path((address, length, list)): Path<(String, String, String)>,
    Query(page): Query<Page>,
    RawQuery(query): RawQuery,
) -> Found {
    let (address, length) = network_in(&address, &length)?;
    let thing = Thing { kind: "network".into(), id: format!("{address}/{length}") };
    let found = list_page(&data, thing, list, page, query.unwrap_or_default()).await?;
    as_json(found, Keep::UntilNewData)
}

async fn explore_domain(State(data): State<Data>, Path(name): Path<String>) -> Found {
    explore::check("domain", &name)?;
    as_json(describe_domain(&data, &name).await?, Keep::Hour)
}

async fn domain_registration(
    State(data): State<Data>,
    Path(name): Path<String>,
) -> Found {
    as_json(find_registration(&data, &name).await?, Keep::Hour)
}

async fn domain_detection(State(data): State<Data>, Path(name): Path<String>) -> Found {
    let name = host_name(&name);
    registrable(&name).ok_or(NOT_A_DOMAIN)?;
    as_json(data.live.detection(&name).await?, Keep::Hour)
}

async fn address_detection(
    State(data): State<Data>,
    Path(address): Path<String>,
) -> Found {
    as_json(find_listings(&data, &address).await?, Keep::Hour)
}

async fn find_websites(
    State(data): State<Data>,
    Query(filters): Query<filter::Websites>,
    RawQuery(query): RawQuery,
) -> Found {
    let found = data.in_turn(move |data| {
        let found = filter::websites(&*current(&data.atlas)?, &filters)?;
        let query = query.unwrap_or_default();
        atlas::paged(found, filters.page(), "/api/websites", &query)
    });
    as_json(found.await?, Keep::UntilNewData)
}

async fn find_members(
    kind: &'static str,
    State(data): State<Data>,
    (Query(filters), RawQuery(query)): (Query<filter::Members>, RawQuery),
) -> Found {
    let found = data.in_turn(move |data| {
        let found = filter::members(&*current(&data.atlas)?, kind, &filters)?;
        let query = query.unwrap_or_default();
        atlas::paged(found, filters.page(), &format!("/api/{kind}"), &query)
    });
    as_json(found.await?, Keep::UntilNewData)
}

async fn similar_domains(State(data): State<Data>, Path(name): Path<String>) -> Found {
    explore::check("domain", &name)?;
    let found = data
        .in_background(move |data| similar::find(&*current(&data.atlas)?, name.trim()));
    as_json(found.await?, Keep::UntilNewData)
}

async fn domain_check(State(data): State<Data>, Path(name): Path<String>) -> Found {
    as_json(check::find(&data, &name).await?, Keep::Minutes)
}

async fn check_email(State(data): State<Data>, Path(address): Path<String>) -> Found {
    as_json(emails::find(&data, &address).await?, Keep::Minutes)
}

async fn check_emails(
    State(data): State<Data>,
    headers: HeaderMap,
    body: String,
) -> Found {
    let asked = posted_list(&headers, &body)?.unwrap_or_else(|| emails::lines(&body));
    let asked = explore::counted(asked, MOST_POSTED)?;
    let found = data.in_turn(move |data| emails::find_all(data, &asked));
    as_json(found.await?, Keep::Never)
}

async fn dns_records(State(data): State<Data>, Path(host): Path<String>) -> Found {
    let found = find_records(&data, &host).await?;
    let host = found["host"].as_str().unwrap_or_default();
    let seconds = data.live.seconds_left(host, live::ALL_RECORDS);
    as_json(found, Keep::Seconds(seconds))
}

async fn find_path(State(data): State<Data>, Query(search): Query<Search>) -> Found {
    let things = explore::things(&search.q, MOST_COMPARED)?;
    let found = data.in_background(move |data| path::find(data, &things));
    as_json(found.await?, Keep::UntilNewData)
}

async fn summarize(State(data): State<Data>, body: Bytes) -> Found {
    let found = data
        .in_turn(move |data| summary::find_all(data, &String::from_utf8_lossy(&body)));
    as_json(found.await?, Keep::Never)
}

async fn where_to_report(
    State(data): State<Data>,
    Query(search): Query<Search>,
) -> Found {
    as_json(report::find(&data, search.asked()?).await?, Keep::Minutes)
}

async fn find_registration(data: &Data, name: &str) -> Result<Value, Failure> {
    let name = host_name(name);
    let domain = registrable(&name).ok_or(NOT_A_DOMAIN)?;
    let mut found = data.live.registration(domain).await?;
    found["kind"] = "domain".into();
    found["id"] = domain.into();
    Ok(found)
}

async fn find_listings(data: &Data, address: &str) -> Result<Value, Failure> {
    let address = address_in(address)?.to_canonical();
    if address.is_ipv4() && is_unreachable(address) {
        return Ok(live::listings_of(address, json!([])));
    }
    data.live.listings(address).await
}

async fn find_records(data: &Data, host: &str) -> Result<Value, Failure> {
    let host = host_name(host);
    let is_name = registrable(&host).is_some();
    let mut found = data
        .live
        .dns(is_name.then_some(&host).ok_or(NOT_A_DOMAIN)?, live::ALL_RECORDS)
        .await?;
    // records are only there for names that exist
    found.as_object_mut().and_then(|found| found.remove("exists"));
    let is_empty = items(&found["records"]).next().is_none();
    if is_empty { Err(UNKNOWN) } else { Ok(found) }
}

async fn describe_domain(data: &Data, name_asked: &str) -> Result<Value, Failure> {
    let store = current(&data.atlas)?;
    let (name, mut facts) =
        atlas::domain_facts(&store, name_asked.trim()).ok_or(NOT_A_DOMAIN)?;
    // the lists know subdomains that the atlas shortens to their domain
    let email = emails::of_domain(data, &host_name(name_asked.trim()));
    if !facts.contains_key("rank") {
        match data.live.records(&name).await {
            Ok(records) => {
                facts.insert("is_asked_now".into(), true.into());
                facts.extend(records.as_object().cloned().unwrap_or_default());
            }
            Err(failure) if facts.is_empty() && email.is_none() => return Err(failure),
            Err(_) => {}
        }
    } else if !facts.contains_key("name_servers") {
        let mut records = data.live.records(&name).await.unwrap_or_default();
        facts.insert("name_servers".into(), records["name_servers"].take());
    }
    data.in_background(move |_| {
        if let Some(email) = email {
            facts.insert("email".into(), email);
        }
        Ok(summarized("domain", atlas::describe_domain(&store, &name, facts)))
    })
    .await
}

fn describe_entity(data: &Data, kind: &str, id: &str) -> Result<Value, Failure> {
    let found = atlas::entity(&*current(&data.atlas)?, kind, id).ok_or(UNKNOWN)?;
    Ok(if DESCRIBED.contains(&kind) { summarized(kind, found) } else { found })
}

fn summarized(kind: &str, mut found: Value) -> Value {
    found["summary"] = sentence::of(kind, &found).into();
    found
}

async fn list_page(
    data: &Data,
    Thing { kind, id }: Thing,
    list: String,
    page: Page,
    query: String,
) -> Result<Value, Failure> {
    let lists = atlas::lists_of(&kind);
    if !lists.contains(&&list[..]) {
        let message = format!("{kind} has no list {list}, it has {}", lists.join(", "));
        let failure = Failure::naming("unknown_list", message);
        return Err(Failure { status: StatusCode::NOT_FOUND, ..failure });
    }
    let id = atlas::known_id(&kind, id.trim());
    let is_live = kind == "domain" && list == "addresses";
    let addresses = match is_live {
        true => Some(describe_domain(data, &id).await?["lists"][&list]["items"].take()),
        false => None,
    };
    data.in_background(move |data| {
        let found = match &addresses {
            Some(all) => Some(atlas::part_of(all, page)),
            None => atlas::list(&*current(&data.atlas)?, &kind, &id, &list, page),
        };
        let place = id.split('/').map(encoded).collect::<Vec<_>>().join("/");
        let path = format!("/api/{kind}/{place}/{}", encoded(&list));
        atlas::paged(found.ok_or(UNKNOWN)?, page, &path, &query)
    })
    .await
}

fn describe_address(
    data: &Data,
    address: IpAddr,
    names: Option<Vec<String>>,
) -> Result<Value, Failure> {
    let mut description = find_everything(data, address, names)?;
    let more = atlas::address(&*current(&data.atlas)?, address);
    let facts = description.as_object_mut().unwrap();
    facts.extend(more);
    let categories = explore::address_categories(address, facts);
    facts.insert("categories".into(), json!(categories));
    facts.extend([("kind".into(), "ip".into()), ("id".into(), json!(address))]);
    Ok(summarized("ip", description))
}

fn describe_network(data: &Data, start: IpAddr, length: u8) -> Result<Value, Failure> {
    let (start, mut description) = atlas::network(&*current(&data.atlas)?, start, length);
    let facts = find_everything(data, start, names::scanned(&data.names, start))?;
    description["first_address"] = facts;
    description["names"] = json!(names::of_network(&data.names, start, length));
    Ok(description)
}

fn inspect_network(data: &Data, start: IpAddr, length: u8) -> Result<Value, Failure> {
    let mut description = describe_network(data, start, length)?;
    let start = atlas::first_address(start, length);
    description["contents"] = summary::of_network(data, start, length)?;
    Ok(summarized("network", description))
}

fn address_in(text: &str) -> Result<IpAddr, Failure> {
    parse_address(text.trim()).ok_or(NOT_AN_ADDRESS)
}

fn network_in(address: &str, length: &str) -> Result<(IpAddr, u8), Failure> {
    let address = address_in(address)?;
    let allowed = if address.is_ipv4() { 8..=32 } else { 16..=128 };
    let length = length.trim().parse().ok().filter(|length| allowed.contains(length));
    Ok((address, length.ok_or(NOT_A_NETWORK)?))
}

fn find_everything(
    data: &Data,
    address: IpAddr,
    ptr: Option<Vec<String>>,
) -> Result<Value, Failure> {
    let answer = find(&data.database, address)?;
    Ok(json!(Lookup { ip: address, answer, ptr }))
}

fn is_unreachable(address: IpAddr) -> bool {
    Special::of(address).is_some_and(|special| !special.reachable)
}

async fn find_names(data: &Data, address: IpAddr) -> Result<Vec<String>, Failure> {
    if is_unreachable(address) {
        return Ok(Vec::new());
    }
    match names::scanned(&data.names, address) {
        Some(names) => Ok(names),
        None => data.live.names(address).await,
    }
}

fn find_country(database: &Database, address: IpAddr) -> Result<String, Failure> {
    let country = find(database, address)?.place.and_then(|place| place.country);
    let code = country.and_then(|country| country.code);
    Ok(code.map(|code| format!("{code}\n")).unwrap_or_default())
}

fn items(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten()
}

fn texts(list: &Value) -> Vec<String> {
    items(list).filter_map(Value::as_str).map(String::from).collect()
}

fn link(kind: &str, id: impl Serialize) -> Value {
    json!({ "kind": kind, "id": id })
}

fn ending(host: &str) -> &str {
    host.rsplit('.').next().unwrap_or_default()
}

fn encoded(text: &str) -> String {
    let encoded = text.bytes().map(|byte| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
            char::from(byte).to_string()
        }
        _ => format!("%{byte:02X}"),
    });
    encoded.collect()
}

fn current<T>(loaded: &Loaded<T>) -> Result<Arc<T>, Failure> {
    loaded.read().unwrap().clone().ok_or(LOADING)
}

fn find(database: &Database, address: IpAddr) -> Result<Answer, Failure> {
    current(database)?.lookup(&address.to_string()).map_err(|_| FAILED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::{
            Request,
            header::{CACHE_CONTROL, ETAG, IF_NONE_MATCH},
        },
        middleware::map_request,
    };
    use tower::ServiceExt;

    async fn ask(path: &str, visitor: &str) -> (StatusCode, String) {
        let visitor = SocketAddr::new(visitor.parse().unwrap(), 0);
        let request = Request::get(path).extension(ConnectInfo(visitor));
        let response = answer(request.body(Body::empty()).unwrap()).await;
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8(body.into()).unwrap())
    }

    async fn answer(request: Request<Body>) -> Response {
        let reader = std::env::var("IPLORE_DATABASE").ok();
        let reader = reader.map(|path| Arc::new(Reader::open(path).unwrap()));
        let database = Arc::new(RwLock::new(reader));
        let atlas = Loaded::default();
        let router = routes(Data {
            database,
            atlas,
            sitemaps: Loaded::default(),
            sources: Loaded::default(),
            emails: Loaded::default(),
            live: Live::default(),
            names: "missing".into(),
            downloads: "missing".into(),
            places: Arc::new(Semaphore::new(1)),
            list_places: Arc::new(Semaphore::new(1)),
        });
        router.oneshot(request).await.unwrap()
    }

    #[tokio::test]
    async fn visitors_get_their_own_address() {
        let found = |address: &str| (StatusCode::OK, format!("{address}\n"));
        assert_eq!(ask("/ip", "2001:db8::1").await, found("2001:db8::1"));
        assert_eq!(ask("/ipv4", "::ffff:192.0.2.1").await, found("192.0.2.1"));
        assert_eq!(ask("/ipv6", "192.0.2.1").await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn only_a_local_proxy_names_the_visitor() {
        for (peer, expected) in
            [("127.0.0.1", "192.0.2.7\n"), ("192.0.2.1", "192.0.2.1\n")]
        {
            let peer = SocketAddr::new(peer.parse().unwrap(), 0);
            let request = Request::get("/ip").header("x-real-ip", "192.0.2.7");
            let request =
                request.extension(ConnectInfo(peer)).body(Body::empty()).unwrap();

            let router = router("missing", "missing", "missing")
                .await
                .layer(map_request(trust_local_proxy));
            let response = router.oneshot(request).await.unwrap();
            assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            assert_eq!(body, expected);
        }
    }

    #[test]
    fn only_who_wants_reverse_names_waits_for_them() {
        let needs = |fields: Option<&str>| {
            Selection { fields: fields.map(String::from) }.needs_names()
        };
        assert!(needs(None));
        assert!(needs(Some("network.asn, ptr")));
        assert!(needs(Some("categories")));
        assert!(!needs(Some("place,network,abuse")));
        assert!(!needs(Some("summary")));
    }

    #[tokio::test]
    async fn names_need_no_database() {
        let nothing = (StatusCode::OK, String::new());
        for address in ["10.0.0.1", "%2010.0.0.1", "fe80::1"] {
            assert_eq!(ask(&format!("/ptr/{address}"), "::1").await, nothing);
        }
    }

    #[tokio::test]
    async fn failures_say_what_is_wrong() {
        for (path, status, code) in [
            ("/lookup/x", 400, "invalid_address"),
            ("/ptr/x", 400, "invalid_address"),
            ("/lookup/", 400, "invalid_address"),
            ("/country/", 400, "invalid_address"),
            ("/ptr/", 400, "invalid_address"),
            ("/api/ip", 400, "invalid_address"),
            ("/api/domain", 400, "invalid_domain"),
            ("/api/dns", 400, "invalid_domain"),
            ("/lookup/8.8.8.0/24", 404, "unknown_path"),
            ("/api/ip/8.8.8.0/24", 404, "unknown_list"),
            ("/api/network/8.8.8.0/x", 400, "invalid_network"),
            ("/api/domain/not_a_domain", 400, "invalid_domain"),
            ("/api/domain/not_a_domain/registration", 400, "invalid_domain"),
            ("/api/ip/x/detection", 400, "invalid_address"),
            ("/api/ip/2606:4700::1111/detection", 400, "only_ipv4"),
            ("/api/asn/abc", 400, "invalid_asn"),
            ("/api/foo/bar", 400, "unknown_kind"),
            ("/api/foo/bar/list", 400, "unknown_kind"),
            ("/api", 404, "unknown_path"),
            ("/api/", 404, "unknown_path"),
            ("/api/asn/3320/upstream", 404, "unknown_list"),
            ("/api/network/8.8.8.0/24/website", 404, "unknown_list"),
            ("/api/ip/::1/detection", 400, "only_ipv4"),
            ("/api/websites?page=-1", 400, "invalid_request"),
            ("/badge/city/1.svg", 400, "unknown_kind"),
            ("/api/foo", 404, "unknown_path"),
            ("/api/a/b/c/d", 404, "unknown_path"),
            ("/api/websites?page=x", 400, "invalid_request"),
            ("/api/summary", 405, "method_not_allowed"),
            ("/api/asn/3320/prefixes?format=txt", 503, "not_loaded"),
            ("/api/asn/3320/prefixes?format=xml", 400, "invalid_request"),
            ("/api/network/8.8.8.0/24/websites", 503, "not_loaded"),
            ("/api/network/8.8.8.0/x/websites", 400, "invalid_network"),
            ("/api/companies?country=DE", 503, "not_loaded"),
            ("/api/batch", 400, "missing_query"),
            ("/api/batch?q=", 400, "missing_query"),
            ("/api/shared?q=", 400, "missing_query"),
            ("/api/report?q=", 400, "missing_query"),
            ("/api/asn/13335", 503, "not_loaded"),
            ("/api/websites?category=ipv6", 503, "not_loaded"),
            ("/api/networks?country=DE", 503, "not_loaded"),
            ("/api/path?q=", 400, "missing_query"),
            ("/api/dns/localhost", 400, "invalid_domain"),
            ("/api/dns/foo..bar", 400, "invalid_domain"),
            ("/api/domain/foo..bar", 400, "invalid_domain"),
            ("/api/domain/foo..bar/check", 400, "invalid_domain"),
            ("/api/domain/foo..bar/detection", 400, "invalid_domain"),
            ("/api/domain/foo..bar/registration", 400, "invalid_domain"),
            ("/api/domain/foo..bar/similar", 400, "invalid_domain"),
            ("/api/email", 400, "invalid_domain"),
            ("/api/email/someone@localhost", 400, "invalid_domain"),
            ("/api/email/someone@example.org", 503, "not_loaded"),
            ("/badge/asn/13335.svg", 503, "not_loaded"),
            ("/badge/me.svg?corner=5", 400, "invalid_option"),
            ("/badge/asn/13335.svg?show=rank", 400, "invalid_option"),
            ("/badge/asn/13335.svg?x=1", 400, "invalid_request"),
            ("/badge/asn/13335.png", 404, "unknown_path"),
            ("/badge/asn/abc.svg", 400, "invalid_asn"),
            ("/badge/network/1.1.1.0.svg", 400, "invalid_network"),
            ("/badge/ip/x.svg", 400, "invalid_address"),
            ("/badge/color/red.svg", 400, "unknown_kind"),
            ("/api/domain/not_a_domain/similar", 400, "invalid_domain"),
            ("/api/domain/not_a_domain/check", 400, "invalid_domain"),
        ] {
            let (found, body) = ask(path, "::1").await;
            let body: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(
                (found.as_u16(), &body["error"]),
                (status, &json!(code)),
                "{path}"
            );
        }
        let many = vec!["1.1.1.1"; MOST_THINGS + 1].join(",");
        let (_, body) = ask(&format!("/api/batch?q={many}"), "::1").await;
        assert!(body.contains("too_many_things"));
    }

    #[test]
    fn broken_json_is_never_read_as_text() {
        let read = |content: &str, body: &str| {
            let headers =
                HeaderMap::from_iter([(CONTENT_TYPE, content.parse().unwrap())]);
            posted_list(&headers, body).map_err(|failure| failure.code)
        };
        let broken = Err(NOT_TEXTS.code);
        for body in
            [r#"["1.1.1.1", 5"#, r#"[ "AS1",]"#, r#"{"a": 1}"#, "{", "[1]", "[[]]"]
        {
            assert_eq!(read("text/plain", body), broken, "{body}");
        }
        for body in ["1.1.1.1", "", "[2001:db8::1]"] {
            assert_eq!(read("application/json; charset=utf-8", body), broken, "{body}");
            assert_eq!(read("text/plain", body), Ok(None), "{body}");
        }
        let texts = ["AS1,AS2", "", "a.com"].map(String::from).to_vec();
        assert_eq!(read("text/plain", r#"["AS1,AS2", "", "a.com"]"#), Ok(Some(texts)));
    }

    #[tokio::test]
    async fn unchanged_answers_are_not_sent_again() {
        let ask = |tag: &str| {
            let request = Request::get("/ptr/10.0.0.1").header(IF_NONE_MATCH, tag);
            answer(request.body(Body::empty()).unwrap())
        };
        let first = ask("").await;
        assert_eq!(first.status(), StatusCode::OK);
        let tag = first.headers()[ETAG].to_str().unwrap().to_string();
        let again = ask(&format!("W/{tag}")).await;
        assert_eq!(again.status(), StatusCode::NOT_MODIFIED);
        assert!(again.headers().contains_key(CACHE_CONTROL));
    }

    #[tokio::test]
    async fn lookups_need_a_database() {
        if std::env::var("IPLORE_DATABASE").is_err() {
            let status = ask("/lookup/1.1.1.1", "192.0.2.1").await.0;
            return assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        }
        let australia = (StatusCode::OK, "AU\n".to_string());
        assert_eq!(ask("/country", "1.1.1.1").await, australia);
        assert_eq!(ask("/country/1.1.1.1", "8.8.8.8").await, australia);
        assert_eq!(ask("/country/x", "1.1.1.1").await.0, StatusCode::BAD_REQUEST);
        let nothing = (StatusCode::OK, String::new());
        assert_eq!(ask("/country/10.0.0.1", "1.1.1.1").await, nothing);
        assert_eq!(ask("/lookup/x", "1.1.1.1").await.0, StatusCode::BAD_REQUEST);

        let (_, answer) = ask("/lookup/1.1.1.1", "192.0.2.1").await;
        let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["network"]["asn"], 13335);
        let (_, own) = ask("/lookup", "1.1.1.1").await;
        let own: Value = serde_json::from_str(&own).unwrap();
        assert_eq!((&own["ip"], &own), (&json!("1.1.1.1"), &answer));
    }

    #[tokio::test]
    async fn only_things_that_can_exist_have_markdown() {
        for (path, status) in [
            ("/network/1.1.1.0/24", StatusCode::SERVICE_UNAVAILABLE),
            ("/network/1.1.1.0/99", StatusCode::BAD_REQUEST),
            ("/ip/1.1.1.1", StatusCode::SERVICE_UNAVAILABLE),
            ("/ip/abc", StatusCode::BAD_REQUEST),
            ("/color/red", StatusCode::BAD_REQUEST),
        ] {
            let request = Request::get(path).header("accept", "text/markdown");
            let found = answer(request.body(Body::empty()).unwrap()).await;
            assert_eq!(found.status(), status, "{path}");
        }
    }

    #[tokio::test]
    async fn own_lookups_need_a_database_but_never_a_page() {
        let (status, body) = ask("/lookup", "192.0.2.1").await;
        let is_loaded = std::env::var("IPLORE_DATABASE").is_ok();
        assert_eq!(status == StatusCode::OK, is_loaded);
        assert!(serde_json::from_str::<Value>(&body).is_ok());
    }

    async fn mcp(method: &str, params: Value) -> Value {
        let body =
            json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let request = Request::post("/mcp")
            .header("host", "localhost")
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .extension(ConnectInfo(SocketAddr::from(([192, 0, 2, 1], 0))))
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = answer(request).await;
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&body);
        serde_json::from_str::<Value>(&text).expect(&text)["result"].take()
    }

    /// Without databases and questions to others, every tool still has to take its
    /// arguments and say what is missing or wrong.
    #[tokio::test]
    async fn every_tool_answers() {
        let loading = &LOADING.message[..];
        let no_domain = &NOT_A_DOMAIN.message[..];
        let calls = [
            ("lookup_ip", json!({ "address": "x" }), &NOT_AN_ADDRESS.message[..]),
            ("reverse_dns", json!({ "address": "x" }), &NOT_AN_ADDRESS.message[..]),
            ("describe", json!({ "thing": "AS13335" }), loading),
            ("list", json!({ "thing": "AS13335", "list": "websites" }), loading),
            ("search", json!({ "query": "cloud" }), loading),
            ("batch", json!({ "things": ["1.1.1.1"] }), loading),
            ("shared", json!({ "things": ["a.com", "b.org"] }), loading),
            ("registration", json!({ "domain": "x" }), no_domain),
            ("where_to_report", json!({ "address": "" }), "not a web address"),
            ("find_websites", json!({ "category": "banking" }), loading),
            ("find_networks", json!({ "category": "hosting" }), loading),
            ("find_companies", json!({ "category": "banking" }), loading),
            ("similar_domains", json!({ "domain": "a.com" }), loading),
            ("path", json!({ "from": "AS1", "to": "AS2" }), loading),
            ("summarize", json!({ "text": "1.1.1.1" }), loading),
            ("check_domain", json!({ "domain": "x" }), no_domain),
            ("check_email", json!({ "domain": "x" }), no_domain),
            ("dns_records", json!({ "host": "x" }), no_domain),
            ("blocklists", json!({ "address": "10.0.0.1" }), "blocklists"),
            ("explain", json!({ "term": "anycast" }), "many places"),
        ];

        let listed = mcp("tools/list", json!({})).await;
        let mut listed: Vec<&str> = listed["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        let mut tested: Vec<&str> = calls.iter().map(|(name, ..)| *name).collect();
        listed.sort_unstable();
        tested.sort_unstable();
        assert_eq!(listed, tested, "a tool without a test");

        for (name, arguments, expected) in calls {
            let params = json!({ "name": name, "arguments": arguments });
            let result = mcp("tools/call", params).await;
            let said = result["content"][0]["text"].as_str().unwrap_or_default();
            assert!(said.contains(expected), "{name}: {result}");
        }
    }
}
