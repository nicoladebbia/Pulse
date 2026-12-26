import { describe, expect, it } from 'vitest';
import { autoReasonLine, cardTake, journalText, parseTradeReason, splitSentences } from './trade-reason';

const auto = (profile: object) => {
	const r = parseTradeReason(JSON.stringify(profile));
	if (r?.kind !== 'auto') throw new Error(`not auto: ${JSON.stringify(r)}`);
	return r;
};

describe('trade reason', () => {
	it('reads an event trade as automatic even with no scores and no stories', () => {
		const r = auto({ insider: 0, news: 0, stories: [], trigger: 'insider_director_buy' });
		expect(r.event).toBe('insider_director_buy');
		expect(autoReasonLine(r, 'long')).toBe('bought automatically: a director bought the stock');
	});

	it('does not offer the scores and headlines beside an event as its reason', () => {
		const r = auto({ search: 0.6, stories: [{ headline: 'Views spike', source: 'Wikipedia Pageviews' }], trigger: 'news_surprise' });
		expect(r.signals).toEqual([]);
		expect(r.stories).toEqual([]);
		expect(autoReasonLine(r, 'short')).toBe('sold short automatically: the news tone changed sharply');
	});

	it('never calls an unknown event convergence', () => {
		expect(autoReasonLine(auto({ trigger: 'something_new' }), 'long')).toBe('bought automatically: a single event signal');
	});

	it('keeps convergence buys, with and without a trigger, as they were', () => {
		for (const extra of [{}, { trigger: 'convergence' }]) {
			const r = auto({ news: 0.88, institutional: 0.9, stories: ['Old headline'], ...extra });
			expect(r.event).toBeNull();
			expect(r.stories).toEqual([{ title: 'Old headline', source: null }]);
			expect(autoReasonLine(r, 'long')).toBe('bought automatically on signal convergence: news 88%');
		}
	});

	it('still knows manual, imported and empty profiles', () => {
		expect(parseTradeReason('{"source":"manual"}')).toEqual({ kind: 'manual' });
		expect(parseTradeReason('{"source":"reconciled"}')).toEqual({ kind: 'reconciled' });
		expect(parseTradeReason('{"news":0}')).toBeNull();
		expect(parseTradeReason('not json')).toBeNull();
	});
});

describe('the summary of a closed trade', () => {
	const text = (by: string) => `Entered Oracle long on 2026-10-09T10:00:20 at $138.79 driven by ${by}. Position size: $1111. Exited after 7 days.`;

	it('names the event instead of convergence or the scores beside it', () => {
		expect(journalText(text('convergence signals'), '{"trigger":"insider_director_buy"}'))
			.toBe('Entered Oracle long on 2026-10-09T10:00:20 at $138.79 because a director bought the stock. Position size: $1111. Exited after 7 days.');
		expect(journalText(text('search (60%), news (12%)'), '{"trigger":"news_surprise"}')).toContain('$138.79 because the news tone changed sharply. Position');
	});

	it('leaves every other trade as written', () => {
		for (const profile of ['{"trigger":"convergence","news":0.9}', '{"news":0.9}', '{"source":"manual"}', '{}', null]) {
			expect(journalText(text('convergence signals'), profile)).toBe(text('convergence signals'));
		}
	});
});

describe('the take on a card', () => {
	const text = 'Pulse bought Acme, Inc. shares because John B. Doe, Jr. spent $3.5 million. Directors rarely buy. It is unproven.';

	it('does not cut a sentence at an abbreviation or a decimal', () => {
		expect(splitSentences(text)).toEqual([
			'Pulse bought Acme, Inc. shares because John B. Doe, Jr. spent $3.5 million.', 'Directors rarely buy.', 'It is unproven.'
		]);
		expect(splitSentences('no full stop')).toEqual(['no full stop']);
	});

	it('shows the event for an event trade and the thesis for a convergence one', () => {
		expect(cardTake(text, 'insider_director_buy')).toMatch(/^Pulse bought Acme.*million\.$/);
		expect(cardTake(text, null)).toBe('Directors rarely buy.');
		expect(cardTake('Only one.', null)).toBe('Only one.');
	});
});
