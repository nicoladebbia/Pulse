use rusqlite::{Connection, Result};
use std::path::Path;
use std::time::Duration;

/// Dev-only database override: `PULSE_DB_PATH=/path/to/copy.db pnpm tauri dev`
/// runs the app against a copy instead of the live DB. Compiled out of release
/// builds, so the installed app can never pick it up from a stray environment.
pub fn dev_db_override() -> Option<std::path::PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var_os("PULSE_DB_PATH").filter(|v| !v.is_empty()).map(std::path::PathBuf::from)
}

/// The installed app's database.
pub fn live_db_path() -> std::path::PathBuf {
    dirs::data_dir().unwrap_or_else(|| std::path::PathBuf::from(".")).join("com.pulse.app").join("pulse.db")
}

/// `PULSE_NO_LIVE_DB` (set to anything) puts the installed app's database off limits for
/// this process, in every build. The night team sets it for its unattended sessions and
/// checks, so nothing built or started there can work on the real data. Returns why
/// `db_path` is refused, or None when it may be opened. Nothing else sets the variable,
/// so the installed app is not affected. (The fetcher has the same check.)
pub fn live_db_refusal(db_path: &Path) -> Option<String> {
    refusal(db_path, &live_db_path(), std::env::var_os("PULSE_NO_LIVE_DB"))
}

fn refusal(db_path: &Path, live: &Path, no_live_db: Option<std::ffi::OsString>) -> Option<String> {
    (no_live_db.is_some_and(|v| !v.is_empty()) && same_file(db_path, live)).then(|| {
        format!(
            "PULSE_NO_LIVE_DB is set, so this run may not use the live database at {}. Use a copy.",
            db_path.display()
        )
    })
}

/// True when both paths name one file on disk. Another spelling of it (upper case on a
/// case-insensitive disk, a symlink, `..`, a hard link) is still the same file. Paths
/// that do not exist yet are compared as written.
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
        _ => a == b,
    }
}

pub const MIGRATION_001: &str = include_str!("../../../migrations/001_initial_schema.sql");
pub const MIGRATION_002: &str = include_str!("../../../migrations/002_fts_indexes.sql");
pub const MIGRATION_003: &str = include_str!("../../../migrations/003_intelligence.sql");
pub const MIGRATION_004: &str = include_str!("../../../migrations/004_freedoms.sql");
pub const MIGRATION_005: &str = include_str!("../../../migrations/005_contextual_prefix.sql");
pub const MIGRATION_006: &str = include_str!("../../../migrations/006_freedoms_search.sql");
#[allow(dead_code)]
pub const MIGRATION_007: &str = include_str!("../../../migrations/007_executive_summary.sql");
pub const MIGRATION_008: &str = include_str!("../../../migrations/008_intelligence_upgrade.sql");
#[allow(dead_code)]
pub const MIGRATION_009: &str = include_str!("../../../migrations/009_multiple_daily_briefings.sql");
pub const MIGRATION_010: &str = include_str!("../../../migrations/010_trajectory_labels.sql");
pub const MIGRATION_011: &str = include_str!("../../../migrations/011_rename_financial_to_wealth.sql");
pub const MIGRATION_012: &str = include_str!("../../../migrations/012_chat_feedback.sql");
pub const MIGRATION_013: &str = include_str!("../../../migrations/013_feedback_reputation.sql");
pub const MIGRATION_014: &str = include_str!("../../../migrations/014_intelligence_upgrade.sql");
pub const MIGRATION_015: &str = include_str!("../../../migrations/015_entity_aliases.sql");
pub const MIGRATION_016: &str = include_str!("../../../migrations/016_feed_health.sql");
#[allow(dead_code)]
pub const MIGRATION_017: &str = include_str!("../../../migrations/017_financial_data.sql");
pub const MIGRATION_018: &str = include_str!("../../../migrations/018_entity_resolution.sql");
pub const MIGRATION_019: &str = include_str!("../../../migrations/019_position_management.sql");
pub const MIGRATION_020: &str = include_str!("../../../migrations/020_performance_indexes.sql");
pub const MIGRATION_021: &str = include_str!("../../../migrations/021_trade_journal.sql");
pub const MIGRATION_022: &str = include_str!("../../../migrations/022_predictions_v2.sql");
pub const MIGRATION_023: &str = include_str!("../../../migrations/023_freedom_whoop.sql");
pub const MIGRATION_024: &str = include_str!("../../../migrations/024_rebuild_fts_porter.sql");
pub const MIGRATION_025: &str = include_str!("../../../migrations/025_half_close_marker.sql");
pub const MIGRATION_026: &str = include_str!("../../../migrations/026_drop_stillborn_trend_tables.sql");
pub const MIGRATION_027: &str = include_str!("../../../migrations/027_ai_trade_rationale.sql");
pub const MIGRATION_028: &str = include_str!("../../../migrations/028_pending_calibration.sql");
pub const MIGRATION_029: &str = include_str!("../../../migrations/029_ticker_eligibility_cache.sql");
pub const MIGRATION_030: &str = include_str!("../../../migrations/030_repair_prediction_citations.sql");
pub const MIGRATION_031: &str = include_str!("../../../migrations/031_drop_dead_tables_and_prune_usage.sql");
pub const MIGRATION_032: &str = include_str!("../../../migrations/032_story_count_excludes_filings.sql");
pub const MIGRATION_033: &str = include_str!("../../../migrations/033_engagement_events.sql");
pub const MIGRATION_034: &str = include_str!("../../../migrations/034_story_feedback.sql");
pub const MIGRATION_035: &str = include_str!("../../../migrations/035_research_papers.sql");
pub const MIGRATION_036: &str = include_str!("../../../migrations/036_trade_order_status.sql");
pub const MIGRATION_037: &str = include_str!("../../../migrations/037_trade_realized_pnl.sql");
pub const MIGRATION_038: &str = include_str!("../../../migrations/038_trade_broker_stop.sql");
pub const MIGRATION_039: &str = include_str!("../../../migrations/039_ticker_industry.sql");
pub const MIGRATION_040: &str = include_str!("../../../migrations/040_signals_page.sql");
pub const MIGRATION_041: &str = include_str!("../../../migrations/041_api_usage_calls.sql");
pub const MIGRATION_042: &str = include_str!("../../../migrations/042_trading_health.sql");
pub const MIGRATION_043: &str = include_str!("../../../migrations/043_trade_learning.sql");
pub const MIGRATION_044: &str = include_str!("../../../migrations/044_rebase_open_scores.sql");
pub const MIGRATION_045: &str = include_str!("../../../migrations/045_event_signals.sql");
pub const MIGRATION_046: &str = include_str!("../../../migrations/046_decision_direction.sql");
pub const MIGRATION_047: &str = include_str!("../../../migrations/047_earnings_calendar.sql");
pub const MIGRATION_048: &str = include_str!("../../../migrations/048_feed_runs.sql");
pub const MIGRATION_049: &str = include_str!("../../../migrations/049_prediction_markets.sql");
pub const MIGRATION_050: &str = include_str!("../../../migrations/050_folded_stories.sql");
pub const MIGRATION_051: &str = include_str!("../../../migrations/051_line_ups.sql");
pub const MIGRATION_052: &str = include_str!("../../../migrations/052_house_corrections.sql");
pub const MIGRATION_053: &str = include_str!("../../../migrations/053_event_trade_ai_takes.sql");

