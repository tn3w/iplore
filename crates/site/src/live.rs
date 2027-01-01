// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

use axum::http::StatusCode;
use serde_json::{Value, json};
use tokio::{sync::Semaphore, task::spawn_blocking};
use ureq::{Agent, Body, Error, config::IpFamily, http::Response};

use crate::{UNKNOWN, answer::Failure, ending, items, texts};

const CONCURRENT: usize = 32;
const REMEMBERED: usize = 50_000;
const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);
const DAY: Duration = Duration::from_secs(86400);
const FAILURE_LASTS: Duration = Duration::from_secs(600);
const PER_VISITOR_AND_HOUR: usize = 1_000;
const TIMEOUT: Duration = Duration::from_secs(8);
// a new connection takes several times as long as the question itself
const IDLE: Duration = Duration::from_secs(120);
const LARGEST_ANSWER: u64 = 1 << 20;
const NEW_DAYS: i64 = 30;
const DAYS_TO_1970: i64 = 719_469;
const UNKNOWN_DATE: &str = "1970-01-01";
const REGISTRIES: &str = "https://data.iana.org/rdap/dns.json";
const UNLISTED_REGISTRIES: [(&str, &str); 8] = [
    ("ac", "https://rdap.identitydigital.services/rdap/"),
    ("ch", "https://rdap.nic.ch/"),
    ("de", "https://rdap.denic.de/"),
    ("io", "https://rdap.identitydigital.services/rdap/"),
    ("li", "https://rdap.nic.li/"),
    ("me", "https://rdap.identitydigital.services/rdap/"),
    ("sh", "https://rdap.identitydigital.services/rdap/"),
    ("us", "https://rdap.nic.us/"),
];
const RESOLVER: &str = "https://cloudflare-dns.com/dns-query";
const A: u16 = 1;
const NS: u16 = 2;
const CNAME: u16 = 5;
const PTR: u16 = 12;
const MX: u16 = 15;
const AAAA: u16 = 28;
/// Only what a check of mail needs, each type is a question of its own.
pub const MAIL_RECORDS: &[(&str, u16)] =
    &[("A", A), ("AAAA", AAAA), ("MX", MX), ("TXT", TXT)];
pub const TEXT_RECORDS: &[(&str, u16)] = &[("TXT", TXT)];
pub const ALL_RECORDS: &[(&str, u16)] = &[
    ("A", A),
    ("AAAA", AAAA),
    ("CNAME", CNAME),
    ("NS", NS),
    ("MX", MX),
    ("TXT", TXT),
    ("CAA", 257),
    ("SOA", 6),
    ("SRV", 33),
    ("HTTPS", 65),
];
const TXT: u16 = 16;

struct Source<'a> {
    name: &'a str,
    lasts: Duration,
    most: usize,
    window: Duration,
}

const IANA: Source = Source { name: "iana", lasts: DAY, most: 60, window: MINUTE };
const REGISTRY: Source =
    Source { name: "registry", lasts: DAY, most: 20, window: Duration::from_secs(10) };
const DNS: Source = Source {
    name: "dns",
    lasts: Duration::from_secs(6 * 3600),
    most: 1_200,
    window: MINUTE,
};
/// The records themselves are promised as they are right now.
const RECORDS: Source = Source { lasts: Duration::from_secs(300), ..DNS };
const REVERSE: Source = Source { name: "reverse", ..DNS };
const BLOCKLISTS: Source =
    Source { name: "blocklists", lasts: HOUR, most: 300, window: MINUTE };
const BLOCKLIST_ZONES: [(&str, &str); 3] = [
    ("s5h.net", "all.s5h.net"),
    ("blocklist.de", "bl.blocklist.de"),
    ("DroneBL", "dnsbl.dronebl.org"),
];
// a lost packet costs little, a slow server still has time to answer
const DNS_TIMEOUTS: [Duration; 3] =
    [Duration::from_millis(400), Duration::from_secs(1), Duration::from_secs(2)];
