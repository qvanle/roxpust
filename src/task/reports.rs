//! Sprint reports (FR-3.5). The burndown is replayed from each story's history, so the days follow the project's time
//! zone even after it changes (FR-3.5.8); at close it is frozen into the sprint (FR-3.5.5).
use super::sprints::{self, Cycle, SprintRow};
use super::{context, stories};
use crate::api::{Burndown, BurndownPoint, SprintReport, SprintReportList, SprintSummary, Velocity, VelocityBar};
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::state::AppState;
use crate::project::access::Action;
use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use std::collections::HashMap;
use uuid::Uuid;

/// One story's life in the sprint: events in time order, each maybe changing whether it is in the sprint and Done.
#[derive(Default, Debug)]
pub struct Life {
    events: Vec<(DateTime<Utc>, Option<bool>, Option<bool>)>,
    in0: bool,
    done0: bool,
}

impl Life {
    /// In the sprint and not Done, after every event before `t`.
    fn open_at(&self, t: DateTime<Utc>) -> bool {
        let (mut i, mut d) = (self.in0, self.done0);
        for (at, inside, done) in &self.events {
            if *at >= t {
                break;
            }
            if let Some(x) = inside {
                i = *x;
            }
            if let Some(x) = done {
                d = *x;
            }
        }
        i && !d
    }

    /// In the sprint after every event before `t`, Done or not.
    fn in_at(&self, t: DateTime<Utc>) -> bool {
        let mut i = self.in0;
        for (at, inside, _) in &self.events {
            if *at >= t {
                break;
            }
            if let Some(x) = inside {
                i = *x;
            }
        }
        i
    }

    /// Times it joined the sprint.
    fn joins(&self) -> Vec<DateTime<Utc>> {
        let mut out = Vec::new();
        let mut i = self.in0;
        for (at, inside, _) in &self.events {
            if let Some(x) = inside {
                if *x && !i {
                    out.push(*at);
                }
                i = *x;
            }
        }
        out
    }
}

/// Midnight starting `day` in `zone`, as an instant.
fn day_start(day: NaiveDate, zone: Tz) -> DateTime<Utc> {
    let midnight = day.and_hms_opt(0, 0, 0).expect("midnight");
    zone.from_local_datetime(&midnight)
        .earliest()
        .map(|t| t.with_timezone(&Utc))
        .unwrap_or_else(|| Utc.from_utc_datetime(&midnight))
}

pub struct Point {
    pub day: NaiveDate,
    pub open: i64,
    pub added: i64,
}

pub struct Computed {
    pub scope: i64,
    pub points: Vec<Point>,
}

/// The burndown's days, from the stories' lives. Stories there when it started are its scope; a sprint started late
/// counts from when it started.
pub fn compute(lives: &[Life], sprint: &SprintRow, cycle: &Cycle, zone: Tz, now: DateTime<Utc>) -> Computed {
    let ms = Duration::milliseconds(1);
    let Some(from) = cycle.start else {
        let scope = lives.iter().filter(|l| l.open_at(now)).count() as i64;
        return Computed {
            scope,
            points: Vec::new(),
        };
    };
    let first = day_start(from, zone);
    let scope_at = match sprint.started_at {
        Some(s) if s > first => s + ms,
        _ => first,
    };
    let scope = lives.iter().filter(|l| l.open_at(scope_at)).count() as i64;
    let today = now.with_timezone(&zone).date_naive();
    let mut last = cycle.end.unwrap_or(today);
    if !sprint.closed() && last > today {
        last = today;
    }
    if let (true, Some(closed)) = (sprint.closed(), sprint.closed_at) {
        let closed_day = closed.with_timezone(&zone).date_naive();
        if closed_day < last {
            last = closed_day;
        }
    }
    let mut points = Vec::new();
    let mut d = from;
    while d <= last {
        let start = day_start(d, zone);
        let end = day_start(d + Duration::days(1), zone);
        let at = if end > now { now + ms } else { end };
        let open = lives.iter().filter(|l| l.open_at(at)).count() as i64;
        let mut added = 0;
        for l in lives {
            // a story that only stepped out and back that day was not added
            if l.in_at(if start > scope_at { start } else { scope_at }) {
                continue;
            }
            if l.joins()
                .iter()
                .any(|j| *j > scope_at && *j >= start && *j < at && l.in_at(at))
            {
                added += 1;
            }
        }
        points.push(Point { day: d, open, added });
        d += Duration::days(1);
    }
    Computed { scope, points }
}

