<script lang="ts">
	import { currentBriefing, isLoading, activeSectors, expandedStoryId, getFilteredStories, getFeaturedFromList, getCompactFromList, isFiling, resolveExpandedStory, needsStoryFetch } from '$lib/stores/briefing';
	import { updateStoryList, focusedStoryId } from '$lib/stores/navigation';
	import BriefingSummary from '$lib/components/stories/BriefingSummary.svelte';
	import FeaturedCard from '$lib/components/stories/FeaturedCard.svelte';
	import CompactStoryRow from '$lib/components/stories/CompactStoryRow.svelte';
	import ConnectionInsight from '$lib/components/stories/ConnectionInsight.svelte';
	import LineUpsPanel from '$lib/components/stories/LineUpsPanel.svelte';
	import PredictionMarketsPanel from '$lib/components/stories/PredictionMarketsPanel.svelte';
	import StoryExpanded from '$lib/components/stories/StoryExpanded.svelte';
	import type { Story, StoryDetail, BriefingWithStories, StoryTrendBadge, PredictionMarkets, LineUps } from '$lib/tauri/types';
	import { isTauri, mockBriefingData, buildMockPredictionMarkets, buildMockLineUps } from '$lib/tauri/mock';
	import { getStoryTrendBadges, getTodayBriefing, safeInvoke } from '$lib/tauri/commands';
	import { isFetching, fetchDone } from '$lib/stores/fetch';
	import FetchTaskList from '$lib/components/FetchTaskList.svelte';

	let trendBadges = $state<Map<number, StoryTrendBadge>>(new Map());
	// What prediction markets say, read by the fetcher. An extra: without a recent
	// reading (or if the read fails) the panel is simply not there.
	let predictionMarkets = $state<PredictionMarkets | null>(null);
	// Stocks where three public records agree. Most days have none: no panel then.
	let lineUps = $state<LineUps | null>(null);

	// Filings are excluded from the front-page TIERS and count. Ranking already kept them
	// out of the top 15 on 129 of 130 days (relevance beats their hardcoded importance 5),
	// but they still inflated the "View all N stories" count with hundreds of SEC forms.
	// They stay reachable in the archive's filings digest.
	let sectorStories = $derived(getFilteredStories($currentBriefing, $activeSectors));
	let allStories = $derived(sectorStories.filter(s => !isFiling(s)));
	let featured = $derived(getFeaturedFromList(allStories, 3));
	let compact = $derived(getCompactFromList(allStories, 3, 12));
	let connections = $derived($currentBriefing?.connections ?? []);
	let executiveSummary = $derived($currentBriefing?.briefing.executive_summary ?? null);
	// The WHOLE briefing, not the visible tiers: Ask Pulse citations and Trends both do
	// `expandedStoryId.set(id); goto('/')`, and this is the only place that renders the
	// panel. Narrowing to `allStories` would blank any citation to a filing, and narrowing
	// to the sector filter blanks any citation to a deselected sector.
	let briefingStories = $derived($currentBriefing?.stories ?? []);

	// Ask Pulse answers from the whole corpus and Trends spans months, so most citations
	// point at a story that is NOT in today's briefing. Resolving against today alone made
	// every one of those clicks a silent no-op — the id was set, nothing matched, and the
	// front page simply re-rendered unchanged. Fall back to loading the story by id.
	// `get_story_detail` already reads the whole stories table, so no new command is needed;
	// StoryExpanded takes a Story and fetches its own entities.
	let fetchedStory = $state<Story | null>(null);
	// Remembered per id so a genuinely missing story reports itself once instead of
	// re-requesting forever.
	let missingStoryId = $state<number | null>(null);

	let expandedStory = $derived(
		resolveExpandedStory($expandedStoryId, briefingStories, fetchedStory)
	);
	let resolvingStory = $derived(
		needsStoryFetch($expandedStoryId, briefingStories, fetchedStory, missingStoryId)
	);

	$effect(() => {
		const wanted = $expandedStoryId;
		if (wanted === null) return;
		if (!needsStoryFetch(wanted, briefingStories, fetchedStory, missingStoryId)) return;
		if (!isTauri()) {
			missingStoryId = wanted;
			return;
		}
		// The id can change while a request is in flight (two citations clicked in a row);
		// a stale response must not overwrite the newer story.
		let cancelled = false;
		// StoryDetail is a Story plus sources and connections — the Rust struct flattens
		// it, so the payload is directly usable as the panel's `story` prop.
		safeInvoke<StoryDetail>('get_story_detail', { storyId: wanted }).then(detail => {
			if (cancelled) return;
			if (detail) fetchedStory = detail;
			else missingStoryId = wanted;
		});
		return () => { cancelled = true; };
	});
	let remainingCount = $derived(Math.max(0, allStories.length - 15));

	let loadError = $state<string | null>(null);
	let loaded = $state(false);
	function handleRefreshReload() {
		fetchDone.set(false);
		loadBriefing();
	}

	// Keep navigation store in sync with visible stories
	$effect(() => {
		updateStoryList(allStories);
	});

	$effect(() => {
		if (loaded) return;
		loaded = true;
		loadBriefing();
	});

	async function loadBriefing() {
		isLoading.set(true);
		loadError = null;

		try {
			if (!isTauri()) {
				currentBriefing.set(mockBriefingData);
				predictionMarkets = buildMockPredictionMarkets();
				lineUps = buildMockLineUps();
				return;
			}

			// Not awaited: the stories must not wait for it. safeInvoke never rejects.
			safeInvoke<PredictionMarkets | null>('get_prediction_markets').then(markets => {
				predictionMarkets = markets;
			});
			safeInvoke<LineUps | null>('get_line_ups').then(found => {
				lineUps = found;
			});

			const briefing = await Promise.race([
				// The throwing wrapper: a DB error must show the error + Retry, not "no briefing today"
				getTodayBriefing(),
				new Promise<null>((_, rej) => setTimeout(() => rej(new Error('Timed out loading briefing')), 10000))
			]);

			currentBriefing.set(briefing);

			// Load trend badges for stories
			if (briefing?.stories?.length) {
				const ids = briefing.stories.map(s => s.id);
				const badges = await safeInvoke<StoryTrendBadge[]>('get_story_trend_badges', { storyIds: ids }, []);
				const map = new Map<number, StoryTrendBadge>();
				for (const b of badges) map.set(b.story_id, b);
				trendBadges = map;
			}
		} catch (e: any) {
			loadError = String(e?.message ?? e);
		} finally {
			isLoading.set(false);
		}
	}

	function handleExpand(story: Story) {
		expandedStoryId.set(story.id);
	}

	function retry() {
		loadBriefing();
	}
