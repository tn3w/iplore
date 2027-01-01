// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{collections::HashSet, net::IpAddr};

use axum::{
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderName, header::CONTENT_TYPE},
};
use serde::Deserialize;
use serde_json::Value;
use store::Store;

use crate::{
    Data, Failure, Keep, Kept, NO_SUCH_PATH, UNKNOWN, Visitor, address_in, atlas,
    current, describe_address, describe_network,
    draw::{Entity, Field, Look, Size, Style, Theme, picture},
    explore, items, names, network_in,
};

const NOT_AN_OPTION: Failure = Failure::invalid(
    "invalid_option",
    "an option has a value that is not offered, see https://ip.tn3w.dev/badges",
);
const NO_BADGE: Failure = Failure::invalid(
    "unknown_kind",
    "badges exist for ip, network, asn, company, domain, country, provider and service",
);
const FIELDS: [(&str, &[&str]); 8] = [
    ("ip", &["company", "asn", "name", "provider", "websites", "block", "country"]),
    ("network", &["company", "addresses", "asn", "country", "websites"]),
    (
        "asn",
        &[
            "name",
            "websites",
            "addresses",
            "country",
            "customers",
            "upstreams",
            "peers",
            "prefixes",
            "registered",
        ],
    ),
    (
        "company",
        &["networks", "websites", "addresses", "founded", "country", "employees"],
    ),
    ("domain", &["rank", "network", "dns", "mail", "services", "linked"]),
    ("country", &["networks", "websites", "addresses", "users"]),
    ("provider", &["countries", "cities", "addresses", "networks", "purpose", "company"]),
    ("service", &["websites", "purpose", "company"]),
];
const CORNERS: [u16; 4] = [0, 4, 8, 12];
const LONGEST_LABEL: usize = 40;
const MOST_NEAR: usize = 5;
const SVG: [(HeaderName, &str); 1] = [(CONTENT_TYPE, "image/svg+xml")];