pub fn initialize(db_path: &Path) -> Result<Connection> {
    let conn = Connection::open(db_path)?;

    conn.execute_batch("PRAGMA journal_mode=WAL;")?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    conn.busy_timeout(Duration::from_secs(5))?;

    run_migrations(&conn)?;

    Ok(conn)
}

/// Check if a column exists on a table via PRAGMA table_info.
fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", table))?;
    let exists = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .any(|r| r.as_deref() == Ok(column));
    Ok(exists)
}

/// Run all pending migrations, each wrapped in a transaction for atomicity.
pub fn run_migrations(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at TEXT NOT NULL DEFAULT (datetime('now'))
        );",
    )?;

    let applied: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT version FROM schema_migrations ORDER BY version")?;
        stmt.query_map([], |row| row.get(0))?
            .collect::<Result<Vec<_>>>()?
    };

    // Migrations 1-4 run as pure SQL batches
    let batch_migrations: &[(i64, &str)] = &[
        (1, MIGRATION_001),
        (2, MIGRATION_002),
        (3, MIGRATION_003),
        (4, MIGRATION_004),
    ];

    for &(version, sql) in batch_migrations {
        if !applied.contains(&version) {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(sql)?;
            tx.execute(
                "INSERT INTO schema_migrations (version) VALUES (?1)",
                [version],
            )?;
            tx.commit()?;
        }
    }

    // Migration 5: ALTER TABLE stories ADD COLUMN context_prefix + FTS rebuild
    // ALTER TABLE ADD COLUMN has no IF NOT EXISTS in SQLite, so guard in Rust
    if !applied.contains(&5) {
        if !column_exists(conn, "stories", "context_prefix")? {
            conn.execute_batch("ALTER TABLE stories ADD COLUMN context_prefix TEXT;")?;
        }
        // Strip the ALTER from the SQL and run the rest (FTS rebuild + triggers)
        let sql_005_rest = MIGRATION_005
            .lines()
            .filter(|line| !line.trim().starts_with("ALTER TABLE stories ADD COLUMN"))
            .collect::<Vec<_>>()
            .join("\n");
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(&sql_005_rest)?;
        tx.execute(
            "INSERT INTO schema_migrations (version) VALUES (5)",
            [],
        )?;
        tx.commit()?;
    }

    // Migration 6: ALTER TABLE freedom_stories ADD COLUMN context_prefix + FTS
    if !applied.contains(&6) {
        if !column_exists(conn, "freedom_stories", "context_prefix")? {
            conn.execute_batch("ALTER TABLE freedom_stories ADD COLUMN context_prefix TEXT;")?;
        }
        let sql_006_rest = MIGRATION_006
            .lines()
            .filter(|line| !line.trim().starts_with("ALTER TABLE freedom_stories ADD COLUMN"))
            .collect::<Vec<_>>()
            .join("\n");
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(&sql_006_rest)?;
        tx.execute(
            "INSERT INTO schema_migrations (version) VALUES (6)",
            [],
        )?;
        tx.commit()?;
    }

    // Migration 7: ALTER TABLE briefings ADD COLUMN executive_summary
    if !applied.contains(&7) {
        if !column_exists(conn, "briefings", "executive_summary")? {
            conn.execute_batch("ALTER TABLE briefings ADD COLUMN executive_summary TEXT;")?;
        }
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO schema_migrations (version) VALUES (7)",
            [],
        )?;
        tx.commit()?;
    }

    // Migration 8: api_usage, project_ideas tables + adaptive summary columns
    if !applied.contains(&8) {
        // Run CREATE TABLE / CREATE INDEX statements (idempotent via IF NOT EXISTS)
        let sql_008_tables = MIGRATION_008
            .lines()
            .filter(|line| !line.trim().starts_with("ALTER TABLE"))
            .collect::<Vec<_>>()
            .join("\n");
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(&sql_008_tables)?;
        tx.commit()?;

        // ALTER TABLE for stories columns (no IF NOT EXISTS in SQLite)
        if !column_exists(conn, "stories", "summary_depth")? {
            conn.execute_batch("ALTER TABLE stories ADD COLUMN summary_depth TEXT DEFAULT 'standard';")?;
        }
        if !column_exists(conn, "stories", "deep_summary")? {
            conn.execute_batch("ALTER TABLE stories ADD COLUMN deep_summary TEXT;")?;
        }

        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO schema_migrations (version) VALUES (8)",
            [],
        )?;
        tx.commit()?;
    }

    // Migration 9: Multiple daily briefings (drop unique index, add time_label)
    if !applied.contains(&9) {
        // DROP INDEX is idempotent-safe, ALTER TABLE needs guard
        conn.execute_batch("DROP INDEX IF EXISTS idx_briefings_date_type;")?;
        if !column_exists(conn, "briefings", "time_label")? {
            conn.execute_batch("ALTER TABLE briefings ADD COLUMN time_label TEXT;")?;
        }
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_briefings_date_type_time ON briefings(date, briefing_type, created_at DESC);"
        )?;
        let tx = conn.unchecked_transaction()?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (9)", [])?;
        tx.commit()?;
    }

    // Migration 10: Update trajectory labels (dominant/hot/rising/fading)
    if !applied.contains(&10) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_010)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (10)", [])?;
        tx.commit()?;
    }

    // Migration 11: Rename financial → wealth in freedom_stories
    if !applied.contains(&11) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_011)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (11)", [])?;
        tx.commit()?;
    }

    // Migration 12: Chat feedback table
    if !applied.contains(&12) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_012)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (12)", [])?;
        tx.commit()?;
    }

    // Migration 13: Feedback reputation cache
    if !applied.contains(&13) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_013)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (13)", [])?;
        tx.commit()?;
    }

    // Migration 14: Intelligence upgrade (probability tracking, novelty, alerts)
    if !applied.contains(&14) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_014)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (14)", [])?;
        tx.commit()?;
    }

    // Migration 15: Entity aliases table
    if !applied.contains(&15) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_015)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (15)", [])?;
        tx.commit()?;
    }

    // Migration 16: Feed health + pipeline health tables
    if !applied.contains(&16) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_016)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (16)", [])?;
        tx.commit()?;
    }

    // Migration 17: Financial data support — table recreation + new tables + signal columns
    if !applied.contains(&17) {
        // Disable foreign keys during table recreation
        conn.execute_batch("PRAGMA foreign_keys = OFF;")?;

        // Step 1: Recreate stories table with finance sector + source_type + financial_metadata
        if !column_exists(conn, "stories", "source_type")? {
            conn.execute_batch(
                "CREATE TABLE stories_new (
                    id              INTEGER PRIMARY KEY AUTOINCREMENT,
                    briefing_id     INTEGER NOT NULL REFERENCES briefings(id),
                    sector          TEXT NOT NULL CHECK(sector IN ('ai', 'miami', 'italy', 'tech', 'finance')),
                    original_title  TEXT NOT NULL,
                    original_url    TEXT NOT NULL,
                    original_language TEXT NOT NULL DEFAULT 'en',
                    content_snippet TEXT,
                    source_name     TEXT NOT NULL,
                    published_at    TEXT,
                    headline        TEXT NOT NULL,
                    summary         TEXT NOT NULL,
                    key_facts       TEXT NOT NULL,
                    why_it_matters  TEXT NOT NULL,
                    what_to_watch   TEXT NOT NULL,
                    importance_score INTEGER NOT NULL DEFAULT 5,
                    relevance_score  INTEGER,
                    relevance_reason TEXT,
                    is_hero         INTEGER NOT NULL DEFAULT 0,
                    display_order   INTEGER NOT NULL DEFAULT 0,
                    created_at      TEXT NOT NULL DEFAULT (datetime('now')),
                    url_hash        TEXT NOT NULL,
                    title_hash      TEXT NOT NULL,
                    context_prefix  TEXT,
                    summary_depth   TEXT DEFAULT 'standard',
                    deep_summary    TEXT,
                    sentiment       REAL,
                    novelty         REAL,
                    event_type      TEXT,
                    source_type     TEXT NOT NULL DEFAULT 'news' CHECK(source_type IN ('news', 'financial')),
                    financial_metadata TEXT
                );

                INSERT INTO stories_new (
                    id, briefing_id, sector, original_title, original_url, original_language,
                    content_snippet, source_name, published_at, headline, summary, key_facts,
                    why_it_matters, what_to_watch, importance_score, relevance_score, relevance_reason,
                    is_hero, display_order, created_at, url_hash, title_hash,
                    context_prefix, summary_depth, deep_summary, sentiment, novelty, event_type,
                    source_type, financial_metadata
                )
                SELECT
                    id, briefing_id, sector, original_title, original_url, original_language,
                    content_snippet, source_name, published_at, headline, summary, key_facts,
                    why_it_matters, what_to_watch, importance_score, relevance_score, relevance_reason,
                    is_hero, display_order, created_at, url_hash, title_hash,
                    context_prefix, summary_depth, deep_summary, sentiment, novelty, event_type,
                    'news', NULL
                FROM stories;

                DROP TABLE stories;
                ALTER TABLE stories_new RENAME TO stories;

                CREATE INDEX IF NOT EXISTS idx_stories_briefing ON stories(briefing_id);
                CREATE INDEX IF NOT EXISTS idx_stories_sector ON stories(sector);
                CREATE INDEX IF NOT EXISTS idx_stories_date ON stories(created_at);
                CREATE INDEX IF NOT EXISTS idx_stories_url_hash ON stories(url_hash);
                CREATE INDEX IF NOT EXISTS idx_stories_title_hash ON stories(title_hash);
                CREATE INDEX IF NOT EXISTS idx_stories_source_type ON stories(source_type);
                CREATE INDEX IF NOT EXISTS idx_stories_published_at ON stories(published_at);"
            )?;
        }

        // Step 2: Recreate FTS table and triggers
        conn.execute_batch(
            "DROP TABLE IF EXISTS stories_fts;
            CREATE VIRTUAL TABLE stories_fts USING fts5(
                headline, summary, key_facts, why_it_matters, context_prefix,
                content='stories',
                content_rowid='id',
                tokenize='porter unicode61'
            );
            INSERT INTO stories_fts(rowid, headline, summary, key_facts, why_it_matters, context_prefix)
                SELECT id, headline, summary, key_facts, why_it_matters, COALESCE(context_prefix, '') FROM stories;

            DROP TRIGGER IF EXISTS stories_fts_insert;
            DROP TRIGGER IF EXISTS stories_fts_delete;
            DROP TRIGGER IF EXISTS stories_fts_update;

            CREATE TRIGGER stories_fts_insert AFTER INSERT ON stories BEGIN
                INSERT INTO stories_fts(rowid, headline, summary, key_facts, why_it_matters, context_prefix)
                VALUES (NEW.id, NEW.headline, NEW.summary, NEW.key_facts, NEW.why_it_matters, COALESCE(NEW.context_prefix, ''));
            END;

            CREATE TRIGGER stories_fts_delete AFTER DELETE ON stories BEGIN
                INSERT INTO stories_fts(stories_fts, rowid, headline, summary, key_facts, why_it_matters, context_prefix)
                VALUES ('delete', OLD.id, OLD.headline, OLD.summary, OLD.key_facts, OLD.why_it_matters, COALESCE(OLD.context_prefix, ''));
            END;

            CREATE TRIGGER stories_fts_update AFTER UPDATE ON stories BEGIN
                INSERT INTO stories_fts(stories_fts, rowid, headline, summary, key_facts, why_it_matters, context_prefix)
                VALUES ('delete', OLD.id, OLD.headline, OLD.summary, OLD.key_facts, OLD.why_it_matters, COALESCE(OLD.context_prefix, ''));
                INSERT INTO stories_fts(rowid, headline, summary, key_facts, why_it_matters, context_prefix)
                VALUES (NEW.id, NEW.headline, NEW.summary, NEW.key_facts, NEW.why_it_matters, COALESCE(NEW.context_prefix, ''));
            END;"
        )?;

        // Step 3: Recreate entities table with expanded entity types
        let mut needs_entity_rebuild = false;
        if let Ok(mut stmt) = conn.prepare("SELECT sql FROM sqlite_master WHERE type='table' AND name='entities'")
            && let Ok(sql) = stmt.query_row([], |row| row.get::<_, String>(0)) {
                needs_entity_rebuild = !sql.contains("insider_trade");
            }

        if needs_entity_rebuild {
            conn.execute_batch(
                "CREATE TABLE entities_new (
                    id              INTEGER PRIMARY KEY AUTOINCREMENT,
                    name            TEXT NOT NULL,
                    name_normalized TEXT NOT NULL,
                    entity_type     TEXT NOT NULL CHECK(entity_type IN (
                        'company', 'person', 'topic', 'product', 'regulation',
                        'insider_trade', 'contract_award', 'patent_cluster',
                        'lobbying_disclosure', 'institutional_holding',
                        'private_placement', 'material_event', 'regulatory_action'
                    )),
                    sector          TEXT,
                    first_seen      TEXT NOT NULL,
                    last_seen       TEXT NOT NULL,
                    mention_count   INTEGER NOT NULL DEFAULT 1,
                    sentiment_avg   REAL NOT NULL DEFAULT 0.0,
                    created_at      TEXT NOT NULL DEFAULT (datetime('now'))
                );

                INSERT INTO entities_new (
                    id, name, name_normalized, entity_type, sector,
                    first_seen, last_seen, mention_count, sentiment_avg, created_at
                )
                SELECT
                    id, name, name_normalized, entity_type, sector,
                    first_seen, last_seen, mention_count, sentiment_avg, created_at
                FROM entities;

                DROP TABLE entities;
                ALTER TABLE entities_new RENAME TO entities;

                CREATE UNIQUE INDEX IF NOT EXISTS idx_entities_name_type ON entities(name_normalized, entity_type);
                CREATE INDEX IF NOT EXISTS idx_entities_sector ON entities(sector);
                CREATE INDEX IF NOT EXISTS idx_entities_mention_count ON entities(mention_count DESC);
                CREATE INDEX IF NOT EXISTS idx_entities_type ON entities(entity_type);"
            )?;
        }

        // Step 4: Create financial infrastructure tables
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS entity_tickers (
                entity_id   INTEGER PRIMARY KEY REFERENCES entities(id),
                ticker      TEXT NOT NULL,
                exchange    TEXT,
                cik         TEXT,
                is_public   INTEGER DEFAULT 1,
                confidence  REAL DEFAULT 1.0,
                last_verified TEXT,
                created_at  TEXT DEFAULT (datetime('now'))
            );
            CREATE INDEX IF NOT EXISTS idx_entity_tickers_ticker ON entity_tickers(ticker);
            CREATE INDEX IF NOT EXISTS idx_entity_tickers_cik ON entity_tickers(cik);

            CREATE TABLE IF NOT EXISTS entity_prices (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                entity_id   INTEGER REFERENCES entities(id),
                ticker      TEXT NOT NULL,
                date        TEXT NOT NULL,
                open        REAL,
                close       REAL NOT NULL,
                high        REAL,
                low         REAL,
                volume      INTEGER,
                change_1d   REAL,
                change_7d   REAL,
                change_30d  REAL,
                created_at  TEXT DEFAULT (datetime('now')),
                UNIQUE(ticker, date)
            );
            CREATE INDEX IF NOT EXISTS idx_entity_prices_entity ON entity_prices(entity_id, date);
            CREATE INDEX IF NOT EXISTS idx_entity_prices_ticker ON entity_prices(ticker, date);

            CREATE TABLE IF NOT EXISTS cross_signals (
                id                  INTEGER PRIMARY KEY AUTOINCREMENT,
                entity_id           INTEGER REFERENCES entities(id),
                ticker              TEXT,
                compound_score      REAL NOT NULL,
                insider_signal      REAL DEFAULT 0,
                institutional_flow  REAL DEFAULT 0,
                news_momentum       REAL DEFAULT 0,
                government_signal   REAL DEFAULT 0,
                search_trend        REAL DEFAULT 0,
                patent_signal       REAL DEFAULT 0,
                supply_chain        REAL DEFAULT 0,
                political_signal    REAL DEFAULT 0,
                source_diversity    INTEGER DEFAULT 0,
                convergence_detected INTEGER DEFAULT 0,
                computed_at         TEXT DEFAULT (datetime('now'))
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_cross_signals_entity_date ON cross_signals(entity_id, date(computed_at));
            CREATE INDEX IF NOT EXISTS idx_cross_signals_entity ON cross_signals(entity_id);
            CREATE INDEX IF NOT EXISTS idx_cross_signals_convergence ON cross_signals(convergence_detected);
            CREATE INDEX IF NOT EXISTS idx_cross_signals_score ON cross_signals(compound_score);

            CREATE TABLE IF NOT EXISTS paper_trades (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                entity_id       INTEGER REFERENCES entities(id),
                ticker          TEXT NOT NULL,
                direction       TEXT NOT NULL CHECK(direction IN ('long', 'short')),
                entry_price     REAL NOT NULL,
                entry_date      TEXT NOT NULL,
                exit_price      REAL,
                exit_date       TEXT,
                position_size   REAL NOT NULL,
                confidence      REAL NOT NULL,
                signal_profile  TEXT NOT NULL,
                prediction_id   INTEGER REFERENCES insights(id),
                alpaca_order_id TEXT,
                status          TEXT NOT NULL DEFAULT 'open' CHECK(status IN ('open', 'closed', 'stopped_out', 'expired')),
                pnl             REAL,
                pnl_pct         REAL,
                created_at      TEXT DEFAULT (datetime('now'))
            );
            CREATE INDEX IF NOT EXISTS idx_paper_trades_status ON paper_trades(status);
            CREATE INDEX IF NOT EXISTS idx_paper_trades_entity ON paper_trades(entity_id);

            CREATE TABLE IF NOT EXISTS backtest_results (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                signal_profile  TEXT NOT NULL,
                start_date      TEXT NOT NULL,
                end_date        TEXT NOT NULL,
                total_signals   INTEGER NOT NULL,
                hit_rate        REAL NOT NULL,
                avg_return      REAL,
                max_drawdown    REAL,
                sharpe_ratio    REAL,
                avg_holding_days REAL,
                details         TEXT,
                created_at      TEXT DEFAULT (datetime('now'))
            );

            CREATE TABLE IF NOT EXISTS financial_dedup (
                source_type TEXT NOT NULL,
                source_id   TEXT NOT NULL,
                story_id    INTEGER REFERENCES stories(id),
                fetched_at  TEXT DEFAULT (datetime('now')),
                PRIMARY KEY (source_type, source_id)
            );"
        )?;

        // Step 5: Add signal dimension columns
        let signal_cols = [
            ("insider_buy_volume", "REAL"),
            ("institutional_flow", "REAL"),
            ("contract_value", "REAL"),
            ("patent_filing_rate", "REAL"),
            ("search_trend_delta", "REAL"),
            ("import_volume_delta", "REAL"),
            ("regulatory_sentiment", "REAL"),
            ("lobbying_spend_delta", "REAL"),
            ("source_diversity", "INTEGER"),
        ];
        for (col, col_type) in &signal_cols {
            if !column_exists(conn, "signals", col)? {
                conn.execute_batch(&format!(
                    "ALTER TABLE signals ADD COLUMN {} {} DEFAULT 0;", col, col_type
                ))?;
            }
        }

        // Re-enable foreign keys
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;

        // Record migration
        conn.execute("INSERT INTO schema_migrations (version) VALUES (17)", [])?;
    }

    // Migration 18: Entity resolution
    if !applied.contains(&18) {
        conn.execute_batch(MIGRATION_018)?;
        if !column_exists(conn, "entities", "canonical_id")? {
            conn.execute_batch("ALTER TABLE entities ADD COLUMN canonical_id INTEGER REFERENCES entity_canonical(id);")?;
            conn.execute_batch("CREATE INDEX IF NOT EXISTS idx_entities_canonical ON entities(canonical_id);")?;
        }
        conn.execute("INSERT INTO schema_migrations (version) VALUES (18)", [])?;
    }

    // Migration 19: Position management
    if !applied.contains(&19) {
        conn.execute_batch(MIGRATION_019)?;
        if !column_exists(conn, "paper_trades", "high_water_mark")? {
            conn.execute_batch("ALTER TABLE paper_trades ADD COLUMN high_water_mark REAL;")?;
        }
        if !column_exists(conn, "paper_trades", "trailing_stop")? {
            conn.execute_batch("ALTER TABLE paper_trades ADD COLUMN trailing_stop REAL;")?;
        }
        if !column_exists(conn, "paper_trades", "original_compound_score")? {
            conn.execute_batch("ALTER TABLE paper_trades ADD COLUMN original_compound_score REAL;")?;
        }
        if !column_exists(conn, "paper_trades", "scale_in_count")? {
            conn.execute_batch("ALTER TABLE paper_trades ADD COLUMN scale_in_count INTEGER DEFAULT 0;")?;
        }
        conn.execute("INSERT INTO schema_migrations (version) VALUES (19)", [])?;
    }

    if !applied.contains(&20) {
        conn.execute_batch(MIGRATION_020)?;
        conn.execute("INSERT INTO schema_migrations (version) VALUES (20)", [])?;
    }

    if !applied.contains(&21) {
        if !column_exists(conn, "paper_trades", "trade_journal")? {
            conn.execute_batch(MIGRATION_021)?;
        }
        conn.execute("INSERT INTO schema_migrations (version) VALUES (21)", [])?;
    }

    if !applied.contains(&22) {
        // Idempotent guard: only run if the v2 column doesn't yet exist.
        if !column_exists(conn, "insights", "target_metric")? {
            conn.execute_batch(MIGRATION_022)?;
        }
        conn.execute("INSERT INTO schema_migrations (version) VALUES (22)", [])?;
    }

    // Migration 23: Add 'whoop' to freedom_stories CHECK constraint (rebuild table)
    if !applied.contains(&23) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_023)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (23)", [])?;
        tx.commit()?;
    }

    // Migration 24: Rebuild stories_fts with porter unicode61 tokenizer, drop
    // orphan triggers (stories_ai/_ad/_au from migration 005) and orphan index
    // (idx_signals_topic from migration 003). See migration file header for
    // full audit context (findings #32-#35).
    if !applied.contains(&24) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_024)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (24)", [])?;
        tx.commit()?;
    }

    // Migration 25: Add half_closed_at marker to paper_trades so the exit engine's
    // CloseHalf action doesn't re-trigger every pipeline run.
    if !applied.contains(&25) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_025)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (25)", [])?;
        tx.commit()?;
    }

    // Migration 26: Drop stillborn trend_threads/trend_points tables (0 rows, no
    // writer or reader in either binary — never-implemented feature). See migration file.
    if !applied.contains(&26) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_026)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (26)", [])?;
        tx.commit()?;
    }

    // Migration 27: Cache column for the AI-generated trade rationale (get_trade_rationale).
    if !applied.contains(&27) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_027)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (27)", [])?;
        tx.commit()?;
    }

    // Migration 28: pending_calibration table — auto-calibration proposals held for
    // manual approval instead of silently overwriting live weights
    // (calibration-backtest-universe audit, Task 3.3).
    if !applied.contains(&28) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_028)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (28)", [])?;
        tx.commit()?;
    }

    // Migration 29: ticker_eligibility_cache — $300M market-cap / $1 min-price /
    // Alpaca-tradability gate cache (calibration-backtest-universe Task 5.1/5.2).
    if !applied.contains(&29) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_029)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (29)", [])?;
        tx.commit()?;
    }

    // Migration 30: strip prediction citations that stored a positional index instead of
    // a stories.id. 70% of stored refs pointed at an unrelated article; the write-time fix
    // is pipeline::resolve_story_refs, this repairs the history once. Both app + fetcher.
    if !applied.contains(&30) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_030)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (30)", [])?;
        tx.commit()?;
    }

    // Migration 31: drop the 5 tables with zero rows AND zero code references, backfill
    // insight_evidence from the (now repaired) source_story_ids so the app-side readers
    // stop seeing 0 for every prediction, and put a 90-day retention policy on api_usage.
    if !applied.contains(&31) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_031)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (31)", [])?;
        tx.commit()?;
    }

    // Migration 32: story_count counts news only, not bulk filings
    if !applied.contains(&32) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_032)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (32)", [])?;
        tx.commit()?;
    }

    // Migration 33: local-only engagement events (the consumption side)
    if !applied.contains(&33) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_033)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (33)", [])?;
        tx.commit()?;
    }

    // Migration 34: curation ground truth — explicit feedback + fetch candidates
    if !applied.contains(&34) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_034)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (34)", [])?;
        tx.commit()?;
    }

    // Migration 35: research lane (papers, full text, deep reads, proposals).
    if !applied.contains(&35) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_035)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (35)", [])?;
        tx.commit()?;
    }

    // Migration 36: paper_trades order_status / filled_qty / exit_reason — a
    // pending entry is settled by order id, not closed on a position 404.
    if !applied.contains(&36) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_036)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (36)", [])?;
        tx.commit()?;
    }

    // Migration 37: paper_trades.realized_pnl — a half close's gain survives
    // calibration's daily mark and the final close.
    if !applied.contains(&37) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_037)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (37)", [])?;
        tx.commit()?;
    }

    // Migration 38: paper_trades.stop_order_id / broker_stop_price — the GTC
    // stop held at Alpaca for each open trade.
    if !applied.contains(&38) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_038)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (38)", [])?;
        tx.commit()?;
    }

    // Migration 39: ticker_industry — industry per ticker for the sector cap.
    if !applied.contains(&39) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_039)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (39)", [])?;
        tx.commit()?;
    }

    if !applied.contains(&40) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_040)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (40)", [])?;
        tx.commit()?;
    }

    if !applied.contains(&41) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_041)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (41)", [])?;
        tx.commit()?;
    }

    if !applied.contains(&42) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_042)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (42)", [])?;
        tx.commit()?;
    }

    if !applied.contains(&43) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_043)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (43)", [])?;
        tx.commit()?;
    }

    if !applied.contains(&44) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_044)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (44)", [])?;
        tx.commit()?;
    }

    if !applied.contains(&45) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_045)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (45)", [])?;
        tx.commit()?;
    }

    if !applied.contains(&46) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_046)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (46)", [])?;
        tx.commit()?;
    }
    if !applied.contains(&47) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_047)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (47)", [])?;
        tx.commit()?;
    }
    if !applied.contains(&48) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_048)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (48)", [])?;
        tx.commit()?;
    }
    if !applied.contains(&49) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_049)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (49)", [])?;
        tx.commit()?;
    }
    if !applied.contains(&50) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_050)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (50)", [])?;
        tx.commit()?;
    }
    if !applied.contains(&51) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_051)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (51)", [])?;
        tx.commit()?;
    }
    if !applied.contains(&52) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_052)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (52)", [])?;
        tx.commit()?;
    }
    if !applied.contains(&53) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_053)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (53)", [])?;
        tx.commit()?;
    }

    // Ensure critical indexes exist (idempotent — some were lost by table rebuilds in earlier migrations)
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_freedom_stories_bf ON freedom_stories(briefing_id, freedom, display_order);
         CREATE INDEX IF NOT EXISTS idx_signals_trajectory ON signals(trajectory, acceleration);
         CREATE INDEX IF NOT EXISTS idx_entity_mentions_date ON entity_mentions(mentioned_at);"
    )?;

    Ok(())
}

