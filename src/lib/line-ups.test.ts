import { describe, expect, it } from 'vitest';
import { amountRange, dollars, legs, representative, safeUrl, shortDay } from './line-ups';
import { buildMockLineUps } from './tauri/mock';

describe('line-ups', () => {
	it('shortens dollars', () => {
		expect([84066254, 714571, 1001, 2_000_000, 999_960_000, 999_600, 0, NaN].map(dollars)).toEqual([
			'$84.1M', '$715k', '$1k', '$2M', '$1B', '$1M', '$0', '$0'
		]);
		expect(amountRange(1001, 15000)).toBe('$1k to $15k');
		expect(amountRange(344.99, 344.99)).toBe('$345');
		expect(amountRange(50_000_000, null)).toBe('more than $50M');
	});

	it('prints days and seats', () => {
		expect(shortDay('2026-12-01')).toBe('Dec 1');
		expect(shortDay('soon')).toBe('');
		expect(representative('Al B', 'NJ07')).toBe('Rep. Al B (NJ07)');
		expect(representative('Al B', 'AK00')).toBe('Rep. Al B (AK)');
		expect(representative('Al B', '')).toBe('Rep. Al B');
	});

	it('tells the three records and who did the opposite', () => {
		const item = buildMockLineUps().items[0];
		item.insiders.filed = '2026-10-28';
		const [insiders, house, contracts] = legs(item);
		expect(insiders.detail).toBe('Doe Jane (Chair and CEO) and 1 other. Last filed Oct 28.');
		expect(insiders.against).toBe('1 insider sold in the same time');
		expect(house.detail).toMatch(/^Rep\. Alex Example \(CA99\)\. Traded /);
		expect(house.against).toBe('2 members reported selling');
		expect([contracts.title, contracts.headline, contracts.against]).toEqual(['13 new federal contracts', '$84.1M largest', '']);
		item.contracts.more = true;
		expect(legs(item)[2].title).toBe('At least 13 new federal contracts');
		item.contracts.count = 1;
		item.insiders.sellers = 0;
		expect(legs(item)[2].title).toBe('New federal contract');
		expect(legs(item)[0].against).toBe('');
	});

	it('opens only the two official sites', () => {
		const item = buildMockLineUps().items[0];
		expect(safeUrl(item.politicians.url)).toBe(item.politicians.url);
		expect(safeUrl(item.contracts.url)).toBe(item.contracts.url);
		for (const bad of ['http://www.usaspending.gov/award/A', 'https://evil.example/award/A', 'https://www.usaspending.gov/award/../x', '', null]) {
			expect(safeUrl(bad)).toBeNull();
		}
	});
});
