use std::{net::IpAddr, sync::LazyLock};

use reader::parse_address;
use serde_json::{Value, json};
use store::{platform, registrable};

use crate::{
    Data, Failure, UNKNOWN, address_in, describe_address, describe_domain,
    find_registration, live::BUSY,
};

const ADDRESSES: usize = 6;
const IMPORTANT: &str = "important";
const REGISTRIES: &str = "https://www.iana.org/domains/root/db";
const INVALID: Failure =
    Failure::invalid("invalid_target", "this is not a web address, domain or IP address");

struct Contact {
    kind: &'static str,
    name: &'static str,
    url: &'static str,
    email: &'static str,
    matches: Vec<&'static str>,
    note: &'static str,
}

static CONTACTS: LazyLock<Vec<Contact>> = LazyLock::new(|| {
    let rows = include_str!("report.tsv").lines().map(|row| {
        let fields: Vec<&str> = row.split('\t').collect();
        let [kind, name, url, email, matches, note] = fields[..] else {
            panic!("report.tsv needs six columns: {row}");
        };
        let matches = matches.split(' ').filter(|text| !text.is_empty()).collect();
        Contact { kind, name, url, email, matches, note }
    });
    rows.collect()
});

struct Target {
    address: String,
    host: String,
    number: Option<IpAddr>,
}

#[derive(Default)]
struct Providers(Vec<Value>);

impl Target {
    fn parse(text: &str) -> Option<Self> {
        let text = text.trim().trim_matches(['<', '>', '"', '\'']);
        let text = text.replace("[.]", ".").replace("(.)", ".").replace("[:]", ":");
        let (scheme, rest) = text.split_once("://").unwrap_or(("https", &text));
        let scheme = scheme.to_lowercase().replace("hxxp", "http");
        let authority = rest.split(['/', '?', '#', '\\']).next()?;
        let authority = authority.rsplit('@').next()?;
        if let Some(number) = parse_address(authority.trim_matches(['[', ']'])) {
            let host = number.to_string();
            return Some(Self { address: text, host, number: Some(number) });
        }

        let host = authority.rsplit_once(':').map_or(authority, |(host, _)| host);
        let host = host.trim_matches(['[', ']', '.']).to_lowercase();
        let number = parse_address(&host);
        if number.is_none() {
            registrable(&host)?;
        }
        Some(Self { address: format!("{scheme}://{rest}"), host, number })
    }

    fn fill(&self, url: &str) -> String {
        url.replace("{address}", &encode(&self.address))
    }
}

impl Providers {
    fn add(&mut self, role: &str, mut provider: Value) {
        let known = self.0.iter_mut().find(|known| known["name"] == provider["name"]);
        let Some(known) = known else {
            provider["roles"] = json!([role]);
            return self.0.push(provider);
        };
        let roles = known["roles"].as_array_mut().expect("a list of roles");
        if !roles.iter().any(|given| given == role) {
            roles.push(role.into());
        }
    }

    fn add_operator(&mut self, role: &str, host: &str, target: &Target) {
        if let Some(contact) = of_host(host) {
            return self.add(role, contact.describe(target));
        }
        let Some(operator) = platform(host).or_else(|| registrable(host)) else {
            return;
        };
        if registrable(&target.host) != Some(operator) {
            self.add(role, standard_mailbox(operator));
        }
    }
}

impl Contact {
    fn describe(&self, target: &Target) -> Value {
        json!({
            "name": self.name,
            "url": some(&target.fill(self.url)),
            "is_filled": self.url.contains('{'),
            "email": some(self.email),
            "note": some(self.note),
        })
    }

    fn covers(&self, host: &str) -> Option<usize> {
        let suffixes = self.matches.iter().filter(|suffix| {
            let start = host.strip_suffix(**suffix);
            start.is_some_and(|start| start.is_empty() || start.ends_with('.'))
        });
        suffixes.map(|suffix| suffix.len()).max()
    }
}

