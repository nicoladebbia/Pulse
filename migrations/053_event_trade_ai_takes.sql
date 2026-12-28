-- Migration 053: forget the AI takes already written for event trades.
--
-- The trade page's "AI take" is written once and kept in paper_trades.ai_rationale.
-- Until now its prompt did not say what opened the trade, so for trades opened by an
-- event (a director's purchase, a change in news tone) the text gave a made-up reason:
-- "entered manually", Wikipedia views, 8-K filings. An empty column makes the app write
-- the text again, from the real event, the next time the trade is shown.
--
-- Convergence trades keep theirs: their prompt always had the signals behind them.
UPDATE paper_trades SET ai_rationale = NULL, ai_rationale_at = NULL
WHERE entry_trigger <> 'convergence';
