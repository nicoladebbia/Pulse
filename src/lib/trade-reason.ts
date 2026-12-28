// signal_profile is a JSON string with these historical shapes:
// auto trades  → {"government":0.7,...,"stories":[...]}  (flat signal scores)
// event trades → the same plus "trigger":"insider_director_buy" (what opened it; the
//                scores and stories were only stored alongside and are no reason)
// manual       → {"source":"manual","confidence":...}
// reconciled   → {"source":"reconciled"}
// Older stories entries may be plain strings; newer ones {headline, source}.
export type TradeReason =
	| { kind: 'event'; event: string }
	| { kind: 'auto'; signals: { label: string; score: number }[]; stories: { title: string; source: string | null }[] }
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

// What opened an event trade, to follow "auto-buy on …" / "opened by …".
const EVENT_LABELS: Record<string, string> = {
	insider_director_buy: 'an outside director’s share purchase',
	news_surprise: 'a sharp change in news tone',
	insider_cluster: 'several insiders buying at once',
};

/** Opened by Pulse itself, so there is an AI take to show. */
export function isPulseTrade(reason: TradeReason | null): boolean {
	return reason?.kind === 'auto' || reason?.kind === 'event';
}

export function parseTradeReason(profileJson: string | null | undefined): TradeReason | null {
	if (!profileJson) return null;
	try {
		const p = JSON.parse(profileJson);
		if (typeof p !== 'object' || p === null) return null;
		if (p.source === 'manual') return { kind: 'manual' };
		if (p.source === 'reconciled') return { kind: 'reconciled' };
		if (typeof p.trigger === 'string' && p.trigger && p.trigger !== 'convergence') {
			return { kind: 'event', event: EVENT_LABELS[p.trigger] ?? p.trigger.replace(/_/g, ' ') };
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
		return { kind: 'auto', signals, stories };
	} catch {
		return null;
	}
}

/**
 * The AI take's second sentence, the one with the reasoning (the first says what fired).
 * A full stop ends a sentence only before a capital, and not after an initial or a title, so
 * "William K. Daniel", "Mr. Apel", "$1.5 million" and "StoneX Group Inc. (SNEX)" stay whole.
 * No regex lookbehind: the web view of older macOS versions cannot read it.
 */
export function thesisSentence(text: string): string {
	const sentences: string[] = [];
	let current = '';
	for (const word of text.trim().split(/\s+/)) {
		const ended = /[.!?]["”’)]*$/.test(current) && !/(^|[\s.(])(\p{Lu}|Mr|Ms|Mrs|Dr)\.$/u.test(current);
		if (ended && /^["“‘]?\p{Lu}/u.test(word)) {
			sentences.push(current);
			current = word;
		} else {
			current = current ? `${current} ${word}` : word;
		}
	}
	sentences.push(current);
	return sentences[1] ?? sentences[0];
}

export function fmtReasonSignals(signals: { label: string; score: number }[]): string {
	return signals.slice(0, 4).map(s => `${s.label} ${(s.score * 100).toFixed(0)}%`).join(' · ');
}
