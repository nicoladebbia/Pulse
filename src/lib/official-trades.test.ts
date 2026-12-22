import { describe, expect, it } from 'vitest';
import { amountLabel, caveat, dayLabel, leading, personName, roleLabel, safeReportUrl, summary } from './official-trades';
import type { OfficialFiling } from '$lib/tauri/types';

const filing = (over: Partial<OfficialFiling> = {}): OfficialFiling => ({
	doc_id: 'x', person: 'Doe, Jane', title: 'Secretary', agency: null, posted: '2026-12-05', url: '', status: 'read',
	scanned: false, lines_unread: 0, trades: 3, share_buys: 1, share_sells: 2, shares: [], ...over,
});

describe('officials’ trades', () => {
	it('names the person and the role', () => {
		expect(personName('Trump, Donald J')).toBe('Donald J Trump');
		expect(personName('Cher')).toBe('Cher');
		expect(roleLabel({ title: 'President', agency: 'White House Office' })).toBe('President');
		expect(roleLabel({ title: 'Secretary', agency: 'Department of Energy' })).toBe('Secretary, Department of Energy');
	});

	it('shows the range of the form, never one amount', () => {
		expect(amountLabel({ amount_low: 1001, amount_high: 15000 })).toBe('$1k – $15k');
		expect(amountLabel({ amount_low: 500001, amount_high: 1000000 })).toBe('$500k – $1M');
		expect(amountLabel({ amount_low: 5000001, amount_high: 25000000 })).toBe('$5M – $25M');
		expect(amountLabel({ amount_low: 50000000, amount_high: null })).toBe('over $50M');
	});

	it('says when the day is unclear', () => {
		const now = new Date(2026, 11, 22);
		expect(dayLabel('2026-10-07', now)).toBe('Oct 7');
		expect(dayLabel('2025-04-18', now)).toBe('Apr 18, 2025');
		expect(dayLabel(null, now)).toBe('day unclear');
	});

	it('sums a report up', () => {
		expect(summary(filing())).toBe('1 buy and 2 sales of shares');
		expect(summary(filing({ trades: 1203 }))).toBe('1 buy and 2 sales of shares · 1,200 other trades');
		expect(summary(filing({ trades: 2, share_buys: 0, share_sells: 0 }))).toBe('2 other trades (bonds, funds, private holdings)');
		expect(summary(filing({ status: 'pending', trades: 0 }))).toBe('Listed, not read yet');
		expect(summary(filing({ status: 'unreadable', trades: 0 }))).toContain('Open the report');
	});

	it('warns about scans and missed lines', () => {
		expect(caveat(filing())).toBe('');
		expect(caveat(filing({ lines_unread: 1 }))).toBe('1 line could not be read.');
		expect(caveat(filing({ scanned: true, lines_unread: 43 }))).toBe('Read from a paper scan: some lines may be missing or misread. 43 lines could not be read.');
	});

	it('leads with the President’s newest report', () => {
		const ids = (list: OfficialFiling[]) => list.map((f) => f.doc_id);
		const all = [filing({ doc_id: 'a' }), filing({ doc_id: 'b' }), filing({ doc_id: 'c', title: 'President' }), filing({ doc_id: 'd', title: 'President' }), filing({ doc_id: 'e' })];
		expect(ids(leading(all, 3))).toEqual(['c', 'a', 'b']);
		expect(ids(leading(all.slice(0, 2), 3))).toEqual(['a', 'b']);
	});

	it('opens only the ethics office', () => {
		const ok = 'https://extapps2.oge.gov/201/Presiden.nsf/PAS+Index/20A6/$FILE/Donald-J-Trump-11.01.2026-278T%20optimized%20version.pdf';
		expect(safeReportUrl(ok)).toBe(ok);
		expect(safeReportUrl('https://example.com/a.pdf')).toBeNull();
		expect(safeReportUrl('javascript:alert(1)//.pdf')).toBeNull();
	});
});
