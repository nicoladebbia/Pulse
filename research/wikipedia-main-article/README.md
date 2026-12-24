# Backtest: page views read from the company's own article (2026-12-23)

## Question
Pulse reads each company's Wikipedia page views. Until now it took the first guessed title that answered, which was often a redirect (`Amd`, `JPMorgan`), a disambiguation page (`Popular`) or another subject (`Adobe`, the building material). The views feed `search_trend`, a small part of the score (weight 0.0543) that also casts one of the two votes a convergence buy needs. Correcting the page therefore changes what Pulse buys. Does the correction make the buys worse?

This is a **do-no-harm** test of a data correction. It is not a search for an edge, and a pass is not evidence of one.

## Method (`replay.py`)
- Every stored `cross_signals` row from 2026-08-24 that is buy-grade, or could become so with any search value, is replayed. That is the period with today's weights and today's title rule. Only `search_trend`, and the one outlet Wikipedia adds to `source_diversity`, are swapped.
- The corrected value comes from the daily views of the article the new rule picks, cut off at what was known on each day, through the same formulas as the fetcher (7 days vs the days before, a story from a 20% change, the sum of 7 days of stories, `1 - exp(-x/50)`).
- The new rule: follow redirects, drop disambiguation pages and redirects into a section, and take the article only when Wikidata's CIK or ticker for it is the company's. An article with neither is taken only if it is a company's, and one that carries another company's is refused. Two names on one article give one story. No story while a page move lies in the 37-day window.
- A company is asked about on a day only when it is among the 300 most recently mentioned, as in the fetcher.
- Signals are counted as episodes: a ticker's buy-grade days with gaps of up to 10 calendar days are one signal, dated on its first day.
- Return: from the close of the next price bar to the close 10 bars later, minus the average of all stocks in `entity_prices` with a price of $5+ (there is no SPY in the table). Bars on weekends and market holidays are left out. Each return is capped at +/-50%.

## Pass mark (written before any return was looked at)
1. The replay reproduces the stored search value within 0.02 on at least 97% of the rows, and the stored buy-grade flag on at least 99%.
2. The corrected set has at least 10 episodes with a measured return. With fewer the test cannot judge, and that counts as a fail.
3. The corrected set's mean 10-day excess return is no more than 0.5 percentage points below the current set's.
4. The corrected set has at most 25% more episodes than the current set.

All four must hold. Otherwise the change is not made.

## Correction before any return was seen
The first run measured 0 of its episodes: the method asked for $10M+ traded, and `entity_prices` stores no volumes. It also stores rows for days the market was closed, which would have counted as bars. The volume filter was dropped and closed days are skipped. The pass mark above was not changed.

## Result: FAIL, the change was not made
| | episodes | measured | mean 10-day excess | beat the market |
|---|---|---|---|---|
| current pages | 69 | 58 | +2.33% (t 1.90) | 35 of 58 |
| corrected pages | 60 | 49 | +0.62% (t 0.37) | 28 of 49 |

Marks 1, 2 and 4 hold (98.8% and 100% reproduced, 49 measured, fewer episodes). Mark 3 does not: the corrected set is 1.71 points lower, and 0.5 was allowed. Full output: `result.txt`.

## Checked after the result (the verdict stands)
- **The two sets were not built the same way.** The current one uses the stored flags, the corrected one values rebuilt from daily views. A current set rebuilt from the stored stories gives 70 episodes, 59 measured, +1.91%. The gap is then 1.29 points instead of 1.71, still above 0.5. `PATH` (-22.8%) disappears as a difference: it was the rebuild, not the page.
- **Where the sets differ** (stored against corrected, by ticker and start date, so a shifted start counts twice): 27 episodes only in the current set, 18 only in the corrected one. The article really changed in 13 and 9 of them; 3 and 4 have the same article and differ by the rebuild or by a day; 11 of the 27 vanish because the new rule proves no article; 5 of the 18 had no page-view story before.
- **The new rule loses some right pages.** Among those 11 are pages that look right by their title (`Flywire`, `Snowflake`, `Weatherford International`) but are not proven by the identifiers it asks for. That is worth improving before another test.
- One episode weighs a lot: `GRABW`, a warrant, lost 47.9%. Without it the corrected mean is about +1.6%, 0.7 points below the stored set and 0.3 below the rebuilt one. It is not taken out: that would be moving the mark after the result.
- Neither set's result is statistically different from zero, and it covers four months. This does not show that wrong pages predict better; it shows that the correction could not be cleared as harmless.
- The pages read today are still wrong for some companies, so the figures on the cards stay wrong until the search signal is corrected or switched off.

`not-applied.patch` holds the drafted fix with its unit tests (`git apply` from the repo root). It compiled and passed them in a scratch copy; it was never run against the live sites.

## Run
`python3 replay.py names <db>`, then `views` and `moves` (they talk to different sites and can run side by side), then `run <db>`. Answers are cached in `cache/`, which is not committed. Standard library only.
