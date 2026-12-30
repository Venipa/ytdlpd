//! SQLite persistence for ytdlpd: pool, embedded migrations, typed repo fns, data paths.
//! Queries are runtime-checked (`query`/`query_as`), no `DATABASE_URL`.

mod paths;
mod repo;

pub use paths::{Paths, app_dir_name, portable_data};
pub use repo::*;

use anyhow::{Context, Result};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{ConnectOptions as _, Connection as _, SqlitePool};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

/// Embedded migrations (`apps/desktop/migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

/// Handle to the database; cheap to clone.
#[derive(Clone)]
pub struct Db {
    pub(crate) pool: SqlitePool,
}

fn options(opts: SqliteConnectOptions) -> SqliteConnectOptions {
    opts.journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_millis(5000))
}

/// One file of `Db::forget_cookies`. `VACUUM`, because deleted rows stay readable in the file. In a backup
/// the emptied table stays, so the version it belongs to can still open it.
async fn clear_cookies(file: &Path) -> sqlx::Result<()> {
    let mut db = SqliteConnectOptions::new().filename(file).connect().await?;
    let has_meta: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sqlite_master WHERE name = 'download_meta'")
            .fetch_one(&mut db)
            .await?;
    if has_meta > 0 {
        sqlx::raw_sql("DELETE FROM download_meta")
            .execute(&mut db)
            .await?;
    }
    // the same marks as `engine::runtime::hide_secrets`
    sqlx::raw_sql(
        "DELETE FROM download_logs WHERE message LIKE '% -cookies%' \
         OR message LIKE '%cookie:%' OR message LIKE '%cookie''%' \
         OR message LIKE '%authorization:%' OR message LIKE '%authorization''%'",
    )
    .execute(&mut db)
    .await?;
    for sql in ["VACUUM", "PRAGMA wal_checkpoint(TRUNCATE)"] {
        sqlx::raw_sql(sql).execute(&mut db).await?;
    }
    db.close().await
}

impl Db {
    /// Opens (creating if needed) the database file, backs it up once per `app_version` when migrations
    /// are pending, migrates, then clears cookies older versions kept. Pool of 4, WAL, foreign keys on, busy timeout 5 s, synchronous NORMAL.
    pub async fn open(path: &Path, app_version: &str) -> Result<Db> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
        }
        let existed = path.exists();
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options(
                SqliteConnectOptions::new()
                    .filename(path)
                    .create_if_missing(true),
            ))
            .await
            .context("cannot open database")?;
        let db = Db { pool };
        if existed && db.pending_migrations().await? > 0 {
            // a failed backup must not keep the app from starting
            if let Err(error) = db.backup(path, app_version).await {
                log::warn!("storage: cannot back up the database before migrating: {error:#}");
            }
        }
        MIGRATOR
            .run(&db.pool)
            .await
            .context("cannot migrate database")?;
        if let Err(error) = db.forget_cookies(path).await {
            log::warn!("storage: cannot clear old cookies: {error:#}");
        }
        Ok(db)
    }

    /// Single-connection in-memory database (each memory connection is its own database), migrated.
    pub async fn memory() -> Result<Db> {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options(SqliteConnectOptions::from_str("sqlite::memory:")?))
            .await
            .context("cannot open in-memory database")?;
        MIGRATOR
            .run(&pool)
            .await
            .context("cannot migrate database")?;
        Ok(Db { pool })
    }

    /// The underlying pool (tests, bulk tools).
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Migrations in the binary that are not applied yet (all of them for a fresh file).
    async fn pending_migrations(&self) -> Result<usize> {
        let has: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sqlite_master WHERE name = '_sqlx_migrations'",
        )
        .fetch_one(&self.pool)
        .await?;
        let applied: i64 = if has > 0 {
            sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success")
                .fetch_one(&self.pool)
                .await?
        } else {
            0
        };
        Ok(MIGRATOR.iter().count().saturating_sub(applied as usize))
    }

    /// Copies the database to `<name>.bak-<app_version>` once per version bump.
    async fn backup(&self, path: &Path, app_version: &str) -> Result<()> {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".bak-{app_version}"));
        let dest: PathBuf = path.with_file_name(name);
        if dest.exists() {
            return Ok(());
        }
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.pool)
            .await?;
        std::fs::copy(path, &dest)
            .with_context(|| format!("cannot back up database to {}", dest.display()))?;
        Ok(())
    }

    /// Removes the sign-in cookies that versions up to 1.1.0 kept (yt-dlp's page details in
    /// `download_meta`, verbose log lines) from the database and every backup beside it. Runs once; a file
    /// that could not be cleared is tried again at the next start.
    async fn forget_cookies(&self, path: &Path) -> Result<()> {
        const DONE: &str = "old_cookies_cleared";
        if self.state_get(DONE).await?.is_some() {
            return Ok(());
        }
        let mut backups = path.file_name().unwrap_or_default().to_os_string();
        backups.push(".bak-");
        let backups = backups.to_string_lossy().into_owned();
        let mut files = vec![path.to_path_buf()];
        for entry in std::fs::read_dir(path.parent().unwrap_or_else(|| Path::new(".")))?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // SQLite's own side files go with their database
            if name.starts_with(&backups) && !name.ends_with("-wal") && !name.ends_with("-shm") {
                files.push(entry.path());
            }
        }
        let mut done = true;
        for file in files {
            if let Err(error) = clear_cookies(&file).await {
                done = false;
                let name = file.file_name().unwrap_or_default().display();
                log::warn!("storage: cannot clear old cookies in {name}: {error}");
            }
        }
        if done {
            self.state_set(DONE, "1").await?;
        }
        Ok(())
    }

    /// Checkpoints the WAL and closes the pool (shutdown).
    pub async fn close(&self) {
        if let Err(error) = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.pool)
            .await
        {
            log::warn!("storage: cannot checkpoint the database at close: {error}");
        }
        self.pool.close().await;
        log::info!("storage: database closed");
    }
}
