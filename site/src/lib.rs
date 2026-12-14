use axum::{
    Json, Router,
    extract::{ConnectInfo, Path, Request, State},
    http::{
        StatusCode,
        header::{CACHE_CONTROL, HeaderName},
    },
    routing::get,
};
use reader::{Answer, Error, Reader};
use std::{
    fs, io,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::{Arc, RwLock},
    time::{Duration, SystemTime},
};
use tokio::{task::spawn_blocking, time::sleep};

const CHECK_INTERVAL: Duration = Duration::from_secs(60);
type Database = Arc<RwLock<Option<Reader>>>;
type Failure = (StatusCode, &'static str);
type Visitor = ConnectInfo<SocketAddr>;
type Cached<T> = ([(HeaderName, &'static str); 1], T);

const NEVER_CACHE: [(HeaderName, &str); 1] = [(CACHE_CONTROL, "no-store")];
const CACHE_FOR_AN_HOUR: [(HeaderName, &str); 1] =
    [(CACHE_CONTROL, "public, max-age=3600")];

pub fn router(path: impl Into<PathBuf>) -> Router {
    let database = Database::default();
    tokio::spawn(keep_updated(path.into(), database.clone()));
    routes(database)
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

fn routes(database: Database) -> Router {
    Router::new()
        .route("/ip", get(|visitor| own_address(visitor, |_| true)))
        .route("/ipv4", get(|visitor| own_address(visitor, IpAddr::is_ipv4)))
        .route("/ipv6", get(|visitor| own_address(visitor, IpAddr::is_ipv6)))
        .route("/country", get(own_country))
        .route("/country/{address}", get(country))
        .route("/lookup/{address}", get(lookup))
        .with_state(database)
}

async fn keep_updated(path: PathBuf, database: Database) {
    let mut loaded: Option<SystemTime> = None;
    loop {
        let modified = fs::metadata(&path).and_then(|file| file.modified()).ok();
        if modified.is_some() && modified != loaded {
            match open(path.clone()).await {
                Ok(reader) => *database.write().unwrap() = Some(reader),
                Err(error) => eprintln!("cannot load {}: {error}", path.display()),
            }
            loaded = modified;
        }
        sleep(CHECK_INTERVAL).await;
    }
}

async fn open(path: PathBuf) -> io::Result<Reader> {
    spawn_blocking(|| Reader::open(path)).await.map_err(io::Error::other)?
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
    State(database): State<Database>,
    ConnectInfo(visitor): Visitor,
) -> Result<Cached<String>, Failure> {
    let country = find_country(&database, &visitor.ip().to_string())?;
    Ok((NEVER_CACHE, country))
}

async fn country(
    State(database): State<Database>,
    Path(address): Path<String>,
) -> Result<Cached<String>, Failure> {
    let country = find_country(&database, &address)?;
    Ok((CACHE_FOR_AN_HOUR, country))
}

async fn lookup(
    State(database): State<Database>,
    Path(address): Path<String>,
) -> Result<Cached<Json<Answer>>, Failure> {
    let answer = find(&database, &address)?;
    Ok((CACHE_FOR_AN_HOUR, Json(answer)))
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
        Error::InvalidAddress => (StatusCode::BAD_REQUEST, "not an IP address\n"),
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

        let router = routes(Arc::new(RwLock::new(reader)));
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

            let router =
                routes(Database::default()).layer(map_request(trust_local_proxy));
            let response = router.oneshot(request).await.unwrap();
            assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            assert_eq!(body, expected);
        }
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
    }
}