type Picture = Result<(Kept<[(HeaderName, &'static str); 1]>, String), Failure>;

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Choice {
    Yes,
    No,
}

/// Unknown options are refused: each would be a new picture for the cache.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    #[serde(default)]
    size: Size,
    style: Option<Style>,
    #[serde(default)]
    theme: Theme,
    show: Option<String>,
    label: Option<String>,
    color: Option<String>,
    corner: Option<u16>,
    height: Option<u16>,
    width: Option<u16>,
    grain: Option<Choice>,
    dot: Option<Choice>,
}

fn offered(asked: Option<u16>, usual: u16, others: &[u16]) -> Result<f64, Failure> {
    let is_offered = asked.is_none_or(|asked| others.contains(&asked));
    let size = asked.unwrap_or(usual).into();
    is_offered.then_some(size).ok_or(NOT_AN_OPTION)
}

impl Options {
    fn look(&self) -> Result<Look, Failure> {
        let is_badge = self.size == Size::Badge;
        let usual = if is_badge { Style::Node } else { Style::Grain };
        let style = self.style.unwrap_or(usual);
        let (heights, usual_width, widths): (&[u16], _, &[u16]) = match self.size {
            Size::Badge => (&[20, 24, 28], 0, &[]),
            Size::Card => (&[], 420, &[320, 420, 520]),
            Size::Banner => (&[], 1200, &[800, 1000, 1200]),
        };
        let can_grain = matches!(style, Style::Solid | Style::Split);
        let is_color = |color: &String| {
            color.len() == 6 && color.bytes().all(|digit| digit.is_ascii_hexdigit())
        };
        let is_label = |label: &String| {
            let length = label.chars().count();
            (1..=LONGEST_LABEL).contains(&length) && !label.chars().any(char::is_control)
        };
        if self.color.as_ref().is_some_and(|color| !is_color(color))
            || self.label.as_ref().is_some_and(|label| !is_label(label))
            || self.grain.is_some() && !can_grain
        {
            return Err(NOT_AN_OPTION);
        }
        Ok(Look {
            size: self.size,
            style,
            theme: self.theme,
            color: self.color.as_ref().map(|color| format!("#{color}")),
            label: self.label.clone(),
            corner: offered(self.corner, if is_badge { 4 } else { 8 }, &CORNERS)?,
            height: offered(self.height, 20, heights)?,
            width: offered(self.width, usual_width, widths)?,
            has_grain: style == Style::Grain || self.grain == Some(Choice::Yes),
            has_dot: self.dot != Some(Choice::No),
        })
    }

    fn shown(&self, kind: &str) -> Result<Option<Vec<&str>>, Failure> {
        let Some(show) = &self.show else { return Ok(None) };
        let (_, known) = FIELDS.iter().find(|(name, _)| *name == kind).ok_or(NO_BADGE)?;
        let show: Vec<&str> = show.split(',').collect();
        let is_known = show.iter().all(|field| known.contains(field));
        let is_unique = show.iter().collect::<HashSet<_>>().len() == show.len();
        let most = if self.size == Size::Card { 6 } else { 4 };
        let is_allowed = is_known && is_unique && show.len() <= most;
        is_allowed.then_some(Some(show)).ok_or(NOT_AN_OPTION)
    }

    fn asks_for_provider(&self) -> bool {
        let mut show = self.show.iter().flat_map(|show| show.split(','));
        show.any(|field| field == "provider")
    }

    /// An address is a VPN for a shorter time than other facts are true.
    fn keep(&self, kind: &str) -> Keep {
        if kind == "ip" && self.asks_for_provider() { Keep::Hour } else { Keep::Days }
    }

    fn draw(&self, entity: &Entity, look: &Look, show: Option<&[&str]>) -> String {
        let fields = &entity.fields;
        let is_new = |field: &&Field| {
            let is_said = entity.about.ends_with(&field.value) || field.name.is_empty();
            self.size == Size::Badge || !is_said
        };
        let most = if self.size == Size::Badge { 2 } else { 4 };
        let fields: Vec<&Field> = match show {
            Some(show) => {
                let found = |key: &&str| fields.iter().find(|field| field.key == *key);
                show.iter().filter_map(found).collect()
            }
            None => fields.iter().filter(is_new).take(most).collect(),
        };
        picture(entity, look, &fields)
    }
}

pub async fn badge(
    State(data): State<Data>,
    Path(path): Path<String>,
    Query(options): Query<Options>,
) -> Picture {
    let path = path.strip_suffix(".svg").ok_or(NO_SUCH_PATH)?;
    let (kind, id) = path.split_once('/').ok_or(NO_SUCH_PATH)?;
    let (kind, _) = FIELDS.iter().find(|(name, _)| *name == kind).ok_or(NO_BADGE)?;
    if !["ip", "network"].contains(kind) {
        explore::check(kind, id)?;
    }
    let (look, id) = (options.look()?, id.to_string());
    options.shown(kind)?;
    let drawn = data.in_background(move |data| {
        let found = match find(data, kind, &id, options.asks_for_provider()) {
            Err(failure) if failure == UNKNOWN => None,
            found => Some(found?),
        };
        let keep = if found.is_some() { options.keep(kind) } else { Keep::Hour };
        let entity = found.unwrap_or_else(|| nothing_known(id));
        let show = options.shown(kind)?;
        Ok((keep, options.draw(&entity, &look, show.as_deref())))
    });
    let (keep, drawn) = drawn.await?;
    Ok(((keep.header(), SVG), drawn))
}

pub async fn own_badge(
    State(data): State<Data>,
    ConnectInfo(visitor): Visitor,
    Query(options): Query<Options>,
) -> Picture {
    let look = options.look()?;
    let address = visitor.ip().to_canonical();
    let drawn = data.in_background(move |data| {
        let found = of_address(data, address, options.asks_for_provider())?;
        let entity = Entity { word: "Your IP address", ..found };
        Ok(options.draw(&entity, &look, options.shown("ip")?.as_deref()))
    });
    Ok(((Keep::Never.header(), SVG), drawn.await?))
}

fn nothing_known(id: String) -> Entity {
    let mut fields = Fields::default();
    fields.text("unknown", "", Some("unknown"));
    let (word, about) = ("Unknown", "Nothing known".into());
    let Fields(fields) = fields;
    Entity { kind: "unknown", label: id, word, about, fields, near: Vec::new() }
}

fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let groups = digits.as_bytes().rchunks(3).rev();
    let groups = groups.map(|group| String::from_utf8_lossy(group).into_owned());
    groups.collect::<Vec<_>>().join(",")
}

fn short(number: u64) -> String {
    let (unit, letter) = match number {
        ..10_000 => return grouped(number),
        10_000..999_500 => (1e3, 'K'),
        999_500..999_500_000 => (1e6, 'M'),
        _ => (1e9, 'B'),
    };
    let number = number as f64 / unit;
    let digits = usize::from(unit > 1e3 && number < 9.95);
    let text = format!("{number:.digits$}");
    format!("{}{letter}", text.strip_suffix(".0").unwrap_or(&text))
}

#[derive(Default)]
struct Fields(Vec<Field>);

impl Fields {
    fn text<'a>(
        &mut self,
        key: &'static str,
        name: &'static str,
        value: impl Into<Option<&'a str>>,
    ) {
        let value = value.into().filter(|value| !value.is_empty());
        self.0.extend(value.map(|value| Field {
            key,
            name,
            value: value.into(),
            phrase: value.into(),
        }));
    }

    fn year(&mut self, key: &'static str, name: &'static str, year: Option<String>) {
        self.0.extend(year.map(|year| Field {
            key,
            name,
            phrase: format!("since {year}"),
            value: year,
        }));
    }

    fn count(
        &mut self,
        key: &'static str,
        name: &'static str,
        count: &Value,
        [one, many]: [&str; 2],
    ) {
        let count = count.as_u64().filter(|count| *count > 0);
        self.0.extend(count.map(|count| Field {
            key,
            name,
            value: grouped(count),
            phrase: format!("{} {}", short(count), if count == 1 { one } else { many }),
        }));
    }
}

