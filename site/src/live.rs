use std::{
    collections::HashMap,
    env,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant, SystemTime},
};

use axum::http::StatusCode;
use serde_json::{Value, json};
use tokio::{sync::Semaphore, task::spawn_blocking};
use ureq::Agent;

use crate::{UNKNOWN, answer::Failure};

const CONCURRENT: usize = 8;
const REMEMBERED: usize = 50_000;
const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);
const DAY: Duration = Duration::from_secs(86400);
const REGISTRATION_LASTS: Duration = DAY;
const DNS_LASTS: Duration = Duration::from_secs(6 * 3600);
const GOOGLE_LASTS: Duration = Duration::from_secs(300);
const FAILURE_LASTS: Duration = Duration::from_secs(600);
const EVERYONE: IpAddr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
const PER_MINUTE: usize = 120;
const PER_DAY: usize = 20_000;
const PER_VISITOR_AND_HOUR: usize = 150;
const TIMEOUT: Duration = Duration::from_secs(8);
const LARGEST_ANSWER: u64 = 1 << 20;
const UNKNOWN_DATE: &str = "1970-01-01";
const REGISTRY: &str = "https://rdap.org/domain";
const RESOLVER: &str = "https://cloudflare-dns.com/dns-query";
const A: u16 = 1;
const NS: u16 = 2;
const CNAME: u16 = 5;
const PTR: u16 = 12;
const MX: u16 = 15;
const AAAA: u16 = 28;

const SAFE_BROWSING: &str =
    "https://safebrowsing.googleapis.com/v4/threatMatches:find?key=";
static SAFE_BROWSING_KEY: LazyLock<Option<String>> =
    LazyLock::new(|| env::var("SAFE_BROWSING_KEY").ok());

const CHECK: &str = "filters ";
const ADVISORY: &str = "google ";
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

pub const BUSY: Failure = Failure::new(
    StatusCode::TOO_MANY_REQUESTS,
    "too_many_live_questions",
    "too many live questions, at most 150 per visitor and hour",
);
const NO_ANSWER: Failure =
    Failure::new(StatusCode::BAD_GATEWAY, "no_answer", "DNS did not answer");

type Remembered = (Instant, Option<Value>);
type Counted = HashMap<(IpAddr, Duration), (Instant, usize)>;

tokio::task_local! {
    pub static VISITOR: Option<IpAddr>;
}

#[derive(Clone)]
pub struct Live {
    agent: Agent,
    places: Arc<Semaphore>,
    answers: Arc<Mutex<HashMap<String, Remembered>>>,
    asked: Arc<Mutex<Counted>>,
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
        let found = self.ask(address, REGISTRATION_LASTS, |agent, address| {
            let object = get(agent, address, "application/rdap+json")?;
            Some(registration(&object))
        });
        found.await?.ok_or(UNKNOWN)
    }

    pub async fn records(&self, host: &str) -> Result<Value, Failure> {
        let found = self.ask(host.to_string(), DNS_LASTS, records);
        found.await?.ok_or(UNKNOWN)
    }

    pub async fn names(&self, address: IpAddr) -> Result<Vec<String>, Failure> {
        let found = self.ask(reverse_name(address), DNS_LASTS, |agent, name| {
            let question = format!("{RESOLVER}?name={name}&type=PTR");
            let answer = get(agent, &question, "application/dns-json")?;
            let is_answered = [0, 3].map(Some).contains(&answer["Status"].as_u64());
            is_answered.then(|| json!(values(&answer, PTR)))
        });
        let names = found.await?.ok_or(NO_ANSWER)?;
        Ok(items(&names).filter_map(Value::as_str).map(String::from).collect())
    }

    pub async fn detection(&self, host: &str, address: &str) -> Result<Value, Failure> {
        let address = address.split(['?', '#']).next().unwrap_or_default();
        let filters = self.ask(format!("{CHECK}{host}"), DNS_LASTS, |agent, subject| {
            ask_filters(agent, subject.strip_prefix(CHECK)?)
        });
        let google = format!("{ADVISORY}{address}");
        let google = self.ask(google, GOOGLE_LASTS, |agent, subject| {
            ask_google(agent, subject.strip_prefix(ADVISORY)?)
        });
        let (filters, google) = tokio::join!(filters, google);
        let filters = filters?.ok_or(UNKNOWN)?;
        let filters = google.ok().flatten().into_iter().chain(items(&filters).cloned());
        let filters: Vec<Value> = filters.collect();
        let blocked = filters.iter().filter(|filter| filter["is_blocked"] == true);
        Ok(json!({
            "host": host,
            "blocked": blocked.count(),
            "checked": filters.len(),
            "filters": filters,
        }))
    }

    async fn ask(
        &self,
        subject: String,
        lasts: Duration,
        question: fn(&Agent, &str) -> Option<Value>,
    ) -> Result<Option<Value>, Failure> {
        if let Some(answer) = self.remembered(&subject) {
            return Ok(answer);
        }
        if !self.may_ask(VISITOR.try_get().ok().flatten()) {
            return Err(BUSY);
        }

        let _place = self.places.acquire().await.map_err(|_| BUSY)?;
        let (agent, asked) = (self.agent.clone(), subject.clone());
        let answer = spawn_blocking(move || question(&agent, &asked)).await;
        let answer = answer.map_err(|_| BUSY)?;
        let lasts = if answer.is_some() { lasts } else { lasts.min(FAILURE_LASTS) };
        self.remember(subject, Instant::now() + lasts, answer.clone());
        Ok(answer)
    }

    fn remembered(&self, subject: &str) -> Option<Option<Value>> {
        let answers = self.answers.lock().unwrap();
        let (until, answer) = answers.get(subject)?;
        (Instant::now() < *until).then(|| answer.clone())
    }

    fn remember(&self, subject: String, until: Instant, answer: Option<Value>) {
        let mut answers = self.answers.lock().unwrap();
        if answers.len() >= REMEMBERED {
            answers.retain(|_, (until, _)| Instant::now() < *until);
        }
        if answers.len() >= REMEMBERED {
            answers.clear();
        }
        answers.insert(subject, (until, answer));
    }

    fn may_ask(&self, visitor: Option<IpAddr>) -> bool {
        let limits = [
            (Some(EVERYONE), MINUTE, PER_MINUTE),
            (Some(EVERYONE), DAY, PER_DAY),
            (visitor.map(household), HOUR, PER_VISITOR_AND_HOUR),
        ];
        let limits = limits.into_iter();
        let limits =
            limits.filter_map(|(who, window, most)| Some(((who?, window), most)));
        let limits: Vec<_> = limits.collect();

        let mut asked = self.asked.lock().unwrap();
        asked.retain(|(_, window), (start, _)| start.elapsed() < *window);
        let is_free = limits
            .iter()
            .all(|(key, most)| asked.get(key).is_none_or(|(_, count)| count < most));
        if is_free {
            for (key, _) in limits {
                asked.entry(key).or_insert((Instant::now(), 0)).1 += 1;
            }
        }
        is_free
    }
}

