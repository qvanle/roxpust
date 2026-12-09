//! A doc page under an old slug answers 301 to the current one.
use super::slugs;
use crate::platform::access::Actor;
use crate::platform::state::AppState;
use crate::project::access;

/// The current slug when `slug` is an old one of a doc this caller may see. Anyone else learns nothing.
pub async fn successor(state: &AppState, actor: &Actor, key: &str, slug: &str) -> Option<String> {
    let project = access::resolve(&state.pool, actor, key).await.ok()?;
    let mut db = state.pool.acquire().await.ok()?;
    let (doc, current) = slugs::find(&mut db, project.id, &slug.to_lowercase()).await.ok()??;
    if current {
        return None;
    }
    slugs::current(&mut db, doc).await.ok()?
}
