// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{future::Future, sync::LazyLock};

use axum::http::request::Parts;

use crate::{
    Data, Failure, MOST_COMPARED, Selection, UNKNOWN, address_in,
    atlas::Page,
    check, current, emails,
    explore::{self, Thing, batch, shared, things},
    filter, find_everything, find_listings, find_names, find_records, find_registration,
    list_page,
    live::VISITOR,
    names_to_keep, path, report, similar, summary, visitor_of,
};
use rmcp::{
    ServerHandler,
    handler::server::{common::Extension, wrapper::Parameters},
    model::{
        CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig,
    },
    prompt_handler,
    schemars::{self, JsonSchema},
    tool, tool_handler, tool_router,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService,
        session::never::NeverSessionManager,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const INSTRUCTIONS: &str = "Connects the dots of the internet: IP addresses, networks, \
    AS numbers, companies, websites, DNS, countries, cities, \
    clouds and the services websites use. Start with describe, it \
    recognizes whatever you have. Every answer holds links with kind and id: pass them \
    on as kind:id, for example company:deutsche-telekom-ag-de. list reads more of one list, \
    shared finds what several things have in common, registration asks who registered a \
    domain, where_to_report finds who can take a harmful website down, explain says what \
    a field means. find_websites, find_networks and find_companies filter by category, \
    service, operator, network and country. similar_domains finds imitations of a domain, check_domain and dns_records ask \
    DNS right now, check_email recognizes disposable email domains, path connects two networks, summarize reads a whole log at once. Locations are estimates. Reverse DNS names are set \
    by whoever holds the address and prove nothing.";
const LARGEST_LIST: usize = 10;
const MOST_BATCHED: usize = 100;
const MOST_SUGGESTED: usize = 20;

static GLOSSARY: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../static/glossary.json")).expect("valid JSON")
});

#[derive(Clone)]
pub struct Tools {
    data: Data,
}

#[derive(Deserialize, JsonSchema)]
struct Address {
    #[schemars(description = "IPv4 or IPv6 address, for example 1.1.1.1")]
    address: String,
}

#[derive(Deserialize, JsonSchema)]
struct Ipv4Address {
    #[schemars(description = "IPv4 address, for example 1.1.1.1")]
    address: String,
}

#[derive(Deserialize, JsonSchema)]
struct Subject {
    #[schemars(
        description = "An address, network (1.1.1.0/24), AS number, domain, URL, \
        email address, name, or kind:id from another answer. Kinds: ip, network, asn, \
        company, domain, country, city, provider, tld, service, \
        category, overview"
    )]
    thing: String,
}

#[derive(Deserialize, JsonSchema)]
struct Name {
    #[schemars(description = "Domain, for example example.org")]
    domain: String,
}

#[derive(Deserialize, JsonSchema)]
struct Suspect {
    #[schemars(description = "URL, domain or IP address. hxxp and [.] are understood")]
    address: String,
}

#[derive(Deserialize, JsonSchema)]
struct Several {
    #[schemars(description = "Things as in describe, up to 100 (shared: 10)")]
    things: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
struct Words {
    #[schemars(description = "Start of a name, at least 2 letters")]
    query: String,
    #[schemars(description = "Only these kinds, like company,asn")]
    #[serde(default)]
    kind: String,
}

#[derive(Deserialize, JsonSchema)]
struct ListPage {
    #[schemars(description = "A thing as in describe, for example AS13335")]
    thing: String,
    #[schemars(description = "Name of a list in the answer of describe, like websites")]
    list: String,
    #[schemars(description = "Page of 50 entries, the first is 0")]
    #[serde(default)]
    page: usize,
}

#[derive(Deserialize, JsonSchema)]
struct Term {
    #[schemars(description = "Field, list or category, for example cone or anycast")]
    term: String,
}

#[derive(Deserialize, JsonSchema)]
struct Host {
    #[schemars(description = "Host name, for example www.example.org or _dmarc.a.com")]
    host: String,
}

#[derive(Deserialize, JsonSchema)]
struct Ends {
    #[schemars(description = "AS number, address, network or domain")]
    from: String,
    #[schemars(description = "AS number, address, network or domain")]
    to: String,
}

#[derive(Deserialize, JsonSchema)]
struct Pasted {
    #[schemars(
        description = "Any text with IP addresses, such as a log or mail headers"
    )]
    text: String,
}

