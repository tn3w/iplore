use std::{
    collections::HashMap,
    env,
    net::{Ipv4Addr, UdpSocket},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant, SystemTime},
};

use axum::http::StatusCode;
use serde_json::{Value, json};
use tokio::{sync::Semaphore, task::spawn_blocking};
use ureq::Agent;

use crate::{Failure, UNKNOWN};

const CONCURRENT: usize = 8;
const QUESTIONS_PER_MINUTE: usize = 120;
const REMEMBERED: usize = 10_000;
const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);
const DETECTION_LASTS: Duration = Duration::from_secs(300);
const TIMEOUT: Duration = Duration::from_secs(8);
const LARGEST_ANSWER: u64 = 1 << 20;
const UNKNOWN_DATE: &str = "1970-01-01";
const REGISTRY: &str = "https://rdap.org/domain";
const RESOLVER: &str = "https://cloudflare-dns.com/dns-query";
const A: u16 = 1;
const NS: u16 = 2;
const CNAME: u16 = 5;
const MX: u16 = 15;
const AAAA: u16 = 28;

const SAFE_BROWSING: &str =
    "https://safebrowsing.googleapis.com/v4/threatMatches:find?key=";
static SAFE_BROWSING_KEY: LazyLock<Option<String>> =
    LazyLock::new(|| env::var("SAFE_BROWSING_KEY").ok());

const CHECK: &str = "check ";
const DNS_TIMEOUT: Duration = Duration::from_secs(2);
const DNS_ATTEMPTS: usize = 2;
const DNS_HEADER: usize = 12;
const NO_SUCH_NAME: u8 = 3;
const UNFILTERED: Ipv4Addr = Ipv4Addr::new(1, 1, 1, 1);
const CONTROL_D: &str = "https://freedns.controld.com/p1";
const FILTERS: [(&str, Ipv4Addr); 4] = [
    ("Cloudflare", Ipv4Addr::new(1, 1, 1, 2)),
    ("Quad9", Ipv4Addr::new(9, 9, 9, 9)),
    ("OpenDNS", Ipv4Addr::new(208, 67, 222, 222)),
    ("DNS4EU", Ipv4Addr::new(86, 54, 11, 1)),
];
const BLOCK_PAGES: [[u8; 3]; 3] = [[0, 0, 0], [146, 112, 61], [51, 15, 69]];

const BUSY: Failure = (StatusCode::TOO_MANY_REQUESTS, "too many live questions\n");

type Remembered = (Instant, Option<Value>);

#[derive(Clone)]
pub struct Live {
    agent: Agent,
    places: Arc<Semaphore>,
    answers: Arc<Mutex<HashMap<String, Remembered>>>,
    asked: Arc<Mutex<(Option<Instant>, usize)>>,
}

impl Default for Live {
    fn default() -> Self {
        let config = Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .https_only(true)
            .user_agent("iplore (+https://github.com/tn3w/iplore)");
        Self {
            agent: config.build().into(),
            places: Arc::new(Semaphore::new(CONCURRENT)),
            answers: Arc::default(),
            asked: Arc::default(),
        }
    }
}

impl Live {
    pub async fn registration(&self, domain: &str) -> Result<Value, Failure> {
        let address = format!("{REGISTRY}/{domain}");
        let found = self.ask(address, |agent, address| {
            let object = get(agent, address, "application/rdap+json")?;
            Some(registration(&object))
        });
        found.await?.ok_or(UNKNOWN)
    }

    pub async fn records(&self, host: &str) -> Result<Value, Failure> {
        let found = self.ask(host.to_string(), records);
        found.await?.ok_or(UNKNOWN)
    }

    pub async fn detection(&self, host: &str, address: &str) -> Result<Value, Failure> {
        let address = address.split(['?', '#']).next().unwrap_or_default();
        let found = self.ask(format!("{CHECK}{host} {address}"), |agent, subject| {
            let (host, address) = subject.strip_prefix(CHECK)?.split_once(' ')?;
            detection(agent, host, address)
        });
        found.await?.ok_or(UNKNOWN)
    }

    async fn ask(
        &self,
        subject: String,
        question: fn(&Agent, &str) -> Option<Value>,
    ) -> Result<Option<Value>, Failure> {
        if let Some(answer) = self.remembered(&subject) {
            return Ok(answer);
        }
        if !self.may_ask() {
            return Err(BUSY);
        }

        let _place = self.places.acquire().await.map_err(|_| BUSY)?;
        let (agent, asked) = (self.agent.clone(), subject.clone());
        let answer = spawn_blocking(move || question(&agent, &asked)).await;
        let answer = answer.map_err(|_| BUSY)?;
        self.remember(subject, answer.clone());
        Ok(answer)
    }

    fn remembered(&self, subject: &str) -> Option<Option<Value>> {
        let answers = self.answers.lock().unwrap();
        let (asked, answer) = answers.get(subject)?;
        let lasts = if subject.starts_with(CHECK) { DETECTION_LASTS } else { HOUR };
        (asked.elapsed() < lasts).then(|| answer.clone())
    }

