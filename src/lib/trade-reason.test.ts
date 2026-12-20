import { describe, expect, it } from 'vitest';
import { autoReasonLine, cardTake, parseTradeReason } from './trade-reason';

const auto = (profile: object) => {
	const r = parseTradeReason(JSON.stringify(profile));
	if (r?.kind !== 'auto') throw new Error(`expected an auto trade, got ${r?.kind}`);
	return r;
};

describe('trade reason', () => {
	it('names the director purchase, not signal convergence', () => {
		const r = auto({ news: 0, trigger: 'insider_director_buy', stories: [{ headline: 'Wikipedia views spike', source: 'Wikipedia' }] });
		expect(autoReasonLine(r)).toBe('because a director bought shares');
	});

	it('knows an event trade with no signals and no headlines', () => {
		expect(auto({ news: 0, trigger: 'insider_director_buy', stories: [] }).event).not.toBeNull();
		expect(parseTradeReason('{"news":0,"stories":[]}')).toBeNull();
	});

	it('keeps the convergence line for other trades', () => {
		expect(autoReasonLine(auto({ news: 0.88, institutional: 0.9 }))).toBe('on signal convergence: news 88%');
		expect(auto({ news: 0.5, trigger: 'convergence' }).event).toBeNull();
		expect(auto({ news: 0.5, trigger: 'toString' }).event).toBeNull();
	});

	it('shows an event take without its closing caveat', () => {
		const event = auto({ trigger: 'insider_director_buy' }).event;
		const take = 'Pulse bought CTVA, Inc. because director Page bought $1.5 million of it. Directors rarely buy. In backtests the edge was small.';
		expect(cardTake(take, event)).toBe('Pulse bought CTVA, Inc. because director Page bought $1.5 million of it. Directors rarely buy.');
		expect(cardTake('What fired. Why it matters. Caveat.', null)).toBe('Why it matters.');
	});
});