const WEBSITES: [&str; 2] = ["website", "websites"];
const ADDRESSES: [&str; 2] = ["address", "addresses"];
const NETWORKS: [&str; 2] = ["network", "networks"];

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn name_of(link: &Value) -> &str {
    link["name"].as_str().unwrap_or(text(&link["id"]))
}

fn near(kind: &'static str, list: &Value, most: usize) -> Vec<(&'static str, String)> {
    let names = items(list).map(name_of).filter(|name| !name.is_empty());
    names.take(most).map(|name| (kind, name.into())).collect()
}

fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|letter| letter.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

fn find(
    data: &Data,
    kind: &'static str,
    id: &str,
    names_vpn: bool,
) -> Result<Entity, Failure> {
    if kind == "ip" {
        return of_address(data, address_in(id)?, names_vpn);
    }
    if kind == "network" {
        return of_network(data, id);
    }
    let store = current(&data.atlas)?;
    if kind == "domain" {
        return of_domain(&store, id);
    }
    let found = atlas::entity(&store, kind, id).ok_or(UNKNOWN)?;
    Ok(match kind {
        "asn" => of_asn(&store, &found),
        "company" => of_company(&store, &found),
        "country" => of_country(&found),
        "provider" => of_provider(&found),
        _ => of_service(&found),
    })
}

