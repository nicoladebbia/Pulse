"""Ticker-match impact backtest: how the new matching changes signals and trades.

Why: `check.py` shows the new matcher books companies to the right ticker. This
shows what that does to what Pulse would buy: which buy-grade signals appear
or disappear, which real trades sat on a ticker the change touches, and how
the signals it removes or adds did afterwards.

How: two runs from the same copy of the database, identical except for the
ticker-matching code.
  A = the fetcher built from main before the change (old matching)
  B = the fetcher built with the change (new matching)
Each run: `backfill-tickers` (maps every entity under its rules; the daily run
does the same 200 at a time), then `backfill-signals` over WINDOW with
`--window-days 90` (the live value). Both use the same signal code, so every
difference comes from the ticker mapping. After each run `export` copies the
mapping and the window's cross-signal rows into a small results file, and the
database is restored. No orders, no network (the SEC list is the fetcher's
7-day cache), no AI calls.

WINDOW: 2026-07-01 .. 2026-12-08, --window-days 90.

Buy-grade = what the auto-trade entry query reads: a cross-signal row with
convergence_detected = 1, compound_score > 0.30 and a ticker (one per ticker
per day). Returns are 10 trading days from the day's close in `entity_prices`.
SPY is not in that table, so a signal's excess return is measured against the
average buy-grade signal of the same day in run A (the same yardstick the
learning report uses, "vs all buy-grade signals").

PASS MARK (fixed before either run's output was read):
  1. No mapping moves sideways inside one filer to its warrants, units or
     rights: no entity row and no canonical group whose ticker is X in A is on
     a different ticker Y in B where Y has the same CIK as X and Y is a
     5+-letter ticker ending in W, U or R ("ACGCU -> ACGCW", "EOSE -> EOSER").
  2. Small: the buy-grade (ticker, day) pairs that are in only one run are at
     most 5% of run A's buy-grade pairs. A targeted fix must not reshuffle the
     signal list. (At least 3 pairs are always allowed: the base is small.)
  3. Contained: at most 1% of run A's buy-grade pairs differ for a ticker the
     mapping change does not touch (a ticker is touched when it is the A or B
     ticker of an entity row or canonical group that differs between the runs);
     at least 1 pair is always allowed.
  4. Real trades kept: of the convergence trades Pulse made in WINDOW whose
     ticker was buy-grade in A on the entry day or the day before, at least 95%
     are still buy-grade in B on one of those days, or every lost one is on a
     ticker that one of its entities left in B (its signal leaned on a booking
     the change removes).
  5. Returns, only when the sample is big enough (n >= 20, else reported only):
     the removed signals must not clearly beat the rest (mean excess t <= 2),
     and the added signals must not clearly lag it (mean excess t >= -2).
Also reported, not marked: every trade (any trigger, any date) on a touched
ticker, and the news mentions of the last 30 days that change ticker (the
`news_surprise` event reads `entity_tickers`; news trades are off by default,
director buys key on the Form 4's own ticker).

Re-run (S = a scratch folder; DB = the database the fetcher may use):
  sqlite3 "$DB" ".backup $S/orig.db"
  git checkout main;   cargo build -p pulse-fetcher; cp <target>/debug/pulse-fetcher $S/fetcher-old
  git checkout <this>; cargo build -p pulse-fetcher; cp <target>/debug/pulse-fetcher $S/fetcher-new
  for v in old new:
    $S/fetcher-$v --mode backfill-tickers --db-path "$DB"
    $S/fetcher-$v --mode backfill-signals --start 2026-07-01 --end 2026-12-08 \
        --window-days 90 --db-path "$DB"
    python3 -I impact.py export "$DB" $S/$v.db 2026-07-01 2026-12-08
    sqlite3 "$DB" ".restore $S/orig.db"
  python3 -I impact.py compare $S/old.db $S/new.db $S/orig.db 2026-07-01 2026-12-08
(run with AUTO_TRADE_ENABLED=false EXIT_DRY_RUN=true; the modes place no orders.)
"""

import math
import sqlite3
import sys
from collections import defaultdict
from datetime import date, timedelta

HORIZON = 10  # trading days
MIN_N = 20


def export(db_path, out_path, start, end):
    db = sqlite3.connect(db_path)
    db.execute("ATTACH ? AS out", (out_path,))
    db.executescript(
        """
        DROP TABLE IF EXISTS out.et; DROP TABLE IF EXISTS out.canon; DROP TABLE IF EXISTS out.xs;
        CREATE TABLE out.et AS
          SELECT et.entity_id, e.name, et.ticker, et.cik, et.confidence
          FROM entity_tickers et JOIN entities e ON e.id = et.entity_id;
        CREATE TABLE out.canon AS SELECT id, ticker FROM entity_canonical;
        """
    )
    db.execute(
        "CREATE TABLE out.xs AS SELECT entity_id, ticker, date(computed_at) AS day,"
        " compound_score AS score, convergence_detected AS conv FROM cross_signals"
        " WHERE date(computed_at) BETWEEN ? AND ?",
        (start, end),
    )
    db.commit()
    db.close()


