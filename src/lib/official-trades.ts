// Labels for the officials' trades on the Signals page (`get_official_trades`).
import type { OfficialFiling, OfficialTrade } from '$lib/tauri/types';

/** "Trump, Donald J" as the list writes it, to "Donald J Trump". */
export function personName(listed: string): string {
	const [last, ...first] = listed.split(',').map((s) => s.trim());
	return first.length > 0 && first.join(' ') ? `${first.join(' ')} ${last}` : listed.trim();
}

/** What the person does: "Secretary, Department of the Interior". The President needs no agency. */
export function roleLabel(f: Pick<OfficialFiling, 'title' | 'agency'>): string {
	const plain = f.title === 'President' || f.title === 'Vice President';
	return f.agency && !plain ? `${f.title}, ${f.agency}` : f.title;
}

function dollars(n: number): string {
	// The form's ranges start one dollar above a round number: 1,001 is "$1k".
	if (n >= 1_000_000) return `$${Math.floor(n / 100_000) / 10}M`;
	return `$${Math.floor(n / 1_000)}k`;
}

/** The disclosed range, short: "$15k – $50k", "over $50M". The exact amount is never public. */
export function amountLabel(t: Pick<OfficialTrade, 'amount_low' | 'amount_high'>): string {
	return t.amount_high == null ? `over ${dollars(t.amount_low)}` : `${dollars(t.amount_low)} – ${dollars(t.amount_high)}`;
}

/** "Oct 7", with the year when it is not `now`'s. A missing or unreadable day is said, not hidden. */
export function dayLabel(day: string | null, now: Date = new Date()): string {
	const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(day ?? '');
	if (!m) return 'day unclear';
	const date = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
	const year = date.getFullYear() === now.getFullYear() ? undefined : 'numeric';
	return date.toLocaleDateString('en-US', { month: 'short', day: 'numeric', year });
}

const plural = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`;

/** One line on what the report holds: "2 buys and 14 sales of shares · 28 bonds, funds and other holdings". */
export function summary(f: OfficialFiling): string {
	if (f.status === 'pending') return 'Listed, not read yet';
	if (f.trades === 0) return 'Could not be read by the app. Open the report to see it.';
	const other = f.trades - f.share_buys - f.share_sells;
	const shares = [f.share_buys ? plural(f.share_buys, 'buy') : '', f.share_sells ? plural(f.share_sells, 'sale') : ''].filter(Boolean);
	const parts = [
		shares.length ? `${shares.join(' and ')} of shares` : '',
		other > 0 ? plural(other, 'other trade') + (shares.length ? '' : ' (bonds, funds, private holdings)') : '',
	];
	return parts.filter(Boolean).join(' · ');
}

/** What to know before trusting the lines, or an empty string. */
export function caveat(f: OfficialFiling): string {
	if (f.trades === 0) return '';
	const missed = f.lines_unread > 0 ? `${plural(f.lines_unread, 'line')} could not be read.` : '';
	return [f.scanned ? 'Read from a paper scan: some lines may be missing or misread.' : '', missed].filter(Boolean).join(' ');
}

/** The reports to show before "Show all": the President's newest first, then the newest of the others. */
export function leading(filings: OfficialFiling[], count: number): OfficialFiling[] {
	const president = filings.find((f) => f.title === 'President');
	if (!president) return filings.slice(0, count);
	return [president, ...filings.filter((f) => f.title !== 'President').slice(0, count - 1)];
}

/** Only the ethics office's own PDFs are opened. */
export function safeReportUrl(url: string): string | null {
	return /^https:\/\/extapps2\.oge\.gov\/201\/Presiden\.nsf\/[^\s"'<>]+\.pdf$/.test(url) ? url : null;
}
