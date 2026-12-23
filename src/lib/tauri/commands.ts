import { invoke, Channel, type InvokeArgs } from '@tauri-apps/api/core';
import { trackChatMessage } from '$lib/engagement';
import type { BriefingWithStories, Story, StoryDetail, StoryHeadline, StoryTrendBadge, ChatThread, ChatMessage, ChatStreamEvent, ProjectIdea, IdeaStreamEvent, Prediction, PredictionStats, CalibrationStats, IntelligenceCounts, UsageStats, TavilyQuota, TrendThread, TrendDossier, ChatContext, CrossSignal, FinancialApiQuota, EntityPrice, Portfolio, PaperTrade, FinancialEvent, SignalEvidence, SourceHealth, FetchStatus, PortfolioAnalytics, ExitReview, Benchmark, GoLiveGate, TradeDecision, SignalScorecard, LearningReport, TradeJournal, TradeDetail, TradeRationale, TradeExplanation, WholeTrade, BacktestConfig, BacktestResult, StreamStatus, PendingCalibrationRow, CalibrationGateStatus, ResearchPaperRow, ResearchStats, ResearchPaperDetail, ProposalBacktest, BacktestRun, BacktestRange, CalendarData, RiskReport, PredictionMarkets, LineUps } from './types';

export function safeInvoke<T>(cmd: string, args?: InvokeArgs): Promise<T | null>;
export function safeInvoke<T>(cmd: string, args: InvokeArgs | undefined, fallback: T): Promise<T>;
export async function safeInvoke<T>(cmd: string, args?: InvokeArgs, fallback?: T): Promise<T | null> {
	try {
		return await invoke<T>(cmd, args);
	} catch (err) {
		console.error(`[invoke ${cmd} failed]`, err);
		return fallback ?? null;
	}
}

export function safeCall<T>(fn: () => Promise<T>): Promise<T | null>;
export function safeCall<T>(fn: () => Promise<T>, fallback: T): Promise<T>;
export async function safeCall<T>(fn: () => Promise<T>, fallback?: T): Promise<T | null> {
	try {
		return await fn();
	} catch (err) {
		console.error('[safeCall failed]', err);
		return fallback ?? null;
	}
}

export async function getTodayBriefing(): Promise<BriefingWithStories | null> {
	return invoke('get_today_briefing');
}

export async function getBriefingByDate(date: string): Promise<BriefingWithStories | null> {
	return invoke('get_briefing_by_date', { date });
}

export async function getStoriesBySector(briefingId: number, sector: string): Promise<Story[]> {
	return invoke('get_stories_by_sector', { briefingId, sector });
}

export async function getStoryDetail(storyId: number): Promise<StoryDetail> {
	return invoke('get_story_detail', { storyId });
}

export async function getStoryHeadlines(storyIds: number[]): Promise<StoryHeadline[]> {
	return invoke('get_story_headlines', { storyIds });
}

export async function fullTextSearch(query: string): Promise<Story[]> {
	return invoke('full_text_search', { query });
}

export async function triggerManualFetch(): Promise<string> {
	return invoke('trigger_manual_fetch');
}

export async function getFetchStatus(): Promise<FetchStatus> {
	return invoke('get_fetch_status');
}

export async function chatListThreads(): Promise<ChatThread[]> {
	return invoke('chat_list_threads');
}

export async function chatGetThread(threadId: string): Promise<ChatMessage[]> {
	return invoke('chat_get_thread', { threadId });
}

export async function chatDeleteThread(threadId: string): Promise<void> {
	return invoke('chat_delete_thread', { threadId });
}

export async function chatSendStream(
	threadId: string | null,
	message: string,
	onEvent: (event: ChatStreamEvent) => void
): Promise<void> {
	// Instrumented here rather than in the Ask page, because the inline follow-up
	// inside StoryExpanded is also a chat message and would otherwise go uncounted.
	// Only the length is recorded — never the question.
	trackChatMessage(message.length);
	const channel = new Channel<ChatStreamEvent>();
	channel.onmessage = onEvent;
	return invoke('chat_send_stream', { threadId, message, onEvent: channel });
}

// === Ideas ===

export async function generateIdeas(
	onEvent: (event: IdeaStreamEvent) => void
): Promise<void> {
	const channel = new Channel<IdeaStreamEvent>();
	channel.onmessage = onEvent;
	return invoke('generate_ideas', { onEvent: channel });
}

