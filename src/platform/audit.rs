//! The audit log: who did what, written in the same transaction as the change.
use super::access::Actor;
use serde_json::{Value, json};
use sqlx::PgExecutor;
use std::net::IpAddr;
use uuid::Uuid;

pub struct Entry<'a> {
    pub project: Option<Uuid>,
    pub actor: Option<&'a Actor>,
    pub action: &'a str,
    pub target: Option<(&'a str, String)>,
    pub data: Value,
    pub ip: Option<IpAddr>,
}

impl<'a> Entry<'a> {
    pub fn new(actor: Option<&'a Actor>, action: &'a str) -> Entry<'a> {
        Entry {
            project: None,
            actor,
            action,
            target: None,
            data: json!({}),
            ip: None,
        }
    }

    pub fn project(mut self, id: Uuid) -> Self {
        self.project = Some(id);
        self
    }

    pub fn target(mut self, kind: &'a str, id: impl ToString) -> Self {
        self.target = Some((kind, id.to_string()));
        self
    }

    pub fn data(mut self, data: Value) -> Self {
        self.data = data;
        self
    }

    pub fn ip(mut self, ip: IpAddr) -> Self {
        self.ip = Some(ip);
        self
    }

    pub async fn record(self, db: impl PgExecutor<'_>) -> Result<(), sqlx::Error> {
        let kind = match self.actor {
            None => "system",
            Some(a) if a.bootstrap => "bootstrap",
            Some(a) if a.token.is_some() => "token",
            Some(_) => "user",
        };
        let (target_type, target_id) = self.target.map_or((None, None), |(t, id)| (Some(t), Some(id)));
        sqlx::query(
            "insert into audit_log (project_id, actor_type, actor_user_id, token_id, action, target_type, target_id, data, source_ip)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9::inet)",
        )
        .bind(self.project)
        .bind(kind)
        .bind(self.actor.and_then(|a| a.user_id))
        .bind(self.actor.and_then(|a| a.token.as_ref()).map(|t| t.id))
        .bind(self.action)
        .bind(target_type)
        .bind(target_id)
        .bind(self.data)
        .bind(self.ip.map(|ip| ip.to_string()))
        .execute(db)
        .await?;
        Ok(())
    }
}
