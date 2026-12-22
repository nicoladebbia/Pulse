import type { BriefingWithStories, Story, Briefing, BriefingConnection, FreedomsBriefing, FreedomStory, ProjectIdea, Prediction, PredictionStats, CalibrationStats, UsageStats, IdeaStreamEvent, TavilyQuota, TrendThread, TrendDossier, ResearchPaperRow, ResearchStats, ResearchPaperDetail, ProposalBacktest, BacktestRun, BacktestRange, CalendarData, RiskReport, PredictionMarkets, OfficialTrades } from './types';

const today = new Date().toISOString().slice(0, 10);

const mockStories: Story[] = [
	{
		id: 1, briefing_id: 1, sector: 'ai',
		headline: 'OpenAI Launches GPT-5 with Real-Time Reasoning',
		summary: 'OpenAI unveiled GPT-5, featuring a new architecture that enables real-time multi-step reasoning. The model demonstrates significant improvements in mathematical proof generation and code synthesis.',
		key_facts: ['GPT-5 uses a hybrid reasoning architecture', 'Benchmarks show 40% improvement over GPT-4 on MATH dataset', 'Available to Plus subscribers immediately'],
		why_it_matters: 'This sets a new bar for foundation models and will pressure competitors to accelerate their own reasoning capabilities.',
		what_to_watch: 'How quickly enterprises adopt GPT-5 for production workloads, and whether the reasoning gains hold up on real-world tasks.',
		importance_score: 9.2, relevance_score: 9.5, relevance_reason: 'Direct impact on AI development landscape',
		is_hero: true, display_order: 1,
		original_url: 'https://example.com/gpt5', source_name: 'TechCrunch',
		published_at: today, created_at: today,
		summary_depth: 'deep', source_type: 'news', financial_metadata: null,
		deep_summary: '**Background**: OpenAI has been racing to maintain its lead in the foundation model space since ChatGPT\'s breakout in late 2022. GPT-4, released in March 2023, set the benchmark for multimodal AI but faced increasing competition from Anthropic\'s Claude, Google\'s Gemini, and open-source models like Llama.\n\n**Key Players**: Sam Altman positioned GPT-5 as a "paradigm shift" in reasoning. Microsoft, as OpenAI\'s primary investor, gains immediate enterprise distribution advantages. Anthropic and Google are likely weeks away from counter-announcements.\n\n**Multiple Angles**: Enterprise users see the reasoning capability as a potential replacement for expensive human review processes. AI safety researchers have expressed concern about the model\'s ability to chain multi-step reasoning without oversight. Open-source advocates argue this widens the capability gap between proprietary and open models.\n\n**Implications**: For AI app builders, GPT-5\'s reasoning API opens new product categories — automated due diligence, real-time strategy analysis, and code architecture planning. The 40% MATH improvement suggests it could handle financial modeling tasks previously requiring specialized systems.\n\n**What Happens Next**: Expect Anthropic to accelerate Claude 4 release timeline. Enterprise adoption will hinge on pricing — if OpenAI maintains GPT-4 pricing levels, expect rapid migration within 90 days.',
	},
	{
		id: 2, briefing_id: 1, sector: 'tech',
		headline: 'Apple Acquires Robotics Startup for $2B',
		summary: 'Apple has acquired a stealth robotics startup specializing in home automation hardware, signaling a push into consumer robotics beyond the Vision Pro ecosystem.',
		key_facts: ['Acquisition valued at $2 billion', 'Startup had 200 employees and 14 patents', 'Products expected to integrate with HomeKit'],
		why_it_matters: 'Apple entering robotics could reshape the smart home market and create a new hardware category.',
		what_to_watch: 'Whether Apple announces a consumer robot product at WWDC this year.',
		importance_score: 8.5, relevance_score: 8.0, relevance_reason: 'Major tech industry move',
		is_hero: false, display_order: 2,
		original_url: 'https://example.com/apple-robotics', source_name: 'Bloomberg',
		published_at: today, created_at: today,
		summary_depth: null, deep_summary: null, source_type: 'news', financial_metadata: null,
	},
	{
		id: 3, briefing_id: 1, sector: 'miami',
		headline: 'Miami Approves $500M Tech District Expansion',
		summary: 'The Miami city commission approved a $500M expansion of the Wynwood tech district, including new co-working spaces, a startup incubator, and transit improvements.',
		key_facts: ['$500M public-private investment', 'Expected to create 5,000 tech jobs by 2028', 'Includes affordable housing component'],
		why_it_matters: 'Solidifies Miami as a top-tier tech hub and could attract more venture capital to the region.',
		what_to_watch: 'Whether major tech companies announce Miami office expansions following this investment.',
		importance_score: 7.8, relevance_score: 8.5, relevance_reason: 'Local Miami tech ecosystem growth',
		is_hero: false, display_order: 3,
		original_url: 'https://example.com/miami-tech', source_name: 'Miami Herald',
		published_at: today, created_at: today,
		summary_depth: null, deep_summary: null, source_type: 'news', financial_metadata: null,
	},
	{
		id: 4, briefing_id: 1, sector: 'italy',
		headline: 'Italy Passes EU-Leading AI Regulation Framework',
		summary: 'The Italian parliament passed comprehensive AI regulation that goes beyond the EU AI Act, establishing a national AI safety board and mandatory impact assessments for high-risk systems.',
		key_facts: ['First EU nation to pass supplementary AI legislation', 'Creates a National AI Safety Board', 'Mandatory audits for public-sector AI'],
		why_it_matters: 'Italy is positioning itself as a leader in responsible AI governance within the EU.',
		what_to_watch: 'How Italian tech companies adapt and whether other EU nations follow suit.',
		importance_score: 7.5, relevance_score: 7.8, relevance_reason: 'Italian tech policy',
		is_hero: false, display_order: 4,
		original_url: 'https://example.com/italy-ai', source_name: 'Corriere della Sera',
		published_at: today, created_at: today,
		summary_depth: null, deep_summary: null, source_type: 'news', financial_metadata: null,
	},
	{
		id: 5, briefing_id: 1, sector: 'ai',
		headline: 'Anthropic Raises $5B Series E at $60B Valuation',
		summary: 'Anthropic closed a $5 billion Series E round, making it one of the largest private AI companies. The funding will accelerate Claude model development and enterprise infrastructure.',
		key_facts: ['$5B raised at $60B valuation', 'Led by a consortium of investors', 'Funds earmarked for compute and safety research'],
		why_it_matters: 'Signals continued investor confidence in frontier AI labs and the race for AGI capabilities.',
		what_to_watch: 'How Anthropic deploys this capital — more compute, more researchers, or new product lines.',
		importance_score: 8.8, relevance_score: 9.0, relevance_reason: 'AI industry funding landscape',
		is_hero: false, display_order: 5,
		original_url: 'https://example.com/anthropic', source_name: 'The Information',
		published_at: today, created_at: today,
		summary_depth: null, deep_summary: null, source_type: 'news', financial_metadata: null,
	},
	{
		id: 6, briefing_id: 1, sector: 'tech',
		headline: 'Rust Surpasses C++ in Developer Satisfaction Survey',
		summary: 'The annual Stack Overflow survey shows Rust as the most loved language for the eighth consecutive year, now also surpassing C++ in adoption for systems programming.',
		key_facts: ['Rust adoption up 35% year-over-year', '87% of Rust developers want to continue using it', 'Major companies migrating core infrastructure to Rust'],
		why_it_matters: 'The shift toward memory-safe languages is accelerating, with implications for security and performance across the industry.',
		what_to_watch: 'Whether the US government mandate for memory-safe languages drives further enterprise Rust adoption.',
		importance_score: 6.5, relevance_score: 7.0, relevance_reason: 'Relevant to Rust-based projects',
		is_hero: false, display_order: 6,
		original_url: 'https://example.com/rust', source_name: 'Stack Overflow Blog',
		published_at: today, created_at: today,
		summary_depth: null, deep_summary: null, source_type: 'news', financial_metadata: null,
	},
	{
		id: 7, briefing_id: 1, sector: 'miami',
		headline: 'South Florida Startup Raises $80M for Climate Tech',
		summary: 'A Coral Gables-based climate tech startup raised $80M to scale its ocean carbon capture technology, with plans to deploy off the coast of Miami-Dade.',
		key_facts: ['$80M Series B', 'Technology captures CO2 from seawater', 'First deployment planned for Biscayne Bay area'],
		why_it_matters: 'Climate tech investment in South Florida is growing, leveraging the region\'s unique vulnerability to climate change.',
		what_to_watch: 'Regulatory approval process and first deployment results.',
		importance_score: 6.8, relevance_score: 7.2, relevance_reason: 'South Florida climate tech',
		is_hero: false, display_order: 7,
		original_url: 'https://example.com/climate', source_name: 'South Florida Business Journal',
		published_at: today, created_at: today,
		summary_depth: null, deep_summary: null, source_type: 'news', financial_metadata: null,
	},
	// Bulk regulatory filings. Production ships 38-462 of these per day against a fixed
	// 120 news stories, all with importance pinned to 5 and no relevance score — the
	// shape that made the archive render 582 cards. Included here so the archive's
	// filings digest and the front page's exclusion of filings are exercisable in mock
	// mode; the proportions are scaled down but the ranking properties are identical.
	...[
		['SEC EDGAR 4', 'Form 4: Officer reports sale of 12,000 shares'],
		['SEC EDGAR 4', 'Form 4: Director reports acquisition of 3,500 shares'],
		['SEC EDGAR 4', 'Form 4: 10% owner reports disposition of 45,000 shares'],
		['SEC EDGAR 8-K', 'Form 8-K: Entry into a material definitive agreement'],
		['SEC EDGAR 8-K', 'Form 8-K: Results of operations and financial condition'],
		['SEC EDGAR 13F-HR', 'Form 13F-HR: Quarterly institutional holdings report'],
		['FEC', 'Committee reports $2.4M in receipts for the reporting period'],
		['FEC', 'Independent expenditure filed for a federal candidate'],
		['Senate LDA', 'Lobbying registration filed for a technology client'],
		['Federal Register', 'Notice of proposed rulemaking on data center emissions'],
		['USASpending', 'Contract award for cloud infrastructure modernization'],
		['Google Patents', 'Patent granted: distributed inference scheduling'],
		// One filer repeating one amendment under new accession numbers: the archive
		// digest folds these four into one line with a ×4 badge.
		...Array.from({ length: 4 }, () => ['SEC EDGAR', 'Riverside Holdings Partners filed 13F-HR/A with SEC']),
	].map(([source, headline], i): Story => ({
		id: 100 + i, briefing_id: 1, sector: 'finance',
		headline,
		summary: 'Filed disclosure. No editorial summary is generated for bulk filings.',
		key_facts: [],
		why_it_matters: '',
		what_to_watch: '',
		importance_score: 5, relevance_score: null, relevance_reason: null,
		is_hero: false, display_order: 100 + i,
		original_url: 'https://example.com/filing/' + (100 + i), source_name: source,
		published_at: today, created_at: today,
		summary_depth: null, deep_summary: null,
		source_type: 'financial', financial_metadata: null,
	})),
];

