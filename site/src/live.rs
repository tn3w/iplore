use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::http::StatusCode;
use reader::parse_address;
use serde_json::{Value, json};
use store::registrable;
use tokio::{sync::Semaphore, task::spawn_blocking};
use ureq::Agent;

use crate::Failure;

const CONCURRENT: usize = 8;
const QUESTIONS_PER_MINUTE: usize = 120;
const REMEMBERED: usize = 10_000;
const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);
const TIMEOUT: Duration = Duration::from_secs(8);
const LARGEST_ANSWER: u64 = 1 << 20;
const UNKNOWN_DATE: &str = "1970-01-01";
const REGISTRY: &str = "https://rdap.org";
const RESOLVER: &str = "https://cloudflare-dns.com/dns-query";
const RECORD_TYPES: [&str; 8] = ["A", "AAAA", "NS", "MX", "TXT", "SOA", "CAA", "HTTPS"];

const BUSY: Failure = (StatusCode::TOO_MANY_REQUESTS, "too many live questions\n");
const INVALID: Failure = (StatusCode::BAD_REQUEST, "live facts need a public name\n");

#[derive(Clone)]
pub struct Live {
    agent: Agent,
    places: Arc<Semaphore>,
    answers: Arc<Mutex<HashMap<String, (Instant, String)>>>,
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
    pub async fn describe(&self, kind: &str, id: &str) -> Result<String, Failure> {
        let question = Question::parse(kind, id).ok_or(INVALID)?;
        let key = format!("{question:?}");
        if let Some(answer) = self.remembered(&key) {
            return Ok(answer);
        }
        if !self.may_ask() {
            return Err(BUSY);
        }

        let _place = self.places.acquire().await.map_err(|_| BUSY)?;
        let agent = self.agent.clone();
        let answer = spawn_blocking(move || question.ask(&agent)).await;
        let answer = answer.map_err(|_| BUSY)?.to_string();
        self.remember(key, answer.clone());
        Ok(answer)
    }

    fn remembered(&self, key: &str) -> Option<String> {
        let answers = self.answers.lock().unwrap();
        let (asked, answer) = answers.get(key)?;
        (asked.elapsed() < HOUR).then(|| answer.clone())
    }

    fn remember(&self, key: String, answer: String) {
        let mut answers = self.answers.lock().unwrap();
        if answers.len() >= REMEMBERED {
            answers.clear();
        }
        answers.insert(key, (Instant::now(), answer));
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

#[derive(Debug)]
enum Question {
    Address(IpAddr),
    Network(u32),
    Domain(String),
}

impl Question {
    fn parse(kind: &str, id: &str) -> Option<Self> {
        match kind {
            "ip" => parse_address(id).map(Self::Address),
            "asn" => id.parse().ok().map(Self::Network),
            "domain" => registrable(&id.to_lowercase()).map(|it| Self::Domain(it.into())),
            _ => None,
        }
    }

    fn ask(&self, agent: &Agent) -> Value {
        match self {
            Self::Address(address) => json!({
                "registry": registry(agent, &format!("ip/{address}")),
                "records": records(agent, &reverse_name(*address), &["PTR"]),
            }),
            Self::Network(asn) => json!({
                "registry": registry(agent, &format!("autnum/{asn}")),
            }),
            Self::Domain(name) => std::thread::scope(|scope| {
                let registry = scope.spawn(|| registry(agent, &format!("domain/{name}")));
                let records = records(agent, name, &RECORD_TYPES);
                json!({ "registry": registry.join().ok().flatten(), "records": records })
            }),
        }
    }
}

fn get(agent: &Agent, address: &str, accept: &str) -> Option<Value> {
    let mut answer = agent.get(address).header("Accept", accept).call().ok()?;
    let body = answer.body_mut().with_config().limit(LARGEST_ANSWER).read_to_vec();
    serde_json::from_slice(&body.ok()?).ok()
}

fn registry(agent: &Agent, path: &str) -> Option<Value> {
    let object = get(agent, &format!("{REGISTRY}/{path}"), "application/rdap+json")?;
    Some(registration(&object))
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
        "name": object["name"],
        "handle": object["handle"],
        "type": object["type"],
        "country": object["country"],
        "first": object["startAddress"],
        "last": object["endAddress"],
        "status": object["status"],
        "registered": event("registration"),
        "changed": event("last changed"),
        "expires": event("expiration"),
        "registrar": registrar.and_then(|registrar| contact(registrar, "fn")),
        "holder": holder.and_then(|holder| contact(holder, "org")),
        "abuse_email": abuse.and_then(|abuse| contact(abuse, "email")),
        "is_signed": object["secureDNS"]["delegationSigned"],
    })
}

fn entity<'a>(object: &'a Value, role: &str) -> Option<&'a Value> {
    items(&object["entities"]).find(|it| items(&it["roles"]).any(|found| found == role))
}

fn contact<'a>(entity: &'a Value, field: &str) -> Option<&'a str> {
    let found = items(&entity["vcardArray"][1]).find(|entry| entry[0] == field)?;
    found[3].as_str().filter(|value| !value.is_empty())
}

fn records(agent: &Agent, name: &str, kinds: &[&'static str]) -> Value {
    let ask = |kind: &str| {
        let question = format!("{RESOLVER}?name={name}&type={kind}");
        let answer = get(agent, &question, "application/dns-json")?;
        let values =
            items(&answer["Answer"]).filter_map(|record| record["data"].as_str());
        let values: Vec<String> =
            values.map(|value| value.replace("\" \"", "")).collect();
        (!values.is_empty()).then(|| values.into())
    };
    std::thread::scope(|scope| {
        let asked: Vec<_> =
            kinds.iter().map(|kind| (*kind, scope.spawn(|| ask(kind)))).collect();
        let found = asked.into_iter().filter_map(|(kind, values)| {
            Some((kind.to_string(), values.join().ok().flatten()?))
        });
        Value::Object(found.collect())
    })
}

fn reverse_name(address: IpAddr) -> String {
    match address {
        IpAddr::V4(address) => {
            let [first, second, third, fourth] = address.octets();
            format!("{fourth}.{third}.{second}.{first}.in-addr.arpa")
        }
        IpAddr::V6(address) => {
            let digits = format!("{:032x}", u128::from(address));
            let digits = digits.chars().rev().map(|digit| format!("{digit}."));
            digits.collect::<String>() + "ip6.arpa"
        }
    }
}

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_names_are_asked_about() {
        assert!(Question::parse("domain", "www.Example.com").is_some());
        assert!(Question::parse("ip", "1.1.1.1").is_some());
        for (kind, id) in [
            ("domain", "localhost"),
            ("domain", "a.com&type=ANY"),
            ("domain", "a.com/../x"),
            ("ip", "x"),
            ("asn", "13335/x"),
            ("company", "a"),
        ] {
            assert!(Question::parse(kind, id).is_none(), "{kind} {id}");
        }
    }

    #[test]
    fn addresses_are_reversed() {
        assert_eq!(reverse_name("1.2.3.4".parse().unwrap()), "4.3.2.1.in-addr.arpa");
        let name = reverse_name("2001:db8::1".parse().unwrap());
        assert!(
            name.starts_with("1.0.0.0.") && name.ends_with("8.b.d.0.1.0.0.2.ip6.arpa")
        );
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
