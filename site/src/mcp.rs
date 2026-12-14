use crate::{Data, Failure, find_everything, find_names};
use rmcp::{
    ServerHandler,
    handler::server::wrapper::Parameters,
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
use serde_json::json;

const INSTRUCTIONS: &str = "Facts about public IP addresses from an offline database: \
    location, network, operator, abuse contact, VPN, proxy, Tor, risk and reverse DNS. \
    Fields without a value are null. Locations are estimates, accuracy is in kilometers.";

#[derive(Clone)]
pub struct Tools {
    data: Data,
}

#[derive(Deserialize, JsonSchema)]
struct Address {
    #[schemars(description = "IPv4 or IPv6 address, for example 1.1.1.1")]
    address: String,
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
        annotations(title = "Look up an IP address", read_only_hint = true)
    )]
    fn lookup_ip(&self, Parameters(query): Parameters<Address>) -> CallToolResult {
        answer(find_everything(&self.data, &query.address))
    }

    #[tool(
        description = "Only the reverse DNS names of an IP address, the fastest answer",
        annotations(title = "Reverse DNS names", read_only_hint = true)
    )]
    fn reverse_dns(&self, Parameters(query): Parameters<Address>) -> CallToolResult {
        let names = find_names(&self.data.names, &query.address);
        answer(names.map(|names| json!({ "ptr": names })))
    }
}

#[tool_handler]
impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        let tools = ServerCapabilities::builder().enable_tools().build();
        ServerConfig::new(tools)
            .with_server_info(Implementation::new("ip.tn3w.dev", "1.0.0"))
            .with_instructions(INSTRUCTIONS)
    }
}

fn answer(found: Result<impl Serialize, Failure>) -> CallToolResult {
    match found {
        Ok(found) => CallToolResult::structured(json!(found)),
        Err((_, reason)) => {
            CallToolResult::error(vec![ContentBlock::text(reason.trim())])
        }
    }
}