/// Every story that was ever in the sprint, with its history replayed from story_activity. Its place is worked out
/// backwards from where it is now: each move says where it was before, so a story whose arrival was never recorded
/// (one made before history was kept) still counts from the start.
async fn lives(db: &mut PgConnection, project: Uuid, sprint: Uuid) -> Result<Vec<Life>> {
    let s = sprint.to_string();
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "select distinct story_id from story_activity
         where project_id = $1 and kind in ('created', 'planned', 'carried')
           and (data ->> 'sprint' = $2 or data ->> 'from' = $2 or data ->> 'to' = $2)
         union select id from stories where project_id = $1 and sprint_id = $3",
    )
    .bind(project)
    .bind(&s)
    .bind(sprint)
    .fetch_all(&mut *db)
    .await?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    type Now = (Uuid, Option<Uuid>, String, Option<DateTime<Utc>>, Option<DateTime<Utc>>);
    let rows: Vec<Now> = sqlx::query_as("select id, sprint_id, status, done_at, deleted_at from stories where id = any($1)")
        .bind(&ids)
        .fetch_all(&mut *db)
        .await?;
    let now: HashMap<Uuid, Now> = rows.into_iter().map(|r| (r.0, r)).collect();
    let events: Vec<(Uuid, String, Value, DateTime<Utc>)> = sqlx::query_as(
        "select story_id, kind, data, at from story_activity
         where story_id = any($1) and kind in ('created', 'planned', 'carried', 'status', 'deleted', 'restored')
         order by at, id",
    )
    .bind(&ids)
    .fetch_all(&mut *db)
    .await?;
    let mut lives: HashMap<Uuid, Life> = HashMap::new();
    let mut moves: HashMap<Uuid, Vec<(DateTime<Utc>, bool)>> = HashMap::new();
    let mut has_status: HashMap<Uuid, bool> = HashMap::new();
    for (id, kind, data, at) in events {
        let placed = now.get(&id).is_some_and(|r| r.1 == Some(sprint));
        let life = lives.entry(id).or_default();
        let m = moves.entry(id).or_default();
        match kind.as_str() {
            "created" => {
                m.push((at, false));
                life.events.push((at, None, Some(false)));
                has_status.insert(id, true);
            }
            "planned" | "carried" => m.push((at, data["from"].as_str() == Some(&s))),
            "deleted" => m.push((at, placed)),
            "restored" => m.push((at, false)),
            "status" => {
                life.events.push((at, None, Some(data["to"].as_str() == Some("done"))));
                has_status.insert(id, true);
            }
            _ => {}
        }
    }
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let mut life = lives.remove(&id).unwrap_or_default();
        let row = now.get(&id);
        // backwards from now: after each move it was where the next one says it was before
        let mut after = row.is_some_and(|r| r.1 == Some(sprint) && r.4.is_none());
        for (at, in_before) in moves.remove(&id).unwrap_or_default().into_iter().rev() {
            life.events.push((at, Some(after), None));
            after = in_before;
        }
        life.in0 = after;
        if !has_status.get(&id).copied().unwrap_or(false) && row.is_some_and(|r| r.2 == "done") {
            match row.and_then(|r| r.3) {
                Some(at) => life.events.push((at, None, Some(true))),
                None => life.done0 = true,
            }
        }
        life.events.sort_by_key(|e| e.0);
        out.push(life);
    }
    Ok(out)
}

/// The average days from last reaching Ready to reaching Done, over the sprint's Done stories; none without any.
pub async fn ready_to_done(db: &mut PgConnection, sprint: Uuid) -> Result<Option<f64>> {
    let days: Vec<f64> = sqlx::query_scalar(
        "select (extract(epoch from (s.done_at - r.at)) / 86400.0)::float8
         from stories s
         join lateral (select max(a.at) as at from story_activity a
                       where a.story_id = s.id and a.kind = 'status' and a.data ->> 'to' = 'ready' and a.at <= s.done_at) r
           on r.at is not null
         where s.sprint_id = $1 and s.status = 'done' and s.done_at is not null and s.deleted_at is null",
    )
    .bind(sprint)
    .fetch_all(db)
    .await?;
    if days.is_empty() {
        return Ok(None);
    }
    let average = days.iter().sum::<f64>() / days.len() as f64;
    Ok(Some((average * 10.0).round() / 10.0))
}

/// What close freezes into burndown_final: the days, the scope and the zone they were counted in.
pub async fn freeze(
    db: &mut PgConnection,
    project: Uuid,
    sprint: &SprintRow,
    cycle: &Cycle,
    now: DateTime<Utc>,
) -> Result<Map<String, Value>> {
    let zone = context::zone(&mut *db, project).await?;
    let lives = lives(db, project, sprint.id).await?;
    let b = compute(&lives, sprint, cycle, zone, now);
    let days: Vec<Value> = b
        .points
        .iter()
        .map(|p| json!({"day": p.day, "open": p.open, "added": p.added}))
        .collect();
    let mut out = Map::new();
    out.insert("days".into(), json!(days));
    out.insert("scope".into(), json!(b.scope));
    out.insert("zone".into(), json!(zone.name()));
    out.insert("readyToDoneDays".into(), json!(ready_to_done(db, sprint.id).await?));
    Ok(out)
}

