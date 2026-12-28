use rusqlite::Connection;

const MIGRATION_001: &str = include_str!("../../../migrations/001_initial_schema.sql");
const MIGRATION_002: &str = include_str!("../../../migrations/002_fts_indexes.sql");
const MIGRATION_003: &str = include_str!("../../../migrations/003_intelligence.sql");
const MIGRATION_004: &str = include_str!("../../../migrations/004_freedoms.sql");
const MIGRATION_005: &str = include_str!("../../../migrations/005_contextual_prefix.sql");
const MIGRATION_006: &str = include_str!("../../../migrations/006_freedoms_search.sql");
// MIGRATION_007/009/017 are declared but not execute_batch'd: those three blocks inline
// their SQL (a guarded ALTER, a DROP INDEX, a full table rebuild) rather than running the
// file, exactly as the app's runner does. The const is kept so every migration file has a
// declaration here and a missing one is visible at a glance.
//
// Until 2026-08-15 this runner also skipped 012/013/014/020/022 entirely, so it could not
// build a complete schema on a fresh database: migration 023 rebuilds `stories` selecting
// `sentiment`, which 014 adds, and the rebuild failed with "no such column: sentiment".
// Masked in practice because the app had always run first on this machine. Both runners now
// cover 001-031; `migration_parity_tests` below fails if they drift again.
#[allow(dead_code)]
const MIGRATION_007: &str = include_str!("../../../migrations/007_executive_summary.sql");
const MIGRATION_008: &str = include_str!("../../../migrations/008_intelligence_upgrade.sql");
#[allow(dead_code)]
const MIGRATION_009: &str = include_str!("../../../migrations/009_multiple_daily_briefings.sql");
const MIGRATION_010: &str = include_str!("../../../migrations/010_trajectory_labels.sql");
const MIGRATION_011: &str = include_str!("../../../migrations/011_rename_financial_to_wealth.sql");
const MIGRATION_012: &str = include_str!("../../../migrations/012_chat_feedback.sql");
const MIGRATION_013: &str = include_str!("../../../migrations/013_feedback_reputation.sql");
const MIGRATION_014: &str = include_str!("../../../migrations/014_intelligence_upgrade.sql");
const MIGRATION_015: &str = include_str!("../../../migrations/015_entity_aliases.sql");
const MIGRATION_016: &str = include_str!("../../../migrations/016_feed_health.sql");
#[allow(dead_code)]
const MIGRATION_017: &str = include_str!("../../../migrations/017_financial_data.sql");
const MIGRATION_018: &str = include_str!("../../../migrations/018_entity_resolution.sql");
const MIGRATION_019: &str = include_str!("../../../migrations/019_position_management.sql");
const MIGRATION_020: &str = include_str!("../../../migrations/020_performance_indexes.sql");
const MIGRATION_021: &str = include_str!("../../../migrations/021_trade_journal.sql");
const MIGRATION_022: &str = include_str!("../../../migrations/022_predictions_v2.sql");
const MIGRATION_023: &str = include_str!("../../../migrations/023_freedom_whoop.sql");
const MIGRATION_024: &str = include_str!("../../../migrations/024_rebuild_fts_porter.sql");
const MIGRATION_025: &str = include_str!("../../../migrations/025_half_close_marker.sql");
const MIGRATION_026: &str = include_str!("../../../migrations/026_drop_stillborn_trend_tables.sql");
const MIGRATION_027: &str = include_str!("../../../migrations/027_ai_trade_rationale.sql");
const MIGRATION_028: &str = include_str!("../../../migrations/028_pending_calibration.sql");
const MIGRATION_029: &str = include_str!("../../../migrations/029_ticker_eligibility_cache.sql");
const MIGRATION_030: &str = include_str!("../../../migrations/030_repair_prediction_citations.sql");
const MIGRATION_031: &str = include_str!("../../../migrations/031_drop_dead_tables_and_prune_usage.sql");
const MIGRATION_032: &str = include_str!("../../../migrations/032_story_count_excludes_filings.sql");
const MIGRATION_033: &str = include_str!("../../../migrations/033_engagement_events.sql");
const MIGRATION_034: &str = include_str!("../../../migrations/034_story_feedback.sql");
const MIGRATION_035: &str = include_str!("../../../migrations/035_research_papers.sql");
const MIGRATION_036: &str = include_str!("../../../migrations/036_trade_order_status.sql");
const MIGRATION_037: &str = include_str!("../../../migrations/037_trade_realized_pnl.sql");
const MIGRATION_038: &str = include_str!("../../../migrations/038_trade_broker_stop.sql");
const MIGRATION_039: &str = include_str!("../../../migrations/039_ticker_industry.sql");
const MIGRATION_040: &str = include_str!("../../../migrations/040_signals_page.sql");
const MIGRATION_041: &str = include_str!("../../../migrations/041_api_usage_calls.sql");
const MIGRATION_042: &str = include_str!("../../../migrations/042_trading_health.sql");
const MIGRATION_043: &str = include_str!("../../../migrations/043_trade_learning.sql");
const MIGRATION_044: &str = include_str!("../../../migrations/044_rebase_open_scores.sql");
const MIGRATION_045: &str = include_str!("../../../migrations/045_event_signals.sql");
const MIGRATION_046: &str = include_str!("../../../migrations/046_decision_direction.sql");
const MIGRATION_047: &str = include_str!("../../../migrations/047_earnings_calendar.sql");
const MIGRATION_048: &str = include_str!("../../../migrations/048_feed_runs.sql");
const MIGRATION_049: &str = include_str!("../../../migrations/049_prediction_markets.sql");
const MIGRATION_050: &str = include_str!("../../../migrations/050_folded_stories.sql");
const MIGRATION_051: &str = include_str!("../../../migrations/051_line_ups.sql");
const MIGRATION_052: &str = include_str!("../../../migrations/052_house_corrections.sql");
const MIGRATION_053: &str = include_str!("../../../migrations/053_event_trade_ai_takes.sql");