const mockBriefing: Briefing = {
	id: 1,
	date: today,
	// News only, matching migration 032 — filings are counted separately in the archive.
	story_count: mockStories.filter(s => s.source_type !== 'financial').length,
	ai_count: mockStories.filter(s => s.sector === 'ai').length,
	miami_count: mockStories.filter(s => s.sector === 'miami').length,
	italy_count: mockStories.filter(s => s.sector === 'italy').length,
	tech_count: mockStories.filter(s => s.sector === 'tech').length,
	status: 'complete',
	created_at: today,
	briefing_type: 'daily',
	executive_summary: 'AI dominates today\'s briefing with OpenAI\'s GPT-5 launch and Anthropic\'s massive fundraise signaling an acceleration in the frontier model race. Meanwhile, Miami continues to cement its tech hub status with a $500M district expansion, and Italy takes a leadership role in EU AI governance.',
	time_label: null,
	hero_headline: 'OpenAI Launches GPT-5 with Real-Time Reasoning',
};

const mockConnections: BriefingConnection[] = [
	{
		story_id_a: 1, headline_a: 'OpenAI Launches GPT-5 with Real-Time Reasoning', sector_a: 'ai',
		story_id_b: 5, headline_b: 'Anthropic Raises $5B Series E at $60B Valuation', sector_b: 'ai',
		connection_text: 'The AI arms race intensifies',
		insight_text: 'Both stories reflect the breakneck pace of frontier AI development. GPT-5\'s launch will pressure Anthropic to accelerate Claude releases, while Anthropic\'s fundraise ensures they have the capital to compete.',
	},
	{
		story_id_a: 4, headline_a: 'Italy Passes EU-Leading AI Regulation Framework', sector_a: 'italy',
		story_id_b: 1, headline_b: 'OpenAI Launches GPT-5 with Real-Time Reasoning', sector_b: 'ai',
		connection_text: 'Regulation meets capability',
		insight_text: 'Italy\'s new AI safety board will immediately face the challenge of evaluating GPT-5-class models, testing whether regulation can keep pace with rapid capability gains.',
	},
];

export const mockBriefingData: BriefingWithStories = {
	briefing: mockBriefing,
	stories: mockStories,
	hero_story: mockStories[0],
	connections: mockConnections,
};

// --- Archive mock data ---

function daysAgo(n: number): string {
	const d = new Date();
	d.setDate(d.getDate() - n);
	return d.toISOString().slice(0, 10);
}

const mockHeroHeadlines = [
	'OpenAI Launches GPT-5 with Real-Time Reasoning',
	'Miami Beach Approves $500M Tech District Expansion',
	'Italy Leads EU Push on AI Governance Framework',
	'Nvidia Unveils Next-Gen Consumer AI Hardware',
	'Anthropic Closes Record Funding Round',
];

