//! Search on Meilisearch (card #222, FR-2.7.1 to FR-2.7.3, FR-3.1.12): docs and stories, indexed from events.
pub mod api;
pub mod indexer;
pub mod meili;
pub mod source;

use crate::platform::config::SearchConfig;
use crate::platform::routes::Api;
use crate::platform::state::AppState;
use axum::http::Method;

pub struct Search {
    pub meili: meili::Meili,
    /// The live index; a rebuild fills `<index>_next` and swaps it in.
    pub index: String,
    /// Whether this instance runs the indexer.
    pub indexer: bool,
    seen: std::sync::Mutex<indexer::Seen>,
    /// One tick or rebuild at a time in this instance.
    running: tokio::sync::Mutex<()>,
}

impl Search {
    pub fn new(c: &SearchConfig) -> std::result::Result<Search, String> {
        Ok(Search {
            meili: meili::Meili::new(c)?,
            index: c.index.clone(),
            indexer: c.indexer,
            seen: Default::default(),
            running: Default::default(),
        })
    }
}

pub fn api(api: Api<AppState>) -> Api<AppState> {
    api.on(Method::GET, "/v1/projects/{key}/search", api::search)
}
