"""Ticker-match check: does the fetcher book companies to the right ticker?

Why: SEC's own name for TBBK is just "Bancorp, Inc.", so the weakest name tier
(word "contains", confidence 0.6) booked every "<X> Bancorp, Inc." to TBBK,
even when the entity's own EDGAR name carried its real ticker ("(HBCP)") or its
own CIK. A wrong ticker means a filing or story counts toward the wrong
company's signals, so this is checked before the matching code changes.

How: on a copy of the database, snapshot `entity_tickers`, run the fetcher's
`backfill-tickers` mode on it (the same code path as the daily run, all
entities instead of 200), and compare before and after. No orders, no AI calls.

PASS MARK (fixed before the change was written):
  1. conflicts == 0 after, among the name-"contains" rows (confidence 0.6, the
     tier this change is about): no entity whose EDGAR name carries its own
     tickers "  (T1, T2)" or its own "(CIK n)" is mapped to a ticker outside
     that list and to a different CIK. A row counts only when its own CIK is
     known (in its name, or SEC lists one of its own tickers).
     Revised once, on the OLD code's numbers and before the new code ran: the
     first version counted every row (24 before), but 4 come from other
     sources this change does not touch (story metadata 1.0, 0.8), and 9 are
     the same company under another of its listings (units "ACGCU" of
     "(ACGC)") that the cached SEC list, which keeps one ticker per name,
     cannot link. Mark 2 and 3 are unchanged.
  2. kept >= 99%: of the entities that before the run were mapped to one of
     their OWN tickers, at least 99% still map to the same company (same CIK,
     or one of their own tickers).
  3. TBBK keeps no entity whose name is not The Bancorp's ("1864 Bancorp",
     "Home Bancorp", ... all gone from it).

Usage (the night team may run Pulse binaries only on its own database copy,
so the fetcher run happens between two calls of this script):
  python3 -I check.py snapshot <db> <before.json>
  (run the fetcher in backfill-tickers mode on <db>)
  python3 -I check.py compare <before.json> <db>
"""

import json
import os
import re
import sqlite3
import sys

OWN_TICKERS = re.compile(r"  \(([A-Z][A-Z0-9.\-]*(?:, [A-Z][A-Z0-9.\-]*)*)\)")
OWN_CIK = re.compile(r"\(CIK\s*0*(\d+)\)", re.I)


def snapshot(path):
    db = sqlite3.connect(path)
    rows = db.execute(
        "SELECT e.id, e.name, et.ticker, et.cik, et.confidence"
        " FROM entity_tickers et JOIN entities e ON e.id = et.entity_id"
    ).fetchall()
    db.close()
    return {r[0]: r[1:] for r in rows}


def own_ids(name):
    m = OWN_TICKERS.search(name)
    tickers = m.group(1).split(", ") if m else []
    c = OWN_CIK.search(name)
    return tickers, (c.group(1) if c else None)


def sec_ciks():
    """Ticker -> CIK from the SEC list the fetcher caches (same data it matches on)."""
    path = os.path.join(os.path.expanduser("~"), ".pulse", "sec_tickers.json")
    with open(path) as f:
        return {t: c for (t, c) in json.load(f).values()}


def conflicts(snap, ciks):
    """Mapped outside the entity's own tickers AND to a different CIK than its own.

    The entity's own CIK is the one in its name, else the CIK SEC gives any of
    its own tickers (a warrant "AACOW" of "(AACO, AACOU)" is the same company).
    """
    out = []
    for eid, (name, ticker, cik, conf) in snap.items():
        if conf != 0.6:
            continue
        tickers, own_cik = own_ids(name)
        if not tickers and not own_cik:
            continue
        own = {own_cik} if own_cik else {ciks[t] for t in tickers if t in ciks}
        if not own:
            continue
        cik_n = (cik or "").lstrip("0")
        if ticker in tickers or cik_n in own:
            continue
        out.append((eid, name, ticker))
    return out


def main():
    if sys.argv[1] == "snapshot":
        with open(sys.argv[3], "w") as f:
            json.dump({str(k): v for k, v in snapshot(sys.argv[2]).items()}, f)
        return
    with open(sys.argv[2]) as f:
        before = {int(k): tuple(v) for k, v in json.load(f).items()}
    after = snapshot(sys.argv[3])

    ciks = sec_ciks()
    c_before, c_after = conflicts(before, ciks), conflicts(after, ciks)
    agreeing = [eid for eid, (n, t, _c, _f) in before.items() if t in own_ids(n)[0]]
    kept = 0
    for eid in agreeing:
        if eid not in after:
            continue
        n, t, c, _ = after[eid]
        if t in own_ids(n)[0] or (c or "").lstrip("0") == (before[eid][2] or "").lstrip(
            "0"
        ):
            kept += 1
    kept_pct = 100.0 * kept / max(len(agreeing), 1)
    tbbk = [(eid, v[0]) for eid, v in after.items() if v[1] == "TBBK"]
    tbbk_bad = [
        x
        for x in tbbk
        if "bancorp" in x[1].lower()
        and not x[1].lower().startswith(("the bancorp", "bancorp"))
    ]

    removed = [eid for eid in before if eid not in after]
    changed = [
        eid for eid in before if eid in after and after[eid][1] != before[eid][1]
    ]
    print(f"entities mapped: before {len(before)}, after {len(after)}")
    print(f"mappings removed: {len(removed)}, ticker changed: {len(changed)}")
    print(
        f"1. conflicts with own ticker/CIK: before {len(c_before)}, after {len(c_after)}"
    )
    for x in c_after[:10]:
        print("   still wrong:", x)
    print(f"2. own-ticker mappings kept: {kept}/{len(agreeing)} = {kept_pct:.2f}%")
    print(f"3. other banks still on TBBK: {len(tbbk_bad)} {tbbk_bad[:5]}")
    for eid in changed[:25]:
        print(f"   changed: {before[eid][0]!r} {before[eid][1]} -> {after[eid][1]}")
    for eid in removed[:25]:
        print(f"   removed: {before[eid][0]!r} was {before[eid][1]} ({before[eid][3]})")

    ok = not c_after and kept_pct >= 99.0 and not tbbk_bad
    print("PASS" if ok else "FAIL")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