const DNS_ATTEMPTS: usize = 2;
const DNS_HEADER: usize = 12;
const NO_SUCH_NAME: u8 = 3;
const DNS_PORT: u16 = 53;
const UNFILTERED: IpAddr = IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1));
const CONTROL_D: &str = "https://freedns.controld.com/p1";
const QUAD9: IpAddr = IpAddr::V6(Ipv6Addr::new(0x2620, 0xfe, 0, 0, 0, 0, 0, 0xfe));
const FILTERS: [(&str, IpAddr); 4] = [
    ("Cloudflare", IpAddr::V4(Ipv4Addr::new(1, 1, 1, 2))),
    // over IPv4 it does not answer our host
    ("Quad9", QUAD9),
    ("OpenDNS", IpAddr::V4(Ipv4Addr::new(208, 67, 222, 222))),
    ("DNS4EU", IpAddr::V4(Ipv4Addr::new(86, 54, 11, 1))),
];
const BLOCK_PAGES: [[u8; 3]; 3] = [[0, 0, 0], [146, 112, 61], [51, 15, 69]];

pub const BUSY: Failure = Failure::new(
    StatusCode::TOO_MANY_REQUESTS,
    "too_many_live_questions",
    "too many live questions, try again in a minute, at most 1,000 per visitor and hour",
);
// Cloudflare replaces the body of a 502, a 503 arrives as it is
const NO_ANSWER: Failure =
    Failure::new(StatusCode::SERVICE_UNAVAILABLE, "no_answer", "DNS did not answer");

const REGISTRY_REFUSED: Failure = Failure::new(
    StatusCode::SERVICE_UNAVAILABLE,
    "no_answer",
    "the registry did not answer",
);

const ONLY_IPV4: Failure =
    Failure::invalid("only_ipv4", "the blocklists are only asked about IPv4 addresses");

type Remembered = (Instant, Option<Value>);
type Counted = HashMap<(String, Option<IpAddr>), (Instant, usize)>;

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
            // the registry of .uk refuses the IPv6 network of our host
            .ip_family(IpFamily::Ipv4Only)
            .max_idle_age(IDLE)
            .max_idle_connections_per_host(CONCURRENT)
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
        let servers = self.ask(REGISTRIES.to_string(), &IANA, |agent, address| {
            Some(registry_servers(&get(agent, address, "application/json")?))
        });
        let servers = servers.await?.unwrap_or_else(known_registries);
        let server = servers[ending(domain)].as_str().ok_or(UNKNOWN)?;
        let registry = Source { name: server, ..REGISTRY };
        let found = self.ask(format!("{server}domain/{domain}"), &registry, ask_registry);
        let found = found.await?.ok_or(REGISTRY_REFUSED)?;
        if found.is_null() { Err(UNKNOWN) } else { Ok(found) }
    }

    pub async fn records(&self, host: &str) -> Result<Value, Failure> {
        let found = self.ask(host.to_string(), &DNS, records);
        let found = found.await?.ok_or(NO_ANSWER)?;
        if found.is_null() { Err(UNKNOWN) } else { Ok(found) }
    }

    pub async fn dns(
        &self,
        host: &str,
        types: &'static [(&str, u16)],
    ) -> Result<Value, Failure> {
        let subject = records_of(host, types);
        let host = host.to_string();
        let question = move |agent: &Agent, _: &str| ask_records(agent, &host, types);
        self.ask(subject, &RECORDS, question).await?.ok_or(NO_ANSWER)
    }

    /// How long the records of `dns` are still kept, never longer than their TTL.
    pub fn seconds_left(&self, host: &str, types: &[(&str, u16)]) -> u64 {
        let answers = self.answers.lock().unwrap();
        let until = answers.get(&records_of(host, types)).map(|(until, _)| *until);
        until.map_or(0, |it| it.saturating_duration_since(Instant::now()).as_secs())
    }

    pub async fn names(&self, address: IpAddr) -> Result<Vec<String>, Failure> {
        let found = self.ask(reverse_name(address), &REVERSE, |agent, name| {
            let answer = resolve(agent, name, "PTR")?;
            is_answered(&answer).then(|| json!(values(&answer, PTR)))
        });
        Ok(texts(&found.await?.ok_or(NO_ANSWER)?))
    }

    pub async fn detection(&self, host: &str) -> Result<Value, Failure> {
        let name = host.to_string();
        let question = move |agent: &Agent, _: &str| ask_filters(agent, &name);
        let filters = self.ask(format!("filters {host}"), &DNS, question);
        let filters = filters.await?.ok_or(UNKNOWN)?;
        let blocked = items(&filters).filter(|filter| filter["is_blocked"] == true);
        Ok(json!({
            "kind": "domain",
            "id": host,
            "blocked": blocked.count(),
            "checked": items(&filters).count(),
            "filters": filters,
        }))
    }

    pub async fn listings(&self, address: IpAddr) -> Result<Value, Failure> {
        if !address.is_ipv4() {
            return Err(ONLY_IPV4);
        }
        let name = reverse_name(address).replace(".in-addr.arpa", "");
        let subject = format!("listed {name}");
        let question = move |agent: &Agent, _: &str| ask_blocklists(agent, &name);
        let found = self.ask(subject, &BLOCKLISTS, question);
        Ok(listings_of(address, found.await?.ok_or(NO_ANSWER)?))
    }

    async fn ask(
        &self,
        subject: String,
        source: &Source<'_>,
        question: impl FnOnce(&Agent, &str) -> Option<Value> + Send + 'static,
    ) -> Result<Option<Value>, Failure> {
        if let Some(answer) = self.remembered(&subject) {
            return Ok(answer);
        }
        if !self.may_ask(source, VISITOR.try_get().ok().flatten()) {
            return Err(BUSY);
        }

        let _place = self.places.acquire().await.map_err(|_| BUSY)?;
        let (live, lasts) = (self.clone(), source.lasts);
        // remembered in here, so a late answer is there for the next visitor
        let answer = spawn_blocking(move || {
            let asked = question(&live.agent, &subject);
            let lasts = match &asked {
                Some(answer) => lasts.min(lowest_ttl(answer)),
                None => lasts.min(FAILURE_LASTS),
            };
            // an old answer is better than none
            let answer = asked.or_else(|| live.outdated(&subject));
            live.remember(subject, Instant::now() + lasts, answer.clone());
            answer
        });
        answer.await.map_err(|_| BUSY)
    }

    fn remembered(&self, subject: &str) -> Option<Option<Value>> {
        let answers = self.answers.lock().unwrap();
        let (until, answer) = answers.get(subject)?;
        (Instant::now() < *until).then(|| answer.clone())
    }

    fn outdated(&self, subject: &str) -> Option<Value> {
        self.answers.lock().unwrap().get(subject)?.1.clone()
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

    fn may_ask(&self, source: &Source<'_>, visitor: Option<IpAddr>) -> bool {
        let everyone = ((source.name.to_string(), None), source.window, source.most);
        // lookups of addresses ask on their own and must not use up what visitors may ask
        let kind = if source.name == REVERSE.name { REVERSE.name } else { "visitor" };
        let visitor = visitor.map(|visitor| {
            ((kind.to_string(), Some(household(visitor))), HOUR, PER_VISITOR_AND_HOUR)
        });
        let limits: Vec<_> = [everyone].into_iter().chain(visitor).collect();

        let now = Instant::now();
        let mut asked = self.asked.lock().unwrap();
        asked.retain(|_, (until, _)| now < *until);
        let is_free = limits
            .iter()
            .all(|(key, _, most)| asked.get(key).is_none_or(|(_, count)| count < most));
        if is_free {
            for (key, window, _) in limits {
                asked.entry(key).or_insert((now + window, 0)).1 += 1;
            }
        }
        is_free
    }
}