// ~40 days of archive history so the timeline's month separators and
// incremental-reveal sentinel (15/day pages) are exercised in mock mode.
export const mockArchiveBriefings: Briefing[] = [
	mockBriefing,
	{ id: 2, date: daysAgo(1), story_count: 5, ai_count: 2, miami_count: 1, italy_count: 1, tech_count: 1, status: 'complete', created_at: daysAgo(1), briefing_type: 'daily', executive_summary: 'Yesterday\'s key developments.', time_label: null, hero_headline: null },
	{ id: 3, date: daysAgo(1), story_count: 4, ai_count: 0, miami_count: 0, italy_count: 0, tech_count: 0, status: 'complete', created_at: daysAgo(1), briefing_type: 'freedoms', executive_summary: null, time_label: null, hero_headline: null },
	{ id: 4, date: daysAgo(2), story_count: 6, ai_count: 3, miami_count: 1, italy_count: 1, tech_count: 1, status: 'complete', created_at: daysAgo(2), briefing_type: 'daily', executive_summary: 'Two days ago highlights.', time_label: null, hero_headline: null },
	{ id: 5, date: daysAgo(3), story_count: 4, ai_count: 1, miami_count: 1, italy_count: 1, tech_count: 1, status: 'complete', created_at: daysAgo(3), briefing_type: 'daily', executive_summary: null, time_label: null, hero_headline: null },
	...Array.from({ length: 36 }, (_, i): Briefing => ({
		id: 100 + i,
		date: daysAgo(4 + i),
		story_count: 4 + ((i * 7) % 9),
		ai_count: 1 + (i % 3),
		miami_count: i % 2,
		italy_count: (i + 1) % 2,
		tech_count: 1,
		status: 'complete',
		created_at: daysAgo(4 + i),
		briefing_type: 'daily',
		executive_summary: i % 3 === 0 ? 'A steady day across sectors with incremental developments in AI infrastructure and local policy.' : null,
		time_label: null,
		hero_headline: mockHeroHeadlines[i % mockHeroHeadlines.length],
	})),
];

// --- Trends mock data ---

// Keyed by topic so an expand in mock mode returns THAT trend's dossier, not a
// single shared fixture that would hide a topic-plumbing bug.
export function mockTrendDossier(topic: string): TrendDossier {
	const seed = topic.length;
	return {
		topic,
		stories: Array.from({ length: 6 }, (_, i) => ({
			story_id: 1000 + seed * 10 + i,
			date: daysAgo(i * 2),
			headline: `${topic}: development ${i + 1} in the last month`,
			sector: (['ai', 'tech', 'miami', 'italy'] as const)[(seed + i) % 4],
			what_to_watch: i % 2 === 0 ? `Whether ${topic} sustains this pace into next quarter.` : null,
		})),
		predictions: [
			{ title: `${topic} keeps accelerating through Q4`, confidence: 0.62, status: 'active', predicted_timeframe: daysAgo(-45) },
			{ title: `${topic} plateaus before year end`, confidence: 0.31, status: 'invalidated', predicted_timeframe: daysAgo(30) },
		],
		related_entities: [
			{ name: 'OpenAI', strength: 8.2 },
			{ name: 'Microsoft', strength: 5.4 },
			{ name: 'Nvidia', strength: 3.1 },
		],
	};
}

export const mockTrends: TrendThread[] = [
	{
		id: 1, title: 'Anthropic', sector: 'ai', trajectory: 'dominant', acceleration: 2.5,
		mention_count: 29, days_active: 14, sparkline: [2, 3, 1, 2, 3, 2, 1, 3, 2, 2, 1, 3, 2, 2],
		points: [
			{ story_id: 1, date: daysAgo(0), headline: 'Claude gains computer control capability for task automation', significance: 8 },
			{ story_id: 2, date: daysAgo(1), headline: 'Anthropic leaks Claude Mythos with dramatically higher benchmarks', significance: 9 },
			{ story_id: 3, date: daysAgo(3), headline: 'Anthropic raises $5B Series E at $60B valuation', significance: 7 },
		],
		sentiment_avg: 0.65, related_entities: [{ name: 'OpenAI', strength: 8 }, { name: 'Google DeepMind', strength: 5 }, { name: 'Claude', strength: 4 }],
		sectors: ['ai', 'tech'], causal_consequence: 'GPU demand',
		prediction: { title: 'Claude will become the default coding assistant', confidence: 0.60 },
	},
	{
		id: 2, title: 'OpenAI', sector: 'ai', trajectory: 'hot', acceleration: 2.4,
		mention_count: 25, days_active: 14, sparkline: [1, 2, 3, 2, 1, 2, 2, 1, 3, 2, 1, 2, 1, 2],
		points: [
			{ story_id: 4, date: daysAgo(0), headline: 'OpenAI preps Operator agentic AI launch', significance: 8 },
			{ story_id: 5, date: daysAgo(2), headline: 'GPT-5 timeline confirmed for Q2 release', significance: 9 },
		],
		sentiment_avg: 0.35, related_entities: [{ name: 'Anthropic', strength: 8 }, { name: 'Microsoft', strength: 7 }],
		sectors: ['ai', 'tech', 'miami'], causal_consequence: 'AI regulation',
		prediction: null,
	},
	{
		id: 3, title: 'Giorgia Meloni', sector: 'italy', trajectory: 'rising', acceleration: 2.6,
		mention_count: 11, days_active: 9, sparkline: [0, 1, 0, 1, 2, 0, 1, 1, 0, 1, 1, 1, 1, 0],
		points: [
			{ story_id: 6, date: daysAgo(1), headline: 'Meloni pushes new AI governance framework in EU', significance: 6 },
			{ story_id: 7, date: daysAgo(4), headline: 'Italy-US tech partnership announced at bilateral summit', significance: 5 },
		],
		sentiment_avg: -0.15, related_entities: [{ name: 'EU', strength: 4 }],
		sectors: ['italy'], causal_consequence: null,
		prediction: null,
	},
	{
		id: 4, title: 'SpaceX', sector: 'tech', trajectory: 'rising', acceleration: 3.8,
		mention_count: 7, days_active: 7, sparkline: [0, 0, 1, 0, 1, 0, 0, 1, 1, 0, 1, 1, 0, 1],
		points: [
			{ story_id: 8, date: daysAgo(0), headline: 'SpaceX Starship completes first orbital refueling test', significance: 9 },
			{ story_id: 9, date: daysAgo(3), headline: 'SpaceX wins $3B NASA Artemis lunar cargo contract', significance: 7 },
		],
		sentiment_avg: 0.8, related_entities: [{ name: 'NASA', strength: 6 }, { name: 'Blue Origin', strength: 3 }],
		sectors: ['tech'], causal_consequence: 'Satellite internet',
		prediction: null,
	},
];

// --- Freedoms mock data ---

const makeFreedomStory = (id: number, freedom: string, headline: string, summary: string): FreedomStory => ({
	id, freedom, headline, summary,
	key_facts: ['Key insight about this topic', 'Supporting data point', 'Expert perspective'],
	why_it_matters: 'This development directly impacts your path to greater freedom.',
	what_to_watch: 'Monitor upcoming developments in this space over the next quarter.',
	importance_score: 7 + Math.random() * 2,
	is_hero: id % 4 === 0,
	original_url: 'https://example.com',
	source_name: 'Mock Source',
	published_at: today,
});

