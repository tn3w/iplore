// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::sync::Arc;

use serde_json::{Map, Value, json};
use store::{Store, host_name, operator, operator_name, registrable};

use crate::{
    Data, Failure, NOT_A_DOMAIN, NOTHING_ASKED, TOO_MANY, atlas,
    check::{judge_dmarc, judge_spf, record, starts_with, values},
    current,
    live::{BUSY, MAIL_RECORDS, TEXT_RECORDS},
    posted_list, texts,
};

const DISPOSABLE: &str = "disposable";
const OTHER: &str = "other";
const LONGEST_DOMAIN: usize = 253;
const LONGEST_LABEL: usize = 63;
const SERVERS_RESOLVED: usize = 3;

pub async fn find(data: &Data, address: &str) -> Result<Value, Failure> {
    let domain = domain_of(address).ok_or(NOT_A_DOMAIN)?;
    let store = current(&data.emails)?;
    let organisation = registrable(&domain).ok_or(NOT_A_DOMAIN)?;
    let policy = format!("_dmarc.{organisation}");
    let (own, dmarc) = tokio::join!(
        data.live.dns(&domain, MAIL_RECORDS),
        data.live.dns(&policy, TEXT_RECORDS),
    );
    let answered = |found: Result<Value, Failure>| match found {
        Err(failure) if failure == BUSY => Err(failure),
        found => Ok(found.ok()),
    };
    let (own, dmarc) = (answered(own)?, answered(dmarc)?);
    let is_asked = own.is_some();
    let has_policy = dmarc.is_some();
    let (own, dmarc) = (own.unwrap_or_default(), dmarc.unwrap_or_default());

    let hosts: Vec<String> = values(&own, "MX")
        .iter()
        .filter_map(|server| server.split(' ').nth(1))
        .filter(|host| *host != ".")
        .map(String::from)
        .collect();
    let mut found = known(&store, &domain);
    if found["type"] == OTHER
        && let Some(service) = throwaway_service(data, &store, &hosts).await
    {
        found = json!({
            "type": DISPOSABLE,
            "is_disposable": true,
            "evidence": "mail_server",
            "status": "active",
            "service": service,
        });
    }

    let policies = values(&own, "TXT");
    let policies: Vec<&String> =
        policies.iter().filter(|text| starts_with(text, "v=spf1")).collect();
    let judged = |(result, found)| json!({ "result": result, "found": found });
    let has_address = !values(&own, "A").is_empty() || !values(&own, "AAAA").is_empty();
    let is_implicit = values(&own, "MX").is_empty() && has_address;
    let servers = hosts.iter().map(|host| {
        let operator = operator(host);
        let named = operator.map(|id| {
            let name = operator_name(id);
            let name = if name.is_empty() { id } else { name };
            json!({ "kind": "domain", "id": id, "name": name })
        });
        json!({ "host": host, "operator": named })
    });

    let facts = found.as_object_mut().expect("known gives an object");
    facts.extend(Map::from_iter([
        ("kind".into(), "email".into()),
        ("id".into(), domain.clone().into()),
        (
            "can_receive_mail".into(),
            json!(is_asked.then_some(!hosts.is_empty() || is_implicit)),
        ),
        ("exists".into(), own["exists"].clone()),
        ("mail_servers".into(), servers.collect()),
        ("spf".into(), json!(is_asked.then(|| judged(judge_spf(&policies))))),
        (
            "dmarc".into(),
            json!(has_policy.then(|| judged(judge_dmarc(record(&dmarc, "v=dmarc1"))))),
        ),
        ("unanswered".into(), unanswered(is_asked, has_policy)),
    ]));
    found["summary"] = sentence(&domain, &found).into();
    Ok(found)
}

fn unanswered(is_asked: bool, has_policy: bool) -> Value {
    let own = ["can_receive_mail", "exists", "mail_servers", "spf"];
    let own = own.into_iter().filter(|_| !is_asked);
    own.chain((!has_policy).then_some("dmarc")).collect()
}

