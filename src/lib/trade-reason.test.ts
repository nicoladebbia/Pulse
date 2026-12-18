import { describe, expect, it } from 'vitest';
import { cardTake, journalText, parseTradeReason } from './trade-reason';

const EVENT = 'Mudick Stephanie B, a director, bought about $47,495 of its stock';
const zeros = { government: 0, insider: 0, news: 0, search: 0, trigger: 'insider_director_buy' };

describe('parseTradeReason', () => {
	it('gives a director buy its event, with or without stories on file', () => {
		const story = { headline: 'FB Bancorp reported material event', source: 'SEC EDGAR 8-K' };
		const withStory = parseTradeReason(JSON.stringify({ ...zeros, stories: [story] }), EVENT);
		expect(withStory).toMatchObject({ kind: 'auto', event: EVENT, signals: [] });
		const without = parseTradeReason(JSON.stringify({ ...zeros, stories: [] }), EVENT);
		expect(without).toMatchObject({ kind: 'auto', event: EVENT, stories: [] });
	});

	it('keeps a convergence trade on its signals', () => {
		const r = parseTradeReason('{"news":0.8,"institutional":0.9,"stories":[]}', null);
		expect(r).toEqual({ kind: 'auto', event: null, signals: [{ label: 'news', score: 0.8 }], stories: [] });
		expect(parseTradeReason('{}')).toBeNull();
	});

	it('still knows manual and imported trades', () => {
		expect(parseTradeReason('{"source":"manual"}')).toEqual({ kind: 'manual' });
		expect(parseTradeReason('{"source":"reconciled"}')).toEqual({ kind: 'reconciled' });
	});
});

describe('cardTake', () => {
	it('shows the idea line of an event take, whole', () => {
		expect(cardTake(`${EVENT}.\nDirectors of Acme Inc. rarely buy. It is a sign.\nUnproven.`, true)).toBe(
			'Directors of Acme Inc. rarely buy. It is a sign.'
		);
	});
	it('shows the second sentence of a convergence take', () => {
		expect(cardTake('News fired. Attention leads flow. No edge.', false)).toBe('Attention leads flow.');
	});
});

describe('journalText', () => {
	const j = 'Entered FBK long on 2026-10-22 at $53.97 driven by convergence signals. Position size: $967. Exited.';
	it('gives an event trade its event and leaves the rest', () => {
		expect(journalText(j, EVENT)).toBe(
			`Entered FBK long on 2026-10-22 at $53.97 on one event: ${EVENT}. Position size: $967. Exited.`
		);
		expect(journalText(j, null)).toBe(j);
	});
});
