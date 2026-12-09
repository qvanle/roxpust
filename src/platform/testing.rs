//! For the e2e suite only (`ROX_E2E=1`): move the application's clock, and run a job at once.
use super::error::{ApiError, Result};
use super::state::AppState;
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{Duration, SecondsFormat};
use serde_json::{Value, json};
use std::collections::HashMap;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/test/clock", get(now).post(advance).delete(reset))
        .route("/test/jobs/{name}", post(run_job))
}

async fn now(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "now": state.clock.now().to_rfc3339_opts(SecondsFormat::AutoSi, true),
        "offset": format!("PT{}S", state.clock.offset().num_seconds()),
    }))
}

async fn advance(State(state): State<AppState>, Query(query): Query<HashMap<String, String>>) -> Result<Json<Value>> {
    let by = query
        .get("advance")
        .and_then(|v| duration(v))
        .ok_or_else(|| ApiError::invalid_field("advance", "format"))?;
    state.clock.advance(by);
    Ok(now(State(state)).await)
}

async fn reset(State(state): State<AppState>) -> Json<Value> {
    state.clock.reset();
    now(State(state)).await
}

async fn run_job(State(state): State<AppState>, Path(name): Path<String>) -> Result<Json<Value>> {
    let job = state
        .jobs
        .iter()
        .find(|j| j.name == name)
        .copied()
        .ok_or_else(ApiError::not_found)?;
    // past the lock: a test wants the job run now
    let changed = (job.on_demand)(state).await?;
    Ok(Json(json!({"job": name, "changed": changed})))
}

/// ISO 8601 in days, hours, minutes and seconds, such as `P14DT1H`.
fn duration(text: &str) -> Option<Duration> {
    let rest = text.strip_prefix('P')?;
    let (days, time) = rest.split_once('T').unwrap_or((rest, ""));
    let mut total = Duration::zero();
    let mut parts = 0;
    for (mut text, units) in [
        (days, [('D', 86_400)].as_slice()),
        (time, &[('H', 3_600), ('M', 60), ('S', 1)]),
    ] {
        for (unit, seconds) in units {
            if let Some((number, after)) = text.split_once(*unit) {
                let number: i64 = number.parse().ok()?;
                total = total.checked_add(&Duration::try_seconds(number.checked_mul(*seconds)?)?)?;
                text = after;
                parts += 1;
            }
        }
        if !text.is_empty() {
            return None;
        }
    }
    (parts > 0).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_durations_the_suite_sends() {
        for (text, seconds) in [("PT16M", 960), ("PT12H1M", 43_260), ("P6DT1H", 522_000), ("P31D", 2_678_400)] {
            assert_eq!(duration(text), Some(Duration::seconds(seconds)), "{text}");
        }
        for bad in ["", "P", "PT", "1D", "P1H", "PT1D", "P1Dx"] {
            assert_eq!(duration(bad), None, "{bad}");
        }
    }
}
