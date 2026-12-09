//! Files on docs and stories (card #221, FR-2.7.5, FR-2.7.6, FR-3.1.9). The bytes go straight between the browser and
//! private object storage through short-lived signed URLs; the app keeps the rows and checks access before signing.
pub mod attachments;
pub mod jobs;
pub mod sign;
pub mod storage;

use crate::platform::routes::Api;
use crate::platform::state::AppState;
pub use attachments::orphan_all;
use axum::http::Method;

pub fn api(api: Api<AppState>) -> Api<AppState> {
    api.on(Method::GET, "/v1/projects/{key}/files", attachments::list)
        .on(Method::POST, "/v1/projects/{key}/files", attachments::create_slot)
        .on(Method::GET, "/v1/projects/{key}/files/{file}", attachments::download)
        .on(Method::DELETE, "/v1/projects/{key}/files/{file}", attachments::detach)
        .on(
            Method::POST,
            "/v1/projects/{key}/files/{file}/complete",
            attachments::complete,
        )
}