    fn remember(&self, subject: String, answer: Option<Value>) {
        let mut answers = self.answers.lock().unwrap();
        if answers.len() >= REMEMBERED {
            answers.clear();
        }
        answers.insert(subject, (Instant::now(), answer));
    }

    fn may_ask(&self) -> bool {
        let mut asked = self.asked.lock().unwrap();
        if asked.0.is_none_or(|start| start.elapsed() > MINUTE) {
            *asked = (Some(Instant::now()), 0);
        }
        asked.1 += 1;
        asked.1 <= QUESTIONS_PER_MINUTE
    }
}

fn get(agent: &Agent, address: &str, accept: &str) -> Option<Value> {
    let mut answer = agent.get(address).header("Accept", accept).call().ok()?;
    let body = answer.body_mut().with_config().limit(LARGEST_ANSWER).read_to_vec();
    serde_json::from_slice(&body.ok()?).ok()
}

fn registration(object: &Value) -> Value {
    let event = |name: &str| {
        let found = items(&object["events"]).find(|event| event["eventAction"] == name);
        let date = found.and_then(|event| event["eventDate"].as_str()?.get(..10));
        date.filter(|date| *date != UNKNOWN_DATE)
    };
    let registrar = entity(object, "registrar");
    let abuse = entity(object, "abuse")
        .or_else(|| items(&object["entities"]).find_map(|it| entity(it, "abuse")));
    let holder = entity(object, "registrant")
        .filter(|holder| contact(holder, "kind").is_none_or(|kind| kind != "individual"));
    json!({
        "status": object["status"],
        "registered": event("registration"),
        "changed": event("last changed"),
        "expires": event("expiration"),
        "registrar": registrar.and_then(|registrar| contact(registrar, "fn")),
        "holder": holder.and_then(|holder| contact(holder, "org")),
        "abuse_email": abuse.and_then(|abuse| contact(abuse, "email")),
    })
}

fn entity<'a>(object: &'a Value, role: &str) -> Option<&'a Value> {
    items(&object["entities"]).find(|it| items(&it["roles"]).any(|found| found == role))
}

fn contact<'a>(entity: &'a Value, field: &str) -> Option<&'a str> {
    let found = items(&entity["vcardArray"][1]).find(|entry| entry[0] == field)?;
    found[3].as_str().filter(|value| !value.is_empty())
}

fn records(agent: &Agent, host: &str) -> Option<Value> {
    let ask = |kind: &str| {
        let question = format!("{RESOLVER}?name={host}&type={kind}");
        get(agent, &question, "application/dns-json").unwrap_or_default()
    };
    let [v4, v6, name_servers, mail_servers] = std::thread::scope(|scope| {
        let asked = ["A", "AAAA", "NS", "MX"].map(|kind| scope.spawn(move || ask(kind)));
        asked.map(|answer| answer.join().unwrap_or_default())
    });

    let addresses = [values(&v4, A), values(&v6, AAAA)].concat();
    let name_servers = values(&name_servers, NS);
    let mail_servers = values(&mail_servers, MX);
    let is_unknown =
        addresses.is_empty() && name_servers.is_empty() && mail_servers.is_empty();
    (!is_unknown).then(|| {
        json!({
            "addresses": addresses,
            "aliases": values(&v4, CNAME),
            "is_signed": v4["AD"],
            "name_servers": name_servers,
            "mail_servers": mail_servers,
        })
    })
}

fn detection(agent: &Agent, host: &str, address: &str) -> Option<Value> {
    let question = question(host);
    let (exists, google, verdicts) = std::thread::scope(|scope| {
        let google = scope.spawn(|| ask_google(agent, address));
        let ask = |server| {
            let question = &question;
            scope.spawn(move || ask_server(server, question))
        };
        let unfiltered = ask(UNFILTERED);
        let filters = FILTERS.map(|(name, server)| (name, ask(server)));
        let control_d = scope.spawn(|| ask_over_https(agent, CONTROL_D, &question));
        let filters = filters.into_iter().chain([("Control D", control_d)]);
        let verdicts = filters.map(|(name, answer)| {
            let answer = answer.join().ok()??;
            Some(json!({ "name": name, "is_blocked": is_blocked(&answer)? }))
        });
        let verdicts: Vec<Option<Value>> = verdicts.collect();
        let answer = unfiltered.join().ok().flatten();
        let exists = answer.is_some_and(|answer| answer[3] & 15 == 0);
        (exists, google.join().ok().flatten(), verdicts)
    });
    let google = google.map(
        |is_blocked| json!({ "name": "Google Safe Browsing", "is_blocked": is_blocked }),
    );
    let filters: Vec<Value> =
        google.into_iter().chain(verdicts.into_iter().flatten()).collect();
    let blocked = filters.iter().filter(|filter| filter["is_blocked"] == true).count();
    (exists && !filters.is_empty()).then(|| {
        json!({
            "host": host,
            "blocked": blocked,
            "checked": filters.len(),
            "filters": filters,
        })
    })
}