export const mockFreedomsBriefing: FreedomsBriefing = {
	date: today,
	summary: 'AI agents colonize the productivity stack while Europe standardizes the 4-day week, reshaping time and location freedom simultaneously.',
	time_stories: [
		makeFreedomStory(100, 'time', 'AI Agents Now Handle 60% of Routine Dev Tasks', 'New study shows AI coding assistants are dramatically reducing time spent on boilerplate and debugging.'),
		makeFreedomStory(101, 'time', 'The 4-Day Work Week Goes Mainstream in Europe', 'Following successful trials, three more EU countries announce nationwide 4-day week pilots.'),
	],
	wealth_stories: [
		makeFreedomStory(104, 'wealth', 'Micro-SaaS Founders Report Record Bootstrapped Revenue', 'The indie SaaS community reports a 40% increase in solo-founder revenue, driven by AI-assisted development.'),
		makeFreedomStory(105, 'wealth', 'New Tax-Advantaged Accounts for Digital Nomads', 'US introduces a new savings vehicle designed for location-independent workers.'),
	],
	location_stories: [
		makeFreedomStory(108, 'location', 'Portugal Launches Enhanced Digital Nomad Visa 2.0', 'Updated visa program offers faster processing, lower income thresholds, and a path to residency.'),
	],
	health_stories: [
		makeFreedomStory(112, 'health', 'Rapamycin Analog Shows Promise in Human Longevity Trial', 'First large-scale human trial of a rapamycin derivative shows 15% reduction in aging biomarkers.'),
		makeFreedomStory(113, 'health', 'Continuous Glucose Monitors for Non-Diabetics Go Mainstream', 'CGM adoption among healthy adults triples as metabolic health awareness grows.'),
	],
	whoop_stories: [
		makeFreedomStory(120, 'whoop', 'Whoop 5.0 Adds On-Device Blood Pressure Estimation', 'New strap firmware unlocks pulse-wave-derived blood pressure trends without an external cuff.'),
		makeFreedomStory(121, 'whoop', 'Whoop Coach Gets Multi-Day Recovery Forecasting', 'Whoop Coach now projects 7-day recovery trajectory based on training load and sleep debt.'),
	],
};

// --- Chat mock streaming ---

const mockChatResponse = `Here's what I found in your news archive:

## Key Developments

**AI & LLMs** are dominating today's cycle. OpenAI's GPT-5 launch represents a significant leap in reasoning capabilities, while Anthropic's $5B raise signals the AI arms race is far from over.

### Cross-Sector Connections

- The **Miami tech district expansion** could attract more AI startups to South Florida
- Italy's **AI regulation framework** will directly impact how GPT-5-class models are deployed in the EU

### What to Watch

1. Enterprise adoption rates for GPT-5
2. Whether Anthropic accelerates Claude releases in response
3. How Italy's safety board evaluates frontier models

[followup: "How does Italy's regulation compare to the EU AI Act?"]
[followup: "What's driving Miami's tech growth?"]`;

export function simulateChatStream(onEvent: (event: any) => void): Promise<void> {
	return new Promise((resolve) => {
		const words = mockChatResponse.split(' ');
		let i = 0;
		const interval = setInterval(() => {
			if (i < words.length) {
				const chunk = words[i] + (i < words.length - 1 ? ' ' : '');
				onEvent({ event: 'Delta', data: { text: chunk } });
				i++;
			} else {
				clearInterval(interval);
				onEvent({
					event: 'Complete',
					data: {
						message: mockChatResponse.replace(/\[followup:.*?\]/g, '').replace(/\[story:\d+\]/g, '').trim(),
						source_story_ids: [1, 4, 5],
						suggested_followups: [
							"How does Italy's regulation compare to the EU AI Act?",
							"What's driving Miami's tech growth?",
						],
						thread_topic: 'general',
						thread_title: 'News Archive Overview',
						proactive_connections: [],
					},
				});
				resolve();
			}
		}, 30);
	});
}

// --- Fetch progress mock ---

const mockStages = [
	{ stage: 'collecting', stage_label: 'Collecting sources', percent: 3, detail: null },
	{ stage: 'deduplicating', stage_label: 'Deduplicating articles', percent: 7, detail: '847 → 156 articles' },
	{ stage: 'summarizing', stage_label: 'Summarizing stories', percent: 15, detail: 'Batch 2/15 (20 done)' },
	{ stage: 'summarizing', stage_label: 'Summarizing stories', percent: 28, detail: 'Batch 6/15 (60 done)' },
	{ stage: 'summarizing', stage_label: 'Summarizing stories', percent: 42, detail: 'Batch 10/15 (100 done)' },
	{ stage: 'analyzing', stage_label: 'Cross-sector analysis', percent: 55, detail: null },
	{ stage: 'executive_summary', stage_label: 'Executive summary', percent: 65, detail: null },
	{ stage: 'contextual', stage_label: 'Contextual prefixes', percent: 72, detail: null },
	{ stage: 'embeddings', stage_label: 'Generating embeddings', percent: 78, detail: null },
	{ stage: 'writing_db', stage_label: 'Writing to database', percent: 82, detail: null },
	{ stage: 'entities', stage_label: 'Extracting entities', percent: 90, detail: 'Batch 3/6' },
	{ stage: 'complete', stage_label: 'Complete', percent: 100, detail: null },
];

let mockFetchStageIdx = 0;
let mockFetchStartTime = 0;

export function startMockFetch() {
	mockFetchStageIdx = 0;
	mockFetchStartTime = Date.now();
}

export function getMockFetchStatus(): { running: boolean; stage: string | null; stage_label: string | null; percent: number | null; detail: string | null; elapsed_secs: number | null; eta_secs: number | null } {
	if (mockFetchStageIdx >= mockStages.length) {
		return { running: false, stage: null, stage_label: null, percent: null, detail: null, elapsed_secs: null, eta_secs: null };
	}

	const s = mockStages[mockFetchStageIdx];
	const elapsed = Math.floor((Date.now() - mockFetchStartTime) / 1000);
	const eta = s.percent > 0 ? Math.max(0, Math.floor(elapsed / (s.percent / 100) - elapsed)) : null;
	mockFetchStageIdx++;

	if (s.stage === 'complete') {
		return { running: false, stage: s.stage, stage_label: s.stage_label, percent: 100, detail: null, elapsed_secs: elapsed, eta_secs: 0 };
	}

	return { running: true, ...s, elapsed_secs: elapsed, eta_secs: eta };
}

export function isTauri(): boolean {
	return !!(window as any).__TAURI_INTERNALS__;
}

// === Mock Ideas ===

