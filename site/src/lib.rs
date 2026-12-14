mod mcp;
mod names;

use axum::{
    Json, Router,
    extract::{ConnectInfo, Path, Request, State},
    http::{
        StatusCode,
        header::{CACHE_CONTROL, HeaderName, LOCATION},
    },
    response::{IntoResponse, Response},
    routing::get,
};
use reader::{Answer, Error, Reader, parse_address};
use serde::Serialize;
use std::{
    fs, io,
    net::SocketAddr,
    path::{Path as FilePath, PathBuf},
    sync::{Arc, RwLock},
    time::{Duration, SystemTime},
};
use tokio::{task::spawn_blocking, time::sleep};

const CHECK_INTERVAL: Duration = Duration::from_secs(60);
type Database = Arc<RwLock<Option<Reader>>>;
type Failure = (StatusCode, &'static str);
type Visitor = ConnectInfo<SocketAddr>;

#[derive(Clone)]
struct Data {
    database: Database,
    names: PathBuf,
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
const CACHE_FOR_AN_HOUR: [(HeaderName, &str); 1] =
    [(CACHE_CONTROL, "public, max-age=3600")];

pub async fn router(path: impl Into<PathBuf>, names: impl Into<PathBuf>) -> Router {
    let (path, database) = (path.into(), Database::default());
    let loaded = update(&path, &database, None).await;
    tokio::spawn(keep_updated(path, database.clone(), loaded));
    routes(Data { database, names: names.into() })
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
        .route("/ip", get(own_address))
        .route("/ipv4", get(own_ipv4))
        .route("/ipv6", get(own_ipv6))
        .route("/country", get(own_country))
        .route("/country/{address}", get(country))
        .route("/lookup/{address}", get(lookup))
        .route("/ptr/{address}", get(ptr))
        .route_service("/mcp", mcp::service(data.clone()))
        .with_state(data)
}

async fn keep_updated(path: PathBuf, database: Database, mut loaded: Option<SystemTime>) {
    loop {
        sleep(CHECK_INTERVAL).await;
        loaded = update(&path, &database, loaded).await;
    }
}

async fn update(
    path: &FilePath,
    database: &Database,
    loaded: Option<SystemTime>,
) -> Option<SystemTime> {
    let modified = fs::metadata(path).and_then(|file| file.modified()).ok();
    if modified.is_none() || modified == loaded {
        return loaded;
    }
    match open(path.into()).await {
        Ok(reader) => *database.write().unwrap() = Some(reader),
        Err(error) => eprintln!("cannot load {}: {error}", path.display()),
    }
    modified
}

async fn open(path: PathBuf) -> io::Result<Reader> {
    spawn_blocking(|| Reader::open(path)).await.map_err(io::Error::other)?
}

async fn own_address(ConnectInfo(visitor): Visitor) -> Cached<String> {
    (NEVER_CACHE, format!("{}\n", visitor.ip().to_canonical()))
}

async fn own_ipv4(visitor: Visitor) -> Response {
    if !visitor.ip().to_canonical().is_ipv4() {
        return redirect("https://ipv4.tn3w.dev");
    }
    own_address(visitor).await.into_response()
}

async fn own_ipv6(visitor: Visitor) -> Response {
    if !visitor.ip().to_canonical().is_ipv6() {
        return redirect("https://ipv6.tn3w.dev");
    }
    own_address(visitor).await.into_response()
}

fn redirect(address: &'static str) -> Response {
    let headers = [(LOCATION, address), (CACHE_CONTROL, "no-store")];
    (StatusCode::TEMPORARY_REDIRECT, headers, format!("see {address}\n")).into_response()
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

fn find(database: &Database, address: &str) -> Result<Answer, Failure> {
    let database = database.read().unwrap();
    let loading = (StatusCode::SERVICE_UNAVAILABLE, "the database is not loaded yet\n");
    database.as_ref().ok_or(loading)?.lookup(address).map_err(|error| match error {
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
        let reader = reader.map(|path| Reader::open(path).unwrap());
        let visitor = SocketAddr::new(visitor.parse().unwrap(), 0);
        let request = Request::get(path).extension(ConnectInfo(visitor));
        let request = request.body(Body::empty()).unwrap();

        let database = Arc::new(RwLock::new(reader));
        let router = routes(Data { database, names: "missing".into() });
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
        assert_eq!(ask("/ipv6", "2001:db8::1").await, found("2001:db8::1"));
        let redirected = |body: &str| (StatusCode::TEMPORARY_REDIRECT, body.into());
        let (ipv4, ipv6) = ("see https://ipv4.tn3w.dev\n", "see https://ipv6.tn3w.dev\n");
        assert_eq!(ask("/ipv4", "2001:db8::1").await, redirected(ipv4));
        assert_eq!(ask("/ipv6", "::ffff:192.0.2.1").await, redirected(ipv6));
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

            let router =
                router("missing", "missing").await.layer(map_request(trust_local_proxy));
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
