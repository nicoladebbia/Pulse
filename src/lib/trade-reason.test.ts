import { describe, expect, it } from 'vitest';
import { isPulseTrade, parseTradeReason, thesisSentence } from './trade-reason';

describe('parseTradeReason', () => {
	it('tells an event trade by its trigger, whatever was stored with it', () => {
		const stories = [{ headline: 'Acme Wikipedia views spike 20%', source: 'Wikipedia Pageviews' }];
		for (const extra of [{}, { stories: [] }, { stories, search: 0.4 }]) {
			const r = parseTradeReason(JSON.stringify({ ...extra, trigger: 'insider_director_buy' }));
			expect(r).toEqual({ kind: 'event', event: 'an outside director’s share purchase' });
			expect(isPulseTrade(r)).toBe(true);
		}
		expect(parseTradeReason('{"trigger":"some_new_event"}')).toEqual({ kind: 'event', event: 'some new event' });
	});

	it('leaves the other kinds as they were', () => {
		const auto = parseTradeReason('{"news":0.8,"institutional":0.9,"trigger":"convergence","stories":["A headline"]}');
		expect(auto).toEqual({ kind: 'auto', signals: [{ label: 'news', score: 0.8 }], stories: [{ title: 'A headline', source: null }] });
		expect(isPulseTrade(auto)).toBe(true);
		expect(parseTradeReason('{"source":"manual"}')).toEqual({ kind: 'manual' });
		expect(isPulseTrade(parseTradeReason('{"source":"reconciled"}'))).toBe(false);
		expect(parseTradeReason('{}')).toBeNull();
		expect(isPulseTrade(null)).toBe(false);
	});
});

describe('thesisSentence', () => {
	it('gives the second sentence', () => {
		expect(thesisSentence('It fired. This is why. A caveat.')).toBe('This is why.');
		expect(thesisSentence('Only one.')).toBe('Only one.');
	});

	it('is not fooled by initials, amounts and company endings', () => {
		const why = 'Directors rarely buy with their own money.';
		for (const first of [
			'William K. Daniel, a director, bought about $1.5 million of Henry Schein, Inc. shares.',
			'GRASSI CARL J. and Anderson James D bought shares of Green Plains, Inc.',
			'Mr. Apel, a director of StoneX Group Inc. (SNEX), bought about $95,750 of its shares.',
			'J. R. Smith Jr. bought U.S. shares at $49.82.',
		]) {
			expect(thesisSentence(`${first} ${why} In backtests, a weak edge.`)).toBe(why);
		}
	});
});
