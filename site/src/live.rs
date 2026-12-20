use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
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
        (asked.elapsed() < HOUR).then(|| answer.clone())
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
