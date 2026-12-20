mod atlas;
mod explore;
mod live;
mod mcp;
mod names;
mod report;

use atlas::Page;
use axum::{
    Json, Router,
    extract::{ConnectInfo, Path, Query, Request, State},
    http::{
        Extensions, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE, HeaderName},
    },
    middleware::{Next, from_fn},
    response::Response,
    routing::get,
};
use explore::Thing;
use live::{Live, VISITOR};
use reader::{Answer, Error, Reader, parse_address};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs, io,
    net::{IpAddr, SocketAddr},
    path::{Path as FilePath, PathBuf},
    sync::{Arc, RwLock},
    time::{Duration, SystemTime},
};
use store::{Store, registrable};
use tokio::{sync::Semaphore, task::spawn_blocking, time::sleep};

const DESCRIBED_AT_ONCE: usize = 4;
const CHECK_INTERVAL: Duration = Duration::from_secs(60);
type Loaded<T> = Arc<RwLock<Option<Arc<T>>>>;
type Database = Loaded<Reader>;
type Failure = (StatusCode, &'static str);
type Visitor = ConnectInfo<SocketAddr>;

#[derive(Clone)]
struct Data {
    database: Database,
    atlas: Loaded<Store>,
    live: Live,
    names: PathBuf,
    places: Arc<Semaphore>,
}

impl Data {
    async fn in_background<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Self) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        let _place = self.places.acquire().await.map_err(|_| FAILED)?;
        let data = self.clone();
        spawn_blocking(move || work(&data)).await.unwrap_or(Err(FAILED))
    }
}

#[derive(Serialize)]
struct Lookup {
    #[serde(flatten)]
    answer: Answer,
    ptr: Vec<String>,
}