def load(path):
    db = sqlite3.connect(path)
    et = {
        r[0]: r[1:]
        for r in db.execute("SELECT entity_id, name, ticker, cik, confidence FROM et")
    }
    canon = {r[0]: r[1] for r in db.execute("SELECT id, ticker FROM canon")}
    grade = set(
        db.execute(
            "SELECT DISTINCT ticker, day FROM xs WHERE conv = 1 AND score > 0.3 AND ticker IS NOT NULL"
        )
    )
    db.close()
    return et, canon, grade


def ncik(c):
    return (c or "").lstrip("0")


def sideways(old, new, cik_of):
    """Old -> new inside one filer, onto its warrants, units or rights."""
    if not old or not new or old == new:
        return False
    c_old, c_new = cik_of.get(old), cik_of.get(new)
    return bool(c_old) and c_old == c_new and len(new) >= 5 and new[-1] in "WUR"


def mean_t(xs):
    n = len(xs)
    if n < 2:
        return (xs[0] if xs else float("nan")), float("nan"), n
    m = sum(xs) / n
    sd = math.sqrt(sum((x - m) ** 2 for x in xs) / (n - 1))
    return m, (m / (sd / math.sqrt(n)) if sd > 0 else float("nan")), n


def forward_returns(orig, tickers):
    """(ticker, day) -> 10-trading-day return from the first close on/after day."""
    closes = defaultdict(list)
    q = ",".join("?" * len(tickers))
    for t, d, c in orig.execute(
        f"SELECT ticker, date, close FROM entity_prices WHERE ticker IN ({q}) AND close > 0 ORDER BY ticker, date",
        list(tickers),
    ):
        closes[t].append((d, c))

    def ret(t, day):
        rows = closes.get(t, [])
        i = next((k for k, (d, _) in enumerate(rows) if d >= day), None)
        if i is None or i + HORIZON >= len(rows):
            return None
        d0 = date.fromisoformat(rows[i][0])
        if (d0 - date.fromisoformat(day)).days > 4:
            return None
        return rows[i + HORIZON][1] / rows[i][1] - 1

    return ret