</script>

{#if $expandedStoryId && expandedStory}
	<StoryExpanded story={expandedStory} onClose={() => expandedStoryId.set(null)} />
{:else if resolvingStory}
	<div class="flex items-center justify-center h-64">
		<div class="text-center">
			<div class="w-8 h-8 border-2 border-ai border-t-transparent rounded-full animate-spin mx-auto mb-4"></div>
			<p class="text-text-muted">Opening story...</p>
		</div>
	</div>
{:else if $expandedStoryId && missingStoryId === $expandedStoryId}
	<!-- A citation to a story that is no longer in the database. Saying so beats the old
	     behaviour, which was to render the front page as if nothing had been clicked. -->
	<div class="flex items-center justify-center h-64">
		<div class="text-center max-w-md">
			<div class="text-4xl mb-4">◌</div>
			<h2 class="text-xl font-semibold text-text mb-2">Story unavailable</h2>
			<p class="text-text-secondary text-sm leading-relaxed mb-4">
				This citation points to a story that is no longer in your database.
			</p>
			<button class="text-sm text-ai hover:underline" onclick={() => expandedStoryId.set(null)}>
				Back to briefing
			</button>
		</div>
	</div>
{:else if $isLoading}
	<div class="flex items-center justify-center h-64">
		<div class="text-center">
			<div class="w-8 h-8 border-2 border-ai border-t-transparent rounded-full animate-spin mx-auto mb-4"></div>
			<p class="text-text-muted">Loading your briefing...</p>
		</div>
	</div>
{:else if loadError}
	<div class="flex items-center justify-center h-64">
		<div class="text-center max-w-md">
			<div class="text-4xl mb-4">⚠</div>
			<h2 class="text-xl font-semibold text-text mb-2">Error Loading Briefing</h2>
			<p class="text-text-secondary text-sm leading-relaxed mb-4">{loadError}</p>
			<button class="text-sm text-ai hover:underline" onclick={retry}>Retry</button>
		</div>
	</div>
{:else if !$currentBriefing}
	<div class="flex items-center justify-center h-64">
		<div class="text-center max-w-md">
			<div class="text-4xl mb-4">◉</div>
			<h2 class="text-xl font-semibold text-text mb-2">No Briefing Yet</h2>
			<p class="text-text-secondary leading-relaxed">
				Your daily Pulse briefing hasn't been generated yet.
				It runs automatically at 8:00 AM and 9:00 PM, or you can trigger it manually.
			</p>
		</div>
	</div>
{:else if allStories.length === 0}
	<div class="flex items-center justify-center h-64">
		<div class="text-center max-w-md">
			<div class="text-4xl mb-4">◉</div>
			<h2 class="text-xl font-semibold text-text mb-2">No coverage today</h2>
			<p class="text-text-secondary leading-relaxed">
				{#if $activeSectors.length > 0}
					No stories found for the selected sectors. Try adding more sectors.
				{:else}
					No stories were curated for today's briefing.
				{/if}
			</p>
		</div>
	</div>
{:else}
	<div class="space-y-8 pt-2 max-w-4xl mx-auto">
		<!-- Staleness nudge -->
		{#if $fetchDone && !$isFetching}
			<div class="flex items-center justify-between bg-emerald-400/5 border border-emerald-400/20 rounded-xl px-4 py-3">
				<div class="flex items-center gap-3">
					<div class="w-2 h-2 rounded-full bg-emerald-400"></div>
					<p class="text-sm text-text-secondary">Briefing refreshed successfully.</p>
				</div>
				<button
					class="text-xs px-3 py-1.5 rounded-lg bg-ai/15 text-ai border border-ai/25 hover:bg-ai/25 transition-colors"
					onclick={handleRefreshReload}
				>
					Reload
				</button>
			</div>
		{:else if $isFetching}
			<div class="bg-bg-card border border-ai/20 rounded-xl px-4 py-4">
				<FetchTaskList />
			</div>
		{/if}

		<!-- TIER 1: Executive Summary -->
		<BriefingSummary summary={executiveSummary} briefing={$currentBriefing.briefing} />

		<!-- TIER 2: Featured Stories (top 3 by relevance) -->
		<div class="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
			{#each featured as story (story.id)}
				<FeaturedCard {story} onExpand={handleExpand} focused={story.id === $focusedStoryId} trendBadge={trendBadges.get(story.id)} />
			{/each}
		</div>

		<!-- Cross-Connections -->
		{#if connections.length > 0}
			<div class="space-y-3">
				{#each connections.slice(0, 3) as connection}
					<ConnectionInsight {connection} />
				{/each}
			</div>
		{/if}

		<!-- Stocks where insider, House and contract records line up -->
		{#if lineUps && lineUps.items.length > 0}
			<LineUpsPanel data={lineUps} />
		{/if}

		<!-- What prediction markets say -->
		{#if predictionMarkets && predictionMarkets.markets.length > 0}
			<PredictionMarketsPanel data={predictionMarkets} />
		{/if}

		<!-- TIER 3: Also Today -->
		{#if compact.length > 0}
			<div>
				<h3 class="text-xs font-semibold uppercase tracking-wider text-text-muted mb-3">Also Today</h3>
				<div class="bg-bg-card border border-border rounded-xl divide-y divide-border/50">
					{#each compact as story (story.id)}
						<CompactStoryRow {story} onExpand={handleExpand} focused={story.id === $focusedStoryId} trendBadge={trendBadges.get(story.id)} />
					{/each}
				</div>
				{#if remainingCount > 0}
					<a href="/archive?date=today" class="block text-center text-sm text-ai hover:underline mt-3 py-2">
						View all {allStories.length} stories in Archive
					</a>
				{/if}
			</div>
		{/if}
	</div>
{/if}
