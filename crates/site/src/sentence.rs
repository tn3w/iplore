// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use serde_json::Value;

use crate::items;

const LIKELY_PERCENT: u64 = 50;
const CITY_KM: f64 = 100.0;

pub fn of(kind: &str, found: &Value) -> Option<String> {
    match kind {
        "ip" => address(found),
        "network" => network(found),
        "asn" => autonomous(found),
        "company" => company(found),
        "domain" => domain(found),
        _ => None,
    }
}

fn address(found: &Value) -> Option<String> {
    let id = found["ip"].as_str()?;
    if let Some(special) = found["special"]["kind"].as_str() {
        return Some(format!("{id} is a special address ({}).", plain(special)));
    }
    let abuse = &found["abuse"];
    let mut sentence = format!("{id} {}", holder(found)?);
    if let Some(anonymizer) = abuse["anonymizer"].as_str() {
        sentence += &format!(" It is used as {}.", plain(anonymizer));
    } else if let Some(provider) = abuse["provider"].as_str() {
        sentence += &format!(" It is one of the addresses of {provider}.");
    }
    if let Some(threat) = abuse["threat"].as_str() {
        sentence += &format!(" It was reported for {}.", plain(threat));
    }
    Some(sentence)
}

fn network(found: &Value) -> Option<String> {
    let prefix = found["prefix"].as_str()?;
    let first = &found["first_address"];
    let mut sentence = format!("{prefix} {}", holder(first)?);
    if let Some(risky) = found["contents"]["risky"].as_u64().filter(|count| *count > 0) {
        let all = &found["contents"]["addresses"];
        sentence += &format!(" {risky} of its {all} addresses are risky.");
    }
    Some(sentence)
}

fn holder(address: &Value) -> Option<String> {
    let network = &address["network"];
    let asn = network["asn"].as_u64();
    let company = network["operator"]["company"].as_str().or(network["handle"].as_str());
    let holder = match (company, asn) {
        (Some(company), Some(asn)) => format!("belongs to {company} (AS{asn})"),
        (Some(company), None) => format!("belongs to {company}"),
        (None, Some(asn)) => format!("belongs to AS{asn}"),
        (None, None) => return None,
    };
    let location = location(address).map(|location| format!(" {location}."));
    Some(format!("{holder}.{}", location.unwrap_or_default()))
}

fn location(address: &Value) -> Option<String> {
    let place = &address["place"];
    let country = place["country"]["name"].as_str()?;
    if items(&address["abuse"]["flags"]).any(|flag| flag == "anycast") {
        return Some(format!("Served from many locations, registered in {country}"));
    }
    let is_exact = place["confidence"].as_u64() >= Some(LIKELY_PERCENT)
        && place["accuracy"].as_f64().is_none_or(|radius| radius <= CITY_KM);
    let place_name = match place["city"]["name"].as_str() {
        Some(city) if is_exact => format!("{city}, {country}"),
        Some(city) => format!("{country}, possibly {city}"),
        None => country.to_string(),
    };
    let certainty = place["confidence"].as_u64().or(place["country_confidence"].as_u64());
    let certainty = certainty.map(|percent| format!(" (confidence {percent} of 100)"));
    let certainty = certainty.unwrap_or_default();
    Some(format!("Probable location: {place_name}{certainty}"))
}

fn autonomous(found: &Value) -> Option<String> {
    let facts = &found["facts"];
    let name = facts["name"].as_str().or(facts["handle"].as_str())?;
    let labels = [&facts["country"], &facts["category"]].into_iter();
    let labels: Vec<String> = labels.filter_map(Value::as_str).map(plain).collect();
    let id = found["id"].as_str()?;
    let mut sentence = match labels.is_empty() {
        true => format!("AS{id} is a network of {name}."),
        false => format!("AS{id} is a network of {name} ({}).", labels.join(", ")),
    };
    let amounts = [
        (&facts["addresses"], "IPv4 addresses"),
        (&facts["users"], "estimated users"),
        (&facts["websites"], "websites"),
    ];
    sentence += &has(&amounts);
    Some(sentence)
}

fn company(found: &Value) -> Option<String> {
    let facts = &found["facts"];
    let name = facts["name"].as_str()?;
    let country = facts["country"].as_str().map(|code| format!(" ({code})"));
    let what = facts["description"].as_str().unwrap_or("network operator");
    let what = what.trim_end_matches('.');
    let networks = found["lists"]["asns"]["total"].clone();
    let amounts = [(&networks, "AS numbers"), (&facts["addresses"], "IPv4 addresses")];
    Some(format!("{name}{}: {what}.{}", country.unwrap_or_default(), has(&amounts)))
}

