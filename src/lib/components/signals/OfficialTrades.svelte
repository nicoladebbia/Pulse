<script lang="ts">
	// Trades the President and the government's top officials disclosed, one
	// report per block. Reading matter: no score or order uses it.
	import type { OfficialTrades } from '$lib/tauri/types';
	import { openExternal } from '$lib/tauri/shell';
	import { amountLabel, caveat, dayLabel, leading, personName, roleLabel, safeReportUrl, summary } from '$lib/official-trades';

	let { data, error = null }: { data: OfficialTrades | null; error?: string | null } = $props();

	const REPORTS = 4;
	const LINES = 4;
	let allReports = $state(false);
	let opened = $state<Record<string, boolean>>({});

	const filings = $derived(data?.filings ?? []);
	const shown = $derived(allReports ? filings : leading(filings, REPORTS));

	const SIDES: Record<string, { label: string; tone: string }> = {
		buy: { label: 'Bought', tone: 'text-emerald-400' },
		sell: { label: 'Sold', tone: 'text-rose-400' },
		exchange: { label: 'Exchanged', tone: 'text-text-secondary' },
	};
</script>

<div class="bg-bg-card border border-border rounded-xl p-4 mb-6" data-testid="official-trades">
	<div class="flex items-baseline justify-between gap-3 mb-1">
		<h2 class="text-xs font-semibold text-text uppercase tracking-wider">White House &amp; cabinet trades</h2>
		{#if data?.checked_at}<span class="text-[10px] text-text-muted shrink-0">checked {dayLabel(data.checked_at)}</span>{/if}
	</div>
	<p class="text-xs text-text-muted leading-relaxed">
		What the President and the government's top officials said they traded. Reports come out weeks or months after the trade.
		Pulse does not score or trade on them.
	</p>

	{#if error}
		<p class="mt-3 text-xs text-rose-400">Couldn't load these trades: {error}</p>
	{:else if data === null}
		<p class="mt-3 text-xs text-text-muted">Loading…</p>
	{:else if filings.length === 0}
		<p class="mt-3 text-xs text-text-muted">
			{data.checked_at ? `No report in the last ${data.window_days} days.` : 'Nothing read yet. The reports arrive with the next briefing run.'}
		</p>
	{:else}
		{#each shown as f (f.doc_id)}
			{@const url = safeReportUrl(f.url)}
			{@const open = opened[f.doc_id] ?? false}
			{@const note = caveat(f)}
			<div class="mt-3 pt-3 border-t border-border/50" data-report={f.doc_id}>
				<div class="flex items-baseline justify-between gap-3">
					<div class="min-w-0">
						<span class="text-sm font-semibold text-text">{personName(f.person)}</span>
						<span class="text-[11px] text-text-muted ml-1.5">{roleLabel(f)}</span>
					</div>
					<span class="text-[11px] text-text-muted shrink-0">published {dayLabel(f.posted)}</span>
				</div>
				<div class="flex items-baseline justify-between gap-3 mt-0.5">
					<span class="text-xs text-text-secondary">{summary(f)}</span>
					{#if url}
						<button onclick={() => openExternal(url)} class="text-[11px] text-blue-400 hover:text-blue-300 transition-colors shrink-0">Open report</button>
					{/if}
				</div>
				{#if f.shares.length > 0}
					<div class="mt-2 space-y-1">
						{#each open ? f.shares : f.shares.slice(0, LINES) as t}
							{@const side = SIDES[t.side] ?? { label: t.side, tone: 'text-text-secondary' }}
							<div class="flex items-baseline gap-2.5 text-[11px]">
								<span class="w-16 shrink-0 font-medium {side.tone}">{side.label}</span>
								<span class="w-14 shrink-0 font-mono font-semibold text-text">{t.ticker}</span>
								<span class="flex-1 min-w-0 truncate text-text-muted" title={t.description}>{t.description}</span>
								<span class="shrink-0 font-mono text-text-secondary">{amountLabel(t)}</span>
								<span class="w-20 shrink-0 text-right text-text-muted" title={t.trade_date ? 'Day of the trade' : 'The scan leaves more than one reading of the day'}>{dayLabel(t.trade_date)}</span>
							</div>
						{/each}
					</div>
					{#if f.shares.length > LINES}
						{@const all = f.shares.length < f.share_buys + f.share_sells ? `the ${f.shares.length} largest` : `all ${f.shares.length}`}
						<button
							onclick={() => (opened = { ...opened, [f.doc_id]: !open })}
							aria-expanded={open}
							class="mt-1.5 text-[11px] text-blue-400 hover:text-blue-300 transition-colors"
						>
							{open ? 'Show fewer' : `Show ${all} share trades`}
						</button>
					{/if}
				{/if}
				{#if note}<p class="mt-1.5 text-[10px] text-amber-400/80">{note}</p>{/if}
			</div>
		{/each}
		{#if filings.length > leading(filings, REPORTS).length}
			<button onclick={() => (allReports = !allReports)} aria-expanded={allReports} class="mt-3 pt-3 w-full text-left border-t border-border/50 text-[11px] text-blue-400 hover:text-blue-300 transition-colors">
				{allReports ? 'Show fewer reports' : `Show all ${filings.length} reports of the last ${data.window_days} days`}
			</button>
		{/if}
		<p class="mt-3 text-[10px] leading-relaxed text-text-muted">
			Source: U.S. Office of Government Ethics. A report gives a range, never the exact amount, and includes trades by a spouse,
			a dependent child or a manager acting for them. "Other trades" are
			bonds, funds, private holdings and names Pulse could not match to a listed company. Reports the office hands out only on request are not here.
		</p>
	{/if}
</div>
