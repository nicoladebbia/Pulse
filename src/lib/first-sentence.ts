/** The first sentence of a text, for a card's teaser line, ending in one full stop. */
export function firstSentence(text: string): string {
	const first = text.trim().split(/[.!?]\s/)[0].replace(/[.!?]+$/, '');
	return first ? `${first}.` : '';
}