fn domain(found: &Value) -> Option<String> {
    let facts = &found["facts"];
    let first = |list: &Value| -> Option<String> {
        let operator = &items(list).next()?["operator"];
        operator["name"].as_str().or(operator["id"].as_str()).map(String::from)
    };
    let host = found.pointer("/lists/addresses/items/0/network");
    let host = host.and_then(|host| host["name"].as_str()).map(String::from);
    let parts = [
        host.map(|host| format!("hosted by {host}")),
        first(&facts["name_servers"]).map(|name| format!("DNS by {name}")),
        first(&facts["mail_servers"]).map(|name| format!("mail by {name}")),
    ];
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    if parts.is_empty() {
        return None;
    }
    let rank = facts["rank"].as_u64();
    let rank = rank.map(|rank| format!(" is website number {rank} by popularity"));
    let id = found["id"].as_str()?;
    Some(format!("{id}{}: {}.", rank.unwrap_or_default(), parts.join(", ")))
}

fn has(amounts: &[(&Value, &str)]) -> String {
    let amounts = amounts.iter().filter_map(|(count, name)| {
        let count = count.as_u64().filter(|count| *count > 0)?;
        Some(format!("{} {name}", grouped(count)))
    });
    let amounts: Vec<String> = amounts.collect();
    if amounts.is_empty() {
        return String::new();
    }
    format!(" It has {}.", amounts.join(", "))
}

pub fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let groups = digits.as_bytes().rchunks(3).rev();
    let groups = groups.map(|group| String::from_utf8_lossy(group).into_owned());
    groups.collect::<Vec<_>>().join(",")
}

fn plain(label: &str) -> String {
    label.replace('_', " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn answers_are_summed_up_in_a_sentence() {
        let found = json!({
            "ip": "192.0.2.1",
            "network": { "asn": 1, "operator": { "company": "One" } },
            "place": { "city": null, "country": { "name": "Germany" } },
            "abuse": { "anonymizer": "tor_exit_node", "threat": "spam" },
        });
        let expected = "192.0.2.1 belongs to One (AS1). Probable location: Germany. \
            It is used as tor exit node. It was reported for spam.";
        assert_eq!(of("ip", &found).unwrap(), expected);
        assert_eq!(of("ip", &json!({ "ip": "192.0.2.1" })), None);
        let only_country = json!({ "place": {
            "country": { "name": "Hungary" }, "confidence": null, "country_confidence": 98,
        } });
        let expected = "Probable location: Hungary (confidence 98 of 100)";
        assert_eq!(location(&only_country).unwrap(), expected);

        let located = |confidence: u64, accuracy: u64, flags: &[&str]| {
            let (city, country) =
                (json!({ "name": "Lenti" }), json!({ "name": "Hungary" }));
            let place = json!({
                "city": city, "country": country, "lat": 46.6,
                "confidence": confidence, "accuracy": accuracy,
            });
            location(&json!({ "place": place, "abuse": { "flags": flags } })).unwrap()
        };
        let expected = "Probable location: Lenti, Hungary (confidence 70 of 100)";
        assert_eq!(located(70, 20, &[]), expected);
        let possible = "Probable location: Hungary, possibly Lenti";
        assert_eq!(located(70, 500, &[]), format!("{possible} (confidence 70 of 100)"));
        assert_eq!(located(35, 20, &[]), format!("{possible} (confidence 35 of 100)"));
        let anycast = "Served from many locations, registered in Hungary";
        assert_eq!(located(70, 20, &["anycast"]), anycast);

        let found = json!({
            "id": "1",
            "facts": { "name": "One", "country": "DE", "addresses": 34224128 },
        });
        let expected = "AS1 is a network of One (DE). It has 34,224,128 IPv4 addresses.";
        assert_eq!(of("asn", &found).unwrap(), expected);

        let found = json!({
            "id": "a.com",
            "facts": { "rank": 7, "name_servers": [{ "operator": { "id": "b.com" } }] },
        });
        let expected = "a.com is website number 7 by popularity: DNS by b.com.";
        assert_eq!(of("domain", &found).unwrap(), expected);
    }
}