fn records_of(host: &str, types: &[(&str, u16)]) -> String {
    format!("{} records {host}", types.len())
}

fn lowest_ttl(answer: &Value) -> Duration {
    let lasts = items(&answer["records"]).filter_map(|record| record["ttl"].as_u64());
    lasts.min().map_or(Duration::MAX, Duration::from_secs)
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
    let answer = agent.get(address).header("Accept", accept).call().ok()?;
    serde_json::from_slice(&read(answer)?).ok()
}

fn read(mut answer: Response<Body>) -> Option<Vec<u8>> {
    answer.body_mut().with_config().limit(LARGEST_ANSWER).read_to_vec().ok()
}

fn ask_registry(agent: &Agent, address: &str) -> Option<Value> {
    let request = agent.get(address).header("Accept", "application/rdap+json");
    match request.call() {
        Ok(answer) => {
            let object = serde_json::from_slice(&read(answer)?).ok()?;
            Some(registration(&object))
        }
        Err(Error::StatusCode(404)) => Some(Value::Null),
        Err(_) => None,
    }
}

fn registry_servers(list: &Value) -> Value {
    let services = items(&list["services"]);
    let listed = services.flat_map(|service| {
        let server = service[1][0].as_str().unwrap_or_default();
        let endings = items(&service[0]).filter_map(Value::as_str);
        endings.map(move |ending| (ending.to_string(), json!(server)))
    });
    let unlisted =
        UNLISTED_REGISTRIES.map(|(ending, server)| (ending.to_string(), json!(server)));
    Value::Object(unlisted.into_iter().chain(listed).collect())
}