pub async fn find(data: &Data, query: &str) -> Result<Value, Failure> {
    let target = Target::parse(query).ok_or(INVALID)?;
    let mut providers = Providers::default();
    let ((addresses, aliases, domain), detection) = match target.number {
        Some(number) => {
            ((vec![number.to_string()], Vec::new(), Value::Null), Value::Null)
        }
        None => {
            let detection = data.live.detection(&target.host, &target.address);
            let (location, detection) = tokio::join!(locate(data, &target), detection);
            (location?, detection.unwrap_or_default())
        }
    };

    let is_on_platform =
        of_host(&target.host).is_some() || platform(&target.host).is_some();
    if is_on_platform {
        providers.add_operator("platform", &target.host, &target);
    }
    aliases.iter().for_each(|alias| providers.add_operator("hosting", alias, &target));
    let addresses: Vec<Value> = data
        .in_background(move |data| {
            let found = addresses.iter().take(ADDRESSES);
            let described = found.filter_map(|address| {
                let number = address_in(address).ok()?;
                let mut facts = describe_address(data, number, None).ok()?;
                facts["id"] = address[..].into();
                Some(facts)
            });
            Ok(described.collect())
        })
        .await?;
    for address in &addresses {
        add_host(&mut providers, address, &target);
    }
    if target.number.is_none() {
        let registration = find_registration(data, &target.host).await;
        let registrar = registrar(registration, &target);
        let is_wanted = |entry: &Value| !is_on_platform || entry["is_unknown"].is_null();
        providers.0.extend(Some(registrar).filter(is_wanted));
    }
    if !is_on_platform && target.number.is_none() {
        add_domain(&mut providers, &domain, &target);
    }

    let ending = target.host.rsplit('.').next().unwrap_or_default().to_uppercase();
    let ending = if ending == "UK" { "GB".into() } else { ending };
    let mut countries: Vec<&str> = addresses
        .iter()
        .filter_map(|address| address["place"]["country"]["code"].as_str())
        .collect();
    countries.push(&ending);
    let mut authorities: Vec<Value> = of_kind("authority")
        .map(|contact| {
            let mut authority = contact.describe(&target);
            let country = contact.matches.first().copied().unwrap_or_default();
            authority["country"] = country.into();
            authority["is_related"] = countries.contains(&country).into();
            authority
        })
        .collect();
    authorities.sort_by_key(|authority| authority["is_related"] != true);

    let blocklists = of_kind("blocklist").map(|contact| {
        let mut blocklist = contact.describe(&target);
        blocklist["is_important"] = contact.matches.contains(&IMPORTANT).into();
        blocklist
    });
    Ok(json!({
        "address": target.address,
        "host": target.host,
        "domain": domain["id"],
        "detection": detection,
        "addresses": addresses.iter().map(network_of).collect::<Vec<_>>(),
        "providers": providers.0,
        "blocklists": blocklists.collect::<Vec<_>>(),
        "authorities": authorities,
    }))
}

type Location = (Vec<String>, Vec<String>, Value);

async fn locate(data: &Data, target: &Target) -> Result<Location, Failure> {
    let domain = describe_domain(data, &target.host).await;
    let name = registrable(&target.host).unwrap_or_default();
    let is_main = target.host.strip_prefix("www.").unwrap_or(&target.host) == name;
    if let Ok(domain) = &domain
        && is_main
    {
        let addresses = domain["lists"]["addresses"]["items"].as_array();
        let addresses = addresses.into_iter().flatten();
        let addresses = addresses.filter_map(|address| address["id"].as_str());
        let addresses: Vec<String> = addresses.map(String::from).collect();
        return Ok((addresses, strings(&domain["facts"]["aliases"]), domain.clone()));
    }

    let records = data.live.records(&target.host).await;
    let domain = match domain {
        Err(failure) if failure != UNKNOWN => return Err(failure),
        found => found.unwrap_or_else(|_| json!({ "id": name })),
    };
    let records = records.unwrap_or_default();
    Ok((strings(&records["addresses"]), strings(&records["aliases"]), domain))
}

