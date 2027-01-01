// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use iplore::Client;
use iplore::api::{Companies, Error, Networks, Websites};

type Requests = Arc<Mutex<Vec<String>>>;

fn reply(status: u16, body: &str) -> String {
    let length = body.len();
    format!(
        "HTTP/1.1 {status} Reply\r\nRetry-After: 0\r\n\
         Last-Modified: Tue, 14 Nov 2023 22:13:20 GMT\r\nConnection: close\r\n\
         Content-Length: {length}\r\n\r\n{body}"
    )
}

fn serve(replies: Vec<String>) -> (Client, Requests) {
    let (address, requests) = serve_at(replies);
    (Client::new().with_base_url(&address), requests)
}

fn serve_at(replies: Vec<String>) -> (String, Requests) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let requests = Requests::default();
    let seen = requests.clone();
    std::thread::spawn(move || {
        for reply in replies {
            let mut stream = listener.accept().unwrap().0;
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = Vec::new();
            for line in reader.by_ref().lines().map_while(Result::ok) {
                if line.is_empty() {
                    break;
                }
                head.push(line.to_lowercase());
            }
            let length =
                head.iter().find_map(|line| line.strip_prefix("content-length: "));
            let mut body = vec![0; length.map_or(0, |length| length.parse().unwrap())];
            reader.read_exact(&mut body).unwrap();
            let path = head[0].split(' ').nth(1).unwrap();
            let body = String::from_utf8(body).unwrap();
            let agent = head.iter().find_map(|line| line.strip_prefix("user-agent: "));
            let agent = agent.filter(|agent| !agent.starts_with("iplore-rust/"));
            let agent = agent.unwrap_or_default();
            seen.lock().unwrap().push(format!("{path}{body}{agent}"));
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    (address, requests)
}

#[test]
fn calls_build_the_documented_url() {
    let page = reply(200, r#"{"total": 0, "page": 2, "pages": 0, "items": []}"#);
    let (client, requests) = serve(vec![
        reply(200, "{}"),
        page,
        reply(200, r#"{"items": []}"#),
        reply(404, ""),
        reply(400, ""),
        reply(200, "{}"),
        reply(200, "{}"),
        reply(200, "{}"),
        reply(200, r#"{"items": []}"#),
        reply(200, r#"{"total": 1, "items": [{"kind": "asn", "id": "1"}]}"#),
        reply(200, r#"{"total": null, "unknown": null, "items": null}"#),
    ]);

    client.lookup("2606:4700::1").unwrap();
    let filters = Websites {
        category: "ipv6",
        not: "no_mail_server",
        page: 2,
        limit: 9,
        ..<_>::default()
    };
    client.websites(filters).unwrap();
    client.batch(&["1.1.1.1,8.8.8.8", "AS3320"]).unwrap();
    client.page("company", "a/b c").unwrap_err();
    client.lookup("").unwrap_err();
    client.my_lookup().unwrap();
    let filters = Companies { category: "banking", country: "DE", ..<_>::default() };
    client.companies(filters).unwrap();
    client.check_email("someone@example.org").unwrap();
    client.check_emails(&["someone@example.org", "", "a.com"]).unwrap();
    assert_eq!(client.search("one").unwrap()[0].id, "1");
    let empty = client.entries("asn", "1", "peers", 1, 1000).unwrap();
    assert_eq!(empty, <_>::default());

    let expected = [
        "/lookup/2606%3a4700%3a%3a1",
        "/api/websites?category=ipv6&not=no_mail_server&page=2&limit=9",
        r#"/api/batch["1.1.1.1,8.8.8.8","AS3320"]"#,
        "/api/company/a%2fb%20c",
        "/lookup/%20",
        "/lookup",
        "/api/companies?category=banking&country=de&page=0",
        "/api/email/example.org",
        r#"/api/email["example.org","","a.com"]"#,
        "/api/search?q=one",
        "/api/asn/1/peers?page=1&limit=1000",
    ];
    assert_eq!(*requests.lock().unwrap(), expected);
}

#[test]
fn a_program_can_name_itself() {
    let (client, requests) = serve(vec![reply(200, "{}"), reply(200, "{}")]);
    client.lookup("1.1.1.1").unwrap();
    let client = client.with_user_agent("shop/1.0").with_timeout(Duration::from_secs(5));
    client.lookup("1.1.1.1").unwrap();
    assert_eq!(*requests.lock().unwrap(), ["/lookup/1.1.1.1", "/lookup/1.1.1.1shop/1.0"]);
}

#[test]
fn large_batches_are_split() {
    let (client, requests) = serve(vec![reply(200, r#"{"items": [{"kind": "ip"}]}"#); 3]);

    let answers = client.batch(&["1.1.1.1"; 2500]).unwrap();

    assert_eq!(answers.len(), 3);
    assert_eq!(requests.lock().unwrap().len(), 3);
}

#[test]
fn items_go_through_all_pages() {
    let first = r#"{"next": "/api/websites?page=1", "items": [{"id": "a"}]}"#;
    let last = r#"{"next": null, "items": [{"id": "b"}]}"#;
    let (client, requests) = serve(vec![reply(200, first), reply(200, last)]);

    let page = client.websites(Websites::default()).unwrap();
    let names: Vec<String> = client.items(page).map(|item| item.unwrap().id).collect();

    assert_eq!(names, ["a", "b"]);
    assert_eq!(requests.lock().unwrap()[1], "/api/websites?page=1");
}

#[test]
fn entry_ids_follow_the_pages() {
    let link = "Reply\r\nLink: </second?page=1>; rel=\"next\"";
    let first = reply(200, "a.com\nb.com\n").replacen("Reply", link, 1);
    let (client, requests) = serve(vec![first, reply(200, "c.com\n")]);

    let ids = client.entry_ids("network", "1.1.1.0/24", "websites").unwrap();

    assert_eq!(ids, ["a.com", "b.com", "c.com"]);
    let expected = ["/api/network/1.1.1.0/24/websites?format=txt", "/second?page=1"];
    assert_eq!(*requests.lock().unwrap(), expected);
}

#[test]
fn files_are_downloaded_only_when_they_are_new() {
    let (client, requests) = serve(vec![reply(200, "1.2.3.4"), reply(304, "")]);
    let path = std::env::temp_dir().join("iplore-download-test.netset");
    let _ = std::fs::remove_file(&path);

    assert!(client.download("tor.netset", &path).unwrap());
    let modified = path.metadata().unwrap().modified().unwrap();
    assert_eq!(modified, UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    assert!(!client.download("tor.netset", &path).unwrap());

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "1.2.3.4");
    std::fs::remove_file(&path).unwrap();
    assert_eq!(requests.lock().unwrap()[0], "/downloads/tor.netset");
}

#[test]
fn files_come_from_the_mirror_if_the_server_fails() {
    let cut = reply(200, "1.2.3.4").replace("Length: 7", "Length: 9");
    let (server, _) = serve(vec![cut, reply(521, "")]);
    let (mirror, requests) = serve_at(vec![reply(200, "1.2.3.4"), reply(404, "")]);
    let client = server.with_retries(0).with_mirror_url(&mirror);
    let path = std::env::temp_dir().join("iplore-mirror-test.netset");
    let _ = std::fs::remove_file(&path);

    assert!(client.download("tor.netset", &path).unwrap());
    std::fs::remove_file(&path).unwrap();
    let failure = client.download("tor.netset", &path).unwrap_err();

    assert!(matches!(failure, Error::Api { status: 521, .. }));
    assert!(!path.exists());
    assert_eq!(*requests.lock().unwrap(), ["/tor.netset", "/tor.netset"]);
}

#[test]
fn temporary_failures_are_retried() {
    let answer = r#"{"network": {"asn": 13335}, "ptr": ["one.one.one.one"]}"#;
    let (client, requests) = serve(vec![reply(503, "busy"), reply(200, answer)]);

    let answer = client.lookup("1.1.1.1").unwrap();

    assert_eq!(answer.network.unwrap().asn, Some(13335));
    assert_eq!(answer.ptr.unwrap(), ["one.one.one.one"]);
    let unknown: iplore::api::Lookup = serde_json::from_str(r#"{"ptr": null}"#).unwrap();
    assert_eq!(unknown.ptr, None);
    assert_eq!(requests.lock().unwrap().len(), 2);
}

#[test]
fn errors_tell_the_code() {
    let body = r#"{"error": "unknown", "message": "nothing known about this"}"#;
    let (client, _) = serve(vec![reply(404, body)]);

    let error = client.domain("example.invalid").unwrap_err();

    assert_eq!(error.to_string(), "unknown: nothing known about this");
    assert!(matches!(error, Error::Api { status: 404, .. }));
}

#[test]
fn live_answers_fit_the_types() {
    let Ok(address) = std::env::var("IPLORE_LIVE") else { return };
    let client = Client::new().with_base_url(&address);

    assert!(client.lookup("185.220.101.1").unwrap().network.is_some());
    assert_eq!(client.country("8.8.8.8").unwrap(), "US");
    assert_eq!(client.ptr("8.8.8.8").unwrap(), ["dns.google"]);
    assert_eq!(client.my_lookup().unwrap().ip, client.my_address().unwrap());
    assert!(!client.search("cloudflare").unwrap().is_empty());
    assert_eq!(client.batch(&["1.1.1.1", "AS3320"]).unwrap().len(), 2);
    assert!(client.shared(&["github.com", "npmjs.com"]).unwrap().total > 0);
    let filters = Websites { category: "ipv6", ending: "de", ..<_>::default() };
    assert_eq!(client.websites(filters).unwrap().items.len(), 50);
    let filters = Networks { category: "hosting", country: "DE", ..<_>::default() };
    assert_eq!(client.networks(filters).unwrap().items.len(), 50);
    let filters = Companies { category: "banking", ..<_>::default() };
    assert_eq!(client.companies(filters).unwrap().items.len(), 50);
    assert!(client.path("AS3320", "github.com").unwrap().hops.len() > 1);
    assert_eq!(client.summary("1.1.1.1 GET /\n8.8.8.8").unwrap().addresses, 2);
    client.report("https://example.pages.dev/login").unwrap();
    assert!(!client.overview().unwrap().lists.is_empty());
    assert!(!client.sources().unwrap().sources.is_empty());
    client.address("185.220.101.1").unwrap();
    client.address("8.8.8.8").unwrap();
    client.listings("1.1.1.1").unwrap();
    assert!(!client.network("140.82.121.0", 24).unwrap().routes.is_empty());
    client.network("8.0.0.0", 9).unwrap();
    client.domain("github.com").unwrap();
    assert!(!client.entry_ids("domain", "github.com", "addresses").unwrap().is_empty());
    assert!(client.registration("github.com").unwrap().registrar.is_some());
    client.detection("github.com").unwrap();
    assert!(!client.similar("paypal.com").unwrap().items.is_empty());
    assert_eq!(client.check("github.com").unwrap().checks.len(), 10);
    let email = client.check_email("someone@yopmail.com").unwrap();
    assert!(email.domain.is_disposable && !email.mail_servers.is_empty());
    let emails = client.check_emails(&["yopmail.com", "", "gmail.com"]).unwrap();
    assert_eq!(emails.len(), 3);
    assert!(emails[1].error.is_some() && emails[2].r#type == "mailbox");
    assert!(!client.dns("github.com").unwrap().records.is_empty());
    let kinds = [("asn", "3320"), ("country", "de"), ("tld", "de"), ("category", "ipv6")];
    for (kind, id) in kinds {
        assert!(!client.page(kind, id).unwrap().lists.is_empty());
    }
    assert_eq!(client.entries("asn", "3320", "prefixes", 1, 100).unwrap().page, 1);
}