/// The list of IANA as it was when the program was built.
fn known_registries() -> Value {
    let list = serde_json::from_str(include_str!("registries.json"));
    registry_servers(&list.expect("valid JSON"))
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
    let phone = abuse.and_then(|abuse| contact(abuse, "tel"));
    let name_servers = items(&object["nameservers"]);
    let name_servers = name_servers.filter_map(|server| server["ldhName"].as_str());
    let name_servers: Vec<String> =
        name_servers.map(|name| name.trim_end_matches('.').to_lowercase()).collect();
    let days = |name: &str| event(name).and_then(days_since);
    let age = days("registration");
    let about = |registrar: &Value| {
        let links = items(&registrar["links"]).find(|link| link["rel"] == "about");
        let address = links.and_then(|link| link["href"].as_str());
        // some registries write the word None
        address.filter(|address| address.starts_with("http")).map(String::from)
    };
    let holder = entity(object, "registrant")
        .filter(|holder| contact(holder, "kind").is_none_or(|kind| kind != "individual"));
    json!({
        "status": object["status"],
        "registered": event("registration"),
        "changed": event("last changed"),
        "expires": event("expiration"),
        "age_days": age,
        "expires_in_days": days("expiration").map(|days| -days),
        "is_new": age.map(|days| days <= NEW_DAYS),
        "registrar": registrar.and_then(|registrar| contact(registrar, "fn")),
        "registrar_id": registrar.map(|it| &it["publicIds"][0]["identifier"]),
        "registrar_url": registrar.and_then(about),
        "holder": holder.and_then(|holder| contact(holder, "org")),
        "abuse_email": abuse.and_then(|abuse| contact(abuse, "email")),
        "abuse_phone": phone.map(|phone| phone.trim_start_matches("tel:")),
        "name_servers": name_servers,
        "is_signed": object["secureDNS"]["delegationSigned"],
    })
}

fn days_since(date: &str) -> Option<i64> {
    let mut parts = date.split('-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    let months = year * 12 + month - 3;
    let (year, month) = (months.div_euclid(12), months.rem_euclid(12));
    let leap_days = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    let date = year * 365 + leap_days + (month * 153 + 2) / 5 + day - DAYS_TO_1970;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).ok()?;
    Some(now.as_secs() as i64 / DAY.as_secs() as i64 - date)
}

fn entity<'a>(object: &'a Value, role: &str) -> Option<&'a Value> {
    items(&object["entities"]).find(|it| items(&it["roles"]).any(|found| found == role))
}

fn contact<'a>(entity: &'a Value, field: &str) -> Option<&'a str> {
    let found = items(&entity["vcardArray"][1]).find(|entry| entry[0] == field)?;
    found[3].as_str().filter(|value| !value.is_empty())
}

fn records(agent: &Agent, host: &str) -> Option<Value> {
    let ask = |kind: &str| ask_resolver(agent, host, kind).unwrap_or_default();
    let [v4, v6, name_servers, mail_servers] = std::thread::scope(|scope| {
        let asked = ["A", "AAAA", "NS", "MX"].map(|kind| scope.spawn(move || ask(kind)));
        asked.map(|answer| answer.join().unwrap_or_default())
    });

    let unanswered = [
        ("addresses", is_answered(&v4) && is_answered(&v6)),
        ("name_servers", is_answered(&name_servers)),
        ("mail_servers", is_answered(&mail_servers)),
    ];
    let unanswered = unanswered.into_iter().filter(|(_, is_answered)| !is_answered);
    let unanswered: Vec<&str> = unanswered.map(|(field, _)| field).collect();

    let addresses = [values(&v4, A), values(&v6, AAAA)].concat();
    let name_servers = values(&name_servers, NS);
    let mail_servers = values(&mail_servers, MX);
    let is_unknown =
        addresses.is_empty() && name_servers.is_empty() && mail_servers.is_empty();
    if unanswered.len() == 3 || (is_unknown && !unanswered.is_empty()) {
        return None;
    }
    if is_unknown {
        return Some(Value::Null);
    }
    Some(json!({
            "addresses": addresses,
            "aliases": values(&v4, CNAME),
            "is_signed": v4["AD"],
            "name_servers": name_servers,
            "mail_servers": mail_servers,
            "unanswered": unanswered,
    }))
}

fn resolve(agent: &Agent, host: &str, kind: &str) -> Option<Value> {
    let question = format!("{RESOLVER}?name={host}&type={kind}");
    get(agent, &question, "application/dns-json")
}

