-- Migration 051: drop the AI takes written without the trade's real reason.
--
-- The AI take of a trade opened by an event (a director's buy, a change in news
-- tone, several insiders buying) was written from its signal scores, which are
-- all zero for these trades, and from unrelated headlines. It called them manual
-- entries or credited Wikipedia page views. The text is only a cache: the app
-- writes it again, from `entry_trigger` and `entry_context`, the next time the
-- trade is shown. Takes of trades bought on several signals keep their text.
UPDATE paper_trades
SET ai_rationale = NULL, ai_rationale_at = NULL
WHERE ai_rationale IS NOT NULL
  AND COALESCE(entry_trigger, 'convergence') <> 'convergence';