/// Check if a column exists on a table via PRAGMA table_info.
fn column_exists(conn: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", table))?;
    let exists = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .any(|r| r.as_deref() == Ok(column));
    Ok(exists)
}

/// Run all pending migrations, each wrapped in a transaction for atomicity.
pub fn run_migrations(conn: &Connection) -> anyhow::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at TEXT NOT NULL DEFAULT (datetime('now'))
        );",
    )?;

    let applied: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT version FROM schema_migrations ORDER BY version")?;
        stmt.query_map([], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?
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
    if !applied.contains(&5) {
        if !column_exists(conn, "stories", "context_prefix")? {
            conn.execute_batch("ALTER TABLE stories ADD COLUMN context_prefix TEXT;")?;
        }
        let sql_005_rest = MIGRATION_005
            .lines()
            .filter(|line| !line.trim().starts_with("ALTER TABLE stories ADD COLUMN"))
            .collect::<Vec<_>>()
            .join("\n");
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(&sql_005_rest)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (5)", [])?;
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
        tx.execute("INSERT INTO schema_migrations (version) VALUES (6)", [])?;
        tx.commit()?;
    }

    // Migration 7: ALTER TABLE briefings ADD COLUMN executive_summary
    if !applied.contains(&7) {
        if !column_exists(conn, "briefings", "executive_summary")? {
            conn.execute_batch("ALTER TABLE briefings ADD COLUMN executive_summary TEXT;")?;
        }
        let tx = conn.unchecked_transaction()?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (7)", [])?;
        tx.commit()?;
    }

    // Migration 8: api_usage, project_ideas tables + adaptive summary columns
    if !applied.contains(&8) {
        let sql_008_tables = MIGRATION_008
            .lines()
            .filter(|line| !line.trim().starts_with("ALTER TABLE"))
            .collect::<Vec<_>>()
            .join("\n");
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(&sql_008_tables)?;
        tx.commit()?;

        if !column_exists(conn, "stories", "summary_depth")? {
            conn.execute_batch("ALTER TABLE stories ADD COLUMN summary_depth TEXT DEFAULT 'standard';")?;
        }
        if !column_exists(conn, "stories", "deep_summary")? {
            conn.execute_batch("ALTER TABLE stories ADD COLUMN deep_summary TEXT;")?;
        }

        let tx = conn.unchecked_transaction()?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (8)", [])?;
        tx.commit()?;
    }

    // Migration 9: Multiple daily briefings
    if !applied.contains(&9) {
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

    // Migration 10: Update trajectory labels
    if !applied.contains(&10) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_010)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (10)", [])?;
        tx.commit()?;
    }

    // Migration 11: Rename financial → wealth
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

    // Migration 14: Intelligence upgrade (probability tracking, novelty, alerts).
    // Adds stories.sentiment / stories.novelty — migration 023's table rebuild selects
    // both, so skipping this one breaks the whole chain on a fresh database.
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
            "insider_buy_volume", "institutional_flow", "contract_value",
            "patent_filing_rate", "search_trend_delta", "import_volume_delta",
            "regulatory_sentiment", "lobbying_spend_delta", "source_diversity",
        ];
        for col in &signal_cols {
            if !column_exists(conn, "signals", col)? {
                let col_type = if *col == "source_diversity" { "INTEGER" } else { "REAL" };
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

    // Migration 18: Entity resolution — canonical entity deduplication
    if !applied.contains(&18) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_018)?;

        // Add canonical_id column to entities if not exists
        if !column_exists(&tx, "entities", "canonical_id")? {
            tx.execute_batch("ALTER TABLE entities ADD COLUMN canonical_id INTEGER REFERENCES entity_canonical(id);")?;
            tx.execute_batch("CREATE INDEX IF NOT EXISTS idx_entities_canonical ON entities(canonical_id);")?;
        }

        tx.execute("INSERT INTO schema_migrations (version) VALUES (18)", [])?;
        tx.commit()?;
    }

    // Migration 19: Position management columns + portfolio snapshots
    if !applied.contains(&19) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_019)?;

        if !column_exists(&tx, "paper_trades", "high_water_mark")? {
            tx.execute_batch("ALTER TABLE paper_trades ADD COLUMN high_water_mark REAL;")?;
        }
        if !column_exists(&tx, "paper_trades", "trailing_stop")? {
            tx.execute_batch("ALTER TABLE paper_trades ADD COLUMN trailing_stop REAL;")?;
        }
        if !column_exists(&tx, "paper_trades", "original_compound_score")? {
            tx.execute_batch("ALTER TABLE paper_trades ADD COLUMN original_compound_score REAL;")?;
        }
        if !column_exists(&tx, "paper_trades", "scale_in_count")? {
            tx.execute_batch("ALTER TABLE paper_trades ADD COLUMN scale_in_count INTEGER DEFAULT 0;")?;
        }

        tx.execute("INSERT INTO schema_migrations (version) VALUES (19)", [])?;
        tx.commit()?;
    }

    // Migration 20: Performance indexes
    if !applied.contains(&20) {
        conn.execute_batch(MIGRATION_020)?;
        conn.execute("INSERT INTO schema_migrations (version) VALUES (20)", [])?;
    }

    // Migration 21: Trade journal
    if !applied.contains(&21) {
        if !column_exists(conn, "paper_trades", "trade_journal")? {
            conn.execute_batch(MIGRATION_021)?;
        }
        conn.execute("INSERT INTO schema_migrations (version) VALUES (21)", [])?;
    }

    // Migration 22: Predictions v2.
    // Idempotent guard: only run if the v2 column doesn't yet exist.
    if !applied.contains(&22) {
        if !column_exists(conn, "insights", "target_metric")? {
            conn.execute_batch(MIGRATION_022)?;
        }
        conn.execute("INSERT INTO schema_migrations (version) VALUES (22)", [])?;
    }

    // Migration 23: Add 'whoop' to freedom_stories CHECK constraint (rebuild table).
    if !applied.contains(&23) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_023)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (23)", [])?;
        tx.commit()?;
    }

    // Migration 24: Rebuild stories_fts with porter unicode61 tokenizer, drop
    // orphan triggers (stories_ai/_ad/_au from migration 005) and orphan index
    // (idx_signals_topic from migration 003). Both the Tauri app and this
    // fetcher run this migration — whichever opens the DB first applies it.
    // See migration file header for full audit context (findings #32-#35).
    if !applied.contains(&24) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_024)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (24)", [])?;
        tx.commit()?;
    }

    // Migration 25: Add half_closed_at marker to paper_trades so the exit engine's
    // CloseHalf action doesn't re-trigger every pipeline run. Both app + fetcher run it.
    if !applied.contains(&25) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_025)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (25)", [])?;
        tx.commit()?;
    }

    // Migration 26: Drop stillborn trend_threads/trend_points tables (0 rows, no
    // writer or reader — never-implemented feature). Both app + fetcher run it.
    if !applied.contains(&26) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_026)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (26)", [])?;
        tx.commit()?;
    }

    // Migration 27: Cache an AI-generated plain-English trade rationale
    // (ai_rationale/ai_rationale_at on paper_trades). Both app + fetcher run it.
    // NOTE: was applied out-of-band on the live DB before this wiring existed —
    // this INSERT is a no-op there (guarded by `!applied.contains`) but fixes
    // the gap for any fresh DB built from migrations alone.
    if !applied.contains(&27) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_027)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (27)", [])?;
        tx.commit()?;
    }

    // Migration 28: pending_calibration table — auto-calibration proposals
    // held for manual approval instead of silently overwriting live weights
    // (calibration-backtest-universe audit, Task 3.3). Both app + fetcher run it.
    if !applied.contains(&28) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_028)?;
        tx.execute("INSERT INTO schema_migrations (version) VALUES (28)", [])?;
        tx.commit()?;
    }

    // Migration 29: ticker_eligibility_cache — $300M market-cap / $1 min-price /
    // Alpaca-tradability gate cache (calibration-backtest-universe Task 5.1/5.2).
    // Both app + fetcher run it.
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

    // Ensure composite indexes exist (idempotent)
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_freedom_stories_bf ON freedom_stories(briefing_id, freedom, display_order);"
    )?;

    Ok(())
}

