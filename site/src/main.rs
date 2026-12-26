// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use axum::middleware::map_request;
use iplore_site::{router, trust_local_proxy};
use std::{env, net::SocketAddr};
use tokio::{
    net::TcpListener,
    signal::unix::{SignalKind, signal},
};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let (database, atlas, names, address) = match arguments.as_slice() {
        [database, atlas, names] => (database, atlas, names, "127.0.0.1:8000"),
        [database, atlas, names, address] => (database, atlas, names, address.as_str()),
        _ => panic!(
            "usage: iplore-site <iplore-full.ipl> <atlas.db> <directory of rdns-scanner> \
             [address]"
        ),
    };
    let static_files = memory_serve::load!()
        .enable_clean_url(true)
        .fallback(Some("/404.html"))
        .into_router();
    let router = router(database, atlas, names).await;
    let router = router.layer(map_request(trust_local_proxy)).merge(static_files);

    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    let listener = TcpListener::bind(address).await.expect("address is free");
    println!("http://{address}");
    axum::serve(listener, service)
        .with_graceful_shutdown(stopped())
        .await
        .expect("server runs");
}

async fn stopped() {
    let mut signals = signal(SignalKind::terminate()).expect("signals work");
    signals.recv().await;
}
