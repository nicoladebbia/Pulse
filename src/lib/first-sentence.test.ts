import { describe, expect, it } from 'vitest';
import { firstSentence } from './first-sentence';

describe('firstSentence', () => {
	it('ends a text of one sentence in a single full stop', () => {
		expect(firstSentence('Museums fear cuts.')).toBe('Museums fear cuts.');
		expect(firstSentence('Museums fear cuts')).toBe('Museums fear cuts.');
	});
	it('keeps only the first of several', () => {
		expect(firstSentence('It costs 13.5 billion. More later.')).toBe('It costs 13.5 billion.');
	});
	it('gives nothing for an empty text', () => {
		expect(firstSentence('')).toBe('');
	});
});