export const mockIdeas: ProjectIdea[] = [
	{
		id: 1, title: 'AI Code Review Bot for Shopify Apps',
		description: 'An automated code review tool that uses Claude to analyze Shopify app submissions for common pitfalls, security issues, and performance problems.',
		why_now: 'With Shopify\'s app ecosystem growing 30% YoY and AI code review becoming mainstream, there\'s a gap for Shopify-specific tooling.',
		competitors: [
			{ name: 'CodeRabbit', url: 'https://coderabbit.ai', weakness: 'Generic — no Shopify-specific checks' },
			{ name: 'Sourcery', url: 'https://sourcery.ai', weakness: 'Python-focused, doesn\'t support Liquid templates' },
		],
		differentiation: 'Deep Shopify API knowledge, Liquid template analysis, and integration with Shopify Partner Dashboard.',
		tech_stack: 'TypeScript, Claude API, GitHub Actions',
		difficulty: 'week', relevance_score: 0.9,
		source_story_ids: [1, 2],
		status: 'new', created_at: today,
	},
	{
		id: 2, title: 'Miami Real Estate AI Agent',
		description: 'A conversational AI that helps Miami homebuyers navigate the market using real-time MLS data, neighborhood analysis, and price prediction.',
		why_now: 'Miami real estate is booming with tech migration, but existing tools are outdated. AI agents are the new interface for complex data.',
		competitors: [
			{ name: 'Zillow', url: 'https://zillow.com', weakness: 'Generic national tool, weak on Miami micro-markets' },
		],
		differentiation: 'Hyper-local Miami knowledge, conversational interface, integrates neighborhood data (crime, schools, walkability).',
		tech_stack: 'Python, Claude API, React, MLS API',
		difficulty: 'month', relevance_score: 0.75,
		source_story_ids: [3, 4],
		status: 'new', created_at: today,
	},
	{
		id: 3, title: 'Serie A Stats Dashboard',
		description: 'A real-time Serie A analytics dashboard combining match data, player performance, and betting market signals.',
		why_now: 'Serie A is gaining global viewership and sports analytics tools are still dominated by EPL-focused products.',
		competitors: [],
		differentiation: 'Italian-language support, integration with local betting markets, and AI-generated match previews.',
		tech_stack: 'SvelteKit, Python, DuckDB',
		difficulty: 'weekend', relevance_score: 0.65,
		source_story_ids: [5],
		status: 'saved', created_at: daysAgo(2),
	},
];

export function simulateIdeaGeneration(onEvent: (event: IdeaStreamEvent) => void) {
	const stages = [
		{ stage: 'loading', detail: 'Loading recent stories...', delay: 500 },
		{ stage: 'generating', detail: 'Analyzing trends and generating project ideas...', delay: 2000 },
		{ stage: 'researching', detail: 'Researching competitors...', delay: 1500 },
		{ stage: 'saving', detail: 'Saving ideas...', delay: 300 },
	];

	let i = 0;
	const next = () => {
		if (i < stages.length) {
			onEvent({ event: 'Progress', data: stages[i] });
			const delay = stages[i].delay;
			i++;
			setTimeout(next, delay);
		} else {
			onEvent({ event: 'Complete', data: { ideas: mockIdeas.filter(id => id.status === 'new') } });
		}
	};
	next();
}

// === Mock Predictions ===

export const mockPredictions: Prediction[] = [
	{ id: 1, title: 'GPT-5 will surpass human performance on ARC-AGI', prediction: 'Within 6 months of release, GPT-5 will achieve >90% on ARC-AGI benchmark', confidence: 0.72, reasoning: 'Based on trajectory of improvements and OpenAI\'s focus on reasoning', evidence_types: ['signal', 'causal_chain'], evidence_story_ids: [1, 3], predicted_timeframe: '2026-09-01', sector: 'ai', status: 'active', probability_history: [0.55, 0.60, 0.65, 0.68, 0.72] },
	{ id: 2, title: 'Miami tech hub will attract 3 major AI companies', prediction: 'At least 3 AI companies valued >$1B will establish Miami offices', confidence: 0.65, reasoning: 'Tax incentives + growing talent pool + recent announcements', evidence_types: ['signal'], evidence_story_ids: [5], predicted_timeframe: '2026-12-31', sector: 'miami', status: 'active', probability_history: [0.50, 0.55, 0.60, 0.65] },
	{ id: 3, title: 'EU AI Act enforcement will cause compliance rush', prediction: 'Major SaaS companies will scramble to comply with EU AI Act by Q3 2026', confidence: 0.85, reasoning: 'Regulatory deadline approaching with most companies unprepared', evidence_types: ['pattern', 'signal'], evidence_story_ids: [2, 7], predicted_timeframe: '2026-08-01', sector: 'tech', status: 'active', probability_history: [0.70, 0.75, 0.80, 0.82, 0.85] },
	{ id: 4, title: 'Italy Serie A streaming deal will double in value', prediction: 'Next Serie A broadcast rights deal will exceed €2B', confidence: 0.55, reasoning: 'Growing international interest and streaming competition', evidence_types: ['signal'], evidence_story_ids: [8], predicted_timeframe: '2027-01-01', sector: 'italy', status: 'active', probability_history: [0.60, 0.58, 0.55] },
	{ id: 5, title: 'Claude will become the default coding assistant', prediction: 'Anthropic\'s Claude will surpass GitHub Copilot in developer adoption', confidence: 0.60, reasoning: 'Claude Code adoption rate and developer satisfaction metrics', evidence_types: ['causal_chain', 'pattern'], evidence_story_ids: [1, 4], predicted_timeframe: '2026-06-15', sector: 'ai', status: 'partially_validated', probability_history: [0.40, 0.45, 0.50, 0.55, 0.58, 0.60] },
	{ id: 6, title: 'Apple Vision Pro price drop', prediction: 'Apple will release a sub-$2000 Vision Pro variant', confidence: 0.78, reasoning: 'Supply chain leaks and competitive pressure from Meta Quest', evidence_types: ['signal'], evidence_story_ids: [6], predicted_timeframe: '2026-03-01', sector: 'tech', status: 'validated', probability_history: [0.65, 0.70, 0.75, 0.78] },
	{ id: 7, title: 'Crypto winter ends with ETF approvals', prediction: 'Bitcoin will reach new ATH following spot ETF approval wave', confidence: 0.70, reasoning: 'Institutional demand + regulatory clarity', evidence_types: ['pattern', 'signal'], evidence_story_ids: [9], predicted_timeframe: '2025-12-01', sector: 'tech', status: 'invalidated', probability_history: [0.80, 0.75, 0.70, 0.60, 0.50] },
	{ id: 8, title: 'Remote work mandate reversal in Big Tech', prediction: 'At least 2 FAANG companies will reverse RTO mandates', confidence: 0.40, reasoning: 'Employee pushback and productivity data', evidence_types: ['contrarian'], evidence_story_ids: [10], predicted_timeframe: '2026-01-01', sector: 'tech', status: 'expired', probability_history: [0.55, 0.50, 0.45, 0.40] },
	{ id: 9, title: 'Italian fintech regulation modernization', prediction: 'Italy will pass comprehensive fintech sandbox legislation', confidence: 0.50, reasoning: 'EU pressure and competition from other member states', evidence_types: ['pattern'], evidence_story_ids: [11], predicted_timeframe: '2026-07-01', sector: 'italy', status: 'active', probability_history: [0.50] },
];

export const mockPredictionStats: PredictionStats = {
	total: 10,
	active: 5,
	validated: 1,
	partially_validated: 1,
	invalidated: 1,
	expired: 1,
	needs_review: 1,
	accuracy_rate: 0.667,
	avg_brier_score: null,
};