/// Log an API call to the usage tracking table.
pub fn log_api_usage(
    conn: &rusqlite::Connection,
    provider: &str,
    model: &str,
    endpoint: &str,
    input_tokens: i64,
    output_tokens: i64,
) {
    // Prices come from the shared pulse-pricing crate, which reads pricing.json
    // (next to pulse.db) on every call — edit that file to update prices live.
    // Local-mode calls never reach a paid API: record them as free so they show
    // up in usage but can never trip the daily cost cap.
    // Only AI providers are rerouted; Alpaca, Finnhub and the data sources are
    // real calls in either mode and must keep their name for the quota panel.
    let ai_provider = matches!(provider, "anthropic" | "groq" | "voyage" | "cerebras" | "openai");
    if pulse_llm::is_local() && ai_provider {
        insert_api_usage(conn, "local", &pulse_llm::local_model(), endpoint, input_tokens, output_tokens, 0.0);
    } else {
        log_cloud_api_usage(conn, provider, model, endpoint, input_tokens, output_tokens);
    }
}

/// Log a fetch run's requests to one free data source (SEC, FRED, ...) as a
/// single row with the request count. Recorded under the source's own name in
/// local AI mode too: these are real external calls with real rate limits.
pub fn log_fetch_calls(conn: &rusqlite::Connection, provider: &str, endpoint: &str, calls: u32) {
    if calls == 0 {
        return;
    }
    conn.execute(
        "INSERT INTO api_usage (provider, model, endpoint, input_tokens, output_tokens, estimated_cost_usd, calls)
         VALUES (?1, 'fetch', ?2, 0, 0, 0.0, ?3)",
        rusqlite::params![provider, endpoint, calls],
    )
    .ok();
}