fn add_host(providers: &mut Providers, address: &Value, target: &Target) {
    let network = &address["network"];
    let origin = &address["routes"][0]["origins"][0]["network"];
    let asn = network["asn"].as_u64().map(|asn| asn.to_string());
    let asn = asn.or_else(|| origin["id"].as_str().map(String::from)).unwrap_or_default();
    let number = format!("AS{asn}");
    let listed = of_kind("provider").find(|it| it.matches.contains(&&number[..]));
    let registered = address["registered"].as_array().into_iter().flatten();
    let mut registered = registered.filter(|range| range["abuse_email"].is_string());
    let range = registered.next().unwrap_or(&Value::Null);
    let email = range["abuse_email"].as_str();

    if let Some(contact) = listed {
        providers.add("hosting", contact.describe(target));
    }
    let is_listed = listed.is_some()
        && email.is_none_or(|email| {
            let contact = of_mail(email);
            contact.is_some_and(|contact| Some(contact.name) == listed.map(|it| it.name))
        });
    if is_listed {
        return;
    }
    if let Some(contact) = email.and_then(of_mail) {
        return providers.add("hosting", contact.describe(target));
    }

    let operator = &network["operator"];
    let names = [&range["company"]["name"], &range["name"], &operator["company"]];
    let is_own = email.is_some();
    let name = names.into_iter().skip(if is_own { 0 } else { 2 });
    let name = name.filter_map(Value::as_str).find(|name| !name.is_empty());
    let name = name.map_or(number.clone(), String::from);
    let email = email.or(operator["abuse_email"].as_str());
    providers.add("hosting", json!({ "name": name, "email": email }));
}

fn registrar(registration: Result<Value, Failure>, target: &Target) -> Value {
    let reason = match registration {
        Err(BUSY) => "Too many questions right now, try again later.",
        _ => "The registry did not name it to us.",
    };
    let registration = registration.unwrap_or_default();
    let Some(name) = registration["registrar"].as_str() else {
        let ending = target.host.rsplit('.').next().unwrap_or_default();
        return json!({
            "name": "Unknown registrar",
            "roles": ["registrar"],
            "url": format!("{REGISTRIES}/{ending}.html"),
            "note": format!("{reason} The page links the search of the registry"),
            "is_unknown": true,
        });
    };
    let email = registration["abuse_email"].as_str();
    let listed = email.and_then(of_mail).or(of_name(name));
    let mut registrar = listed.map_or(json!({}), |contact| contact.describe(target));
    registrar["name"] = name.into();
    registrar["note"] = Value::Null;
    registrar["roles"] = json!(["registrar"]);
    if let Some(email) = email {
        registrar["email"] = email.into();
    }
    registrar
}

fn add_domain(providers: &mut Providers, domain: &Value, target: &Target) {
    for (role, field) in [("dns", "name_servers"), ("mail", "mail_servers")] {
        let servers = domain["facts"][field].as_array().into_iter().flatten();
        for host in servers.filter_map(|server| server["host"].as_str()) {
            providers.add_operator(role, host, target);
        }
    }
    let ending = target.host.rsplit('.').next().unwrap_or_default();
    let registry = of_kind("registry").find(|it| it.matches.contains(&ending));
    if let Some(registry) = registry {
        providers.add("registry", registry.describe(target));
    }
}

fn of_kind(kind: &'static str) -> impl Iterator<Item = &'static Contact> {
    CONTACTS.iter().filter(move |contact| contact.kind == kind)
}

fn of_host(host: &str) -> Option<&'static Contact> {
    let host = if host.contains(".awsdns-") { "awsdns.com" } else { host };
    let found = of_kind("provider").filter_map(|it| Some((it.covers(host)?, it)));
    found.max_by_key(|(length, _)| *length).map(|(_, contact)| contact)
}

fn of_mail(email: &str) -> Option<&'static Contact> {
    of_host(&email.rsplit('@').next()?.to_lowercase())
}

fn of_name(name: &str) -> Option<&'static Contact> {
    let name = name.to_lowercase();
    of_kind("provider").find(|contact| {
        let known = contact.name.to_lowercase();
        name.strip_prefix(&known)
            .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
    })
}

