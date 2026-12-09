//! Every scheduled job, its times in UTC as the prototype has them.
use crate::platform::error::Result;
use crate::platform::jobs::{Job, When};
use crate::platform::state::AppState;
use crate::{blocks, files, identity, project, search, task, wiki};
use chrono::Duration;

/// Events are kept 24 hours; replay never reaches further back.
async fn event_retention(state: AppState) -> Result<u64> {
    let done = sqlx::query("delete from events where at < $1")
        .bind(state.clock.now() - Duration::hours(24))
        .execute(&state.pool)
        .await?;
    Ok(done.rows_affected())
}

macro_rules! job {
    ($name:literal, $when:expr, $minutes:literal, $run:path) => {
        job!($name, $when, $minutes, $run, $run)
    };
    ($name:literal, $when:expr, $minutes:literal, $run:path, $on_demand:path) => {
        Job {
            name: $name,
            when: $when,
            at_most: Duration::minutes($minutes),
            run: |state| Box::pin($run(state)),
            on_demand: |state| Box::pin($on_demand(state)),
        }
    };
}

pub fn all() -> Vec<Job> {
    let hourly = |minute| When::Hourly { minute };
    let night = |minute| When::Daily { hour: 3, minute };
    vec![
        job!("block-compaction", When::Every { seconds: 10 }, 5, blocks::compaction::run),
        job!(
            "doc-snapshot",
            hourly(5),
            50,
            wiki::jobs::daily_snapshot,
            wiki::jobs::snapshot_now
        ),
        job!(
            "snapshot-expiry",
            When::Daily { hour: 1, minute: 30 },
            30,
            wiki::jobs::snapshot_expiry
        ),
        job!("trash-purge", hourly(15), 30, wiki::jobs::trash_purge),
        job!("story-trash-purge", hourly(20), 30, task::trash::purge),
        job!("project-purge", hourly(0), 30, project::jobs::purge),
        job!("purge-warning", hourly(5), 10, project::jobs::purge_warning),
        job!("event-retention", hourly(7), 15, event_retention),
        job!("token-warnings", hourly(15), 10, identity::jobs::token_warnings),
        job!("session-sweep", hourly(30), 10, identity::jobs::session_sweep),
        job!("key-release", night(10), 10, project::jobs::key_release),
        job!("invite-expiry", night(20), 10, project::jobs::invite_expiry),
        job!("orphan-files", night(40), 60, files::jobs::orphan_files),
        job!("upload-expiry", When::Every { seconds: 300 }, 5, files::jobs::upload_expiry),
        job!("search-indexer", When::Every { seconds: 2 }, 10, search::indexer::tick),
        job!(
            "search-reindex",
            When::Weekly {
                weekday: 6,
                hour: 4,
                minute: 0
            },
            120,
            search::indexer::reindex
        ),
    ]
}