def compare(a_path, b_path, orig_path, start, end):
    a_et, a_canon, a_grade = load(a_path)
    b_et, b_canon, b_grade = load(b_path)
    orig = sqlite3.connect(orig_path)

    cik_of = {}
    for rows in (a_et, b_et):
        for _n, t, c, _f in rows.values():
            if t and ncik(c):
                cik_of.setdefault(t, ncik(c))

    # Mapping differences.
    changed = [e for e in a_et if e in b_et and a_et[e][1] != b_et[e][1]]
    removed = [e for e in a_et if e not in b_et]
    added = [e for e in b_et if e not in a_et]
    canon_changed = [g for g in a_canon if a_canon[g] != b_canon.get(g)]
    touched = set()
    for e in changed + removed + added:
        touched.update(
            x
            for x in ((a_et.get(e) or (None,) * 4)[1], (b_et.get(e) or (None,) * 4)[1])
            if x
        )
    for g in canon_changed:
        touched.update(x for x in (a_canon[g], b_canon.get(g)) if x)

    side_rows = [
        (a_et[e][0], a_et[e][1], b_et[e][1])
        for e in changed
        if sideways(a_et[e][1], b_et[e][1], cik_of)
    ]
    side_groups = [
        (g, a_canon[g], b_canon.get(g))
        for g in canon_changed
        if sideways(a_canon[g], b_canon.get(g), cik_of)
    ]

    only_a, only_b = a_grade - b_grade, b_grade - a_grade
    diff = only_a | only_b
    unexplained = [p for p in diff if p[0] not in touched]
    base = max(len(a_grade), 1)

    # Real convergence trades in the window.
    trades = orig.execute(
        "SELECT id, ticker, substr(entry_date, 1, 10), pnl_pct, status FROM paper_trades"
        " WHERE entry_trigger = 'convergence' AND substr(entry_date, 1, 10) BETWEEN ? AND ?",
        (start, end),
    ).fetchall()

    def graded(grade, t, d):
        prev = (date.fromisoformat(d) - timedelta(days=1)).isoformat()
        return (t, d) in grade or (t, prev) in grade

    in_a = [t for t in trades if graded(a_grade, t[1], t[2])]
    lost = [t for t in in_a if not graded(b_grade, t[1], t[2])]
    kept_pct = 100.0 * (len(in_a) - len(lost)) / max(len(in_a), 1)

    # Every trade on a touched ticker.
    exposed = []
    if touched:
        q = ",".join("?" * len(touched))
        exposed = orig.execute(
            f"SELECT id, ticker, substr(entry_date, 1, 10), entry_trigger, status, pnl_pct FROM paper_trades"
            f" WHERE ticker IN ({q}) ORDER BY entry_date",
            sorted(touched),
        ).fetchall()

    # News mentions of the last 30 days that change ticker.
    moved_ids = changed + removed + added
    mention_moves = defaultdict(int)
    if moved_ids:
        since = (date.fromisoformat(end) - timedelta(days=30)).isoformat()
        q = ",".join("?" * len(moved_ids))
        for e, n in orig.execute(
            f"SELECT em.entity_id, COUNT(*) FROM entity_mentions em JOIN stories s ON s.id = em.story_id"
            f" WHERE s.source_type = 'news' AND em.mentioned_at >= ? AND em.entity_id IN ({q})"
            f" GROUP BY em.entity_id",
            [since] + moved_ids,
        ):
            old = (a_et.get(e) or (None,) * 4)[1] or "-"
            new = (b_et.get(e) or (None,) * 4)[1] or "-"
            mention_moves[(old, new)] += n

    # Returns: excess vs the same day's average buy-grade signal in A.
    ret = forward_returns(orig, {t for t, _ in a_grade | b_grade})
    by_day = defaultdict(list)
    for t, d in a_grade:
        r = ret(t, d)
        if r is not None:
            by_day[d].append(r)
    day_avg = {d: sum(v) / len(v) for d, v in by_day.items()}

    def excess(pairs):
        out = []
        for t, d in pairs:
            r = ret(t, d)
            if r is not None and d in day_avg:
                out.append(r - day_avg[d])
        return out

    rm, rt, rn = mean_t(excess(only_a))
    am, at, an = mean_t(excess(only_b))

    m1 = not side_rows and not side_groups
    m2 = len(diff) <= max(0.05 * base, 3)
    m3 = len(unexplained) <= max(0.01 * base, 1)
    left = {a_et[e][1] for e in changed + removed}
    m4 = kept_pct >= 95.0 or all(t[1] in left for t in lost)
    m5 = (rn < MIN_N or not (rt > 2)) and (an < MIN_N or not (at < -2))

    pct = lambda x: f"{100.0 * x / base:.2f}%"  # noqa: E731
    print(f"window {start} .. {end}")
    print(
        f"mapping: {len(a_et)} rows (A) vs {len(b_et)} (B); ticker changed {len(changed)},"
        f" only in A {len(removed)}, only in B {len(added)}; groups changed {len(canon_changed)}"
    )
    print(f"tickers touched: {len(touched)}")
    print(
        f"1. sideways moves to warrants/units/rights: rows {len(side_rows)}, groups {len(side_groups)}"
        f"  {'ok' if m1 else 'FAIL'}"
    )
    for x in (side_rows + side_groups)[:10]:
        print("   ", x)
    print(
        f"2. buy-grade pairs: A {len(a_grade)}, B {len(b_grade)}; only A {len(only_a)}, only B {len(only_b)}"
        f" = {pct(len(diff))} (mark <= 5%)  {'ok' if m2 else 'FAIL'}"
    )
    print(
        f"3. differing pairs on untouched tickers: {len(unexplained)} = {pct(len(unexplained))}"
        f" (mark <= 1%)  {'ok' if m3 else 'FAIL'}"
    )
    for p in sorted(unexplained)[:10]:
        print("   ", p)
    print(
        f"4. window convergence trades: {len(trades)}; buy-grade in A {len(in_a)}; lost in B {len(lost)};"
        f" kept {kept_pct:.1f}% (mark >= 95%)  {'ok' if m4 else 'FAIL'}"
    )
    for t in lost:
        print("    lost:", t)
    fmt = lambda m, t, n: f"n={n} mean {m * 100:+.2f} pts t={t:.2f}" if n else "n=0"  # noqa: E731
    print(
        f"5. 10-day excess vs same-day buy-grade average: removed {fmt(rm, rt, rn)};"
        f" added {fmt(am, at, an)} (gates only at n >= {MIN_N})  {'ok' if m5 else 'FAIL'}"
    )
    print("removed buy-grade signals (ticker: days):")
    for t, ds in sorted(group(only_a).items()):
        print(f"    {t}: {len(ds)} days, {ds[0]} .. {ds[-1]}")
    print("added buy-grade signals (ticker: days):")
    for t, ds in sorted(group(only_b).items()):
        print(f"    {t}: {len(ds)} days, {ds[0]} .. {ds[-1]}")
    print(f"trades on a touched ticker (any trigger, any date): {len(exposed)}")
    for x in exposed:
        print("   ", x)
    print("news mentions (last 30 days) changing ticker, old -> new:")
    for (o, n), c in sorted(mention_moves.items(), key=lambda kv: -kv[1])[:20]:
        print(f"    {o} -> {n}: {c}")
    print("mapping changes (first 30):")
    for e in changed[:30]:
        print(f"    {a_et[e][0]!r}: {a_et[e][1]} -> {b_et[e][1]}")
    ok = m1 and m2 and m3 and m4 and m5
    print("PASS" if ok else "FAIL")
    return ok


def group(pairs):
    out = defaultdict(list)
    for t, d in pairs:
        out[t].append(d)
    return {t: sorted(ds) for t, ds in out.items()}


def main():
    if sys.argv[1] == "export":
        export(*sys.argv[2:6])
        return
    sys.exit(0 if compare(*sys.argv[2:7]) else 1)


if __name__ == "__main__":
    main()