pub fn service(data: Data) -> StreamableHttpService<Tools, NeverSessionManager> {
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .disable_allowed_hosts();
    let tools = move || Ok(Tools { data: data.clone() });
    StreamableHttpService::new(tools, NeverSessionManager::default().into(), config)
}

#[tool_router]
impl Tools {
    #[tool(
        description = "Everything known about an IP address: place, network, operator, \
            abuse contact, VPN, proxy or Tor service, threats, risk from 0 to 1, and \
            reverse DNS names",
        annotations(
            title = "Look up an IP address",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn lookup_ip(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(query): Parameters<Address>,
    ) -> CallToolResult {
        let found = async {
            let address = address_in(&query.address)?;
            let (names, _) =
                names_to_keep(&self.data, address, &Selection::default()).await;
            find_everything(&self.data, address, names)
        };
        answer_visitor(&parts, found).await
    }

    #[tool(
        description = "Only the reverse DNS names of an IP address, the fastest answer",
        annotations(
            title = "Reverse DNS names",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn reverse_dns(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(query): Parameters<Address>,
    ) -> CallToolResult {
        let found = async {
            let names = find_names(&self.data, address_in(&query.address)?).await?;
            Ok(json!({ "ptr": names }))
        };
        answer_visitor(&parts, found).await
    }

    #[tool(
        description = "Everything known about any one thing, with the first 10 entries \
            of each list and their totals. An address: routes, registrations, transfers, \
            clouds, websites. A domain: hosting, DNS, mail, services, all its addresses. \
            A network: peers, customers, prefixes, websites. overview:all has rankings \
            and the counts of everything",
        annotations(
            title = "Describe anything",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn describe(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(query): Parameters<Subject>,
    ) -> CallToolResult {
        let found = async {
            let thing = self.find(&query.thing)?;
            thing.describe_now(&self.data).await.map(shorten)
        };
        answer_visitor(&parts, found).await
    }

    #[tool(
        description = "More entries of one list of a thing, 50 per page",
        annotations(
            title = "Read a list",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(query): Parameters<ListPage>,
    ) -> CallToolResult {
        let found = async {
            let thing = self.find(&query.thing)?;
            let page = Page::number(query.page);
            list_page(&self.data, thing, query.list, page, String::new()).await
        };
        answer_visitor(&parts, found).await
    }

    #[tool(
        description = "Finds networks, companies, places, \
            providers, services, categories and websites by the start of their name",
        annotations(
            title = "Search by name",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    fn search(&self, Parameters(query): Parameters<Words>) -> CallToolResult {
        let found = current(&self.data.atlas).and_then(|store| {
            let found = explore::search(&store, query.query.trim(), &query.kind)?;
            Ok(json!({ "total": found.len(), "items": found }))
        });
        answer(found)
    }

    #[tool(
        description = "The main facts of up to 100 addresses, networks or domains at once",
        annotations(
            title = "Describe many things",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn batch(&self, Parameters(query): Parameters<Several>) -> CallToolResult {
        let found = async {
            let things = things(&query.things.join("\n"), MOST_BATCHED)?;
            let items = self.data.in_turn(move |data| batch(data, &things));
            Ok(json!({ "items": items.await? }))
        };
        answer(found.await)
    }

    #[tool(
        description = "What 2 to 10 things have in common: the networks, companies, \
            name servers, mail providers, services and websites that lead to at least \
            two of them, and in which field each was found",
        annotations(
            title = "Find shared connections",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn shared(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(query): Parameters<Several>,
    ) -> CallToolResult {
        let found = async {
            shared(&self.data, &things(&query.things.join("\n"), MOST_COMPARED)?).await
        };
        answer_visitor(&parts, found).await
    }

    #[tool(
        description = "Who registered a domain and when: registrar with its abuse \
            contact, dates and status, asked from the registry right now",
        annotations(
            title = "Registration of a domain",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn registration(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(query): Parameters<Name>,
    ) -> CallToolResult {
        answer_visitor(&parts, find_registration(&self.data, &query.domain)).await
    }

    #[tool(
        description = "Where to report a phishing, scam or malware website or a harmful \
            address: the providers responsible for it (platform, host, registrar, \
            registry, DNS, mail) with their report pages, blocklists such as Google \
            Safe Browsing, and authorities. Also how many security filters already block \
            it. The website itself is not opened",
        annotations(
            title = "Where to report abuse",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn where_to_report(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(query): Parameters<Suspect>,
    ) -> CallToolResult {
        answer_visitor(&parts, report::find(&self.data, &query.address)).await
    }

    #[tool(
        description = "Websites that match all filters, most popular first: categories, services \
            they use, DNS, mail, sending and certificate operators, the network that hosts \
            them, ending. For example \
            government websites without IPv6 that end in de. Categories are listed by \
            describe with overview:all",
        annotations(
            title = "Find websites",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn find_websites(
        &self,
        Parameters(query): Parameters<filter::Websites>,
    ) -> CallToolResult {
        let found = self
            .data
            .in_turn(move |data| filter::websites(&*current(&data.atlas)?, &query));
        answer(found.await)
    }

    #[tool(
        description = "Networks that match all filters, most addresses first: categories such as \
            hosting, vpn_exits or tier_1, and countries",
        annotations(
            title = "Find networks",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn find_networks(
        &self,
        Parameters(query): Parameters<filter::Members>,
    ) -> CallToolResult {
        self.find_members("networks", query).await
    }

    #[tool(
        description = "Companies that match all filters, most addresses first: categories such \
            as banking, education or hosting, and countries",
        annotations(
            title = "Find companies",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn find_companies(
        &self,
        Parameters(query): Parameters<filter::Members>,
    ) -> CallToolResult {
        self.find_members("companies", query).await
    }

    #[tool(
        description = "Existing domains that can be mistaken for a domain: typing errors, letters that \
            look alike, other endings, added words like login. A similar name is no proof \
            of phishing: check it with describe and registration",
        annotations(
            title = "Find similar domains",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn similar_domains(
        &self,
        Parameters(query): Parameters<Name>,
    ) -> CallToolResult {
        let found = self.data.in_background(move |data| {
            similar::find(&*current(&data.atlas)?, query.domain.trim())
        });
        answer(found.await)
    }

    #[tool(
        description = "The shortest way from one network to another over providers, peers and \
            customers. An estimate from routing tables, not a measured route",
        annotations(
            title = "Way between networks",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn path(&self, Parameters(query): Parameters<Ends>) -> CallToolResult {
        let found = self
            .data
            .in_background(move |data| path::find(data, &[query.from, query.to]));
        answer(found.await)
    }

    #[tool(
        description = "Finds up to 5,000 IP addresses in a pasted text, such as a server log, and sums \
            up their countries, networks, services, threats and the riskiest ones. \
            Nothing is stored",
        annotations(
            title = "Sum up a log",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn summarize(&self, Parameters(query): Parameters<Pasted>) -> CallToolResult {
        let found = self.data.in_turn(move |data| summary::find_all(data, &query.text));
        answer(found.await)
    }

    #[tool(
        description = "Checks the DNS and mail settings of a domain right now: name servers, DNSSEC, \
            IPv6, CAA, SPF, DMARC, MTA-STS and TLS reports, with advice",
        annotations(
            title = "Check a domain",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn check_domain(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(query): Parameters<Name>,
    ) -> CallToolResult {
        answer_visitor(&parts, check::find(&self.data, &query.domain)).await
    }

    #[tool(
        description = "Whether an email domain is disposable (throwaway), a free mailbox, a \
            forwarding service or an internet provider, with the evidence, and whether it \
            can receive mail right now, its mail servers, SPF and DMARC. Send only the \
            part after the @",
        annotations(
            title = "Check an email domain",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn check_email(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(query): Parameters<Name>,
    ) -> CallToolResult {
        answer_visitor(&parts, emails::find(&self.data, &query.domain)).await
    }

    #[tool(
        description = "All DNS records of a host name right now: A, AAAA, CNAME, NS, MX, TXT, CAA, \
            SOA, SRV and HTTPS",
        annotations(
            title = "DNS records",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn dns_records(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(query): Parameters<Host>,
    ) -> CallToolResult {
        answer_visitor(&parts, find_records(&self.data, &query.host)).await
    }

    #[tool(
        description = "Whether three public blocklists of others list an IPv4 address right now",
        annotations(
            title = "Ask blocklists",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn blocklists(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(query): Parameters<Ipv4Address>,
    ) -> CallToolResult {
        answer_visitor(&parts, find_listings(&self.data, &query.address)).await
    }

    #[tool(
        description = "What a field, list or category of the answers means",
        annotations(
            title = "Explain a term",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    fn explain(&self, Parameters(query): Parameters<Term>) -> CallToolResult {
        let term = query.term.trim().to_lowercase().replace([' ', '-'], "_");
        let parts = || GLOSSARY.as_object().into_iter().flatten();
        let found = parts().filter_map(|(part, terms)| {
            let mut terms = terms.as_object()?.iter();
            let (_, text) = terms.find(|(name, _)| name.replace('-', "_") == term)?;
            Some((part.clone(), text.clone()))
        });
        let found: serde_json::Map<String, Value> = found.collect();
        if !found.is_empty() {
            return answer(Ok(found));
        }
        let names = parts().flat_map(|(_, terms)| terms.as_object()).flatten();
        let similar = names.map(|(name, _)| name).filter(|name| name.contains(&term));
        let similar: Vec<&String> = similar.take(MOST_SUGGESTED).collect();
        let is_unknown = similar.is_empty();
        answer(if is_unknown { Err(UNKNOWN) } else { Ok(json!({ "similar": similar })) })
    }

    async fn find_members(
        &self,
        kind: &'static str,
        query: filter::Members,
    ) -> CallToolResult {
        let found = self.data.in_background(move |data| {
            filter::members(&*current(&data.atlas)?, kind, &query)
        });
        answer(found.await)
    }

    fn find(&self, text: &str) -> Result<Thing, Failure> {
        Thing::find(&*current(&self.data.atlas)?, text).ok_or(UNKNOWN)
    }
}

#[tool_handler]
#[prompt_handler]
impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        let abilities =
            ServerCapabilities::builder().enable_tools().enable_prompts().build();
        ServerConfig::new(abilities)
            .with_server_info(Implementation::new("ip.tn3w.dev", "2.6.0"))
            .with_instructions(INSTRUCTIONS)
    }
}

pub fn shorten(value: Value) -> Value {
    match value {
        Value::Array(mut items) => {
            items.truncate(LARGEST_LIST);
            items.into_iter().map(shorten).collect()
        }
        Value::Object(fields) => {
            let fields = fields.into_iter().map(|(name, field)| (name, shorten(field)));
            Value::Object(fields.collect())
        }
        value => value,
    }
}

async fn answer_visitor(
    parts: &Parts,
    found: impl Future<Output = Result<impl Serialize, Failure>>,
) -> CallToolResult {
    answer(VISITOR.scope(visitor_of(&parts.extensions), found).await)
}

fn answer(found: Result<impl Serialize, Failure>) -> CallToolResult {
    match found {
        Ok(found) => CallToolResult::structured(json!(found)),
        Err(failure) => CallToolResult::error(vec![ContentBlock::text(failure.message)]),
    }
}