fn of_address(data: &Data, address: IpAddr, names_vpn: bool) -> Result<Entity, Failure> {
    let names = names::scanned(&data.names, address).unwrap_or_default();
    let name = names.first().cloned().unwrap_or_default();
    let found = describe_address(data, address, Some(names))?;
    let (network, abuse) = (&found["network"], &found["abuse"]);
    let company = text(&network["operator"]["company"]);
    let country = text(&found["place"]["country"]["name"]);
    let blocks = items(&found["routes"]).filter_map(|route| route["prefix"].as_str());
    let length = |block: &&str| block.split_once('/')?.1.parse::<u8>().ok();
    let block = blocks.max_by_key(length).unwrap_or_default();
    let asn = network["asn"].as_u64().map(|asn| format!("AS{asn}"));
    // most badges live for a week, too long to call an address a VPN
    let provider = text(&abuse["provider"]);
    let is_named = names_vpn || abuse["anonymizer"].is_null();
    let provider = if is_named { provider } else { "" };
    let is_anycast = items(&abuse["flags"]).any(|flag| flag == "anycast");
    let place = if is_anycast { "Registered in" } else { "Country" };

    let mut fields = Fields::default();
    fields.text("company", "Company", company);
    fields.text("asn", "Network", asn.as_deref());
    fields.text("name", "Name", name.as_str());
    fields.text("provider", "Provider", provider);
    fields.count("websites", "Websites", &found["websites"]["total"], WEBSITES);
    fields.text("block", "Block", block);
    fields.text("country", place, country);
    let special = capitalized(&text(&found["special"]["kind"]).replace('_', " "));
    fields.text("special", "Type", special.as_str());
    let near = [
        ("asn", company),
        ("provider", provider),
        ("domain", &name),
        ("network", block),
        ("country", country),
    ];
    let near = near.into_iter().filter(|(_, name)| !name.is_empty());
    let about = [name.as_str(), company, &special].into_iter().find(|it| !it.is_empty());
    Ok(Entity {
        kind: "ip",
        label: address.to_string(),
        word: "IP address",
        about: about.unwrap_or_default().into(),
        near: near.map(|(kind, name)| (kind, name.into())).collect(),
        fields: fields.0,
    })
}

fn of_network(data: &Data, id: &str) -> Result<Entity, Failure> {
    let (address, length) = id.split_once('/').unwrap_or((id, ""));
    let (address, length) = network_in(address, length)?;
    let found = describe_network(data, address, length)?;
    let first = &found["first_address"];
    let company = text(&first["network"]["operator"]["company"]);
    let country = text(&first["place"]["country"]["name"]);
    let asn = first["network"]["asn"].as_u64().map(|asn| format!("AS{asn}"));

    let mut fields = Fields::default();
    fields.text("company", "Company", company);
    fields.count("addresses", "Addresses", &found["addresses"], ADDRESSES);
    fields.text("asn", "Network", asn.as_deref());
    fields.text("country", "Country", country);
    fields.count("websites", "Websites", &found["websites"]["total"], WEBSITES);
    let mut close = vec![("asn", company.to_string())];
    close.extend(near("domain", &found["websites"]["items"], 3));
    close.push(("country", country.into()));
    close.retain(|(_, name)| !name.is_empty());
    Ok(Entity {
        kind: "network",
        label: text(&found["prefix"]).into(),
        word: "Block of addresses",
        about: company.into(),
        fields: fields.0,
        near: close,
    })
}

fn country_name(store: &Store, code: &Value) -> String {
    let country = atlas::named(store, "country", text(code)).unwrap_or_default();
    text(&country["name"]).into()
}

fn of_asn(store: &Store, found: &Value) -> Entity {
    let (facts, lists) = (&found["facts"], &found["lists"]);
    let country = country_name(store, &facts["country"]);
    let year = facts["registered"].as_str().and_then(|day| day.get(..4));
    let total = |list: &str| &lists[list]["total"];

    let mut fields = Fields::default();
    fields.text("name", "Name", text(&facts["name"]));
    fields.count("websites", "Websites", &facts["websites"], WEBSITES);
    fields.count("addresses", "IPv4 addresses", &facts["addresses"], ADDRESSES);
    fields.text("country", "Country", country.as_str());
    let customers = ["customer", "customers"];
    fields.count("customers", "Customer networks", total("customers"), customers);
    fields.count("upstreams", "Upstreams", total("upstreams"), ["upstream", "upstreams"]);
    fields.count("peers", "Peers", total("peers"), ["peer", "peers"]);
    fields.count("prefixes", "Announced blocks", total("prefixes"), ["block", "blocks"]);
    fields.year("registered", "Registered", year.map(String::from));

    let mut close = near("asn", &lists["upstreams"]["items"], MOST_NEAR - 1);
    let peers = near("asn", &lists["peers"]["items"], MOST_NEAR);
    close.extend(
        peers.into_iter().filter(|peer| !close.contains(peer)).collect::<Vec<_>>(),
    );
    close.truncate(MOST_NEAR - 1);
    close.extend(near("domain", &lists["websites"]["items"], MOST_NEAR));
    close.push(("country", country.clone()));
    close.retain(|(_, name)| !name.is_empty());
    close.truncate(MOST_NEAR);
    Entity {
        kind: "asn",
        label: format!("AS{}", text(&found["id"])),
        word: "Network",
        about: text(&facts["name"]).into(),
        fields: fields.0,
        near: close,
    }
}

