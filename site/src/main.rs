use std::{env, net::SocketAddr};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let (database, address) = match arguments.as_slice() {
        [database] => (database, "127.0.0.1:8000"),
        [database, address] => (database, address.as_str()),
        _ => panic!("usage: iplore-site <iplore-full.ipl> [address]"),
    };
    let listener = TcpListener::bind(address).await.expect("address is free");
    println!("http://{address}");

    let router = iplore_site::router(database);
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service).await.expect("server runs");
}