fn household(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(address) => Ipv6Addr::from_bits(address.to_bits() >> 64 << 64).into(),
        address => address,
    }
}

fn reverse_name(address: IpAddr) -> String {
    match address {
        IpAddr::V4(address) => {
            let [a, b, c, d] = address.octets();
            format!("{d}.{c}.{b}.{a}.in-addr.arpa")
        }
        IpAddr::V6(address) => {
            let digits = format!("{:032x}", address.to_bits());
            let digits = digits.chars().rev().map(|digit| format!("{digit}."));
            digits.collect::<String>() + "ip6.arpa"
        }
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

fn ask_filters(agent: &Agent, host: &str) -> Option<Value> {
    let question = &question(host);
    std::thread::scope(|scope| {
        let ask = |server| scope.spawn(move || ask_server(server, question));
        let unfiltered = ask(UNFILTERED);
        let filters = FILTERS.map(|(name, server)| (name, ask(server)));
        let control_d = scope.spawn(|| ask_over_https(agent, CONTROL_D, question));
        let filters = filters.into_iter().chain([("Control D", control_d)]);
        let verdicts: Vec<Value> = filters
            .filter_map(|(name, answer)| {
                let is_blocked = is_blocked(&answer.join().ok()??)?;
                Some(json!({ "name": name, "is_blocked": is_blocked }))
            })
            .collect();
        let exists = unfiltered.join().ok()??[3] & 15 == 0;
        (exists && !verdicts.is_empty()).then(|| json!(verdicts))
    })
}

fn ask_google(agent: &Agent, address: &str) -> Option<Value> {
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
    let is_blocked = items(&answer["matches"]).next().is_some();
    Some(json!({ "name": "Google Safe Browsing", "is_blocked": is_blocked }))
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
    fn questions_are_limited_by_visitor_and_altogether() {
        let live = Live::default();
        let visitor = |last: u8| Some(IpAddr::from([192, 0, 2, last]));
        let asked = (0..PER_MINUTE).filter(|_| live.may_ask(visitor(1))).count();
        assert_eq!(asked, PER_MINUTE);
        assert!(!live.may_ask(visitor(2)));

        live.asked.lock().unwrap().remove(&(EVERYONE, MINUTE));
        let asked = (0..PER_MINUTE).filter(|_| live.may_ask(visitor(1))).count();
        assert_eq!(asked, PER_VISITOR_AND_HOUR - PER_MINUTE);
        assert!(live.may_ask(visitor(2)));
        let [left, right] =
            ["2001:db8::1", "2001:db8::ffff:1"].map(|it| it.parse().unwrap());
        assert_eq!(household(left), household(right));
    }

    #[test]
    fn answers_are_kept_until_they_expire() {
        let live = Live::default();
        let answer = Some(json!(1));
        live.remember("new".into(), Instant::now() + MINUTE, answer.clone());
        live.remember("old".into(), Instant::now(), answer.clone());
        assert_eq!(live.remembered("new"), Some(answer));
        assert_eq!(live.remembered("old"), None);
    }

    #[test]
    fn reverse_names_are_spelled_backwards() {
        let name = |address: &str| reverse_name(address.parse().unwrap());
        assert_eq!(name("192.0.2.1"), "1.2.0.192.in-addr.arpa");
        let end = ".8.b.d.0.1.0.0.2.ip6.arpa";
        assert!(name("2001:db8::1").starts_with("1.0.0."));
        assert!(name("2001:db8::1").ends_with(end));
        assert_eq!(name("2001:db8::1").len(), 72);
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
