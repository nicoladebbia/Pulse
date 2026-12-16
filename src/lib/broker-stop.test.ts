import { describe, expect, it } from 'vitest';
import { brokerStopBasis, brokerStopNote } from './broker-stop';

// The trade the tester saw: TTMI, a director buy at $67.40 with a -30% hard stop
// ($47.18 at Alpaca) and a 6x ATR trailing stop far below it ($12.80).
const ttmi = { short: false, noAtrFallback: false, liveTrailingStop: 12.8, hardStopPrice: 47.18 };

describe('brokerStopBasis', () => {
	it('is the hard stop when a long trailing stop sits under it', () => {
		expect(brokerStopBasis(ttmi)).toBe('hard');
	});
	it('is the trailing stop once it climbs past the hard stop', () => {
		expect(brokerStopBasis({ ...ttmi, liveTrailingStop: 52 })).toBe('trailing');
	});
	it('is the fixed stop without ATR data', () => {
		expect(brokerStopBasis({ ...ttmi, noAtrFallback: true })).toBe('fixed');
		expect(brokerStopBasis({ ...ttmi, liveTrailingStop: null })).toBe('fixed');
	});
	it('mirrors for a short: hard stop when the trailing stop is above it', () => {
		const short = { short: true, noAtrFallback: false, liveTrailingStop: 130, hardStopPrice: 115 };
		expect(brokerStopBasis(short)).toBe('hard');
		expect(brokerStopBasis({ ...short, liveTrailingStop: 105 })).toBe('trailing');
	});
});

describe('brokerStopNote', () => {
	it('no longer says the TTMI stop follows the trailing stop', () => {
		const note = brokerStopNote(ttmi);
		expect(note).not.toContain('follows the trailing stop below');
		expect(note).toContain('sits at the hard stop ($47.18)');
		expect(note).toContain('trailing stop ($12.80) is below it');
		expect(note).toContain('once that climbs above $47.18');
	});
	it('keeps the trailing wording when the trailing stop is the higher level', () => {
		expect(brokerStopNote({ ...ttmi, liveTrailingStop: 52 })).toContain('It follows the trailing stop below and only moves up.');
	});
	it('speaks of a buy-stop that moves down for a short', () => {
		const note = brokerStopNote({ short: true, noAtrFallback: false, liveTrailingStop: 105, hardStopPrice: 115 });
		expect(note).toContain('GTC buy-stop');
		expect(note).toContain('only moves down');
	});
	it('explains a broker stop left tighter than both levels', () => {
		const note = brokerStopNote({ ...ttmi, brokerStopPrice: 55 });
		expect(note).toContain('never loosened');
		expect(note).not.toContain('sits at the hard stop');
	});
	it('still says hard stop when the broker holds it (to the cent)', () => {
		expect(brokerStopNote({ ...ttmi, brokerStopPrice: 47.18 })).toContain('sits at the hard stop');
	});
	it('names the fixed stop without ATR data', () => {
		expect(brokerStopNote({ ...ttmi, noAtrFallback: true })).toContain('fixed stop');
	});
});