pub fn find_all(data: &Data, body: &str, most: usize) -> Result<Value, Failure> {
    let store = current(&data.emails)?;
    let asked = asked(body)?;
    if asked.is_empty() {
        return Err(NOTHING_ASKED);
    }
    if asked.len() > most {
        return Err(TOO_MANY);
    }
    let found = asked.iter().map(|address| match domain_of(address) {
        Some(domain) => {
            let mut found = known(&store, &domain);
            found["id"] = domain.into();
            found
        }
        None => NOT_A_DOMAIN.of_entry(address),
    });
    Ok(atlas::listed(asked.len(), found))
}

fn asked(body: &str) -> Result<Vec<String>, Failure> {
    Ok(posted_list(body)?.unwrap_or_else(|| {
        let lines = body.split([',', '\n']).map(str::trim);
        lines.filter(|line| !line.is_empty()).map(String::from).collect()
    }))
}

pub fn of_domain(data: &Data, domain: &str) -> Option<Value> {
    let found = known(&*current(&data.emails).ok()?, domain);
    (found["type"] != OTHER).then_some(found)
}

fn domain_of(address: &str) -> Option<String> {
    let address = address.trim().trim_matches(['<', '>']);
    let domain = host_name(address.rsplit('@').next()?);
    let is_label = |label: &str| (1..=LONGEST_LABEL).contains(&label.len());
    let is_domain = domain.len() <= LONGEST_DOMAIN
        && domain.split('.').all(is_label)
        && registrable(&domain).is_some();
    is_domain.then_some(domain)
}

fn known(store: &Store, domain: &str) -> Value {
    let domains = store.table("domains");
    let parents = std::iter::successors(Some(domain), |name| {
        name.split_once('.').map(|(_, parent)| parent)
    });
    let listed = parents.into_iter().find_map(|name| Some((name, domains.get(name)?)));
    let Some((name, facts)) = listed else {
        return json!({ "type": OTHER, "is_disposable": false });
    };
    let mut facts: Map<String, Value> = serde_json::from_slice(facts).unwrap_or_default();
    let kind = facts.remove("kind").unwrap_or_default();
    facts.insert("is_disposable".into(), (kind == DISPOSABLE).into());
    facts.insert("type".into(), kind);
    if name != domain {
        facts.insert("listed_as".into(), name.into());
    }
    facts.into()
}

async fn throwaway_service(
    data: &Data,
    store: &Arc<Store>,
    hosts: &[String],
) -> Option<Value> {
    let named = |server: &str| {
        let service = store.table("servers").get(server)?;
        let service = String::from_utf8_lossy(service);
        Some(Some(service).filter(|name| !name.is_empty()).into())
    };
    let by_name =
        |host: &String| named(host).or_else(|| named(registrable(host.as_str())?));
    if let Some(service) = hosts.iter().find_map(by_name) {
        return Some(service);
    }
    for host in hosts.iter().take(SERVERS_RESOLVED) {
        let records = data.live.records(host).await.unwrap_or_default();
        let service = texts(&records["addresses"]).iter().find_map(|it| named(it));
        if service.is_some() {
            return service;
        }
    }
    None
}

