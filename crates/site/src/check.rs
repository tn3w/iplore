// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use serde_json::{Value, json};
use std::collections::BTreeSet;
use store::{host_name, operator, registrable};

use crate::{
    Data, Failure, NOT_A_DOMAIN, UNKNOWN, items,
    live::{ALL_RECORDS, TEXT_RECORDS},
};

const FEWEST_NAME_SERVERS: usize = 2;

struct Check {
    id: &'static str,
    result: &'static str,
    found: Option<String>,
    advice: &'static str,
}

pub async fn find(data: &Data, name: &str) -> Result<Value, Failure> {
    let name = host_name(name);
    let name = registrable(&name).ok_or(NOT_A_DOMAIN)?;
    let [dmarc, mta_sts, tls_reports] =
        ["_dmarc", "_mta-sts", "_smtp._tls"].map(|start| format!("{start}.{name}"));
    let (own, dmarc, mta_sts, tls_reports) = tokio::join!(
        data.live.dns(name, ALL_RECORDS),
        data.live.dns(&dmarc, TEXT_RECORDS),
        data.live.dns(&mta_sts, TEXT_RECORDS),
        data.live.dns(&tls_reports, TEXT_RECORDS),
    );
    let own = own?;
    if values(&own, "NS").is_empty() {
        return Err(UNKNOWN);
    }
    let checks = judge(&own, [&dmarc?, &mta_sts?, &tls_reports?]);
    let count = |is_counted: fn(&str) -> bool| {
        checks.iter().filter(|check| is_counted(check.result)).count()
    };
    let (passed, checked) =
        (count(|result| result == "passed"), count(|result| result != "not_needed"));
    let checks = checks.iter().map(|check| {
        let is_fine = ["passed", "not_needed"].contains(&check.result);
        json!({
            "id": check.id,
            "result": check.result,
            "found": check.found,
            "advice": (!is_fine).then_some(check.advice),
        })
    });
    Ok(json!({
        "kind": "domain",
        "id": name,
        "passed": passed,
        "checked": checked,
        "checks": checks.collect::<Vec<_>>(),
    }))
}

fn judge(own: &Value, [dmarc, mta_sts, tls_reports]: [&Value; 3]) -> Vec<Check> {
    let name_servers = values(own, "NS");
    let operators: BTreeSet<&str> =
        name_servers.iter().filter_map(|host| operator(host)).collect();
    let addresses = [values(own, "A"), values(own, "AAAA")];
    let mail_servers = values(own, "MX");
    let refuses_mail = mail_servers == ["0 ."];
    let has_mail = !mail_servers.is_empty() && !refuses_mail;
    let texts = values(own, "TXT");
    let policies: Vec<&String> =
        texts.iter().filter(|text| starts_with(text, "v=spf1")).collect();
    let dmarc = record(dmarc, "v=dmarc1");
    let for_mail = |record: Option<String>| match record {
        Some(_) => ("passed", record),
        None if has_mail => ("warning", None),
        None => ("not_needed", None),
    };
    let or_warning = |is_fine| if is_fine { "passed" } else { "warning" };
    let check = |id, (result, found), advice| Check { id, result, found, advice };

    vec![
        check(
            "name_servers",
            (or_failed(name_servers.len() >= FEWEST_NAME_SERVERS), joined(&name_servers)),
            "Use at least two name servers, or one failure takes the domain offline.",
        ),
        check(
            "dns_operators",
            (or_warning(operators.len() > 1), joined(&Vec::from_iter(operators))),
            "All name servers belong to one operator. A second one keeps the domain \
             reachable if the first fails.",
        ),
        check(
            "dnssec",
            (or_warning(own["is_signed"] == true), None),
            "Sign the domain with DNSSEC, or its DNS answers can be forged.",
        ),
        check(
            "ipv6",
            match &addresses {
                [v4, v6] if v4.is_empty() && v6.is_empty() => ("not_needed", None),
                [_, v6] => (or_warning(!v6.is_empty()), joined(v6)),
            },
            "Add an AAAA record, so that networks with IPv6 only reach the website.",
        ),
        check(
            "caa",
            (or_warning(!values(own, "CAA").is_empty()), joined(&values(own, "CAA"))),
            "Name the authorities that may issue certificates in a CAA record.",
        ),
        check(
            "mail_servers",
            (or_warning(!mail_servers.is_empty()), joined(&mail_servers)),
            "Without mail, say so with the record MX 0 . (a single dot).",
        ),
        check(
            "spf",
            judge_spf(&policies),
            "Publish exactly one SPF record ending in -all or ~all, or \
             others can send mail in your name.",
        ),
        check(
            "dmarc",
            judge_dmarc(dmarc),
            "Publish a DMARC record with p=quarantine or p=reject, or \
             forged mail is delivered.",
        ),
        check(
            "mta_sts",
            for_mail(record(mta_sts, "v=stsv1")),
            "Publish an MTA-STS policy, so that mail to you is always encrypted.",
        ),
        check(
            "tls_reports",
            for_mail(record(tls_reports, "v=tlsrptv1")),
            "Add a TLS-RPT record to hear of mail that could not be encrypted.",
        ),
    ]
}

