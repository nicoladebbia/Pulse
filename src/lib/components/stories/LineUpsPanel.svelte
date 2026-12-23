<script lang="ts">
	import type { LineUps } from '$lib/tauri/types';
	import { openExternal } from '$lib/tauri/shell';
	import { legs } from '$lib/line-ups';

	let { data }: { data: LineUps } = $props();
</script>

<div data-testid="line-ups">
	<div class="flex items-baseline justify-between mb-3">
		<h3 class="text-xs font-semibold uppercase tracking-wider text-text-muted">Three Records Line Up</h3>
		<span class="text-[11px] text-text-muted">Last 90 days</span>
	</div>
	<div class="bg-bg-card border border-border rounded-xl divide-y divide-border/50">
		{#each data.items as item (item.ticker)}
			<section class="p-4" data-ticker={item.ticker}>
				<div class="flex items-baseline gap-2.5 mb-3">
					<span class="text-base font-semibold text-text">{item.ticker}</span>
					<span class="text-sm text-text-secondary truncate">{item.company}</span>
				</div>
				<div class="grid grid-cols-1 sm:grid-cols-3 gap-4">
					{#each legs(item) as leg (leg.title)}
						{@const url = leg.url}
						<div class="min-w-0">
							<p class="text-[11px] text-text-muted">{leg.title}</p>
							<p class="text-lg font-semibold text-text tabular-nums leading-snug">{leg.headline}</p>
							<p class="text-xs text-text-secondary leading-relaxed mt-1">{leg.detail}</p>
							{#if leg.against}
								<p class="text-xs text-amber-400/90 mt-1">{leg.against}</p>
							{/if}
							{#if url}
								<button class="text-xs text-ai hover:underline mt-1.5 cursor-pointer" onclick={() => openExternal(url)}>
									{leg.link}
								</button>
							{/if}
						</div>
					{/each}
				</div>
			</section>
		{/each}
		<p class="px-4 py-2.5 text-[11px] leading-relaxed text-text-muted">
			A House report can cover a spouse's or an adviser's trade and comes up to 45 days late. Senators and reports filed
			on paper are not covered. For insiders, Pulse reads the first trade on each form. Three records agreeing is a reason to look, not a tested signal; Pulse does not trade on it.
		</p>
	</div>
</div>