export const mockCalibrationStats: CalibrationStats = {
	computed_at: '2026-04-21T12:00:00Z',
	total_resolved: 62,
	accuracy_overall: 0.58,
	avg_brier: 0.21,
	accuracy_by_confidence: {
		'50-60': { accuracy: 0.42, n: 12 },
		'60-70': { accuracy: 0.55, n: 18 },
		'70-80': { accuracy: 0.71, n: 14 },
		'80-90': { accuracy: 0.78, n: 9 },
	},
	accuracy_by_topic: {
		ai: { accuracy: 0.65, n: 22 },
		tech: { accuracy: 0.55, n: 15 },
		miami: { accuracy: 0.48, n: 8 },
	},
	accuracy_by_timeframe: {
		'7d': { accuracy: 0.72, n: 11 },
		'30d': { accuracy: 0.58, n: 27 },
		'90d': { accuracy: 0.44, n: 14 },
	},
	accuracy_by_source: {
		'Hacker News': { accuracy: 0.68, n: 19 },
		'Google News': { accuracy: 0.52, n: 23 },
	},
};

// === Mock Usage Stats ===

export const mockUsageStats: UsageStats = {
	period: 'last 7 days',
	total_cost_usd: 0.47,
	today_cost_usd: 0.08,
	total_input_tokens: 285000,
	total_output_tokens: 42000,
	total_calls: 188,
	by_provider: [
		{ provider: 'anthropic', model: 'claude-sonnet', total_input_tokens: 180000, total_output_tokens: 35000, total_cost_usd: 0.38, call_count: 23 },
		{ provider: 'groq', model: 'llama-3.3-70b', total_input_tokens: 85000, total_output_tokens: 5000, total_cost_usd: 0.05, call_count: 80 },
		{ provider: 'voyage', model: 'voyage-3-lite', total_input_tokens: 20000, total_output_tokens: 0, total_cost_usd: 0.0004, call_count: 80 },
		{ provider: 'tavily', model: 'search', total_input_tokens: 0, total_output_tokens: 0, total_cost_usd: 0, call_count: 5 },
	],
	daily: [
		{ date: '2026-04-17', cost: 0.08 },
		{ date: '2026-04-16', cost: 0.12 },
		{ date: '2026-04-15', cost: 0.09 },
	],
};

export const mockTavilyQuota: TavilyQuota = {
	used: 5,
	limit: 1000,
	remaining: 995,
	warning: null,
};

// === Mock Research (browser-only preview; the app reads the real tables) ===

export const mockResearchPapers: ResearchPaperRow[] = [
	{
		id: 1, arxiv_id: '2609.00001', title: 'Mock: Combining Alternative-Data Signals Under Sparse Evidence',
		authors: 'A. Author, B. Author', categories: 'q-fin.PM stat.ML', published_at: '2026-09-22T10:00:00Z',
		pages: 24, status: 'read', triage_score: 8, triage_reason: 'Directly about weighting multiple sparse signals.',
		component: 'weights', one_line: 'Shrinking signal weights toward equal weight beats fitted weights when each signal has few events.',
		proposal_count: 1, error: null
	},
	{
		id: 2, arxiv_id: '2609.00002', title: 'Mock: Option Pricing With Rough Volatility',
		authors: 'C. Author', categories: 'q-fin.CP', published_at: '2026-09-21T10:00:00Z',
		pages: 31, status: 'skipped', triage_score: 1, triage_reason: 'Option pricing; the system trades no options.',
		component: 'none', one_line: null, proposal_count: 0, error: null
	}
];

export const mockResearchStats: ResearchStats = {
	total: 2, read: 1, queued: 0, skipped: 1, proposals: 1, tested: 0, spent_today_usd: 0, spent_30d_usd: 0.27
};

export const mockResearchDetail: ResearchPaperDetail = {
	paper: mockResearchPapers[0],
	abstract_text: 'Mock abstract.',
	triage: { relevance: 8, component: 'weights', testable_here: true, data_feasible: true, reason: 'Mock.' },
	study: {
		one_line: 'Shrinking weights toward $1/N$ beats fitted weights when each signal has few events.',
		problem: 'Fitted combination weights overfit when every signal fires rarely.',
		method: 'Shrink the fitted weight vector $w$ toward equal weights with intensity $\\lambda$.',
		key_equations: [{ latex: 'w^{*} = (1-\\lambda)\\,\\hat{w} + \\lambda\\,\\tfrac{1}{N}\\mathbf{1}', meaning: 'Blend the estimated weights with equal weights.' }],
		data: 'Mock data description.',
		results: [{ claim: 'Out-of-sample Sharpe improves', number: '0.41 → 0.58', where: 'Table 3' }],
		robustness: 'Mock robustness.',
		critique: [{ issue: 'small_sample', detail: 'Only 9 years of data.', severity: 'medium' }],
		evidence_strength: 'moderate',
		transfers_to_pulse: 'Pulse fits no weights by regression, but calibration multiplies by hit rate on tiny samples — the same risk.',
		glossary: [{ term: 'Shrinkage', definition: 'Pulling an estimate toward a simple prior to cut variance.' }]
	},
	read_model: 'claude-opus-5', read_cost_usd: 0.21, read_at: '2026-09-23 09:00:00', text_source: 'html',
	proposals: [{
		id: 1, kind: 'param', component: 'weights', title: 'Move weights halfway to equal', rationale: 'Mock.',
		falsifier: 'Holdout Sharpe does not improve.', delta: { weights: [{ dimension: 'search_trend', weight: 0.25 }] },
		spec_md: null, status: 'proposed', result: null, tested_at: null
	}]
};

// Shape of a real what-if run on a DB copy (SL -6%, 2026-09-25); numbers rounded.
const mockArm = (trades: number, hit: number, ret: number, sharpe: number) => ({
	signals: 309, trades, open_at_end: 10, hit_rate: hit, avg_return_pct: ret / trades,
	total_return_pct: ret, max_drawdown_pct: 1.2, sharpe
});
export const mockProposalBacktest: ProposalBacktest = {
	result: {
		train_window: ['2026-05-03', '2026-08-13'],
		holdout_window: ['2026-08-14', '2026-09-24'],
		train: { baseline: mockArm(38, 34.2, 1.9, 0.41), variant: mockArm(44, 27.3, 1.1, 0.22) },
		holdout: { baseline: mockArm(12, 25.0, -0.6, -0.9), variant: mockArm(16, 18.75, -0.86, -1.48) },
		verdict: 'inconclusive',
		verdict_reason: 'holdout has 12 baseline and 16 variant closed trades; 20 each are needed before a difference means anything',
		fidelity: { rows_checked: 2583, rows_matched: 2583, ok: true },
		notes: []
	},
	hypotheses_tested: 1
};

