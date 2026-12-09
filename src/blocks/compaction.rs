//! Folds a block's updates into its state once it has been quiet for a while, or has gathered many.
use super::yjs::{Body, Stored};
use super::{Owner, store};
use crate::platform::error::{ApiError, Result};
use crate::platform::state::AppState;
use crate::wiki::content;
use chrono::Duration;
use std::collections::HashMap;
use uuid::Uuid;

const QUIET: Duration = Duration::seconds(30);
const MANY: i64 = 500;
const PER_RUN: i64 = 200;

/// A block's state, the updates since, and the number of the last of them.
type Folding = (Option<Vec<u8>>, Vec<Vec<u8>>, Vec<i64>);

pub async fn run(state: AppState) -> Result<u64> {
    let due: Vec<(Uuid, Uuid, Uuid, String)> = sqlx::query_as(
        "select u.block_id, b.project_id, b.owner_id, k.key::text from block_updates u
         join blocks b on b.id = u.block_id
         join project_keys k on k.project_id = b.project_id and k.is_current
         group by u.block_id, b.project_id, b.owner_id, k.key having count(*) >= $1 or max(u.at) < $2
         order by count(*) desc limit $3",
    )
    .bind(MANY)
    .bind(state.clock.now() - QUIET)
    .bind(PER_RUN)
    .fetch_all(&state.pool)
    .await?;
    let mut done = 0;
    let mut owners: HashMap<Uuid, Owner> = HashMap::new();
    for (block, project, doc, key) in due {
        // one bad block does not hold up the rest
        match compact(&state, block).await {
            Ok(()) => {
                done += 1;
                owners.insert(doc, Owner::doc(project, key, doc));
            }
            Err(e) => tracing::error!("block {block} was not compacted: {}", e.code),
        }
    }
    for owner in owners.values() {
        if let Err(e) = saved(&state, owner).await {
            tracing::error!("the mentions of doc {} were not rebuilt: {}", owner.id, e.code);
        }
    }
    Ok(done)
}

async fn saved(state: &AppState, owner: &Owner) -> Result<()> {
    let mut tx = state.pool.begin().await?;
    content::saved(&mut tx, owner, state.clock.now()).await?;
    tx.commit().await?;
    Ok(())
}

async fn compact(state: &AppState, block: Uuid) -> Result<()> {
    let mut tx = state.pool.begin().await?;
    store::lock(&mut tx, block).await?;
    // one statement, so that the updates and the last of them are of the same moment
    let found: Option<Folding> = sqlx::query_as(
        "select b.ytext, coalesce(array_agg(u.update order by u.seq) filter (where u.seq is not null), '{}'), coalesce(array_agg(u.seq order by u.seq) filter (where u.seq is not null), '{}')
         from blocks b left join block_updates u on u.block_id = b.id where b.id = $1 group by b.id",
    )
    .bind(block)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((state_before, updates, seqs)) = found.filter(|f| !f.2.is_empty()) else {
        return Ok(());
    };
    let body = Body::load(&Stored {
        state: state_before,
        updates,
    })
    .map_err(|_| ApiError::server(format!("block {block} has unreadable text")))?;
    store::compacted(&mut tx, block, &body.state(), &body.plain(), &seqs).await?;
    tx.commit().await?;
    Ok(())
}