/// Log a call that really went to a cloud provider, even in local mode
/// (`PULSE_CLOUD_TASKS` offload), so usage and the cost cap see it as such.
pub fn log_cloud_api_usage(
    conn: &rusqlite::Connection,
    provider: &str,
    model: &str,
    endpoint: &str,
    input_tokens: i64,
    output_tokens: i64,
) {
    let cost = pulse_pricing::estimate_cost(provider, model, input_tokens, output_tokens);
    insert_api_usage(conn, provider, model, endpoint, input_tokens, output_tokens, cost);
}

fn insert_api_usage(
    conn: &rusqlite::Connection,
    provider: &str,
    model: &str,
    endpoint: &str,
    input_tokens: i64,
    output_tokens: i64,
    cost: f64,
) {
    conn.execute(
        "INSERT INTO api_usage (provider, model, endpoint, input_tokens, output_tokens, estimated_cost_usd)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        rusqlite::params![provider, model, endpoint, input_tokens, output_tokens, cost],
    ).ok();
}

#[cfg(test)]
mod migration_parity_tests {
    //! Guards the defect this module shipped with for months: `run_migrations` skipped
    //! 012/013/014/020/022, so the fetcher alone could not build a working schema on a
    //! fresh database — migration 023 rebuilds `stories` selecting `sentiment` (added by
    //! 014) and died with "no such column: sentiment". It went unnoticed because the app's
    //! separate runner in src-tauri/src/db/connection.rs had always run first here.
    //!
    //! These read `migrations/` from disk AT TEST TIME rather than asserting a hardcoded
    //! list, so a migration 032 added tomorrow is covered without touching this file: forget
    //! to wire it into `run_migrations` and `every_migration_file_is_applied` fails.

    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    fn migrations_dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations")
    }

    /// (version, filename, sql) for every migration file, ordered by version.
    fn migration_files() -> Vec<(i64, String, String)> {
        let mut out: Vec<(i64, String, String)> = std::fs::read_dir(migrations_dir())
            .expect("migrations/ is readable")
            .filter_map(|e| {
                let path = e.ok()?.path();
                if path.extension()? != "sql" {
                    return None;
                }
                let name = path.file_name()?.to_str()?.to_string();
                // Files are NNN_description.sql — the numeric prefix is the version.
                let version: i64 = name.split('_').next()?.parse().ok()?;
                Some((version, name, std::fs::read_to_string(&path).ok()?))
            })
            .collect();
        out.sort_by_key(|(v, _, _)| *v);
        assert!(!out.is_empty(), "found no migration files");
        out
    }

    /// table name -> its column names, for every real table (FTS shadow tables and
    /// bookkeeping excluded — neither is part of the schema contract).
    fn schema_of(conn: &Connection) -> BTreeMap<String, BTreeSet<String>> {
        let mut stmt = conn
            .prepare(
                "SELECT name FROM sqlite_master
                 WHERE type = 'table'
                   AND name NOT LIKE 'sqlite_%'
                   AND name NOT LIKE '%_fts_%'
                   AND name NOT IN ('schema_migrations', 'fetcher_flags')
                 ORDER BY name",
            )
            .unwrap();
        let tables: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        tables
            .into_iter()
            .map(|t| {
                let mut cols = conn
                    .prepare(&format!("PRAGMA table_info({t})"))
                    .unwrap();
                let set: BTreeSet<String> = cols
                    .query_map([], |r| r.get::<_, String>(1))
                    .unwrap()
                    .collect::<Result<_, _>>()
                    .unwrap();
                (t, set)
            })
            .collect()
    }

    /// Ground truth: apply every migration file in order, exactly as sqlite3 would.
    fn reference_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        for (version, name, sql) in migration_files() {
            conn.execute_batch(&sql)
                .unwrap_or_else(|e| panic!("migration {version} ({name}) failed: {e}"));
        }
        conn
    }

    fn runner_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        run_migrations(&conn).expect("run_migrations builds a schema from empty");
        conn
    }

    #[test]
    fn runner_builds_a_complete_schema_from_empty() {
        // The regression test proper: before the fix this panicked inside run_migrations
        // with "no such column: sentiment".
        let runner = schema_of(&runner_db());
        let reference = schema_of(&reference_db());

        let missing_tables: Vec<_> = reference
            .keys()
            .filter(|t| !runner.contains_key(*t))
            .collect();
        assert!(
            missing_tables.is_empty(),
            "run_migrations never creates these tables: {missing_tables:?}"
        );

        // Column sets, not CREATE TABLE text: a rebuild migration reformats the SQL, and
        // the missing column is what actually broke.
        for (table, want) in &reference {
            let got = &runner[table];
            let missing: Vec<_> = want.difference(got).collect();
            assert!(
                missing.is_empty(),
                "table `{table}` is missing columns {missing:?} after run_migrations"
            );
        }
    }

    #[test]
    fn every_migration_file_is_applied() {
        let conn = runner_db();
        let recorded: BTreeSet<i64> = conn
            .prepare("SELECT version FROM schema_migrations")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        let unapplied: Vec<_> = migration_files()
            .into_iter()
            .filter(|(v, _, _)| !recorded.contains(v))
            .map(|(v, name, _)| format!("{v} ({name})"))
            .collect();
        assert!(
            unapplied.is_empty(),
            "migration files on disk that run_migrations never applies: {unapplied:?}"
        );
    }

    #[test]
    fn running_twice_is_a_no_op() {
        // Every block is guarded by schema_migrations, but the guards are hand-written per
        // migration and the ALTER/rebuild ones are the easy thing to get wrong.
        let conn = Connection::open_in_memory().unwrap();
        run_migrations(&conn).unwrap();
        let first = schema_of(&conn);
        run_migrations(&conn).expect("second run must be a no-op, not an error");
        assert_eq!(first, schema_of(&conn), "a second run changed the schema");
    }
}
