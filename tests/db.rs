//! Needs a Postgres it may create databases in (DATABASE_URL): `make it` runs these against the compose stack.
use roxpust::platform::db;
use sqlx::{PgPool, Row};

async fn applied(pool: &PgPool) -> i64 {
    sqlx::query("select count(*) from _sqlx_migrations")
        .fetch_one(pool)
        .await
        .unwrap()
        .get(0)
}

#[sqlx::test(migrations = false)]
#[ignore = "needs Postgres"]
async fn an_empty_database_is_migrated_once(pool: PgPool) {
    db::migrate(&pool).await.unwrap();
    let first = applied(&pool).await;
    assert_eq!(first, db::MIGRATOR.iter().count() as i64);
    db::migrate(&pool).await.unwrap();
    assert_eq!(applied(&pool).await, first);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_changed_applied_migration_stops_the_start(pool: PgPool) {
    sqlx::query("update _sqlx_migrations set checksum = '\\x00' where version = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert!(db::migrate(&pool).await.is_err());
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn an_unknown_applied_migration_stops_the_start(pool: PgPool) {
    sqlx::query(
        "insert into _sqlx_migrations (version, description, success, checksum, execution_time)
         values (9999, 'from a newer build', true, '\\x00', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(db::migrate(&pool).await.is_err());
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn sessions_are_utc_whatever_the_database_default(pool: PgPool) {
    let options = pool.connect_options();
    let name = options.get_database().unwrap().to_string();
    sqlx::query(&format!("alter database \"{name}\" set timezone = 'Asia/Ho_Chi_Minh'"))
        .execute(&pool)
        .await
        .unwrap();
    let ours = db::pool_options().connect_with((*options).clone()).await.unwrap();
    let zone: String = sqlx::query("show timezone").fetch_one(&ours).await.unwrap().get(0);
    assert_eq!(zone, "UTC");
    ours.close().await;
}