fn standard_mailbox(domain: &str) -> Value {
    json!({
        "name": domain,
        "email": format!("abuse@{domain}"),
        "is_standard_address": true,
    })
}

fn network_of(address: &Value) -> Value {
    let network = &address["network"];
    let origin = &address["routes"][0]["origins"][0]["network"];
    let known = network["asn"].as_u64().map(|asn| {
        let name = &network["operator"]["company"];
        json!({ "kind": "asn", "id": asn.to_string(), "name": name })
    });
    json!({
        "kind": "ip",
        "id": address["id"],
        "network": known.unwrap_or_else(|| origin.clone()),
    })
}

fn strings(list: &Value) -> Vec<String> {
    let items = list.as_array().into_iter().flatten().filter_map(Value::as_str);
    items.map(String::from).collect()
}

fn some(text: &str) -> Option<&str> {
    Some(text).filter(|text| !text.is_empty())
}

fn encode(text: &str) -> String {
    let encoded = text.bytes().map(|byte| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
            char::from(byte).to_string()
        }
        _ => format!("%{byte:02X}"),
    });
    encoded.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn disarmed_addresses_are_understood() {
        let target = Target::parse("hxxps://Login.Example[.]com:8443/a?b=1").unwrap();
        assert_eq!(target.host, "login.example.com");
        assert_eq!(target.address, "https://Login.Example.com:8443/a?b=1");
        assert_eq!(target.fill("x?u={address}").split("%2F%2F").count(), 2);
        assert_eq!(Target::parse("a.com").unwrap().address, "https://a.com");
        assert_eq!(Target::parse("http://user@1.1.1.1:80/").unwrap().host, "1.1.1.1");
        assert!(Target::parse("2606:4700::1").unwrap().number.is_some());
        for text in ["", "localhost", "javascript:alert(1)", "a b.com"] {
            assert!(Target::parse(text).is_none(), "{text}");
        }
    }

    #[test]
    fn the_closest_provider_is_responsible() {
        let name = |host: &str| of_host(host).map(|contact| contact.name);
        assert_eq!(name("sites.google.com"), Some("Google Sites"));
        assert_eq!(name("ns1.google.com"), Some("Google Cloud"));
        assert_eq!(name("login.pages.dev"), Some("Cloudflare"));
        assert_eq!(name("notgoogle.com"), None);
        assert_eq!(of_name("NameSilo, LLC").unwrap().name, "NameSilo");
        assert!(of_name("Wixen Ltd").is_none());
        assert_eq!(of_mail("abuse@NAMECHEAP.com").unwrap().name, "Namecheap");
    }

    #[test]
    fn registrars_are_always_listed() {
        let target = Target::parse("example.de").unwrap();
        let known =
            json!({ "registrar": "Cloudflare, Inc.", "abuse_email": "a@b.example" });
        let known = registrar(Ok(known), &target);
        assert_eq!(known["name"], "Cloudflare, Inc.");
        assert_eq!(known["email"], "a@b.example");
        assert_eq!(known["url"], "https://abuse.cloudflare.com/");
        let unknown = registrar(Err(UNKNOWN), &target);
        assert_eq!(unknown["is_unknown"], true);
        assert_eq!(unknown["url"], "https://www.iana.org/domains/root/db/de.html");
        assert_eq!(of_host("ns-1.awsdns-07.org").unwrap().name, "Amazon Web Services");
    }

    #[test]
    fn every_contact_can_be_reached() {
        let mut seen = HashSet::new();
        for contact in CONTACTS.iter() {
            let Contact { name, url, email, kind, matches, .. } = contact;
            assert!(url.is_empty() || url.starts_with("https://"), "{name}");
            assert!(!url.is_empty() || email.contains('@'), "{name}");
            assert!(!url.replace("{address}", "").contains('{'), "{name}");
            for text in matches.iter().filter(|_| ["provider", "registry"].contains(kind))
            {
                assert!(seen.insert(*text), "{name} repeats {text}");
            }
        }
    }
}