fn of_company(store: &Store, found: &Value) -> Entity {
    let (facts, lists) = (&found["facts"], &found["lists"]);
    let country = country_name(store, &facts["country"]);
    let place = [text(&facts["headquarters"]), &country];
    let place: Vec<&str> = place.into_iter().filter(|part| !part.is_empty()).collect();
    let founded = facts["founded"].as_u64().map(|year| year.to_string());

    let mut fields = Fields::default();
    fields.count("networks", "Networks", &lists["asns"]["total"], NETWORKS);
    fields.count("websites", "Websites", &facts["websites"], WEBSITES);
    fields.count("addresses", "IPv4 addresses", &facts["addresses"], ADDRESSES);
    fields.year("founded", "Founded", founded);
    fields.text("country", "Country", country.as_str());
    let employees = ["employee", "employees"];
    fields.count("employees", "Employees", &facts["employees"], employees);

    let networks = items(&lists["asns"]["items"]).take(2);
    let networks = networks.map(|link| ("asn", format!("AS{}", text(&link["id"]))));
    let countries = near("country", &lists["countries"]["items"], MOST_NEAR);
    Entity {
        kind: "company",
        label: text(&facts["name"]).into(),
        word: "Company",
        about: place.join(", "),
        fields: fields.0,
        near: networks.chain(countries).take(MOST_NEAR).collect(),
    }
}

fn of_country(found: &Value) -> Entity {
    let (facts, lists) = (&found["facts"], &found["lists"]);
    let continent = match text(&facts["continent"]) {
        "AF" => "Africa",
        "AN" => "Antarctica",
        "AS" => "Asia",
        "EU" => "Europe",
        "NA" => "North America",
        "OC" => "Oceania",
        "SA" => "South America",
        _ => "",
    };
    let place = [text(&facts["capital"]), continent];
    let place: Vec<&str> = place.into_iter().filter(|part| !part.is_empty()).collect();

    let mut fields = Fields::default();
    fields.count("networks", "Networks", &lists["networks"]["total"], NETWORKS);
    fields.count("websites", "Websites", &facts["websites"], WEBSITES);
    fields.count("addresses", "IPv4 addresses", &facts["addresses"], ADDRESSES);
    let users = ["internet user", "internet users"];
    fields.count("users", "Internet users", &facts["internet_users"], users);
    let mut close = near("asn", &lists["networks_by_users"]["items"], 3);
    close.extend(near("domain", &lists["websites"]["items"], 2));
    Entity {
        kind: "country",
        label: text(&facts["name"]).into(),
        word: "Country",
        about: place.join(", "),
        fields: fields.0,
        near: close,
    }
}

fn of_provider(found: &Value) -> Entity {
    let (facts, lists) = (&found["facts"], &found["lists"]);
    let total = |list: &str| &lists[list]["total"];
    let mut fields = Fields::default();
    fields.count("countries", "Countries", total("countries"), ["country", "countries"]);
    fields.count("cities", "Cities", total("cities"), ["city", "cities"]);
    fields.count("addresses", "Addresses", &facts["addresses"], ADDRESSES);
    fields.count("networks", "Networks", total("networks"), NETWORKS);
    let purpose = capitalized(text(&facts["purpose"]));
    fields.text("purpose", "Provides", purpose.as_str());
    fields.text("company", "Company", text(&facts["company"]));
    let mut close = near("country", &lists["countries"]["items"], 3);
    close.extend(near("asn", &lists["networks"]["items"], 2));
    Entity {
        kind: "provider",
        label: text(&facts["name"]).replace('_', " "),
        word: "Provider",
        about: purpose,
        fields: fields.0,
        near: close,
    }
}