// === Backtest page fixture ===
export const mockBacktestRange: BacktestRange = { first_signal_date: '2026-04-14', last_price_date: '2026-10-09', price_days: 125 };
export function buildMockBacktestRun(): BacktestRun {
	// Deterministic wiggle so screenshots are stable: bot ends ahead of SPY with a visible drawdown.
	const days: string[] = [];
	for (let d = new Date('2026-05-01T12:00:00Z'); days.length < 110; d.setDate(d.getDate() + 1)) {
		if (d.getDay() !== 0 && d.getDay() !== 6) days.push(d.toISOString().slice(0, 10));
	}
	let bot = 10000;
	let spy = 10000;
	const equity_curve = days.map((date, i) => {
		bot *= 1 + 0.0016 + Math.sin(i / 4.2) * 0.004 - (i > 60 && i < 75 ? 0.004 : 0);
		return { date, value: Math.round(bot * 100) / 100 };
	});
	const spy_curve = days.map((date, i) => {
		spy *= 1 + 0.0007 + Math.sin(i / 6.1) * 0.003;
		return { date, value: Math.round(spy * 100) / 100 };
	});
	const trade = (ticker: string, name: string, entry: string, exit: string, pnl: number, reason: string, score: number) => ({
		ticker, entity_name: name, entry_date: entry, entry_price: 100, exit_date: exit, exit_price: 100 * (1 + pnl / 100),
		pnl_pct: pnl, pnl_dollars: pnl * 5, holding_days: 21, exit_reason: reason, compound_score: score, signal_profile: '{}'
	});
	const last = equity_curve[equity_curve.length - 1].value;
	return {
		result: {
			config_summary: 'score>=0.4, ATR trail 3x / -15% hard stop, 10 positions, 5% size',
			total_signals: 309, tickers_signalled: 142, tickers_tradable: 118, trades_taken: 38, open_at_end: 6,
			trades_won: 21, trades_lost: 17, hit_rate: 55.3, avg_return_pct: 1.9, total_return_pct: (last / 10000 - 1) * 100,
			max_drawdown_pct: 6.4, sharpe_ratio: 1.12, avg_holding_days: 17.4, starting_equity: 10000, ending_equity: last,
			trades: [
				trade('NVDA', 'NVIDIA', '2026-05-12', '2026-06-09', 12.4, 'trailing_stop', 0.52),
				trade('TENB', 'Tenable Holdings', '2026-05-20', '2026-06-04', -6.1, 'stop_loss', 0.44),
				trade('ACN', 'Accenture', '2026-06-02', '2026-07-01', 8.7, 'max_hold', 0.47),
				trade('DDOG', 'Datadog', '2026-06-18', '2026-07-09', -3.2, 'trailing_stop', 0.41),
				trade('AMD', 'Advanced Micro Devices', '2026-07-07', '2026-08-04', 15.3, 'trailing_stop', 0.58)
			],
			equity_curve,
			monthly_returns: [
				{ month: '2026-05', pnl_dollars: 310, pnl_pct: 3.1, trade_count: 7 },
				{ month: '2026-06', pnl_dollars: 180, pnl_pct: 1.7, trade_count: 9 },
				{ month: '2026-07', pnl_dollars: -240, pnl_pct: -2.2, trade_count: 8 },
				{ month: '2026-08', pnl_dollars: 520, pnl_pct: 4.8, trade_count: 8 },
				{ month: '2026-09', pnl_dollars: 150, pnl_pct: 1.3, trade_count: 6 }
			]
		},
		spy_curve,
		spy_return_pct: (spy_curve[spy_curve.length - 1].value / 10000 - 1) * 100,
		spy_error: null
	};
}
// === Calendar fixture (dates are relative to the day the page opens) ===
function mockDay(offset: number): string {
	const d = new Date();
	d.setDate(d.getDate() + offset);
	return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}