fn ask_resolver(agent: &Agent, host: &str, kind: &str) -> Option<Value> {
    (0..DNS_ATTEMPTS).find_map(|_| resolve(agent, host, kind).filter(is_answered))
}

fn ask_records(agent: &Agent, host: &str, types: &[(&str, u16)]) -> Option<Value> {
    let answers: Vec<Option<Value>> = std::thread::scope(|scope| {
        let asked = types
            .iter()
            .map(|(name, _)| scope.spawn(move || ask_resolver(agent, host, name)));
        let asked: Vec<_> = asked.collect();
        asked.into_iter().map(|answer| answer.join().ok().flatten()).collect()
    });
    let answers: Vec<Value> = answers.into_iter().collect::<Option<_>>()?;

    let records = answers.iter().zip(types).flat_map(|(answer, (name, number))| {
        let records = items(&answer["Answer"]).filter(move |it| it["type"] == *number);
        records.filter_map(move |record| {
            let value = record_value(name, record["data"].as_str()?);
            // a CNAME also brings the records of the name it points to
            let owner = record["name"].as_str()?.trim_end_matches('.').to_lowercase();
            Some(json!({
                "name": owner, "type": name, "value": value, "ttl": record["TTL"],
            }))
        })
    });
    let is_signed = answers.iter().all(|answer| answer["AD"] == true);
    let exists = !answers.iter().any(|answer| answer["Status"] == NO_SUCH_NAME);
    Some(json!({
        "host": host,
        "exists": exists,
        "is_signed": is_signed,
        "records": records.collect::<Vec<_>>(),
    }))
}

fn record_value(name: &str, data: &str) -> String {
    match name {
        "TXT" => {
            let parts = data.trim_matches('"').split("\" \"");
            parts.collect::<String>().replace("\\\"", "\"")
        }
        "NS" | "CNAME" | "MX" | "SRV" => {
            let data = data.to_lowercase();
            let host = data.strip_suffix('.').filter(|host| !host.ends_with(' '));
            host.unwrap_or(&data).to_string()
        }
        _ => data.to_string(),
    }
}