async fn summary(db: &mut PgConnection, sprint: &SprintRow) -> Result<SprintSummary> {
    if let (true, Some(f)) = (sprint.closed(), &sprint.burndown_final) {
        let rtd = match f.get("readyToDoneDays").and_then(Value::as_f64) {
            Some(x) => Some(x),
            None => ready_to_done(db, sprint.id).await?,
        };
        let n = |k: &str| f.get(k).and_then(Value::as_i64);
        return Ok(SprintSummary {
            carried: Some(n("carried").unwrap_or(0)),
            done: n("done").unwrap_or(0),
            ready_to_done_days: rtd,
            returned: Some(n("returned").unwrap_or(0)),
        });
    }
    Ok(SprintSummary {
        carried: None,
        done: sprints::counts(db, sprint.id).await?.0,
        ready_to_done_days: ready_to_done(db, sprint.id).await?,
        returned: None,
    })
}

pub async fn burndown(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, id)): Path<(String, Uuid)>,
) -> Result<Json<Burndown>> {
    let (project, mut db) = stories::reading(&state, &actor, &key, Action::Read).await?;
    let sprint = sprints::require(&mut db, project.id, id, false).await?;
    let cycle = sprints::cycle(&mut db, project.id, sprint.cycle_doc_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let zone = context::zone(&mut *db, project.id).await?;
    let frozen = sprint.closed() && sprint.burndown_final.as_ref().is_some_and(|f| f.get("days").is_some());
    let (scope, points, zone_name) = if frozen {
        let f = sprint.burndown_final.as_ref().expect("frozen");
        let points = f["days"]
            .as_array()
            .map(|days| {
                days.iter()
                    .filter_map(|d| {
                        Some(BurndownPoint {
                            day: d["day"].as_str()?.parse().ok()?,
                            open: d["open"].as_i64().unwrap_or(0),
                            added: d["added"].as_i64().unwrap_or(0),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let name = f["zone"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| zone.name().to_string());
        (f["scope"].as_i64().unwrap_or(0), points, name)
    } else {
        let lives = lives(&mut db, project.id, sprint.id).await?;
        let b = compute(&lives, &sprint, &cycle, zone, state.clock.now());
        let points = b
            .points
            .into_iter()
            .map(|p| BurndownPoint {
                day: p.day,
                open: p.open,
                added: p.added,
            })
            .collect();
        (b.scope, points, zone.name().to_string())
    };
    Ok(Json(Burndown {
        end: cycle.end,
        frozen,
        points,
        scope,
        sprint_id: sprint.id,
        start: cycle.start,
        summary: summary(&mut db, &sprint).await?,
        zone: zone_name,
    }))
}

/// The cycle's kickoff, daily and review sub-docs (FR-3.5.4).
pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, id)): Path<(String, Uuid)>,
) -> Result<Json<SprintReportList>> {
    let (project, mut db) = stories::reading(&state, &actor, &key, Action::Read).await?;
    let sprint = sprints::require(&mut db, project.id, id, false).await?;
    type Report = (Uuid, String, String, Option<String>, Option<Uuid>, DateTime<Utc>);
    let rows: Vec<Report> = sqlx::query_as(
        "select d.id, d.subdoc_kind, d.title, s.slug::text, d.created_by, d.created_at
         from docs d left join doc_slugs s on s.doc_id = d.id and s.is_current
         where d.project_id = $1 and d.parent_id = $2 and d.deleted_at is null
           and d.subdoc_kind in ('kickoff', 'daily', 'review')
         order by d.sort_key, d.id",
    )
    .bind(project.id)
    .bind(sprint.cycle_doc_id)
    .fetch_all(&mut *db)
    .await?;
    let by: Vec<Uuid> = rows.iter().filter_map(|r| r.4).collect();
    let people = users::briefs(&mut *db, &by).await?;
    let items = rows
        .into_iter()
        .filter_map(|(id, kind, title, slug, created_by, created_at)| {
            Some(SprintReport {
                author: created_by.and_then(|u| people.get(&u).cloned()),
                created_at,
                id,
                kind: kind.parse().ok()?,
                slug: slug.unwrap_or_default(),
                title,
            })
        })
        .collect();
    Ok(Json(SprintReportList { items }))
}

/// The last six closed sprints of a plan and their average (FR-3.5.3).
pub async fn velocity_of(db: &mut PgConnection, project: Uuid, plan: Uuid) -> Result<Velocity> {
    let is_plan: bool =
        sqlx::query_scalar("select exists (select 1 from docs where project_id = $1 and id = $2 and type = 'plan')")
            .bind(project)
            .bind(plan)
            .fetch_one(&mut *db)
            .await?;
    if !is_plan {
        return Err(ApiError::not_found());
    }
    let cycles: HashMap<Uuid, Cycle> = sprints::cycles(&mut *db, project)
        .await?
        .into_iter()
        .filter(|c| c.plan_id == Some(plan) && c.state != "deleted")
        .map(|c| (c.id, c))
        .collect();
    let mut bars = Vec::new();
    for r in sprints::all(&mut *db, project).await? {
        if !r.closed() {
            continue;
        }
        let Some(c) = cycles.get(&r.cycle_doc_id) else {
            continue;
        };
        let done = match r.burndown_final.as_ref().and_then(|f| f.get("done")).and_then(Value::as_i64) {
            Some(d) => d,
            None => sprints::counts(&mut *db, r.id).await?.0,
        };
        bars.push((c.start, c.number, r.id, c.title.clone(), c.end, done));
    }
    bars.sort_by_key(|b| sprints::when(b.0, b.1));
    let last = &bars[bars.len().saturating_sub(6)..];
    let average = if last.is_empty() {
        0.0
    } else {
        let mean = last.iter().map(|b| b.5 as f64).sum::<f64>() / last.len() as f64;
        (mean * 10.0).round() / 10.0
    };
    Ok(Velocity {
        average,
        items: last
            .iter()
            .map(|b| VelocityBar {
                done: b.5,
                end: b.4,
                number: b.1.into(),
                sprint_id: b.2,
                title: b.3.clone(),
            })
            .collect(),
        plan_id: plan,
    })
}

pub async fn velocity(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, plan)): Path<(String, Uuid)>,
) -> Result<Json<Velocity>> {
    let (project, mut db) = stories::reading(&state, &actor, &key, Action::Read).await?;
    Ok(Json(velocity_of(&mut db, project.id, plan).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u32, hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, day, hour, 0, 0).unwrap()
    }

    fn sprint(started: Option<DateTime<Utc>>) -> SprintRow {
        SprintRow {
            id: Uuid::nil(),
            project_id: Uuid::nil(),
            cycle_doc_id: Uuid::nil(),
            state: "active".into(),
            started_at: started,
            started_by: None,
            closed_at: None,
            closed_by: None,
            burndown_final: None,
            version: 0,
        }
    }

    fn cycle(start: u32, end: u32) -> Cycle {
        Cycle {
            id: Uuid::nil(),
            plan_id: None,
            number: 1,
            title: "Cycle 1: x".into(),
            slug: None,
            start: NaiveDate::from_ymd_opt(2026, 12, start),
            end: NaiveDate::from_ymd_opt(2026, 12, end),
            goal: None,
            ratified: true,
            drafted_by: None,
            state: "active".into(),
        }
    }

    #[test]
    fn the_burndown_counts_open_stories_per_day_and_the_ones_added() {
        // two stories from the start; one is Done on day 2; a third joins on day 3
        let first = Life {
            in0: true,
            ..Life::default()
        };
        let second = Life {
            in0: true,
            events: vec![(at(2, 10), None, Some(true))],
            ..Life::default()
        };
        let third = Life {
            in0: false,
            events: vec![(at(3, 9), Some(true), None)],
            ..Life::default()
        };
        let lives = [first, second, third];
        let b = compute(&lives, &sprint(None), &cycle(1, 5), chrono_tz::UTC, at(4, 12));
        assert_eq!(b.scope, 2);
        let open: Vec<i64> = b.points.iter().map(|p| p.open).collect();
        let added: Vec<i64> = b.points.iter().map(|p| p.added).collect();
        // to today, not past it
        assert_eq!(open, [2, 1, 2, 2]);
        assert_eq!(added, [0, 0, 1, 0]);
    }

    #[test]
    fn days_follow_the_projects_time_zone() {
        // Done at 20:00 UTC on the 1st is 03:00 on the 2nd in Ho Chi Minh City (UTC+7): open through its 1st
        let done = Life {
            in0: true,
            events: vec![(at(1, 20), None, Some(true))],
            ..Life::default()
        };
        let lives = [done];
        let zone: Tz = "Asia/Ho_Chi_Minh".parse().unwrap();
        let b = compute(&lives, &sprint(None), &cycle(1, 3), zone, at(3, 12));
        let open: Vec<i64> = b.points.iter().map(|p| p.open).collect();
        assert_eq!(open, [1, 0, 0]);
        let b = compute(&lives, &sprint(None), &cycle(1, 3), chrono_tz::UTC, at(3, 12));
        assert_eq!(b.points[0].open, 0);
        let late = compute(&lives, &sprint(Some(at(2, 0))), &cycle(1, 3), chrono_tz::UTC, at(3, 12));
        assert_eq!(late.scope, 0);
    }
}