type Cached<T> = ([(HeaderName, &'static str); 1], T);

const NOT_AN_ADDRESS: Failure = (StatusCode::BAD_REQUEST, "not an IP address\n");
const NEVER_CACHE: [(HeaderName, &str); 1] = [(CACHE_CONTROL, "no-store")];
const CACHED: (HeaderName, &str) = (CACHE_CONTROL, "public, max-age=3600");
const CACHED_BRIEFLY: (HeaderName, &str) = (CACHE_CONTROL, "public, max-age=300");
const CACHE_FOR_AN_HOUR: [(HeaderName, &str); 1] = [CACHED];

pub async fn router(
    database: impl Into<PathBuf>,
    atlas: impl Into<PathBuf>,
    names: impl Into<PathBuf>,
) -> Router {
    let (database, atlas) = tokio::join!(
        keep_loaded(database.into(), |path| Reader::open(path)),
        keep_loaded(atlas.into(), |path| Store::open(path)),
    );
    routes(Data {
        database,
        atlas,
        live: Live::default(),
        names: names.into(),
        places: Arc::new(Semaphore::new(DESCRIBED_AT_ONCE)),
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
        .route("/lookup/{address}", get(lookup))
        .route("/ptr/{address}", get(ptr))
        .route("/api/search", get(search))
        .route("/api/resolve", get(resolve))
        .route("/api/batch", get(batch))
        .route("/api/shared", get(shared))
        .route("/api/overview", get(overview))
        .route("/api/ip/{address}", get(explore_address))
        .route("/api/network/{address}/{length}", get(explore_network))
        .route("/api/report", get(where_to_report))
        .route("/api/domain/{name}", get(explore_domain))
        .route("/api/domain/{name}/addresses.txt", get(domain_addresses))
        .route("/api/domain/{name}/registration", get(domain_registration))
        .route("/api/domain/{name}/detection", get(domain_detection))
        .route("/api/{kind}/{id}", get(explore))
        .route("/api/{kind}/{id}/{list}", get(explore_list))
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
) -> Result<Cached<String>, Failure> {
    let address = visitor.ip().to_canonical();
    if !is_wanted(&address) {
        return Err((StatusCode::NOT_FOUND, "you are connected with the other type\n"));
    }
    Ok((NEVER_CACHE, format!("{address}\n")))
}

async fn own_country(
    State(data): State<Data>,
    ConnectInfo(visitor): Visitor,
) -> Result<Cached<String>, Failure> {
    let country = find_country(&data.database, &visitor.ip().to_string())?;
    Ok((NEVER_CACHE, country))
}

async fn country(
    State(data): State<Data>,
    Path(address): Path<String>,
) -> Result<Cached<String>, Failure> {
    let country = find_country(&data.database, &address)?;
    Ok((CACHE_FOR_AN_HOUR, country))
}

async fn lookup(
    State(data): State<Data>,
    Path(address): Path<String>,
) -> Result<Cached<Json<Lookup>>, Failure> {
    Ok((CACHE_FOR_AN_HOUR, Json(find_everything(&data, &address)?)))
}

async fn ptr(
    State(data): State<Data>,
    Path(address): Path<String>,
) -> Result<Cached<String>, Failure> {
    let names = find_names(&data.names, &address)?;
    if names.is_empty() {
        return Err((StatusCode::NOT_FOUND, "no name\n"));
    }
    Ok((CACHE_FOR_AN_HOUR, names.join("\n") + "\n"))
}

#[derive(Deserialize)]
struct Search {
    q: String,
}

const FAILED: Failure = (StatusCode::INTERNAL_SERVER_ERROR, "this went wrong\n");
const UNKNOWN: Failure = (StatusCode::NOT_FOUND, "nothing known about this\n");

type Text = Result<([(HeaderName, &'static str); 2], String), Failure>;

fn plain(body: String) -> Text {
    Ok(([CACHED, (CONTENT_TYPE, "text/plain")], body))
}

fn as_json(body: String) -> Text {
    Ok(([CACHED, (CONTENT_TYPE, "application/json")], body))
}

fn as_json_briefly(body: String) -> Text {
    Ok(([CACHED_BRIEFLY, (CONTENT_TYPE, "application/json")], body))
}

async fn search(State(data): State<Data>, Query(search): Query<Search>) -> Text {
    as_json(atlas::search(&*current(&data.atlas)?, &search.q))
}

async fn resolve(State(data): State<Data>, Query(search): Query<Search>) -> Text {
    let thing = Thing::find(&*current(&data.atlas)?, &search.q).ok_or(UNKNOWN)?;
    as_json(json!({ "kind": thing.kind, "id": thing.id }).to_string())
}

async fn batch(State(data): State<Data>, Query(search): Query<Search>) -> Text {
    let found = data.in_background(move |data| explore::batch(data, &search.q));
    as_json(found.await?.to_string())
}

async fn shared(State(data): State<Data>, Query(search): Query<Search>) -> Text {
    let found = data.in_background(move |data| explore::shared(data, &search.q));
    as_json(found.await?.to_string())
}

async fn overview(State(data): State<Data>) -> Text {
    as_json(describe_entity(&data, "overview", "all")?)
}

async fn explore_address(State(data): State<Data>, Path(address): Path<String>) -> Text {
    let found = data.in_background(move |data| describe_address(data, &address));
    as_json(found.await?.to_string())
}

async fn explore_network(
    State(data): State<Data>,
    Path((address, length)): Path<(String, u8)>,
) -> Text {
    let found = data.in_background(move |data| describe_network(data, &address, length));
    as_json(found.await?.to_string())
}

async fn explore(
    State(data): State<Data>,
    Path((kind, id)): Path<(String, String)>,
) -> Text {
    let found = data.in_background(move |data| describe_entity(data, &kind, &id));
    as_json(found.await?)
}

async fn explore_list(
    State(data): State<Data>,
    Path((kind, id, list)): Path<(String, String, String)>,
    Query(Page { page }): Query<Page>,
) -> Text {
    let atlas = current(&data.atlas)?;
    as_json(atlas::list(&atlas, &kind, &id, &list, page).ok_or(UNKNOWN)?)
}

async fn explore_domain(State(data): State<Data>, Path(name): Path<String>) -> Text {
    as_json(describe_domain(&data, &name).await?.to_string())
}

async fn domain_registration(State(data): State<Data>, Path(name): Path<String>) -> Text {
    as_json(find_registration(&data, &name).await?.to_string())
}

async fn domain_detection(State(data): State<Data>, Path(name): Path<String>) -> Text {
    let name = name.to_lowercase();
    registrable(&name).ok_or(UNKNOWN)?;
    let address = format!("https://{name}/");
    as_json_briefly(data.live.detection(&name, &address).await?.to_string())
}

async fn where_to_report(State(data): State<Data>, Query(search): Query<Search>) -> Text {
    as_json_briefly(report::find(&data, &search.q).await?.to_string())
}

async fn domain_addresses(State(data): State<Data>, Path(name): Path<String>) -> Text {
    let atlas = current(&data.atlas)?;
    plain(atlas::reverse_ranges(&atlas, &name).ok_or(UNKNOWN)?)
}

async fn find_registration(data: &Data, name: &str) -> Result<Value, Failure> {
    let name = name.to_lowercase();
    data.live.registration(registrable(&name).ok_or(UNKNOWN)?).await
}

async fn describe_domain(data: &Data, name: &str) -> Result<Value, Failure> {
    let store = current(&data.atlas)?;
    let (name, mut facts) = atlas::domain_facts(&store, name).ok_or(UNKNOWN)?;
    if !facts.contains_key("rank") {
        let records = data.live.records(&name).await;
        if facts.is_empty() || records.is_ok() {
            facts.insert("is_asked_now".into(), true.into());
            facts.extend(records?.as_object().cloned().unwrap_or_default());
        }
    }
    data.in_background(move |_| Ok(atlas::describe_domain(&store, &name, facts))).await
}

fn describe_entity(data: &Data, kind: &str, id: &str) -> Result<String, Failure> {
    atlas::entity(&*current(&data.atlas)?, kind, id).ok_or(UNKNOWN)
}

fn describe_address(data: &Data, text: &str) -> Result<Value, Failure> {
    let address = parse_address(text).ok_or(NOT_AN_ADDRESS)?;
    let mut description = json!(find_everything(data, text)?);
    let more = atlas::address(&*current(&data.atlas)?, address);
    let facts = description.as_object_mut().unwrap();
    facts.extend(more);
    let categories = explore::address_categories(address, facts);
    facts.insert("categories".into(), json!(categories));
    Ok(description)
}

fn describe_network(data: &Data, address: &str, length: u8) -> Result<Value, Failure> {
    let start = parse_address(address).ok_or(NOT_AN_ADDRESS)?;
    let longest = if start.is_ipv4() { 32 } else { 128 };
    let shortest = if start.is_ipv4() { 8 } else { 16 };
    if !(shortest..=longest).contains(&length) {
        return Err((
            StatusCode::BAD_REQUEST,
            "this network is too large or too small\n",
        ));
    }
    let (start, mut description) = atlas::network(&*current(&data.atlas)?, start, length);
    let facts = find_everything(data, &start.to_string())?;
    description["first_address"] = json!(facts);
    if let IpAddr::V4(start) = start {
        description["names"] = json!(names::of_network(&data.names, start, length));
    }
    Ok(description)
}

fn find_everything(data: &Data, address: &str) -> Result<Lookup, Failure> {
    let answer = find(&data.database, address)?;
    let ptr = find_names(&data.names, address)?;
    Ok(Lookup { answer, ptr })
}

fn find_names(directory: &FilePath, address: &str) -> Result<Vec<String>, Failure> {
    let address = parse_address(address).ok_or(NOT_AN_ADDRESS)?;
    Ok(names::names(directory, address))
}

fn find_country(database: &Database, address: &str) -> Result<String, Failure> {
    let answer = find(database, address)?;
    let country = answer.place.and_then(|place| place.country);
    let code = country.and_then(|country| country.code);
    code.map(|code| format!("{code}\n"))
        .ok_or((StatusCode::NOT_FOUND, "unknown country\n"))
}

fn current<T>(loaded: &Loaded<T>) -> Result<Arc<T>, Failure> {
    let loading = (StatusCode::SERVICE_UNAVAILABLE, "the database is not loaded yet\n");
    loaded.read().unwrap().clone().ok_or(loading)
}

fn find(database: &Database, address: &str) -> Result<Answer, Failure> {
    current(database)?.lookup(address).map_err(|error| match error {
        Error::InvalidAddress => NOT_AN_ADDRESS,
        _ => (StatusCode::INTERNAL_SERVER_ERROR, "the database is damaged\n"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
        middleware::map_request,
    };
    use tower::ServiceExt;

    async fn ask(path: &str, visitor: &str) -> (StatusCode, String) {
        let reader = std::env::var("IPLORE_DATABASE").ok();
        let reader = reader.map(|path| Arc::new(Reader::open(path).unwrap()));
        let visitor = SocketAddr::new(visitor.parse().unwrap(), 0);
        let request = Request::get(path).extension(ConnectInfo(visitor));
        let request = request.body(Body::empty()).unwrap();

        let database = Arc::new(RwLock::new(reader));
        let atlas = Loaded::default();
        let router = routes(Data {
            database,
            atlas,
            live: Live::default(),
            names: "missing".into(),
            places: Arc::new(Semaphore::new(1)),
        });
        let response = router.oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8(body.into()).unwrap())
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

    #[tokio::test]
    async fn names_need_no_database() {
        assert_eq!(ask("/ptr/1.1.1.1", "::1").await.0, StatusCode::NOT_FOUND);
        assert_eq!(ask("/ptr/x", "::1").await.0, StatusCode::BAD_REQUEST);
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
        assert_eq!(ask("/country/10.0.0.1", "1.1.1.1").await.0, StatusCode::NOT_FOUND);
        assert_eq!(ask("/lookup/x", "1.1.1.1").await.0, StatusCode::BAD_REQUEST);

        let (_, answer) = ask("/lookup/1.1.1.1", "192.0.2.1").await;
        let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["network"]["asn"], 13335);
        assert_eq!(answer["ptr"], serde_json::json!([]));
    }
}
