// signal_profile is a JSON string with four shapes:
// auto trades  → {"government":0.7,...,"stories":[...]}  (flat signal scores)
// event trades → the same plus "trigger":"insider_director_buy" (or another event)
// manual       → {"source":"manual","confidence":...}
// reconciled   → {"source":"reconciled"}
// Older stories entries may be plain strings; newer ones {headline, source}.
export type TradeReason =
	/** `event`: the one event that opened the trade; null for a convergence buy. The scores and
	 * stories stored beside an event did not open the trade, so they are left empty for it. */
	| { kind: 'auto'; event: string | null; signals: { label: string; score: number }[]; stories: { title: string; source: string | null }[] }
	| { kind: 'manual' }
	| { kind: 'reconciled' };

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
		if (typeof p.trigger === 'string' && p.trigger !== 'convergence') {
			return { kind: 'auto', event: p.trigger, signals: [], stories: [] };
		}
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
		if (signals.length === 0 && stories.length === 0) return null;
		return { kind: 'auto', event: null, signals, stories };
	} catch {
		return null;
	}
}

export function fmtReasonSignals(signals: { label: string; score: number }[]): string {
	return signals.slice(0, 4).map(s => `${s.label} ${(s.score * 100).toFixed(0)}%`).join(' · ');
}

const EVENT_WORDS: Record<string, string> = {
	insider_director_buy: 'a director bought the stock',
	news_surprise: 'the news tone changed sharply',
	insider_cluster: 'several insiders bought the stock'
};

/** What opened an automatic trade, in a few words: "bought automatically: a director bought the stock". */
export function autoReasonLine(reason: Extract<TradeReason, { kind: 'auto' }>, direction: string): string {
	const verb = direction === 'short' ? 'sold short' : 'bought';
	if (reason.event) return `${verb} automatically: ${EVENT_WORDS[reason.event] ?? 'a single event signal'}`;
	const signals = fmtReasonSignals(reason.signals);
	return `${verb} automatically on signal convergence${signals ? `: ${signals}` : ''}`;
}

/** The stored summary of a closed trade. The trader writes "driven by convergence signals" (or
 * the scores stored beside the event) into every one; an event trade gets its event instead. */
export function journalText(text: string, profileJson: string | null | undefined): string {
	const reason = parseTradeReason(profileJson);
	if (reason?.kind !== 'auto' || !reason.event) return text;
	const because = EVENT_WORDS[reason.event] ?? 'a single event signal fired';
	return text.replace(/driven by .*?(?=\. Position size:)/, () => `because ${because}`);
}

// A full stop after one of these, or after a single initial, does not end the sentence.
const ABBREVIATION = /(?:^|[\s(])(?:Inc|Corp|Co|Ltd|Jr|Sr|Mr|Mrs|Ms|Dr|St|No|vs|[A-Za-z])\.$/;

/** Splits prose into sentences without cutting at "Acme, Inc. shares", "Doe, Jr." or "$3.5". */
export function splitSentences(text: string): string[] {
	const out: string[] = [];
	let current = '';
	for (const piece of text.trim().split(/(?<=[.!?])\s+/)) {
		current = current ? `${current} ${piece}` : piece;
		if (ABBREVIATION.test(current)) continue;
		out.push(current);
		current = '';
	}
	if (current) out.push(current);
	return out;
}

/** The one sentence of the AI take a position card has room for. A convergence take opens with
 * the scores the card already lists, so its second sentence (the thesis) is used; an event
 * take opens with the event itself. */
export function cardTake(text: string, event: string | null): string {
	const sentences = splitSentences(text);
	return (event ? sentences[0] : sentences[1] ?? sentences[0]) ?? text;
}
