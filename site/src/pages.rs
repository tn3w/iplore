use std::{cmp::Reverse, collections::HashMap, io, net::IpAddr, path::Path as FilePath};

use axum::{
    extract::{Path, State},
    http::{HeaderName, header::CONTENT_TYPE},
    response::Html,
};
use serde_json::{Value, json};
use store::Store;

use crate::{
    Data, Failure, Keep, Kept, UNKNOWN, address_in, atlas, current, find_everything,
    names, network_in,
};

const PAGE: &str = include_str!("../static/index.html");
const HOME: &str = "https://ip.tn3w.dev/";
const TITLE: &str = "What is my IP address, and what is it connected to?";
const DESCRIPTION: &str = "Follow any IP address, network, ASN, company, domain or place \
    to everything it is connected to. Free, with an API.";
const NO_SCRIPT: &str = "<h1>This page needs JavaScript</h1>";
const LONGEST_TITLE: usize = 60;
const LISTED_PER_KIND: usize = 10_000;
const BUSY_SERVER: u64 = 100;
const RICHEST_LISTED: [&str; 6] =
    ["asn", "country", "provider", "exchange", "facility", "tld"];

pub type Sitemaps = HashMap<String, String>;
type Sitemap = ([(HeaderName, &'static str); 1], String);

struct Summary {
    title: String,
    description: String,
}

pub async fn page(
    State(data): State<Data>,
    Path((kind, id)): Path<(String, String)>,
) -> Kept<Html<String>> {
    show(data, kind, id).await
}

pub async fn network_page(
    State(data): State<Data>,
    Path((address, length)): Path<(String, String)>,
) -> Kept<Html<String>> {
    show(data, "network".into(), format!("{address}/{length}")).await
}

async fn show(data: Data, kind: String, id: String) -> Kept<Html<String>> {
    let path = format!("{kind}/{id}");
    let found = data.in_background(move |data| summary(data, &kind, &id)).await;
    let keep = if found.is_ok() { Keep::UntilNewData } else { Keep::Minutes };
    (keep.header(), Html(fill(&path, found.ok())))
}

fn fill(path: &str, summary: Option<Summary>) -> String {
    let Some(Summary { title, description }) = summary else {
        return PAGE.replacen("\"index, follow,", "\"noindex, follow,", 1);
    };
    let title = escape(&title);
    let description = escape(&description);
    let address = escape(&format!("{HOME}{path}"));
    PAGE.replace(&format!("<title>{TITLE}"), &format!("<title>{title}"))
        .replace(&format!("content=\"{TITLE}\""), &format!("content=\"{title}\""))
        .replace(
            &format!("content=\"{DESCRIPTION}\""),
            &format!("content=\"{description}\""),
        )
        .replace(&format!("href=\"{HOME}\""), &format!("href=\"{address}\""))
        .replace(&format!("content=\"{HOME}\""), &format!("content=\"{address}\""))
        .replace(NO_SCRIPT, &format!("<h1>{title}</h1><p>{description}</p>"))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn summary(data: &Data, kind: &str, id: &str) -> Result<Summary, Failure> {
    let store = current(&data.atlas)?;
    if kind == "ip" {
        return of_address(data, address_in(id)?);
    }
    if kind == "network" {
        let (address, length) = id.split_once('/').ok_or(UNKNOWN)?;
        let (start, _) = network_in(address, length)?;
        let owner = owner(data, start)?;
        let long = format!("{id}: {owner}. Its routes, registration, names and websites");
        return Ok(shortened(id, &owner, &long));
    }
    if kind == "domain" {
        atlas::domain(&store, id).ok_or(UNKNOWN)?;
        let long = format!("Hosting, DNS, mail, security and reverse names of {id}");
        return Ok(shortened(id, "hosting, DNS and mail", &long));
    }

    let kind = if kind == "place" { "country" } else { kind };
    let entity = atlas::entity(&store, kind, id).ok_or(UNKNOWN)?;
    let entity: Value = serde_json::from_str(&entity).map_err(|_| UNKNOWN)?;
    let name = entity["facts"]["name"].as_str().unwrap_or(id).replace('_', " ");
    let name = if kind == "asn" { format!("AS{id} {name}") } else { name };
    let (short, long) = contents(kind);
    Ok(shortened(&name, short, &format!("{long} of {name}")))
}

fn contents(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "asn" => {
            ("prefixes, peers and websites", "Prefixes, peers, upstreams and websites")
        }
        "company" => ("networks and addresses", "Networks, addresses and websites"),
        "country" => {
            ("networks and websites", "Networks, cities, exchanges and websites")
        }
        "city" => ("networks and data centres", "Networks, exchanges and data centres"),
        "exchange" => ("members and prefixes", "Members, prefixes and data centres"),
        "facility" => ("networks in the data centre", "Networks and exchanges"),
        "provider" => ("addresses and ranges", "Addresses, ranges and networks"),
        "tld" => ("registry and websites", "Registry, websites, DNS and mail"),
        _ => ("networks and websites", "Networks, companies and websites"),
    }
}

fn of_address(data: &Data, address: IpAddr) -> Result<Summary, Failure> {
    let owner = owner(data, address)?;
    let names = names::scanned(&data.names, address).unwrap_or_default();
    let named = names.first().map(|name| format!(" Reverse name {name}."));
    let named = named.unwrap_or_default();
    let address = address.to_string();
    let long =
        format!("{address}: {owner}.{named} Its network, location, risk and websites");
    Ok(shortened(&address, &owner, &long))
}

fn owner(data: &Data, address: IpAddr) -> Result<String, Failure> {
    let answer = json!(find_everything(data, address, None)?);
    let company = answer["network"]["operator"]["company"].as_str();
    let country = answer["place"]["country"]["name"].as_str();
    let special = answer["special"]["kind"].as_str().map(|kind| kind.replace('_', " "));
    let known: Vec<&str> =
        [special.as_deref(), company, country].into_iter().flatten().collect();
    if known.is_empty() {
        return Err(UNKNOWN);
    }
    Ok(known.join(", "))
}

fn shortened(name: &str, short: &str, long: &str) -> Summary {
    let title = format!("{name}: {short}");
    let title = if title.chars().count() > LONGEST_TITLE { name.into() } else { title };
    Summary {
        title,
        description: format!("{}. Free, with an API.", long.trim_end_matches('.')),
    }
}

pub fn sitemaps(atlas: &FilePath) -> io::Result<Sitemaps> {
    let store = Store::open(atlas)?;
    let richest = RICHEST_LISTED.map(|kind| (kind, richest(&store, kind)));
    let lists = richest.into_iter().chain([("ip", busy_servers(&store))]);
    Ok(lists.map(|(kind, pages)| (format!("{kind}.xml"), list(&pages))).collect())
}

pub async fn sitemap(
    State(data): State<Data>,
    Path(file): Path<String>,
) -> Result<Kept<Sitemap>, Failure> {
    let body = current(&data.sitemaps)?.get(&file).ok_or(UNKNOWN)?.clone();
    Ok((Keep::UntilNewData.header(), ([(CONTENT_TYPE, "application/xml")], body)))
}

fn list(addresses: &[String]) -> String {
    let entries = addresses.iter().map(|address| {
        let address = escape(address);
        format!("  <url><loc>{HOME}{address}</loc></url>\n")
    });
    let entries: String = entries.collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n\
         {entries}</urlset>\n"
    )
}

fn busy_servers(store: &Store) -> Vec<String> {
    let mut servers: Vec<(u64, IpAddr)> =
        atlas::servers(store).filter(|(users, _)| *users >= BUSY_SERVER).collect();
    servers.sort_unstable_by_key(|(users, address)| (Reverse(*users), *address));
    servers.truncate(LISTED_PER_KIND);
    servers.into_iter().map(|(_, address)| format!("ip/{address}")).collect()
}

fn richest(store: &Store, kind: &str) -> Vec<String> {
    let mut pages: Vec<(usize, &str)> = atlas::sizes(store, kind).collect();
    pages.sort_unstable_by_key(|(size, id)| (Reverse(*size), *id));
    pages.truncate(LISTED_PER_KIND);
    let folder = if kind == "country" { "place" } else { kind };
    pages.into_iter().map(|(_, id)| format!("{folder}/{}", encoded(id))).collect()
}

fn encoded(id: &str) -> String {
    let encoded = id.bytes().map(|byte| match byte {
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

    #[test]
    fn every_page_has_its_own_head() {
        let contents = shortened("8.8.8.8", "<Google>", "A \"network\".");
        let page = fill("ip/8.8.8.8", Some(contents));
        for part in [
            "<title>8.8.8.8: &lt;Google&gt;</title>",
            "name=\"description\" content=\"A &quot;network&quot;. Free, with an API.\"",
            "rel=\"canonical\" href=\"https://ip.tn3w.dev/ip/8.8.8.8\"",
            "property=\"og:url\" content=\"https://ip.tn3w.dev/ip/8.8.8.8\"",
            "<h1>8.8.8.8: &lt;Google&gt;</h1>",
        ] {
            assert!(page.contains(part), "{part}");
        }
        assert!(!page.contains(TITLE));
        assert!(fill("ip/abc", None).contains("content=\"noindex, follow,"));
    }

    #[test]
    fn long_names_stand_alone_in_the_title() {
        let name = "a".repeat(LONGEST_TITLE);
        assert_eq!(shortened(&name, "networks", "").title, name);
    }

    #[test]
    fn listed_addresses_are_encoded() {
        assert_eq!(encoded("A b/ü"), "A%20b%2F%C3%BC");
        assert!(
            list(&["ip/::1".into()]).contains("<loc>https://ip.tn3w.dev/ip/::1</loc>")
        );
    }
}
