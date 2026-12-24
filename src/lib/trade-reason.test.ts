import { describe, expect, it } from 'vitest';
import { entryReason, entryTiming } from './trade-reason';

const directorBuy = (stories: unknown[]) =>
	JSON.stringify({ insider: 0, news: 0, stories, trigger: 'insider_director_buy' });

describe('entryReason', () => {
	it('knows an event buy from its trigger, with or without a saved filing notice', () => {
		const filing = { headline: 'ROE JANE filed insider transaction report (Form 4)', source: 'SEC EDGAR 4' };
		expect(entryReason('insider_director_buy', directorBuy([]))).toEqual({ kind: 'event' });
		expect(entryReason('insider_director_buy', directorBuy([filing]))).toEqual({ kind: 'event' });
		expect(entryReason('news_surprise', null)).toEqual({ kind: 'event' });
	});

	it('keeps the other kinds as they were', () => {
		expect(entryReason('convergence', '{"news":0.8}')?.kind).toBe('auto');
		expect(entryReason('convergence', '{"source":"manual"}')).toEqual({ kind: 'manual' });
		expect(entryReason('convergence', '{"source":"reconciled"}')).toEqual({ kind: 'reconciled' });
		expect(entryReason('convergence', '{"news":0,"stories":[]}')).toBeNull();
	});
});

describe('entryTiming', () => {
	it('gives the real buying hours', () => {
		const text = entryTiming('2026-12-16T13:00:33');
		expect(text).toContain('from 10:00 and from 13:00 New York time');
	});

	it('does not claim market hours for trades opened before them', () => {
		for (const d of ['2026-09-28T00:27:46', '2026-04-15', '2026-10-05T09:34:20']) {
			expect(entryTiming(d)).toContain('before Pulse kept to market hours');
		}
	});
});