fn ask_google(agent: &Agent, address: &str) -> Option<bool> {
    let key = SAFE_BROWSING_KEY.as_deref()?;
    let question = json!({
        "client": { "clientId": "iplore", "clientVersion": "1" },
        "threatInfo": {
            "threatTypes": ["MALWARE", "SOCIAL_ENGINEERING", "UNWANTED_SOFTWARE"],
            "platformTypes": ["ANY_PLATFORM"],
            "threatEntryTypes": ["URL"],
            "threatEntries": [{ "url": address }],
        },
    });
    let request = agent.post(format!("{SAFE_BROWSING}{key}"));
    let request = request.header("Content-Type", "application/json");
    let mut answer = request.send(question.to_string()).ok()?;
    let body = answer.body_mut().with_config().limit(LARGEST_ANSWER).read_to_vec();
    let answer: Value = serde_json::from_slice(&body.ok()?).ok()?;
    Some(items(&answer["matches"]).next().is_some())
}

fn question(host: &str) -> Vec<u8> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let [.., high, low] = now.unwrap_or_default().subsec_micros().to_be_bytes();
    let mut question = vec![high, low, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in host.split('.') {
        question.push(label.len() as u8);
        question.extend(label.bytes());
    }
    question.extend([0, 0, 1, 0, 1]);
    question
}

fn ask_server(server: Ipv4Addr, question: &[u8]) -> Option<Vec<u8>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((server, 53)).ok()?;
    socket.set_read_timeout(Some(DNS_TIMEOUT)).ok()?;
    let mut answer = [0; 2048];
    (0..DNS_ATTEMPTS).find_map(|_| {
        socket.send(question).ok()?;
        let length = socket.recv(&mut answer).ok()?;
        let answer = answer.get(..length)?;
        let is_ours = answer.get(..2)? == &question[..2]
            && answer.get(DNS_HEADER..question.len())? == &question[DNS_HEADER..];
        is_ours.then(|| answer.to_vec())
    })
}

fn ask_over_https(agent: &Agent, server: &str, question: &[u8]) -> Option<Vec<u8>> {
    let request = agent.post(server).header("Accept", "application/dns-message");
    let request = request.header("Content-Type", "application/dns-message");
    let mut answer = request.send(question).ok()?;
    let body = answer.body_mut().with_config().limit(LARGEST_ANSWER).read_to_vec();
    body.ok().filter(|answer| answer.len() > DNS_HEADER)
}

fn is_blocked(answer: &[u8]) -> Option<bool> {
    match answer[3] & 15 {
        0 => {
            let has_records = answer[6..8] != [0, 0];
            let [first, second, third, _] = *answer.last_chunk()?;
            Some(has_records && BLOCK_PAGES.contains(&[first, second, third]))
        }
        NO_SUCH_NAME => Some(true),
        _ => None,
    }
}

fn values(answer: &Value, kind: u16) -> Vec<String> {
    let records = items(&answer["Answer"]).filter(|record| record["type"] == kind);
    let values = records.filter_map(|record| record["data"].as_str());
    let values = values.filter_map(|value| value.split(' ').next_back());
    let values = values.map(|value| value.trim_end_matches('.').to_lowercase());
    values.filter(|value| !value.is_empty()).collect()
}

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_records_of_the_asked_type_count() {
        let answer = json!({ "Answer": [
            { "type": 5, "data": "shop.Example.net." },
            { "type": 15, "data": "10 mail.example.org." },
            { "type": 15, "data": "0 ." },
        ] });
        assert_eq!(values(&answer, CNAME), ["shop.example.net"]);
        assert_eq!(values(&answer, MX), ["mail.example.org"]);
        assert!(values(&json!(null), A).is_empty());
    }

    #[test]
    fn filters_block_with_a_block_page_or_a_denial() {
        let answer = |code: u8, records: u8, address: [u8; 4]| {
            let header = [0, 0, 0x81, 0x80 | code, 0, 1, 0, records, 0, 0, 0, 0];
            is_blocked(&[&header[..], &address].concat())
        };
        assert_eq!(answer(0, 1, [0, 0, 0, 0]), Some(true));
        assert_eq!(answer(0, 1, [146, 112, 61, 108]), Some(true));
        assert_eq!(answer(0, 1, [140, 82, 121, 4]), Some(false));
        assert_eq!(answer(0, 0, [0, 0, 0, 0]), Some(false));
        assert_eq!(answer(NO_SUCH_NAME, 0, [0, 0, 0, 0]), Some(true));
        assert_eq!(answer(2, 0, [0, 0, 0, 0]), None);
        assert_eq!(question("a.bc")[DNS_HEADER..], *b"\x01a\x02bc\0\0\x01\0\x01");
    }

    #[test]
    fn holders_who_are_people_stay_private() {
        let holder = |kind: &str| {
            let card =
                json!(["vcard", [["kind", {}, "text", kind], ["org", {}, "text", "A"]]]);
            let holder = json!({ "roles": ["registrant"], "vcardArray": card });
            registration(&json!({ "entities": [holder] }))["holder"].clone()
        };
        assert_eq!(holder("org"), "A");
        assert_eq!(holder("individual"), Value::Null);
    }
}
