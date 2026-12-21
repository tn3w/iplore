use std::sync::LazyLock;

use axum::http::request::Parts;

use crate::{
    Data, Failure, MOST_COMPARED, MOST_THINGS, UNKNOWN, address_in, atlas, current,
    describe_domain,
    explore::{Thing, batch, shared, things},
    find_everything, find_names, find_registration,
    live::VISITOR,
    report, visitor_of,
};
use rmcp::{
    ServerHandler,
    handler::server::{common::Extension, wrapper::Parameters},
    model::{
        CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig,
    },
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
    AS numbers, companies, websites, DNS, countries, cities, internet exchanges, \
    data centres, clouds and the services websites use. Start with describe, it \
    recognizes whatever you have. Every answer holds links with kind and id: pass them \
    on as kind:id, for example company:ORG-DTA2-RIPE. list reads more of one list, \
    shared finds what several things have in common, registration asks who registered a \
    domain, where_to_report finds who can take a harmful website down, explain says what \
    a field means. Locations are estimates. Reverse DNS names are set \
    by whoever holds the address and prove nothing.";
const LARGEST_LIST: usize = 10;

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
struct Subject {
    #[schemars(
        description = "An address, network (1.1.1.0/24), AS number, domain, URL, \
        email address, name, or kind:id from another answer. Kinds: ip, network, asn, \
        company, domain, country, city, exchange, facility, provider, tld, service, \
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
    #[schemars(description = "Things as in describe, up to 50 (shared: 10)")]
    things: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
struct Words {
    #[schemars(description = "Start of a name, at least 2 letters")]
    query: String,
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
        let address = match address_in(&query.address) {
            Ok(address) => address,
            Err(failure) => return answer(Err::<Value, _>(failure)),
        };
        let names = find_names(&self.data, address);
        let names = VISITOR.scope(visitor_of(&parts.extensions), names).await;
        answer(find_everything(&self.data, address, names.ok()))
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
        let names = async { find_names(&self.data, address_in(&query.address)?).await };
        let names = VISITOR.scope(visitor_of(&parts.extensions), names).await;
        answer(names.map(|names| json!({ "ptr": names })))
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
        let thing = match self.find(&query.thing) {
            Ok(thing) => thing,
            Err(failure) => return answer(Err::<Value, _>(failure)),
        };
        if thing.kind == "domain" {
            let found = describe_domain(&self.data, &thing.id);
            let found = VISITOR.scope(visitor_of(&parts.extensions), found).await;
            return answer(found.map(shorten));
        }
        let found = self.data.in_background(move |data| thing.describe(data));
        answer(found.await.map(shorten))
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
    fn list(&self, Parameters(query): Parameters<ListPage>) -> CallToolResult {
        let found = self.find(&query.thing).and_then(|thing| {
            let store = current(&self.data.atlas)?;
            let found =
                atlas::list(&store, &thing.kind, &thing.id, &query.list, query.page);
            let found = found.ok_or(UNKNOWN)?;
            serde_json::from_str::<Value>(&found).map_err(|_| UNKNOWN)
        });
        answer(found)
    }

    #[tool(
        description = "Finds networks, companies, places, exchanges, data centres, \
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
            let found = atlas::search(&store, &query.query);
            let items: Value = serde_json::from_str(&found).map_err(|_| UNKNOWN)?;
            Ok(json!({ "items": items }))
        });
        answer(found)
    }

    #[tool(
        description = "The main facts of up to 50 addresses, networks or domains at once",
        annotations(
            title = "Describe many things",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn batch(&self, Parameters(query): Parameters<Several>) -> CallToolResult {
        let things = match things(&query.things.join("\n"), MOST_THINGS) {
            Ok(things) => things,
            Err(failure) => return answer(Err::<Value, _>(failure)),
        };
        let found = self.data.in_background(move |data| batch(data, &things));
        answer(found.await.map(|items| json!({ "items": items })))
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
        answer(VISITOR.scope(visitor_of(&parts.extensions), found).await)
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
        let found = find_registration(&self.data, &query.domain);
        answer(VISITOR.scope(visitor_of(&parts.extensions), found).await)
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
        let found = report::find(&self.data, &query.address);
        answer(VISITOR.scope(visitor_of(&parts.extensions), found).await)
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
        let parts = GLOSSARY.as_object().into_iter().flatten();
        let found = parts.filter_map(|(part, terms)| {
            Some((part.clone(), terms.get(&query.term)?.clone()))
        });
        let found: serde_json::Map<String, Value> = found.collect();
        answer(if found.is_empty() { Err(UNKNOWN) } else { Ok(found) })
    }

    fn find(&self, text: &str) -> Result<Thing, Failure> {
        Thing::find(&*current(&self.data.atlas)?, text).ok_or(UNKNOWN)
    }
}

#[tool_handler]
impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        let tools = ServerCapabilities::builder().enable_tools().build();
        ServerConfig::new(tools)
            .with_server_info(Implementation::new("ip.tn3w.dev", "2.0.0"))
            .with_instructions(INSTRUCTIONS)
    }
}

fn shorten(value: Value) -> Value {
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

fn answer(found: Result<impl Serialize, Failure>) -> CallToolResult {
    match found {
        Ok(found) => CallToolResult::structured(json!(found)),
        Err(failure) => CallToolResult::error(vec![ContentBlock::text(failure.message)]),
    }
}
