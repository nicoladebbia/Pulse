// signal_profile is a JSON string with three historical shapes:
// auto trades  → {"government":0.7,...,"trigger":"convergence","stories":[...]}  (flat signal scores;
//                no trigger on trades before 2026-10-09, which were all convergence)
// manual       → {"source":"manual","confidence":...}
// reconciled   → {"source":"reconciled"}
// Older stories entries may be plain strings; newer ones {headline, source}.
export type TradeReason =
	| {
			kind: 'auto';
			/** What opened a trade that did not go through the convergence score; null for a convergence trade. */
			event: TradeEvent | null;
			signals: { label: string; score: number }[];
			stories: { title: string; source: string | null }[];
	  }
	| { kind: 'manual' }
	| { kind: 'reconciled' };

/** A single event that opened a trade (`event_signals.rs` in the fetcher). */
export interface TradeEvent {
	trigger: string;
	/** Reads after "because". */
	because: string;
	/** What had to happen for Pulse to act; null for a kind this page does not know. */
	rule: string | null;
}

// The numbers in `rule` are the fetcher's: DIRECTOR_DOLLARS, SURPRISE_MIN and the
// filing windows in `crates/pulse-fetcher/src/event_signals.rs`.
const EVENTS: Record<string, Omit<TradeEvent, 'trigger'>> = {
	insider_director_buy: {
		because: 'an outside director bought shares',
		rule: 'an outside director (not an executive or a 10% owner) bought at least $10,000 of shares on the open market, in a filing at most 3 days old when Pulse found it'
	},
	news_surprise: {
		because: 'the tone of its news changed sharply',
		rule: 'the tone of the day’s news about the company differed from its last 30 days by at least 0.5, on a scale from −1 to 1'
	},
	insider_cluster: {
		because: 'several insiders bought shares',
		rule: 'two or more insiders bought on the open market within 30 days, $100,000 or more together'
	}
};

function eventOf(trigger: unknown): TradeEvent | null {
	if (typeof trigger !== 'string' || trigger === '' || trigger === 'convergence') return null;
	const known = Object.hasOwn(EVENTS, trigger) ? EVENTS[trigger] : null;
	return { trigger, ...(known ?? { because: `of a “${trigger.replace(/_/g, ' ')}” signal`, rule: null }) };
}

// pipeline.rs::load_calibrated_weights hardcodes institutional_flow and
// supply_chain to ZERO weight in the compound score that actually gates
// entries — institutional_flow fires on a known substring-match bug (ticker
// "X" matched 61 funds), supply_chain is a market-wide constant with no
// per-entity signal. Their raw values are still stored in signal_profile for
// audit purposes, but they carry zero decision weight, so they must NEVER be
// shown as part of "why this trade fired" — that's misleading by omission of
// their true (non-)role. Excluded here at the source so every consumer
// (position card convergence line, fallback signal bars) inherits the fix.
const ZERO_WEIGHT_SIGNAL_KEYS = new Set(['institutional', 'supply_chain']);

export function parseTradeReason(profileJson: string | null | undefined): TradeReason | null {
	if (!profileJson) return null;
	try {
		const p = JSON.parse(profileJson);
		if (typeof p !== 'object' || p === null) return null;
		if (p.source === 'manual') return { kind: 'manual' };
		if (p.source === 'reconciled') return { kind: 'reconciled' };
		const signals = Object.entries(p)
			.filter(([k, v]) => k !== 'stories' && !ZERO_WEIGHT_SIGNAL_KEYS.has(k) && typeof v === 'number' && v > 0.05)
			.map(([k, v]) => ({ label: k.replace(/_/g, ' '), score: v as number }))
			.sort((a, b) => b.score - a.score);
		const stories = (Array.isArray(p.stories) ? p.stories : [])
			.map((s: any) => {
				if (typeof s === 'string') return { title: s, source: null };
				const t = s?.headline ?? s?.title;
				return typeof t === 'string' ? { title: t, source: s.source ?? null } : null;
			})
			.filter((s: any): s is { title: string; source: string | null } => s !== null)
			.slice(0, 3);
		const event = eventOf(p.trigger);
		if (!event && signals.length === 0 && stories.length === 0) return null;
		return { kind: 'auto', event, signals, stories };
	} catch {
		return null;
	}
}

export function fmtReasonSignals(signals: { label: string; score: number }[]): string {
	return signals.slice(0, 4).map(s => `${s.label} ${(s.score * 100).toFixed(0)}%`).join(' · ');
}

/** Why an automatic trade was opened, to follow "auto-buy" or "Opened automatically". */
export function entryReason(reason: Extract<TradeReason, { kind: 'auto' }>): string {
	if (reason.event) return `because ${reason.event.because}`;
	const signals = fmtReasonSignals(reason.signals);
	return signals ? `on signal convergence: ${signals}` : 'on signal convergence';
}

/**
 * The note written when a trade closed, with its real reason. The writers
 * (`generate_trade_journal`, `generate_journal_text`) say "driven by convergence signals"
 * whenever no signal score was stored, which is every event trade.
 */
export function journalText(journal: string, profileJson: string | null | undefined): string {
	const reason = parseTradeReason(profileJson);
	if (reason?.kind !== 'auto' || !reason.event) return journal;
	const because = reason.event.because;
	return journal.replace('driven by convergence signals', () => `because ${because}`);
}
