// signal_profile is a JSON string with three historical shapes:
// auto trades  → {"government":0.7,...,"stories":[...]}  (flat signal scores)
// manual       → {"source":"manual","confidence":...}
// reconciled   → {"source":"reconciled"}
// Older stories entries may be plain strings; newer ones {headline, source}.
export type TradeReason =
	| { kind: 'auto'; event: TradeEvent | null; signals: { label: string; score: number }[]; stories: { title: string; source: string | null }[] }
	| { kind: 'manual' }
	| { kind: 'reconciled' };

/** One event that opened a trade by itself, instead of several signals agreeing. */
export interface TradeEvent {
	/** Ends the sentence "auto-buy because …". */
	because: string;
	/** The event's entry rule, for the trade page. */
	rule: string;
}

// `trigger` in signal_profile (the same value as paper_trades.entry_trigger).
const EVENTS: Record<string, TradeEvent> = {
	insider_director_buy: {
		because: 'a director bought shares',
		rule: 'an outside director (not an executive or a 10% owner) bought $10,000 or more of the stock on the open market, filed in the days before the trade'
	},
	news_surprise: {
		because: 'the tone of the news changed sharply',
		rule: "the tone of the day's news about the company was far from its usual tone over the last 30 days"
	},
	insider_cluster: {
		because: 'several insiders bought shares',
		rule: 'several insiders of the company bought shares around the same time'
	}
};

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
		const event = (typeof p.trigger === 'string' && Object.hasOwn(EVENTS, p.trigger)) ? EVENTS[p.trigger] : null;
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
		if (!event && signals.length === 0 && stories.length === 0) return null;
		return { kind: 'auto', event, signals, stories };
	} catch {
		return null;
	}
}

export function fmtReasonSignals(signals: { label: string; score: number }[]): string {
	return signals.slice(0, 4).map(s => `${s.label} ${(s.score * 100).toFixed(0)}%`).join(' · ');
}

/** Why Pulse opened it, in one line: the event, or the signals that agreed. */
export function autoReasonLine(reason: Extract<TradeReason, { kind: 'auto' }>): string {
	return reason.event ? `because ${reason.event.because}` : `on signal convergence: ${fmtReasonSignals(reason.signals)}`;
}

// The convergence prompt makes sentence 1 the mechanical "what fired" line and sentence 2
// the reasoning, so the card shows sentence 2. An event trade's take is short and names the
// event in sentence 1, so all of it is shown except the caveat the app adds as its last
// sentence: the card has its own.
export function cardTake(text: string, event: TradeEvent | null): string {
	if (event) return text.trim().replace(/\s+[^.!?]+[.!?]$/, '');
	const sentences = text.match(/[^.!?]+[.!?]+(?:\s+|$)/g)?.map(s => s.trim()) ?? [text.trim()];
	return sentences[1] ?? sentences[0] ?? text;
}