fn is_answered(answer: &Value) -> bool {
    [0, 3].map(Some).contains(&answer["Status"].as_u64())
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

fn ask_blocklists(agent: &Agent, name: &str) -> Option<Value> {
    let verdicts: Vec<Value> = std::thread::scope(|scope| {
        let asked = BLOCKLIST_ZONES.map(|(blocklist, zone)| {
            let host = format!("{name}.{zone}");
            (blocklist, scope.spawn(move || resolve(agent, &host, "A")))
        });
        let answers = asked.into_iter().filter_map(|(blocklist, answer)| {
            let is_listed = is_listed(&answer.join().ok()??)?;
            Some(json!({ "name": blocklist, "is_listed": is_listed }))
        });
        answers.collect()
    });
    (!verdicts.is_empty()).then(|| json!(verdicts))
}

fn is_listed(answer: &Value) -> Option<bool> {
    let codes = values(answer, A);
    match answer["Status"].as_u64()? {
        0 if codes.iter().any(|code| code.starts_with("127.0.0.")) => Some(true),
        3 => Some(false),
        _ => None,
    }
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

fn ask_server(server: IpAddr, question: &[u8]) -> Option<Vec<u8>> {
    let any = match server {
        IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    };
    let socket = UdpSocket::bind((any, 0)).ok()?;
    socket.connect((server, DNS_PORT)).ok()?;
    let mut answer = [0; 2048];
    DNS_TIMEOUTS.into_iter().find_map(|timeout| {
        socket.set_read_timeout(Some(timeout)).ok()?;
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
    read(request.send(question).ok()?).filter(|answer| answer.len() > DNS_HEADER)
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

pub fn listings_of(address: IpAddr, blocklists: Value) -> Value {
    let listed = items(&blocklists).filter(|blocklist| blocklist["is_listed"] == true);
    json!({
        "kind": "ip",
        "id": address,
        "listed": listed.count(),
        "checked": items(&blocklists).count(),
        "blocklists": blocklists,
    })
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
    fn days_are_counted_from_a_date() {
        let since_1970 = days_since("1970-01-01").unwrap();
        for (date, days) in
            [("1970-01-02", 1), ("2000-03-01", 11_017), ("2024-12-31", 20_088)]
        {
            assert_eq!(since_1970 - days_since(date).unwrap(), days, "{date}");
        }
        assert_eq!(days_since("soon"), None);
    }

    #[test]
    fn records_are_plain_text() {
        for (name, data, value) in [
            ("TXT", r#""v=spf1 -" "all""#, "v=spf1 -all"),
            ("MX", "10 Mail.example.com.", "10 mail.example.com"),
            ("MX", "0 .", "0 ."),
            ("CAA", r#"0 issue "a.org""#, r#"0 issue "a.org""#),
        ] {
            assert_eq!(record_value(name, data), value, "{data}");
        }
    }

    #[test]
    fn records_are_kept_until_the_first_runs_out() {
        let records = json!({ "records": [{ "ttl": 300 }, { "ttl": 20 }] });
        assert_eq!(lowest_ttl(&records), Duration::from_secs(20));
        assert_eq!(lowest_ttl(&json!({ "records": [] })), Duration::MAX);
        let (live, name) = (Live::default(), records_of("a.de", TEXT_RECORDS));
        assert_eq!(live.seconds_left("a.de", TEXT_RECORDS), 0);
        live.remember(name, Instant::now() + Duration::from_secs(20), None);
        assert!((18..=20).contains(&live.seconds_left("a.de", TEXT_RECORDS)));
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
    fn only_a_clear_answer_of_a_blocklist_counts() {
        let answer = |status: u64, address: &str| {
            let records = json!([{ "type": A, "data": address }]);
            is_listed(&json!({ "Status": status, "Answer": records }))
        };
        assert_eq!(answer(0, "127.0.0.14"), Some(true));
        assert_eq!(answer(0, "127.255.255.254"), None);
        assert_eq!(answer(0, "185.53.179.149"), None);
        assert_eq!(is_listed(&json!({ "Status": 3 })), Some(false));
        assert_eq!(is_listed(&json!({ "Status": 2 })), None);
        assert_eq!(is_listed(&json!({ "Status": 0 })), None);
        assert_eq!(is_listed(&Value::Null), None);
    }

    #[test]
    fn questions_are_limited_by_visitor_and_source() {
        let live = Live::default();
        let visitor = |last: u8| Some(IpAddr::from([192, 0, 2, last]));
        let ask = |source, who| live.may_ask(source, visitor(who));
        assert_eq!((0..100).filter(|_| ask(&REGISTRY, 1)).count(), REGISTRY.most);
        assert!(!ask(&REGISTRY, 2));
        assert!(ask(&Source { name: "other registry", ..REGISTRY }, 2));

        let left = PER_VISITOR_AND_HOUR - REGISTRY.most;
        assert_eq!((0..DNS.most).filter(|_| ask(&DNS, 1)).count(), left);
        assert!(ask(&DNS, 2));
        let [left, right] =
            ["2001:db8::1", "2001:db8::ffff:1"].map(|it| it.parse().unwrap());
        assert_eq!(household(left), household(right));
    }

    #[test]
    fn every_ending_leads_to_its_registry() {
        let list = json!({ "services": [
            [["com", "io"], ["https://a.example/"]],
            [["app", "dev"], ["https://b.example/"]],
        ] });
        let servers = registry_servers(&list);
        assert_eq!(servers["com"], "https://a.example/");
        assert_eq!(servers["dev"], "https://b.example/");
        assert_eq!(servers["io"], "https://a.example/");
        assert_eq!(servers["de"], "https://rdap.denic.de/");
        assert_eq!(servers["it"], Value::Null);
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

    #[test]
    fn only_a_web_address_of_a_registrar_is_named() {
        for (address, expected) in
            [("https://a.example", json!("https://a.example")), ("None", Value::Null)]
        {
            let links = json!([{ "rel": "about", "href": address }]);
            let registrar = json!({ "roles": ["registrar"], "links": links });
            let found = registration(&json!({ "entities": [registrar] }));
            assert_eq!(found["registrar_url"], expected, "{address}");
        }
    }

    #[tokio::test]
    async fn an_old_answer_outlasts_a_failed_question() {
        let live = Live::default();
        live.remember("name".into(), Instant::now(), Some(json!("old")));
        let failed = live.ask("name".into(), &DNS, |_, _| None).await;
        assert_eq!(failed, Ok(Some(json!("old"))));
    }

    #[test]
    fn the_registries_are_known_without_asking() {
        let registries = known_registries();
        for ending in ["com", "org", "de"] {
            assert!(registries[ending].is_string(), "{ending}");
        }
    }
}