const mockEarning = (ticker: string, name: string, offset: number, hour: string | null, eps: number | null, held = false, score: number | null = null, blackout = offset >= 0 && offset <= 3) => ({
	ticker, name, date: mockDay(offset), hour, eps_estimate: eps, revenue_estimate: eps == null ? null : eps * 5e9,
	days_until: offset, held, blackout, signal_score: score
});
export function buildMockCalendar(): CalendarData {
	return {
		today: mockDay(0), days: 30, has_earnings_data: true, earnings_updated_at: `${mockDay(0)} 06:12:00`,
		held_in_blackout: ['TENB'],
		earnings: [
			mockEarning('ACN', 'Accenture', -1, 'bmo', 2.78, true),
			mockEarning('TENB', 'Tenable Holdings', 2, 'amc', 0.31, true, 0.42),
			mockEarning('JPM', 'JPMorgan Chase', 3, 'bmo', 4.88, false, 0.27),
			mockEarning('NFLX', 'Netflix', 9, 'amc', 5.12, false),
			mockEarning('TSLA', 'Tesla', 11, 'amc', 0.58, false, 0.33),
			mockEarning('MSFT', 'Microsoft', 18, 'amc', 3.34, true),
			mockEarning('NVDA', 'NVIDIA', 19, 'amc', 1.08, false, 0.51),
			mockEarning('XOM', 'Exxon Mobil', 21, 'bmo', null, false)
		],
		macro_events: [
			{ date: mockDay(3), kind: 'cpi', title: 'Consumer prices (CPI)', time_et: '8:30 AM', note: null, days_until: 3 },
			{ date: mockDay(4), kind: 'ppi', title: 'Producer prices (PPI)', time_et: '8:30 AM', note: null, days_until: 4 },
			{ date: mockDay(17), kind: 'fomc', title: 'Fed interest-rate decision', time_et: '2:00 PM', note: 'Two-day meeting starting 2 days before', days_until: 17 },
			{ date: mockDay(26), kind: 'jobs', title: 'Jobs report', time_et: '8:30 AM', note: null, days_until: 26 }
		]
	};
}
// === Prediction markets fixture (read "today at 08:04") ===
const mockMarket = (market_id: string, topic: string, question: string, probability: number, change_1d: number | null, volume_24h: number, kind: string, slug: string | null) => ({
	market_id, topic, question, event_title: null, url: slug ? `https://polymarket.com/event/${slug}` : null,
	probability, change_1d, change_1w: null, volume_24h, end_date: null, kind
});
export function buildMockPredictionMarkets(): PredictionMarkets {
	return {
		day: mockDay(0), fetched_at: `${mockDay(0)}T08:04:00`, source: 'polymarket',
		markets: [
			mockMarket('m1', 'geopolitics', 'Will there be 2 US aircraft carriers in CENTCOM on November 30?', 0.97, 0.69, 19359, 'mover', 'us-aircraft-carriers-in-centcom'),
			mockMarket('m2', 'ai', "Will the lab's IPO valuation be between $1.25T and $1.50T?", 0.07, -0.493, 109625, 'mover', 'ipo-valuation'),
			mockMarket('m3', 'economy', 'Will the Fed raise interest rates by 50+ bps after the December meeting?', 0.12, 0.06, 500692, 'mover', 'fed-decision-in-december'),
			mockMarket('a1', 'economy', 'Will the Fed raise interest rates by 25 bps after the December meeting?', 0.915, -0.02, 504231, 'active', 'fed-decision-in-december'),
			mockMarket('a2', 'geopolitics', 'Israel x Iran ceasefire continues through December 31?', 0.655, -0.02, 187267, 'active', 'israel-x-iran-ceasefire'),
			mockMarket('a3', 'politics', 'Will Marine Le Pen win the 2027 French presidential election?', 0.458, -0.036, 171666, 'active', 'next-french-presidential-election'),
			mockMarket('a4', 'tech', 'Will the chip maker name a new CEO by December 31?', 0.085, null, 1196452, 'active', null)
		]
	};
}
// === Officials' disclosed trades fixture: a scan, a printed report, one without shares, one that waits ===
const mockOfficialTrade = (ticker: string, description: string, side: string, trade_date: string | null, amount_low: number, amount_high: number | null) => ({
	ticker, description, side, trade_date, amount_low, amount_high
});
const mockOfficialFiling = (doc_id: string, person: string, title: string, agency: string | null, posted: string) => ({
	doc_id, person, title, agency, posted, url: `https://extapps2.oge.gov/201/Presiden.nsf/PAS+Index/${doc_id}/$FILE/report.pdf`,
	status: 'read', scanned: false, lines_unread: 0, trades: 0, share_buys: 0, share_sells: 0, shares: []
});
export function buildMockOfficialTrades(): OfficialTrades {
	return {
		window_days: 90, checked_at: `${mockDay(0)}T08:04:00`,
		filings: [
			{
				...mockOfficialFiling('A1', 'Doe, Jane', 'Chairman', 'Council of Economic Advisers', mockDay(-3)),
				trades: 3, share_sells: 2,
				shares: [
					mockOfficialTrade('XOM', 'Exxon Mobil Corp. (XOM)', 'sell', mockDay(-61), 100001, 250000),
					mockOfficialTrade('AAPL', 'Apple, Inc. (AAPL)', 'sell', mockDay(-61), 15001, 50000)
				]
			},
			{
				...mockOfficialFiling('B2', 'Roe, Richard J', 'President', 'White House Office', mockDay(-20)),
				status: 'partial', scanned: true, lines_unread: 43, trades: 711, share_buys: 5, share_sells: 1,
				shares: [
					mockOfficialTrade('HD', 'HOME DEPOT INC', 'sell', mockDay(-70), 1000001, 5000000),
					mockOfficialTrade('TJX', 'TJX COS INC', 'buy', mockDay(-75), 250001, 500000),
					mockOfficialTrade('FIS', 'FIDELITY NATIONAL INFORMATION SERVICES INC', 'buy', null, 15001, 50000),
					mockOfficialTrade('GLW', 'CORNING INC', 'buy', null, 15001, 50000),
					mockOfficialTrade('SHW', 'SHERWIN WILLIAMS CO', 'buy', mockDay(-80), 15001, 50000),
					mockOfficialTrade('AMGN', 'AMGEN INC', 'buy', mockDay(-80), 1001, 15000)
				]
			},
			{ ...mockOfficialFiling('C3', 'Poe, Mary', 'Secretary', 'Department of the Interior', mockDay(-26)), trades: 27 },
			{ ...mockOfficialFiling('D4', 'Loe, Sam', 'Governor & Chairman', 'Federal Reserve System', mockDay(-40)), status: 'pending' },
			{ ...mockOfficialFiling('E5', 'Roe, Richard J', 'President', 'White House Office', mockDay(-60)), status: 'unreadable', scanned: true }
		]
	};
}
// === Risk dashboard fixture ===
const mockDrawdownPoints = [100000, 102400, 104100, 101800, 99200, 103300, 107800, 106100, 108900, 105200, 104700, 109600].map(
	(equity, i, all) => {
		const peak = Math.max(...all.slice(0, i + 1));
		return { date: `2026-09-${String(i + 1).padStart(2, '0')}`, equity, drawdown_pct: (equity / peak - 1) * 100 };
	}
);
export const mockRiskReport: RiskReport = {
	equity: 109600, cash: 41200, long_value: 62300, short_value: 6100,
	gross_pct: 62.4, net_pct: 51.2, cash_pct: 37.6, position_count: 6, largest_position_pct: 14.2,
	positions: [
		{ symbol: 'NVDA', side: 'long', industry: 'Semiconductors', market_value: 15560, pct_of_equity: 14.2, unrealized_pl: 1820, stop_price: 118.4, stop_loss_dollars: 1190, beta: 1.74 },
		{ symbol: 'MSFT', side: 'long', industry: 'Technology', market_value: 12900, pct_of_equity: 11.8, unrealized_pl: 640, stop_price: 401.5, stop_loss_dollars: 980, beta: 1.08 },
		{ symbol: 'JPM', side: 'long', industry: 'Banking', market_value: 11300, pct_of_equity: 10.3, unrealized_pl: -210, stop_price: null, stop_loss_dollars: null, beta: 0.96 },
		{ symbol: 'XOM', side: 'long', industry: 'Oil & Gas', market_value: 9800, pct_of_equity: 8.9, unrealized_pl: 310, stop_price: 104.2, stop_loss_dollars: 640, beta: 0.71 },
		{ symbol: 'LLY', side: 'long', industry: 'Pharmaceuticals', market_value: 12740, pct_of_equity: 11.6, unrealized_pl: 905, stop_price: 755.0, stop_loss_dollars: 1010, beta: null },
		{ symbol: 'COIN', side: 'short', industry: 'Financial Services', market_value: -6100, pct_of_equity: 5.6, unrealized_pl: 240, stop_price: 262.0, stop_loss_dollars: 520, beta: 2.31 }
	],
	industries: [
		{ industry: 'Semiconductors', count: 1, long_value: 15560, short_value: 0, net_value: 15560, gross_pct: 14.2 },
		{ industry: 'Pharmaceuticals', count: 1, long_value: 12740, short_value: 0, net_value: 12740, gross_pct: 11.6 },
		{ industry: 'Technology', count: 1, long_value: 12900, short_value: 0, net_value: 12900, gross_pct: 11.8 },
		{ industry: 'Banking', count: 1, long_value: 11300, short_value: 0, net_value: 11300, gross_pct: 10.3 },
		{ industry: 'Oil & Gas', count: 1, long_value: 9800, short_value: 0, net_value: 9800, gross_pct: 8.9 },
		{ industry: 'Financial Services', count: 1, long_value: 0, short_value: 6100, net_value: -6100, gross_pct: 5.6 }
	],
	stop_loss_dollars: 4340, stop_loss_pct: 4.0, positions_without_stop: 1,
	beta_exposure_pct: 58.3, beta_coverage_pct: 80.5,
	stress: [
		{ label: 'S&P 500 -10%', spy_move_pct: -10, pnl_dollars: -6400, pnl_pct: -5.8 },
		{ label: 'S&P 500 -5%', spy_move_pct: -5, pnl_dollars: -3200, pnl_pct: -2.9 },
		{ label: 'S&P 500 +5%', spy_move_pct: 5, pnl_dollars: 3200, pnl_pct: 2.9 },
		{ label: 'S&P 500 +10%', spy_move_pct: 10, pnl_dollars: 6400, pnl_pct: 5.8 }
	],
	drawdown: { current_pct: 0, max_pct: -4.7, peak_equity: 109600, peak_date: '2026-09-12', points: mockDrawdownPoints },
	warnings: ['NVDA is 14% of the account', '1 position(s) have no stop at the broker', 'Market sensitivity measured for 81% of the book; the rest is assumed to move 1:1 with the S&P 500']
};