fn sentence(domain: &str, found: &Value) -> String {
    let service = found["service"].as_str().map(|name| format!(" of {name}"));
    let service = service.unwrap_or_default();
    let what = match (found["type"].as_str(), found["evidence"].as_str()) {
        (Some(DISPOSABLE), Some("mail_server")) => {
            format!("receives mail for disposable addresses{service}")
        }
        (Some(DISPOSABLE), Some("collected_list")) => {
            "is on lists of disposable email domains, which we could not confirm".into()
        }
        (Some(DISPOSABLE), _) => "is a known disposable email domain".into(),
        (Some("forwarding"), _) => "forwards mail to a mailbox elsewhere".into(),
        (Some("isp"), _) => "belongs to an internet provider with mailboxes".into(),
        (Some("mailbox"), _) => "belongs to a mailbox provider".into(),
        _ => "is not known as disposable".into(),
    };
    let has_servers = found["mail_servers"].as_array().is_none_or(|it| !it.is_empty());
    let receives = match (found["exists"].as_bool(), found["can_receive_mail"].as_bool())
    {
        (Some(false), _) => " It does not exist, so it cannot receive mail.",
        (_, Some(false)) => " It cannot receive mail.",
        (_, Some(true)) if !has_servers => {
            " It names no mail server, so mail goes to the address of its website."
        }
        _ => "",
    };
    format!("{domain} {what}.{receives}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use store::Writer;

    #[test]
    fn only_the_domain_of_an_address_counts() {
        for (address, domain) in [
            ("Someone@Mail.Example.org", Some("mail.example.org")),
            (" <a@example.org> ", Some("example.org")),
            ("example.org.", Some("example.org")),
            ("someone@localhost", None),
            ("a..example.org", None),
            (".example.org", None),
            ("", None),
        ] {
            assert_eq!(domain_of(address).as_deref(), domain, "{address}");
        }
    }

    #[test]
    fn an_array_keeps_every_entry_and_text_only_full_lines() {
        let read = |body| asked(body).unwrap();
        assert_eq!(read(r#"["a.com", "", "b.org"]"#), ["a.com", "", "b.org"]);
        assert_eq!(read("a.com\n\n b.org, c.net\n"), ["a.com", "b.org", "c.net"]);
        for body in [r#"{"a": 1}"#, "{", "[1, 2]", "[[]]"] {
            assert!(asked(body).is_err(), "{body}");
        }
    }

    #[test]
    fn a_domain_is_known_by_itself_or_its_parent() {
        let path = std::env::temp_dir().join("iplore-emails-test.db");
        let mut writer = Writer::create(&path).unwrap();
        let facts = r#"{"kind":"disposable","evidence":"mail_server","service":"One"}"#;
        let mailbox = r#"{"kind":"mailbox","cost":"free"}"#;
        writer.table("domains", [("a.com", facts), ("b.org", mailbox)]).unwrap();
        writer.finish().unwrap();
        let store = Store::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        let child = known(&store, "x.a.com");
        assert_eq!(
            (&child["is_disposable"], &child["listed_as"]),
            (&true.into(), &"a.com".into())
        );
        assert_eq!(
            known(&store, "b.org"),
            json!({ "type": "mailbox", "is_disposable": false, "cost": "free" })
        );
        assert_eq!(
            known(&store, "c.net"),
            json!({ "type": OTHER, "is_disposable": false })
        );
    }

    #[test]
    fn the_sentence_says_how_sure_it_is() {
        let found = json!({
            "type": DISPOSABLE, "evidence": "mail_server", "service": "YOPmail",
            "can_receive_mail": true,
        });
        let expected = "a.com receives mail for disposable addresses of YOPmail.";
        assert_eq!(sentence("a.com", &found), expected);
        let found = json!({ "type": OTHER, "can_receive_mail": false });
        let expected = "a.com is not known as disposable. It cannot receive mail.";
        assert_eq!(sentence("a.com", &found), expected);
        let found = json!({ "type": OTHER, "exists": false, "can_receive_mail": false });
        assert!(sentence("a.com", &found).contains("does not exist"));
        let found =
            json!({ "type": OTHER, "can_receive_mail": true, "mail_servers": [] });
        assert!(sentence("a.com", &found).contains("names no mail server"));
    }

    #[test]
    fn what_dns_did_not_answer_is_named_and_not_judged() {
        assert_eq!(unanswered(true, true), json!([]));
        let all = json!(["can_receive_mail", "exists", "mail_servers", "spf", "dmarc"]);
        assert_eq!(unanswered(false, false), all);
        let found = json!({ "type": OTHER, "can_receive_mail": null });
        assert_eq!(sentence("a.com", &found), "a.com is not known as disposable.");
    }
}
