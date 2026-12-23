// Words for the line-up panel of the briefing page (`get_line_ups`). Which stocks
// are listed is decided by the fetcher.
import type { LineUp } from '$lib/tauri/types';

/** $84.1M, $715k, $2.3B. */
export function dollars(amount: number): string {
	if (!Number.isFinite(amount) || amount <= 0) return '$0';
	if (amount >= 999_950_000) return `$${(amount / 1e9).toFixed(1).replace(/\.0$/, '')}B`;
	if (amount >= 999_500) return `$${(amount / 1e6).toFixed(1).replace(/\.0$/, '')}M`;
	if (amount >= 1_000) return `$${Math.round(amount / 1_000)}k`;
	return `$${Math.round(amount)}`;
}

/** The range on a House report: "$1k to $15k", "more than $50M". */
export function amountRange(low: number, high: number | null): string {
	if (high === low) return dollars(low);
	return high == null ? `more than ${dollars(low)}` : `${dollars(low)} to ${dollars(high)}`;
}

/** "Dec 15" from YYYY-MM-DD, as a calendar day (no time zone shift). */
export function shortDay(day: string): string {
	const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day ?? '');
	if (!m) return '';
	return new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
}

/** "Rep. Alex Example (CA99)"; a seat for a whole state is numbered 00. */
export function representative(name: string, district: string): string {
	const seat = district.replace(/00$/, '');
	return seat ? `Rep. ${name} (${seat})` : `Rep. ${name}`;
}

function others(n: number, one: string, many: string): string {
	return n > 0 ? ` and ${n} ${n === 1 ? one : many}` : '';
}

export interface Leg {
	title: string;
	headline: string;
	detail: string;
	/** Said when some did the opposite, so a purchase is not shown alone. */
	against: string;
	url: string | null;
	link: string;
}

/** The three records of a line-up, ready to print. */
export function legs(item: LineUp): Leg[] {
	const { insiders: i, politicians: p, contracts: c } = item;
	const role = i.role ? ` (${i.role})` : '';
	return [
		{
			title: 'Insiders bought',
			headline: dollars(i.dollars),
			detail: `${i.name}${role}${others(i.buyers - 1, 'other', 'others')}. ${i.buyers > 1 ? 'Last filed' : 'Filed'} ${shortDay(i.filed)}.`,
			against: i.sellers > 0 ? `${i.sellers} ${i.sellers === 1 ? 'insider' : 'insiders'} sold in the same time` : '',
			url: null,
			link: ''
		},
		{
			title: 'House member reported a buy',
			headline: amountRange(p.amount_low, p.amount_high),
			detail: `${representative(p.name, p.district)}${others(p.buyers - 1, 'other member', 'other members')}. Traded ${shortDay(p.traded)}, reported ${shortDay(p.filed)}.`,
			against: p.sellers > 0 ? `${p.sellers} ${p.sellers === 1 ? 'member' : 'members'} reported selling` : '',
			url: safeUrl(p.url),
			link: 'Open the report'
		},
		{
			title: c.count > 1 ? `${c.more ? 'At least ' : ''}${c.count} new federal contracts` : 'New federal contract',
			headline: `${dollars(c.dollars)}${c.count > 1 ? ' largest' : ''}`,
			detail: `${c.agency}, with ${c.recipient}. Signed ${shortDay(c.signed)}.`,
			against: '',
			url: safeUrl(c.url),
			link: 'Open the contract'
		}
	];
}

/** Only the two official sites are opened. */
export function safeUrl(url: string | null | undefined): string | null {
	if (!url) return null;
	const house = /^https:\/\/disclosures-clerk\.house\.gov\/public_disc\/ptr-pdfs\/\d{4}\/\d+\.pdf$/;
	const award = /^https:\/\/www\.usaspending\.gov\/award\/[A-Za-z0-9_-]+$/;
	return house.test(url) || award.test(url) ? url : null;
}