export async function getIdeas(statusFilter?: string): Promise<ProjectIdea[]> {
	return invoke('get_ideas', { statusFilter: statusFilter ?? null });
}

export async function updateIdeaStatus(id: number, status: string): Promise<void> {
	return invoke('update_idea_status', { id, status });
}

// === Predictions ===

export async function getAllPredictions(): Promise<Prediction[]> {
	return invoke('get_all_predictions');
}

export async function getPredictionStats(): Promise<PredictionStats> {
	return invoke('get_prediction_stats');
}

export async function manuallyValidatePrediction(id: number, outcome: string): Promise<void> {
	return invoke('manually_validate_prediction', { id, outcome });
}

export async function getCalibrationStats(): Promise<CalibrationStats> {
	return invoke('get_calibration_stats');
}

// === Trend Badges ===

export async function getStoryTrendBadges(storyIds: number[]): Promise<StoryTrendBadge[]> {
	return invoke('get_story_trend_badges', { storyIds });
}

// === Chat Context ===

export async function getChatContext(): Promise<ChatContext> {
	return invoke('get_chat_context');
}

// === Trends ===

export async function getTrends(): Promise<TrendThread[]> {
	return invoke('get_trends');
}

export async function getTrendDossier(topic: string): Promise<TrendDossier> {
	return invoke('get_trend_dossier', { topic });
}

export async function getIntelligenceCounts(): Promise<IntelligenceCounts> {
	return invoke('get_intelligence_counts');
}

// === API Usage ===

export async function getApiUsage(days: number): Promise<UsageStats> {
	return invoke('get_api_usage', { days });
}

export async function getTavilyQuota(): Promise<TavilyQuota> {
	return invoke('get_tavily_quota');
}

export async function getFinancialQuotas(): Promise<FinancialApiQuota[]> {
	return invoke('get_financial_quotas');
}

// === Cross-Signal Intelligence ===

export async function getCrossSignals(limit?: number): Promise<CrossSignal[]> {
	return invoke('get_cross_signals', { limit: limit ?? 20 });
}

export async function getConvergenceAlerts(limit?: number): Promise<CrossSignal[]> {
	return invoke('get_convergence_alerts', { limit: limit ?? 10 });
}

export async function getEntityPrices(limit?: number): Promise<EntityPrice[]> {
	return invoke('get_entity_prices', { limit: limit ?? 50 });
}

export async function refreshPrices(): Promise<number> {
	return invoke('refresh_prices');
}

export async function getFinancialEvents(limit?: number): Promise<FinancialEvent[]> {
	return invoke('get_financial_events', { limit: limit ?? 30 });
}

export async function getSignalEvidence(limit?: number): Promise<SignalEvidence[]> {
	return invoke('get_signal_evidence', { limit: limit ?? 10 });
}

export async function getSourceHealth(): Promise<SourceHealth[]> {
	return invoke('get_source_health');
}

// === Paper Trading ===

export async function getPortfolio(): Promise<Portfolio> {
	return invoke('get_portfolio');
}

export async function getPaperTrades(status?: string): Promise<PaperTrade[]> {
	return invoke('get_paper_trades', { status: status ?? 'open' });
}

export async function executeTrade(ticker: string, confidence: number): Promise<PaperTrade | null> {
	return invoke('execute_trade', { ticker, confidence });
}

export async function closePosition(tradeId: number): Promise<PaperTrade> {
	return invoke('close_position', { tradeId });
}

export async function getPortfolioAnalytics(): Promise<PortfolioAnalytics> {
	return invoke('get_portfolio_analytics');
}

export async function getExitReview(): Promise<ExitReview> {
	return invoke('get_exit_review');
}

export async function getBenchmark(): Promise<Benchmark> {
	return invoke('get_benchmark');
}

export async function getGoLiveGate(): Promise<GoLiveGate> {
	return invoke('get_go_live_gate');
}

export async function getTradeDecisions(days?: number): Promise<TradeDecision[]> {
	return invoke('get_trade_decisions', { days });
}

export async function getSignalScorecard(): Promise<SignalScorecard> {
	return invoke('get_signal_scorecard');
}

export async function getLearningReport(limit = 8): Promise<LearningReport> {
	return invoke('get_learning_report', { limit });
}

