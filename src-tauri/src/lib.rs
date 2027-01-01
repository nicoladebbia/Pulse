mod commands;
pub mod connector;
pub mod db;
mod models;
pub mod services;

use tauri::Manager;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub struct ChatAbortFlag(pub Arc<AtomicBool>);

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            let app_data = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("failed to get app data dir: {e}"))?;
            std::fs::create_dir_all(&app_data).ok();

            let db_path = db::connection::dev_db_override().unwrap_or_else(|| app_data.join("pulse.db"));
            if let Some(why) = db::connection::live_db_refusal(&db_path) {
                return Err(why.into());
            }

            // Load .env from the project directory for API keys
            // ~/Projects/Pulse is the long-standing checkout; otherwise use the
            // checkout this binary was built from.
            let project_env = [
                dirs::home_dir().unwrap_or_default().join("Projects/Pulse/.env"),
                std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.env")),
                // Installed builds (made on CI) have no checkout: settings live next to the DB.
                app_data.join(".env"),
            ]
            .into_iter()
            .find(|p| p.exists())
            .unwrap_or_default();
            if project_env.exists() {
                dotenvy::from_path(&project_env).ok();
            }

            // Log to file since macOS swallows stderr for .app bundles
            let log_dir = dirs::home_dir().unwrap_or_default().join("Library/Logs/Pulse");
            std::fs::create_dir_all(&log_dir).ok();
            let log_path = log_dir.join("app-debug.log");
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log_path) {
                use std::io::Write;
                let _ = writeln!(f, "\n--- Pulse started at {} ---", chrono::Local::now());
                let _ = writeln!(f, "DB path: {}", db_path.display());
                if db::connection::dev_db_override().is_some() {
                    let _ = writeln!(f, "DEV DB OVERRIDE ACTIVE (PULSE_DB_PATH): manual fetch disabled");
                }
                let _ = writeln!(f, "DB exists: {}", db_path.exists());
            }

            let conn = db::connection::initialize(&db_path)
                .map_err(|e| format!("failed to initialize database: {e}"))?;

            // Startup maintenance: migrate prediction dates and expire stale predictions
            if let Ok(migrated) = services::predictions::migrate_prediction_dates(&conn)
                && migrated > 0 {
                    eprintln!("Migrated {} prediction dates to ISO format", migrated);
                }
            if let Ok(expired) = services::predictions::expire_stale_predictions(&conn)
                && expired > 0 {
                    eprintln!("Expired {} stale predictions", expired);
                }
            match commands::trading::clear_outdated_rationales(&conn) {
                Ok(0) => {}
                Ok(cleared) => eprintln!("Cleared {cleared} AI takes written without the trade's trigger"),
                Err(e) => eprintln!("Could not clear outdated AI takes: {e}"),
            }

            app.manage(db::DbPath(db_path.clone()));
            app.manage(db::DbState(std::sync::Mutex::new(conn)));
            app.manage(ChatAbortFlag(Arc::new(AtomicBool::new(false))));
            app.manage(Arc::new(services::live_prices::LivePriceState::new()));

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::briefing::get_today_briefing,
            commands::briefing::get_briefing_by_date,
            commands::briefing::get_briefing_by_id,
            commands::briefing::list_briefings,
            commands::stories::get_stories_by_sector,
            commands::stories::get_story_detail,
            commands::stories::get_story_headlines,
            commands::search::full_text_search,
            commands::fetch::trigger_manual_fetch,
            commands::fetch::get_fetch_status,
            commands::chat::chat_send_stream,
            commands::chat::chat_list_threads,
            commands::chat::chat_get_thread,
            commands::chat::chat_delete_thread,
            commands::chat::get_chat_context,
            commands::chat::submit_chat_feedback,
            commands::chat::get_feedback_stats,
            commands::chat::chat_cancel_stream,
            commands::freedoms::get_today_freedoms,
            commands::freedoms::get_freedoms_by_date,
            commands::trends::get_trends,
            commands::trends::get_trend_dossier,
            commands::trends::get_story_trend_badges,
            commands::trends::get_intelligence_counts,
            commands::trends::get_story_entities,
            commands::ideas::generate_ideas,
            commands::ideas::get_ideas,
            commands::ideas::update_idea_status,
            commands::predictions::get_all_predictions,
            commands::predictions::get_prediction_stats,
            commands::predictions::manually_validate_prediction,
            commands::predictions::expire_stale_predictions,
            commands::predictions::get_calibration_stats,
            commands::usage::get_api_usage,
            commands::usage::get_tavily_quota,
            commands::usage::get_financial_quotas,
            commands::cross_signals::get_cross_signals,
            commands::cross_signals::get_convergence_alerts,
            commands::cross_signals::get_entity_prices,
            commands::cross_signals::refresh_prices,
            commands::cross_signals::get_financial_events,
            commands::cross_signals::get_signal_evidence,
            commands::cross_signals::get_source_health,
            commands::trading::get_portfolio,
            commands::calendar::get_calendar,
            commands::prediction_markets::get_prediction_markets,
            commands::line_ups::get_line_ups,
            commands::risk::get_risk_report,
            commands::trading::get_paper_trades,
            commands::trading::execute_trade,
            commands::trading::close_position,
            commands::trading::get_portfolio_analytics,
            commands::trading::get_exit_review,
            commands::trading::get_benchmark,
            commands::trading::get_go_live_gate,
            commands::trading::get_trade_decisions,
            commands::trading::get_signal_scorecard,
            commands::trading::get_learning_report,
            commands::trading::get_trade_journal,
            commands::trading::get_trade_detail,
            commands::trading::get_trade_rationale,
            commands::trading::get_trade_explanations,
            commands::trade_view::get_whole_trades,
            commands::trading::run_backtest,
            commands::trading::get_backtest_range,
            commands::research::get_research_papers,
            commands::research::get_research_stats,
            commands::research::get_research_paper,
            commands::research::queue_paper_read,
            commands::research::backtest_proposal,
            commands::research::set_proposal_status,
            commands::trading::get_backtest_history,
            commands::trading::auto_backtest_if_due,
            commands::trading::get_auto_trade_status,
            commands::trading::start_price_stream,
            commands::trading::stop_price_stream,
            commands::trading::get_stream_status,
            commands::trading::get_pending_calibration,
            commands::trading::apply_pending_calibration,
            commands::trading::reject_pending_calibration,
            commands::trading::get_calibration_gate_status,
            commands::engagement::record_engagement,
            commands::engagement::get_engagement_summary,
            commands::engagement::set_story_feedback,
            commands::engagement::get_story_feedback,
        ])
        .build(tauri::generate_context!())
        .expect("error building Pulse")
        .run(|app, event| {
            // Handle macOS dock click — focus existing window instead of creating new one.
            //
            // `RunEvent::Reopen` is a macOS-only variant, so this arm has to be
            // cfg-gated to match the comment above it. Without the gate the crate
            // does not compile anywhere else at all, which is what kept CI from
            // running a single one of the 427 tests on a Linux runner.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { has_visible_windows, .. } = event
                && !has_visible_windows
                    && let Some(window) = app.get_webview_window("main") {
                        let _ = window.show();
                        let _ = window.set_focus();
                    }

            // Both bindings are used only by the macOS arm above.
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        });
}
