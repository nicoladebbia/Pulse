// signal_profile is a JSON string with three historical shapes:
// auto trades  → {"government":0.7,...,"stories":[...]}  (flat signal scores)
// manual       → {"source":"manual","confidence":...}
// reconciled   → {"source":"reconciled"}
// Older stories entries may be plain strings; newer ones {headline, source}.
export type TradeReason =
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

// `entryEvent` is the trade's `entry_event`. A trade opened by one event (a director's
// purchase, a jump in news tone) was not opened by its scores, which are usually all zero,
// nor by the stories on file: callers must show `event` as the reason, not `signals`.
export function parseTradeReason(
	profileJson: string | null | undefined,
	entryEvent?: string | null
): TradeReason | null {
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
		const event = entryEvent || null;
		if (!event && signals.length === 0 && stories.length === 0) return null;
		return { kind: 'auto', event, signals, stories };
	} catch {
		return null;
	}
}

export function fmtReasonSignals(signals: { label: string; score: number }[]): string {
	return signals.slice(0, 4).map(s => `${s.label} ${(s.score * 100).toFixed(0)}%`).join(' · ');
}

/** The part of an AI take the trade card shows. An event trade's take is stored one part a
 * line (what happened, the idea, the caveat) and the card already shows the event, so it takes
 * the idea. The convergence prompt structures sentence 1 as the mechanical "what fired" line
 * and sentence 2 as the actual thesis, so there the card takes sentence 2. */
export function cardTake(text: string, isEvent: boolean): string {
	if (isEvent) return text.split('\n')[1] ?? text;
	const sentences = text.match(/[^.!?]+[.!?]+(?:\s+|$)/g)?.map((s) => s.trim()) ?? [text.trim()];
	return sentences[1] ?? sentences[0] ?? text;
}

/** A closed trade's journal, with an event trade's real reason. The journal writers only know
 * signal scores, so they say "driven by convergence signals" for a director buy; the stored
 * text stays as it is and is corrected where it is shown. */
export function journalText(journal: string, entryEvent?: string | null): string {
	if (!entryEvent) return journal;
	// A function, because the event holds "$47,495" and "$4" means a group in a plain replacement.
	return journal.replace(/driven by .*?\. Position size:/, () => `on one event: ${entryEvent}. Position size:`);
}
