//! One JSON object per line with ECS field names.
use serde_json::{Map, Value};
use std::fmt::Debug;
use std::time::SystemTime;
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::FmtContext;
use tracing_subscriber::fmt::format::{FormatEvent, FormatFields, Writer};
use tracing_subscriber::registry::LookupSpan;

tokio::task_local! {
    /// Set for the length of one request.
    pub static REQUEST_ID: String;
}

pub fn init(json: bool) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    if json {
        builder.event_format(Ecs).init();
        // a panic message must be a JSON line too
        std::panic::set_hook(Box::new(|p| tracing::error!("panic: {p}")));
    } else {
        builder.init();
    }
}

pub struct Ecs;

struct Fields<'a>(&'a mut Map<String, Value>);

impl Visit for Fields<'_> {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().into(), value.into());
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name().into(), value.into());
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().into(), value.into());
    }
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.0.insert(field.name().into(), format!("{value:?}").into());
    }
}

impl<S, N> FormatEvent<S, N> for Ecs
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(&self, _: &FmtContext<'_, S, N>, mut out: Writer<'_>, event: &Event<'_>) -> std::fmt::Result {
        let mut line = Map::new();
        event.record(&mut Fields(&mut line));
        let meta = event.metadata();
        line.insert(
            "@timestamp".into(),
            humantime::format_rfc3339_millis(SystemTime::now()).to_string().into(),
        );
        line.insert("log.level".into(), meta.level().as_str().into());
        line.insert("log.logger".into(), meta.target().into());
        line.insert("service.name".into(), "roxpust".into());
        let _ = REQUEST_ID.try_with(|id| line.insert("requestId".into(), id.clone().into()));
        writeln!(out, "{}", Value::Object(line))
    }
}
