use std::sync::Arc;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig,
};
use rmcp::schemars::{self, JsonSchema};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService,
};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use serde::Deserialize;
use serde_json::Value;

use crate::failure::Failure;
use crate::{Batch, Search, Store, find_words, look_up};

const INSTRUCTIONS: &str = "Products by barcode (EAN, UPC, GTIN): name, brand, company, \
    category, ingredients, nutrition. Read `confidence` before relying on an answer. \
    `derived` holds values read out of texts, not stated by a source. Never rely on \
    allergens for a decision about health.";

#[derive(Deserialize, JsonSchema)]
struct Question {
    #[schemars(
        description = "Words of the name or brand, a quantity such as 400 g, or a barcode"
    )]
    q: String,
    #[schemars(description = "20 if missing", range(min = 1, max = 100))]
    limit: Option<usize>,
    #[schemars(description = "Names of the wanted fields, all if missing")]
    fields: Option<Vec<String>>,
}

#[derive(Clone)]
pub struct Tools {
    store: Arc<Store>,
}

pub fn service(store: Arc<Store>) -> StreamableHttpService<Tools, NeverSessionManager> {
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .disable_allowed_hosts();
    let tools = Tools { store };
    StreamableHttpService::new(
        move || Ok(tools.clone()),
        NeverSessionManager::default().into(),
        config,
    )
}

#[tool_router]
impl Tools {
    #[tool(
        description = "Look up the products behind 1 to 100 barcodes",
        annotations(
            title = "Look up barcodes",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn look_up_barcodes(
        &self,
        Parameters(batch): Parameters<Batch>,
    ) -> CallToolResult {
        result(look_up(&self.store, batch).await)
    }

    #[tool(
        description = "Find products by words of their name and brand, exact names first",
        annotations(
            title = "Search products",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn search_products(
        &self,
        Parameters(question): Parameters<Question>,
    ) -> CallToolResult {
        let search = Search {
            q: question.q,
            limit: question.limit,
            fields: question.fields.map(|names| names.join(",")),
        };
        result(find_words(&self.store, search).await)
    }
}

fn result(answer: Result<Value, Failure>) -> CallToolResult {
    match answer {
        Ok(answer) => CallToolResult::structured(answer),
        Err(failure) => CallToolResult::error(vec![ContentBlock::text(failure.message)]),
    }
}

#[tool_handler]
impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        let tools = ServerCapabilities::builder().enable_tools().build();
        ServerConfig::new(tools)
            .with_server_info(Implementation::new("barcode.tn3w.dev", "1.0.0"))
            .with_instructions(INSTRUCTIONS)
    }
}