fn of_service(found: &Value) -> Entity {
    let facts = &found["facts"];
    let purpose = capitalized(text(&facts["purpose"]));
    let mut fields = Fields::default();
    let users = ["website uses it", "websites use it"];
    fields.count("websites", "Websites that use it", &facts["websites"], users);
    fields.text("purpose", "Purpose", purpose.as_str());
    fields.text("company", "Company", text(&facts["company"]));
    let description = text(&facts["description"]);
    Entity {
        kind: "service",
        label: text(&facts["name"]).into(),
        word: "Service",
        about: if description.is_empty() { purpose } else { description.into() },
        fields: fields.0,
        near: near("domain", &found["lists"]["websites"]["items"], MOST_NEAR),
    }
}

fn operators(servers: &Value) -> Vec<String> {
    let names = items(servers).map(|server| name_of(&server["operator"]));
    let mut seen = HashSet::new();
    let names = names.filter(|name| !name.is_empty() && seen.insert(*name));
    names.map(String::from).collect()
}

fn of_domain(store: &Store, name: &str) -> Result<Entity, Failure> {
    let found = atlas::domain(store, name).ok_or(UNKNOWN)?;
    let (facts, addresses) = (&found["facts"], &found["lists"]["addresses"]["items"]);
    let network = name_of(&addresses[0]["network"]);
    let (dns, mail) =
        (operators(&facts["name_servers"]), operators(&facts["mail_servers"]));

    let mut fields = Fields::default();
    let rank = facts["rank"].as_u64().map(grouped);
    fields.0.extend(rank.map(|rank| Field {
        key: "rank",
        name: "Popularity",
        value: format!("Rank {rank}"),
        phrase: format!("rank {rank}"),
    }));
    fields.text("network", "Network", network);
    fields.text("dns", "DNS", dns.join(", ").as_str());
    fields.text("mail", "Mail", mail.join(", ").as_str());
    let services = facts["services"].as_array().map_or(0, Vec::len);
    fields.count("services", "Services", &services.into(), ["service", "services"]);
    let linking = ["linking network", "linking networks"];
    let linked = &facts["referring_networks"];
    fields.count("linked", "Linked from networks", linked, linking);

    let operators = dns.into_iter().take(2).chain(mail.into_iter().take(1));
    let mut close = vec![("asn", network.to_string())];
    close.extend(operators.map(|name| ("domain", name)));
    close.extend(near("service", &facts["services"], MOST_NEAR));
    close.extend(near("ip", addresses, 2));
    let mut seen = HashSet::from([String::new(), text(&found["id"]).into()]);
    close.retain(|(_, name)| seen.insert(name.clone()));
    close.truncate(MOST_NEAR);
    let hosted = if network.is_empty() { "" } else { "Hosted by " };
    Ok(Entity {
        kind: "domain",
        label: text(&found["id"]).into(),
        word: "Website",
        about: format!("{hosted}{network}"),
        fields: fields.0,
        near: close,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::picture;

    fn options(query: &str) -> Result<Options, ()> {
        let address = format!("/badge/ip/1.1.1.1.svg?{query}").parse().unwrap();
        Query::try_from_uri(&address).map(|Query(options)| options).map_err(|_| ())
    }

    fn drawn(query: &str) -> String {
        let mut fields = Fields::default();
        fields.count("websites", "Websites", &114_000.into(), WEBSITES);
        fields.text("name", "Name", "<Größe> 株式会社");
        let entity = Entity {
            kind: "asn",
            label: "AS1".into(),
            word: "Network",
            about: "A & B".into(),
            fields: fields.0,
            near: vec![("ip", "1.1.1.1".into()), ("domain", "example.org".into())],
        };
        let options = options(query).unwrap();
        let look = options.look().unwrap();
        options.draw(&entity, &look, options.shown("asn").unwrap().as_deref())
    }

    #[test]
    fn numbers_are_short() {
        for (number, text) in [
            (0, "0"),
            (4_489, "4,489"),
            (41_107, "41K"),
            (999_600, "1M"),
            (3_466_496, "3.5M"),
            (9_960_000, "10M"),
            (140_721_545, "141M"),
            (1_600_000_000, "1.6B"),
        ] {
            assert_eq!(short(number), text);
        }
        assert_eq!(grouped(1_234_567), "1,234,567");
    }

    #[test]
    fn only_offered_options_are_drawn() {
        for query in [
            "corner=5",
            "height=21",
            "width=420",
            "size=card&width=421",
            "size=card&height=24",
            "color=red",
            "label=",
            "label=a%0Ab",
            "grain=yes",
            "style=line&grain=yes",
        ] {
            assert!(options(query).unwrap().look().is_err(), "{query}");
        }
        for query in ["size=huge", "x=1", "corner=a", "size=card&size=card"] {
            assert!(options(query).is_err(), "{query}");
        }
        for show in ["nothing", "name,name", "", "rank"] {
            let options = options(&format!("show={show}")).unwrap();
            assert!(options.shown("asn").is_err(), "{show}");
        }
        let accepted = options("size=card&width=320&corner=0&style=solid&grain=yes");
        assert!(accepted.unwrap().look().is_ok());
    }

    #[test]
    fn pictures_that_may_name_a_vpn_are_kept_shortly() {
        for (query, kind, is_short) in [
            ("show=provider", "ip", true),
            ("show=country,provider", "ip", true),
            ("show=country", "ip", false),
            ("", "ip", false),
            ("show=countries", "provider", false),
        ] {
            let keep = options(query).unwrap().keep(kind);
            assert_eq!(matches!(keep, Keep::Hour), is_short, "{query}");
        }
    }

    #[test]
    fn every_look_is_a_whole_picture() {
        for size in ["badge", "card", "banner"] {
            for style in ["node", "grain", "split", "solid", "line"] {
                let svg = drawn(&format!("size={size}&style={style}"));
                assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
                assert!(!svg.contains("NaN") && !svg.contains("<Größe>"));
                for tag in ["g", "text", "mask", "filter", "clipPath"] {
                    let opened = svg.matches(&format!("<{tag} ")).count()
                        + svg.matches(&format!("<{tag}>")).count();
                    let closed = svg.matches(&format!("</{tag}>")).count();
                    assert_eq!(opened, closed, "{size} {style} {tag}");
                }
            }
        }
        assert!(drawn("theme=auto").contains("prefers-color-scheme"));
        assert!(!drawn("theme=dark").contains("prefers-color-scheme"));
        assert!(drawn("label=%3Cb%3E").contains("&lt;b&gt;"));
    }

    #[test]
    fn addresses_are_never_cut_whatever_is_next_to_them() {
        let label = "2a01:4f8:c2c:123f:6464:5555:6810:c665";
        for count in 0..=MOST_NEAR {
            let mut entity = nothing_known(label.into());
            entity.kind = "ip";
            entity.about = String::new();
            entity.near = vec![("asn", "1".into()); count];
            for query in ["width=800", "width=1200&style=split", "width=800&style=node"] {
                let options = options(&format!("size=banner&{query}")).unwrap();
                let svg = picture(&entity, &options.look().unwrap(), &[]);
                let ellipsis = format!("id=\"m{}\"", u32::from('…'));
                assert!(!svg.contains(&ellipsis), "{count} {query}");
            }
        }
    }

    #[test]
    fn names_without_facts_are_drawn_too() {
        let entity = nothing_known("a".repeat(250));
        for size in ["badge", "card", "banner"] {
            let look = options(&format!("size={size}")).unwrap().look().unwrap();
            assert!(picture(&entity, &look, &[]).ends_with("</svg>"));
        }
    }
}