fn or_failed(is_fine: bool) -> &'static str {
    if is_fine { "passed" } else { "failed" }
}

pub fn judge_spf(policies: &[&String]) -> (&'static str, Option<String>) {
    let result = match policies {
        [policy] => {
            let policy = policy.to_lowercase();
            let mut parts = policy.split_whitespace().skip(1);
            let is_strict = parts.any(|part| {
                ["-all", "~all"].contains(&part) || part.starts_with("redirect=")
            });
            or_failed(is_strict)
        }
        _ => "failed",
    };
    (result, joined(policies))
}

pub fn judge_dmarc(record: Option<String>) -> (&'static str, Option<String>) {
    let policy = record.as_ref().and_then(|record| {
        let tags = record.split(';').filter_map(|tag| tag.split_once('='));
        let mut tags = tags.map(|(name, value)| (name.trim(), value.trim()));
        tags.find(|(name, _)| name.eq_ignore_ascii_case("p"))
            .map(|(_, value)| value.to_lowercase())
    });
    let result = match policy.as_deref() {
        Some("quarantine" | "reject") => "passed",
        Some("none") => "warning",
        _ => "failed",
    };
    (result, record)
}

pub fn record(answer: &Value, start: &str) -> Option<String> {
    values(answer, "TXT").into_iter().find(|text| starts_with(text, start))
}

pub fn starts_with(text: &str, start: &str) -> bool {
    text.get(..start.len()).is_some_and(|found| found.eq_ignore_ascii_case(start))
}

pub fn values(answer: &Value, kind: &str) -> Vec<String> {
    let records = items(&answer["records"]).filter(|record| record["type"] == kind);
    records.filter_map(|record| record["value"].as_str().map(String::from)).collect()
}

fn joined(values: &[impl ToString]) -> Option<String> {
    let values: Vec<String> = values.iter().map(ToString::to_string).collect();
    (!values.is_empty()).then(|| values.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(records: &[(&str, &str)]) -> Value {
        let records = records
            .iter()
            .map(|(kind, value)| json!({ "type": kind, "value": value, "ttl": 300 }));
        json!({ "is_signed": false, "records": records.collect::<Vec<_>>() })
    }

    fn results(own: &Value, dmarc: &str) -> Vec<(&'static str, &'static str)> {
        let nothing = json!({});
        let checks = judge(own, [&answer(&[("TXT", dmarc)]), &nothing, &nothing]);
        checks.iter().map(|check| (check.id, check.result)).collect()
    }

    #[test]
    fn settings_of_a_domain_are_judged() {
        let own = answer(&[
            ("NS", "ns1.example.com"),
            ("NS", "ns1.example.net"),
            ("A", "192.0.2.1"),
            ("MX", "10 mail.example.com"),
            ("TXT", "V=SPF1 include:example.com ~all"),
        ]);
        assert_eq!(
            results(&own, "v=DMARC1; p=none"),
            [
                ("name_servers", "passed"),
                ("dns_operators", "passed"),
                ("dnssec", "warning"),
                ("ipv6", "warning"),
                ("caa", "warning"),
                ("mail_servers", "passed"),
                ("spf", "passed"),
                ("dmarc", "warning"),
                ("mta_sts", "warning"),
                ("tls_reports", "warning"),
            ]
        );
    }

    #[test]
    fn domains_without_mail_need_no_mail_encryption() {
        let own =
            answer(&[("NS", "ns1.example.com"), ("MX", "0 ."), ("TXT", "v=spf1 +all")]);
        let results = results(&own, "v=DMARC1;p=Reject;sp=none");
        for expected in [
            ("name_servers", "failed"),
            ("ipv6", "not_needed"),
            ("mail_servers", "passed"),
            ("spf", "failed"),
            ("dmarc", "passed"),
            ("mta_sts", "not_needed"),
        ] {
            assert!(results.contains(&expected), "{expected:?}");
        }
    }
}