export async function getTradeJournal(tradeId: number): Promise<TradeJournal> {
	return invoke('get_trade_journal', { tradeId });
}

export async function getTradeDetail(tradeId: number): Promise<TradeDetail> {
	return invoke('get_trade_detail', { tradeId });
}

export async function getTradeRationale(tradeId: number, regenerate = false): Promise<TradeRationale> {
	return invoke('get_trade_rationale', { tradeId, regenerate });
}

/** Plain-language reasons per trade id (open and recently closed). `livePct` is each held ticker's return now, in %. */
export async function getTradeExplanations(livePct: Record<string, number>): Promise<Record<number, TradeExplanation>> {
	return invoke('get_trade_explanations', { livePct });
}

/** Money first put in and the average sale price of closed trades, keyed by id. */
export async function getWholeTrades(tradeIds: number[]): Promise<Record<number, WholeTrade>> {
	if (tradeIds.length === 0) return {};
	return invoke('get_whole_trades', { tradeIds });
}

// === Weight Calibration Review ===

export async function getPendingCalibration(status?: string): Promise<PendingCalibrationRow[]> {
	return invoke('get_pending_calibration', { status: status ?? null });
}

export async function applyPendingCalibration(batchId?: string): Promise<number> {
	return invoke('apply_pending_calibration', { batchId: batchId ?? null });
}

export async function rejectPendingCalibration(batchId?: string): Promise<number> {
	return invoke('reject_pending_calibration', { batchId: batchId ?? null });
}

export async function getCalibrationGateStatus(): Promise<CalibrationGateStatus> {
	return invoke('get_calibration_gate_status');
}

export async function runBacktest(config: BacktestConfig): Promise<BacktestRun> {
	return invoke('run_backtest', { config });
}

export async function getBacktestRange(): Promise<BacktestRange> {
	return invoke('get_backtest_range');
}

export async function getBacktestHistory(): Promise<BacktestResult[]> {
	return invoke('get_backtest_history');
}

export interface AutoBacktestStatus {
	ran_today: boolean;
	days_of_data: number;
	threshold_days: number;
	last_result: BacktestResult | null;
	message: string;
}

export async function autoBacktestIfDue(): Promise<AutoBacktestStatus> {
	return invoke('auto_backtest_if_due');
}

export interface AutoTradeStatus {
	enabled: boolean;
	reason: string;
}

export async function getAutoTradeStatus(): Promise<AutoTradeStatus> {
	return invoke('get_auto_trade_status');
}

export async function startPriceStream(): Promise<void> {
	return invoke('start_price_stream');
}

export async function stopPriceStream(): Promise<void> {
	return invoke('stop_price_stream');
}

export async function getStreamStatus(): Promise<StreamStatus> {
	return invoke('get_stream_status');
}

// === Research lane ===

export async function getResearchPapers(limit?: number): Promise<ResearchPaperRow[]> {
	return invoke('get_research_papers', { limit });
}

export async function getResearchStats(): Promise<ResearchStats> {
	return invoke('get_research_stats');
}

export async function getResearchPaper(id: number): Promise<ResearchPaperDetail> {
	return invoke('get_research_paper', { id });
}

/** Queues a skipped/failed paper; the fetcher reads it on its next hourly wake. */
export async function queuePaperRead(id: number): Promise<void> {
	return invoke('queue_paper_read', { id });
}

export async function backtestProposal(proposalId: number): Promise<ProposalBacktest> {
	return invoke('backtest_proposal', { proposalId });
}

export async function setProposalStatus(proposalId: number, status: 'kept' | 'rejected' | 'proposed' | 'tested'): Promise<void> {
	return invoke('set_proposal_status', { proposalId, status });
}

export async function getCalendar(days = 30): Promise<CalendarData> {
	return invoke('get_calendar', { days });
}

/** The latest prediction-market reading, or null when there is no recent one. */
export async function getPredictionMarkets(): Promise<PredictionMarkets | null> {
	return invoke('get_prediction_markets');
}

/** Stocks where insider, House and contract records line up; null without a recent reading. */
export async function getLineUps(): Promise<LineUps | null> {
	return invoke('get_line_ups');
}

export async function getRiskReport(): Promise<RiskReport> {
	return invoke('get_risk_report');
}
