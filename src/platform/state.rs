//! What request handlers share.
use super::clock::Clock;
use super::config::Config;
use super::hub::Hub;
use super::jobs::Job;
use crate::files::storage::Storage;
use crate::identity::Identity;
use crate::search::Search;
use sqlx::PgPool;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
    pub clock: Arc<Clock>,
    pub identity: Arc<Identity>,
    pub hub: Arc<Hub>,
    pub jobs: Arc<[Job]>,
    /// `None` when storage is not set.
    pub storage: Option<Arc<Storage>>,
    /// `None` when search is not set.
    pub search: Option<Arc<Search>>,
}

impl AppState {
    /// Panics on a storage setting that `Config::from_env` let through but cannot be used, as at start.
    pub fn new(pool: PgPool, config: Config) -> AppState {
        let storage = config
            .storage
            .as_ref()
            .map(|c| Arc::new(Storage::new(c).expect("storage settings")));
        let search = config
            .search
            .as_ref()
            .map(|c| Arc::new(Search::new(c).expect("search settings")));
        AppState {
            search,
            storage,
            pool,
            config: Arc::new(config),
            clock: Arc::default(),
            identity: Arc::default(),
            hub: Arc::default(),
            jobs: crate::jobs::all().into(),
        }
    }
}