/// Create an in-memory DB with all migrations applied (for testing)
#[allow(dead_code)]
pub fn initialize_in_memory() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    run_migrations(&conn)?;
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PULSE_NO_LIVE_DB refuses the live database under any spelling, and nothing else.
    #[test]
    fn the_live_database_can_be_put_off_limits() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("pulse.db");
        std::fs::write(&live, b"x").unwrap();
        let copy = dir.path().join("copy.db");
        std::fs::write(&copy, b"x").unwrap();
        let link = dir.path().join("link.db");
        std::os::unix::fs::symlink(&live, &link).unwrap();
        let on = || Some(std::ffi::OsString::from("1"));

        assert!(refusal(&live, &live, on()).is_some());
        assert!(refusal(&link, &live, on()).is_some());
        assert!(refusal(&dir.path().join(".").join("pulse.db"), &live, on()).is_some());
        assert!(refusal(&copy, &live, on()).is_none());
        // Not set, or set to nothing: the installed app opens its database as always.
        assert!(refusal(&live, &live, None).is_none());
        assert!(refusal(&live, &live, Some(std::ffi::OsString::new())).is_none());
    }

    /// Migration 053 forgets the AI takes of event trades, whose reason was made up, and only those.
    #[test]
    fn migration_053_forgets_only_event_ai_takes() {
        let conn = initialize_in_memory().expect("init in-memory DB");
        for (id, trigger) in [(1, "convergence"), (2, "insider_director_buy"), (3, "news_surprise")] {
            conn.execute(
                "INSERT INTO paper_trades (id, ticker, direction, entry_price, entry_date, position_size, confidence,
                     signal_profile, entry_trigger, ai_rationale, ai_rationale_at)
                 VALUES (?1, 'ACME', 'long', 1.0, '2026-11-09', 1.0, 0.5, '{}', ?2, 'text', '2026-11-11')",
                rusqlite::params![id, trigger],
            )
            .unwrap();
        }
        conn.execute("DELETE FROM schema_migrations WHERE version = 53", []).unwrap();
        run_migrations(&conn).unwrap();
        let kept: Vec<i64> = conn
            .prepare("SELECT id FROM paper_trades WHERE ai_rationale IS NOT NULL OR ai_rationale_at IS NOT NULL")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(kept, vec![1]);
    }

    /// Migration 024 must result in stories_fts using porter unicode61.
    #[test]
    fn migration_024_uses_porter_tokenizer() {
        let conn = initialize_in_memory().expect("init in-memory DB");
        let sql: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type='table' AND name='stories_fts'",
                [],
                |row| row.get(0),
            )
            .expect("query stories_fts schema");
        assert!(
            sql.contains("porter unicode61"),
            "stories_fts should use porter unicode61 tokenizer, got: {}",
            sql
        );
    }

    /// Migration 024 must leave exactly 3 stories triggers (insert/delete/update)
    /// and no orphans (stories_ai/_ad/_au from migration 005).
    #[test]
    fn migration_024_drops_orphan_triggers() {
        let conn = initialize_in_memory().expect("init in-memory DB");
        let names: Vec<String> = {
            let mut stmt = conn
                .prepare(
                    "SELECT name FROM sqlite_master WHERE type='trigger' AND tbl_name='stories' ORDER BY name",
                )
                .unwrap();
            stmt.query_map([], |row| row.get::<_, String>(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert_eq!(
            names,
            vec![
                "stories_fts_delete".to_string(),
                "stories_fts_insert".to_string(),
                "stories_fts_update".to_string(),
            ],
            "expected exactly the 3 fts triggers; got: {:?}",
            names
        );
    }

    /// Migration 024 must drop the orphan idx_signals_topic from migration 003.
    #[test]
    fn migration_024_drops_orphan_index() {
        let conn = initialize_in_memory().expect("init in-memory DB");
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_signals_topic'",
                [],
                |row| row.get(0),
            )
            .expect("query idx_signals_topic");
        assert_eq!(count, 0, "idx_signals_topic should be dropped, found {}", count);
    }

    /// Upgrade path: simulate a DB that has the migration-17 bugs in place
    /// (FTS without porter tokenizer + orphan stories_ai/_ad/_au triggers +
    /// orphan idx_signals_topic), record migrations 1-23 as applied, then run
    /// migrations. Migration 024 should run exactly once and fix everything.
    #[test]
    fn migration_024_upgrade_path_fixes_buggy_state() {
        let conn = Connection::open_in_memory().expect("open in-memory");
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();

        // First, bring the DB up to migration 23 the normal way.
        run_migrations(&conn).expect("initial migrations");

        // Now simulate the pre-024 buggy state: replace stories_fts with one
        // that has the default tokenizer, and add the orphan stories_ai/_ad/_au
        // triggers ALONGSIDE the existing fts_insert/_delete/_update triggers
        // (production state after migration 017 ran). Also add orphan
        // idx_signals_topic. Then DELETE the 024 marker so it re-runs.
        conn.execute_batch(
            "DROP TRIGGER IF EXISTS stories_fts_insert;
             DROP TRIGGER IF EXISTS stories_fts_delete;
             DROP TRIGGER IF EXISTS stories_fts_update;
             DROP TABLE IF EXISTS stories_fts;
             CREATE VIRTUAL TABLE stories_fts USING fts5(
                 headline, summary, key_facts, why_it_matters, context_prefix,
                 content='stories', content_rowid='id'
             );
             CREATE TRIGGER stories_ai AFTER INSERT ON stories BEGIN
                 INSERT INTO stories_fts(rowid, headline, summary, key_facts, why_it_matters, context_prefix)
                 VALUES (NEW.id, NEW.headline, NEW.summary, NEW.key_facts, NEW.why_it_matters, NEW.context_prefix);
             END;
             CREATE TRIGGER stories_ad AFTER DELETE ON stories BEGIN
                 INSERT INTO stories_fts(stories_fts, rowid, headline, summary, key_facts, why_it_matters, context_prefix)
                 VALUES ('delete', OLD.id, OLD.headline, OLD.summary, OLD.key_facts, OLD.why_it_matters, OLD.context_prefix);
             END;
             CREATE TRIGGER stories_au AFTER UPDATE ON stories BEGIN
                 INSERT INTO stories_fts(stories_fts, rowid, headline, summary, key_facts, why_it_matters, context_prefix)
                 VALUES ('delete', OLD.id, OLD.headline, OLD.summary, OLD.key_facts, OLD.why_it_matters, OLD.context_prefix);
                 INSERT INTO stories_fts(rowid, headline, summary, key_facts, why_it_matters, context_prefix)
                 VALUES (NEW.id, NEW.headline, NEW.summary, NEW.key_facts, NEW.why_it_matters, NEW.context_prefix);
             END;
             CREATE TRIGGER stories_fts_insert AFTER INSERT ON stories BEGIN
                 INSERT INTO stories_fts(rowid, headline, summary, key_facts, why_it_matters, context_prefix)
                 VALUES (NEW.id, NEW.headline, NEW.summary, NEW.key_facts, NEW.why_it_matters, NEW.context_prefix);
             END;
             CREATE TRIGGER stories_fts_delete AFTER DELETE ON stories BEGIN
                 INSERT INTO stories_fts(stories_fts, rowid, headline, summary, key_facts, why_it_matters, context_prefix)
                 VALUES ('delete', OLD.id, OLD.headline, OLD.summary, OLD.key_facts, OLD.why_it_matters, OLD.context_prefix);
             END;
             CREATE TRIGGER stories_fts_update AFTER UPDATE ON stories BEGIN
                 INSERT INTO stories_fts(stories_fts, rowid, headline, summary, key_facts, why_it_matters, context_prefix)
                 VALUES ('delete', OLD.id, OLD.headline, OLD.summary, OLD.key_facts, OLD.why_it_matters, OLD.context_prefix);
                 INSERT INTO stories_fts(rowid, headline, summary, key_facts, why_it_matters, context_prefix)
                 VALUES (NEW.id, NEW.headline, NEW.summary, NEW.key_facts, NEW.why_it_matters, NEW.context_prefix);
             END;
             CREATE INDEX IF NOT EXISTS idx_signals_topic ON signals(topic, sector);
             DELETE FROM schema_migrations WHERE version = 24;"
        ).expect("inject buggy state");

        // Sanity check — confirm the buggy state actually got installed.
        let sql_before: String = conn.query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='stories_fts'",
            [], |r| r.get(0),
        ).unwrap();
        assert!(!sql_before.contains("porter unicode61"), "pre-test setup failed");

        let trigger_count_before: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name='stories'",
            [], |r| r.get(0),
        ).unwrap();
        assert_eq!(trigger_count_before, 6, "should have 6 triggers in buggy state (3 fts + 3 orphan)");

        // Now run migrations again — migration 024 should fix everything.
        run_migrations(&conn).expect("upgrade-path migration");

        // Verify the fix
        let sql_after: String = conn.query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='stories_fts'",
            [], |r| r.get(0),
        ).unwrap();
        assert!(sql_after.contains("porter unicode61"), "FTS should have porter after 024");

        let trigger_count_after: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name='stories'",
            [], |r| r.get(0),
        ).unwrap();
        assert_eq!(trigger_count_after, 3, "should have exactly 3 fts triggers after 024");

        let idx_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_signals_topic'",
            [], |r| r.get(0),
        ).unwrap();
        assert_eq!(idx_count, 0, "idx_signals_topic should be dropped");

        // And migration 024 should now be recorded as applied
        let applied_24: i64 = conn.query_row(
            "SELECT COUNT(*) FROM schema_migrations WHERE version = 24",
            [], |r| r.get(0),
        ).unwrap();
        assert_eq!(applied_24, 1, "migration 024 should be recorded once");
    }

    /// Porter stemming proof: "running" in headline must match a search for "runs".
    #[test]
    fn migration_024_porter_stemming_works() {
        let conn = initialize_in_memory().expect("init in-memory DB");

        // Seed a minimal briefing + story
        conn.execute(
            "INSERT INTO briefings (date, story_count, ai_count, miami_count, italy_count, tech_count, status)
             VALUES ('2026-05-12', 1, 1, 0, 0, 0, 'complete')",
            [],
        ).unwrap();
        let briefing_id = conn.last_insert_rowid();

        conn.execute(
            "INSERT INTO stories (
                briefing_id, sector, original_title, original_url, source_name,
                headline, summary, key_facts, why_it_matters, what_to_watch,
                url_hash, title_hash
            ) VALUES (?1, 'tech', 'Test', 'https://example.com/test', 'TestSrc',
                      'OpenAI is running new experiments', 'Summary', '[]', 'Why', 'Watch',
                      'h', 't')",
            rusqlite::params![briefing_id],
        ).unwrap();

        // Search for "runs" — porter stemming should match "running"
        let hits: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM stories_fts WHERE stories_fts MATCH 'runs'",
                [],
                |row| row.get(0),
            )
            .expect("fts match");
        assert!(
            hits >= 1,
            "porter stemming should match 'running' on a search for 'runs', got {} hits",
            hits
        );
    }
}
