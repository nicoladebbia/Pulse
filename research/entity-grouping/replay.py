"""Replay of entity grouping (`resolve_entities`) and fuzzy SEC ticker matching
(`resolve_ticker_sec` step 3), old rule vs new rule, on a copy of the Pulse database.

Why: one shared generic word grouped unrelated names under one stock ticker. The entity
"SPACE" got York Space Systems' ticker YSS from a fuzzy SEC match ("space" is a word of
"york space systems"), then "National Aeronautics and Space Administration" joined SPACE's
group because its name contains the word "space", so NASA's government-contract score was
shown on Signals under YSS. "United States" took in United States Lime & Minerals (USLM)
and "Engineering" took Omnitek Engineering's OMTK the same way.

New rule (what the Rust change will do):
  * Group names by containment only when the shorter name is the START of the longer one
    (whole words, punctuation trimmed), and:
      - both sides carry an SEC registration number (CIK): only when they are equal;
      - one side carries CIK x: only when the shorter name stands for exactly that company;
      - neither does: only when the shorter name is not generic.
    Two names with different CIKs never group by name, not even when equal ("Sea Ltd").
  * A name stands for the listed company whose own name it is (suffixes like Inc/Corp
    stripped), else for every listed company whose name starts with it. It is generic when
    that is two or more companies: "united states" starts United States Steel, United
    States Lime, ...; "apple" is Apple Inc.'s own name, so Apple Hospitality REIT (another
    CIK) cannot join the "Apple" group.
  * A group that learns its company (a name with a CIK joins it) keeps that company. A
    name's CIK is the one written in it, else the CIK of its ticker mapping.
  * The fuzzy SEC ticker guess (step 3, confidence 0.6) needs leading words: when the name
    starts with listed names, the longest of them must be one company; else the listed
    names that start with the name must be one company. Two or more is a guess, not a
    match. An existing guess is dropped only when its company is still listed and the
    rule does not give it (a company gone from the list cannot be judged).

History: a first version (leading words + not generic + no differing CIKs between the
two names only) cleared M1-M3 but missed M4 (37% fewer multi-CIK groups, mark 50%). The
mark was kept and the rule tightened to the one above before this file was committed.
A dry run of the Rust port on a database copy then showed two misses of the ticker guess
(MSDL taken for ambiguous with Morgan Stanley; TruBridge's guess dropped though its company
is no longer in the list); the longest-name and cannot-judge parts above were added and
this replay re-run, still before any trading code was committed. A second dry run showed
names losing their right ticker over a leading "The" ("THE BOEING COMPANY", "The PNC
Financial Services Group"); words() now drops a leading "the", re-run likewise.

Label (fixed before the new rule was run, so it cannot be fitted): a name-containment merge
whose two sides both carry a CIK (from `entity_tickers` at confidence >= 0.95 or written in
the name as "(CIK n)") is CORRECT when the CIKs are equal and WRONG when they differ.

PASS MARK (written down before running the new rule; never moved afterwards):
  M1  The three cases the tester found split: under the new rule NASA's group, "United
      States" and "Engineering" no longer show YSS, USLM and OMTK.
  M2  At least 90% of the correct (same-CIK) containment merges are kept.
  M3  At least 80% of the wrong (different-CIK) containment merges are dropped.
  M4  Groups that hold two or more different CIKs fall by at least 50% (full replay).
Reported, not scored: the tickers that change for names on the Signals list (the
cross_signals rows of the last 7 days), and how many fuzzy 0.6 tickers the new rule keeps.

Run:  python3 -I research/entity-grouping/replay.py <db copy> [<sec_tickers.json>]
The SEC list defaults to ~/.pulse/sec_tickers.json (the fetcher's own cache). Read-only.
"""

import collections
import json
import os
import sqlite3
import sys

SUFFIXES = [
    " inc",
    " inc.",
    " corp",
    " corp.",
    " corporation",
    " ltd",
    " ltd.",
    " llc",
    " co",
    " co.",
    " plc",
    " sa",
    " ag",
    " se",
    " nv",
    " holdings",
    " group",
    " technologies",
    " technology",
    " international",
    " solutions",
    " systems",
    " enterprises",
    " company",
    " partners",
    " capital",
    " industries",
]


def strip_end(s, suf):
    while suf and s.endswith(suf):
        s = s[: -len(suf)]
    return s


def cut_cik(n):
    i = n.find("(cik")
    return n[:i].strip() if i >= 0 else n


def normalize(name):
    """`normalize` in resolve_entities."""
    n = cut_cik(name.lower().strip())
    for s in SUFFIXES:
        n = strip_end(n, s)
    return n.strip()


def words(s):
    """Whole words, lowercased, punctuation trimmed from each end, "(cik ...)" cut, a
    leading "the" dropped."""
    out = []
    for t in cut_cik(s.lower()).split():
        t = t.strip("".join(c for c in set(t) if not c.isalnum()))
        if t:
            out.append(t)
    # A leading "the" is not part of the name: "The Boeing Company" is Boeing Co.
    if len(out) > 1 and out[0] == "the":
        out = out[1:]
    return out


def contains_words(hay, needle):
    """Old rule: whole-word run anywhere, either string, raw whitespace tokens."""
    if len(needle) < 3:
        return False
    h, n = hay.split(), needle.split()
    if not n or len(n) > len(h):
        return False
    return any(h[i : i + len(n)] == n for i in range(len(h) - len(n) + 1))


def starts_with(longer, shorter):
    return 0 < len(shorter) <= len(longer) and longer[: len(shorter)] == shorter


def cik_of(raw):
    if not raw:
        return None
    d = "".join(c for c in str(raw) if c.isdigit()).lstrip("0")
    return d or None


def name_cik(name):
    i = name.lower().find("(cik")
    return cik_of(name[i:]) if i >= 0 else None


class Sec:
    def __init__(self, sec_map):
        self.entries = [(k, t, cik_of(c)) for k, (t, c) in sec_map.items()]
        self.exact = set()
        self.by_first = collections.defaultdict(list)
        for k, t, c in self.entries:
            w = words(normalize(k))
            if w:
                self.exact.add(tuple(w))
                self.by_first[w[0]].append((w, c))
        self.raw_by_first = collections.defaultdict(list)
        for k, t, c in self.entries:
            w = words(k)
            if w:
                self.raw_by_first[w[0]].append((k, w, t, c))

    def denotes(self, w):
        """The listed companies (CIKs) a name stands for: the company whose own name it is,
        else every company whose name starts with it."""
        if not w:
            return set()
        exact = {c or ("?" + " ".join(tw)) for tw, c in self.by_first[w[0]] if tw == w}
        if exact:
            return exact
        return {c or ("?" + " ".join(tw)) for tw, c in self.by_first[w[0]] if starts_with(tw, w)}

    def fuzzy_new(self, name):
        """New step 3 of resolve_ticker_sec. When the name starts with listed names, the
        longest of them must be one company ("morgan stanley direct lending fund (msdl)" is
        MSDL, not Morgan Stanley); else the listed names starting with it must be one."""
        nl = cut_cik(name.strip().lower())
        if len(nl) < 5:
            return None
        nw = words(nl)
        if not nw:
            return None
        inside, longer = {}, {}
        for k, kw, t, c in self.raw_by_first[nw[0]]:
            if len(" ".join(kw)) >= 5 and starts_with(nw, kw):
                inside.setdefault(len(kw), {}).setdefault(c or t, []).append(t)
            elif starts_with(kw, nw):
                longer.setdefault(c or t, []).append(t)
        hits = inside[max(inside)] if inside else longer
        if len(hits) != 1:
            return None
        ((c, ts),) = hits.items()
        return (sorted(ts)[0], c)

    def lists(self, cik, ticker):
        """Is this company in the current list at all (else a guess cannot be judged)?"""
        if not hasattr(self, "_known"):
            self._known = {c for _, _, c in self.entries if c} | {t for _, t, _ in self.entries}
        return (cik_of(cik) or ticker) in self._known


def contains_ok_new(c_norm, e_norm, c_cik, e_cik, sec):
    """New containment rule. Names equal in words always match (unless the CIKs differ,
    checked by the caller); otherwise the shorter must start the longer, and:
      both sides carry a CIK -> they must be equal;
      one side carries CIK x -> the shorter name must stand for exactly that company;
      neither -> the shorter name must not stand for two or more companies (generic)."""
    a, b = words(c_norm), words(e_norm)
    if not a or not b:
        return False
    if c_cik and e_cik and c_cik != e_cik:
        return False
    if a == b:
        return True
    s, l = (a, b) if len(a) <= len(b) else (b, a)
    if len(" ".join(s)) < 3 or not starts_with(l, s):
        return False
    if c_cik and e_cik:
        return True
    d = sec.denotes(s)
    x = c_cik or e_cik
    if x:
        return d == {x}
    return len(d) <= 1


def replay(rows, rule, sec):
    """Full grouping from scratch, in mention order, like run_recanonicalize.
    rows: (id, name, type, ticker, cik, conf, strong_cik). Returns (entity->canon idx,
    canon list, list of containment merges (canon idx, entity id))."""
    canon = []  # [name, norm, ticker, cik, strong_cik]
    tok = collections.defaultdict(list)
    by_cik, by_tk = {}, {}
    link, merges = {}, []
    for eid, name, typ, tk, cik, conf, scik in rows:
        nn = normalize(name)
        if len(nn) < 2 or typ in ("topic", "regulation"):
            continue
        m, how = None, None
        if cik and cik in by_cik:
            m, how = by_cik[cik], "cik"
        if m is None and tk and tk in by_tk:
            m, how = by_tk[tk], "ticker"
        if m is None:
            keys = set(nn.split()) | set(words(nn))
            for i in sorted({i for t in keys for i in tok.get(t, ())}):
                c = canon[i]
                if c[1] == nn and (rule == "old" or not (c[4] and scik and c[4] != scik)):
                    m, how = i, "exact"
                    break
                if rule == "old":
                    hit = contains_words(c[1], nn) or contains_words(nn, c[1])
                else:
                    hit = contains_ok_new(c[1], nn, c[4], scik, sec)
                if hit:
                    m, how = i, "contains"
                    break
        if m is None:
            m = len(canon)
            canon.append([name, nn, tk, cik, scik, eid])
            for t in set(nn.split()) | set(words(nn)):
                tok[t].append(m)
            if cik:
                by_cik.setdefault(cik, m)
            if tk:
                by_tk.setdefault(tk, m)
        else:
            if how == "contains":
                merges.append((m, eid))
            # New rule: a group that learns its company (a CIK joins) keeps it.
            if rule == "new" and scik and not canon[m][4]:
                canon[m][4] = scik
        link[eid] = m
    return link, canon, merges


def group_tickers(link, tick):
    """Best ticker per group: highest confidence, then lowest entity id."""
    best = {}
    for eid, g in link.items():
        if eid in tick:
            t, conf = tick[eid]
            if (
                g not in best
                or conf > best[g][1]
                or (conf == best[g][1] and eid < best[g][2])
            ):
                best[g] = (t, conf, eid)
    return {g: v[0] for g, v in best.items()}


def multi_cik_groups(link, strong):
    ciks = collections.defaultdict(set)
    for eid, g in link.items():
        if strong.get(eid):
            ciks[g].add(strong[eid])
    return sum(1 for s in ciks.values() if len(s) >= 2)


def main():
    db = sys.argv[1]
    sec_path = (
        sys.argv[2]
        if len(sys.argv) > 2
        else os.path.expanduser("~/.pulse/sec_tickers.json")
    )
    sec = Sec(json.load(open(sec_path)))
    con = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
    base = con.execute(
        """SELECT e.id, e.name, e.entity_type, et.ticker, et.cik, et.confidence
           FROM entities e LEFT JOIN entity_tickers et ON et.entity_id = e.id
           ORDER BY e.mention_count DESC, e.id"""
    ).fetchall()
    names = {r[0]: r[1] for r in base}

    def rows_for(rule):
        out, tick = [], {}
        for eid, name, typ, tk, cik, conf in base:
            if (
                tk is not None
                and conf is not None
                and abs(conf - 0.6) < 1e-9
                and rule == "new"
            ):
                hit = sec.fuzzy_new(name)
                agrees = hit is not None and (
                    hit[1] == cik_of(cik) if hit[1] and cik_of(cik) else hit[0] == tk
                )
                # Dropped only when refuted: the company is listed and the rule does not
                # give it for this name. A company gone from the list cannot be judged.
                if not agrees and sec.lists(cik, tk):
                    tk, cik, conf = None, None, None
            # The company a name is known to be: a CIK written in the name, else the CIK
            # of its ticker mapping (the 0.6 guesses the new rule rejects are gone above).
            scik = name_cik(name) or cik_of(cik)
            out.append((eid, name, typ, tk, cik_of(cik), conf, scik))
            if tk is not None:
                tick[eid] = (tk, conf)
        return out, tick

    old_rows, old_tick = rows_for("old")
    new_rows, new_tick = rows_for("new")
    # The label: a CIK in the name, or one mapped at confidence >= 0.95.
    strong = {eid: name_cik(name) or (cik_of(cik) if conf is not None and conf >= 0.95 else None)
              for eid, name, typ, tk, cik, conf in base}
    old_link, old_canon, old_merges = replay(old_rows, "old", sec)
    new_link, new_canon, _ = replay(new_rows, "new", sec)

    # M2/M3: every old containment merge with a CIK on both sides, judged pair by pair.
    same_kept = same_all = diff_drop = diff_all = 0
    examples = {"same_lost": [], "diff_kept": []}
    by_id = {r[0]: r for r in old_rows}
    for g, eid in old_merges:
        c = old_canon[g]
        e = by_id[eid]
        a, b = strong.get(c[5]), strong.get(eid)
        if not a or not b:
            continue
        ok = contains_ok_new(c[1], normalize(e[1]), c[4], e[6], sec)
        if a == b:
            same_all += 1
            same_kept += ok
            if not ok and len(examples["same_lost"]) < 12:
                examples["same_lost"].append((c[0], e[1]))
        else:
            diff_all += 1
            diff_drop += not ok
            if ok and len(examples["diff_kept"]) < 12:
                examples["diff_kept"].append((c[0], e[1]))

    # M1: the tester's three cases.
    old_gt, new_gt = (
        group_tickers(old_link, old_tick),
        group_tickers(new_link, new_tick),
    )

    def shown(link, gt, eid):
        return gt.get(link.get(eid)) if eid in link else None

    cases = [(3692, "YSS"), (179, "USLM"), (29925, "OMTK")]
    m1 = []
    for eid, bad in cases:
        o, n = shown(old_link, old_gt, eid), shown(new_link, new_gt, eid)
        m1.append((names.get(eid), bad, o, n, n != bad))

    m4_old, m4_new = (
        multi_cik_groups(old_link, strong),
        multi_cik_groups(new_link, strong),
    )

    fuzzy_all = sum(1 for r in base if r[5] is not None and abs(r[5] - 0.6) < 1e-9)
    fuzzy_kept = sum(1 for eid, (t, c) in new_tick.items() if abs(c - 0.6) < 1e-9)

    # Signals list: entities in cross_signals of the last 7 days (latest computed_at).
    cs = con.execute(
        """SELECT entity_id, ticker, compound_score, convergence_detected FROM cross_signals
           WHERE computed_at >= (SELECT date(MAX(computed_at), '-7 day') FROM cross_signals)
           ORDER BY compound_score DESC"""
    ).fetchall()
    seen, changed, cs_n = set(), [], 0
    for eid, tk, score, conv in cs:
        if eid in seen:
            continue
        seen.add(eid)
        cs_n += 1
        o, n = shown(old_link, old_gt, eid), shown(new_link, new_gt, eid)
        if o != n:
            changed.append((round(score, 3), conv, names.get(eid), o, n))

    p2 = same_kept / same_all if same_all else 1.0
    p3 = diff_drop / diff_all if diff_all else 1.0
    m4 = (m4_old - m4_new) / m4_old if m4_old else 1.0
    marks = {
        "M1 tester cases split": all(x[4] for x in m1),
        "M2 same-CIK merges kept >= 90%": p2 >= 0.90,
        "M3 different-CIK merges dropped >= 80%": p3 >= 0.80,
        "M4 multi-CIK groups down >= 50%": m4 >= 0.50,
    }
    print(f"entities {len(base)}, SEC names {len(sec.entries)}")
    print(f"old rule: {len(old_canon)} groups, {len(old_merges)} containment merges")
    print(f"new rule: {len(new_canon)} groups")
    print("M1 tester cases (name, wrong ticker, shown old, shown new, split):")
    for x in m1:
        print("   ", x)
    print(f"M2 same-CIK containment merges kept: {same_kept}/{same_all} = {p2:.1%}")
    for x in examples["same_lost"]:
        print("    lost:", x)
    print(
        f"M3 different-CIK containment merges dropped: {diff_drop}/{diff_all} = {p3:.1%}"
    )
    for x in examples["diff_kept"]:
        print("    still merged:", x)
    print(f"M4 groups with 2+ CIKs: old {m4_old}, new {m4_new} ({m4:.1%} fewer)")
    print(f"fuzzy 0.6 tickers kept by the new step 3: {fuzzy_kept}/{fuzzy_all}")
    print(
        f"Signals list (last 7 days, {cs_n} names): {len(changed)} change ticker (score, convergence, name, old, new):"
    )
    for x in changed[:40]:
        print("   ", x)
    for k, v in marks.items():
        print(f"{'PASS' if v else 'FAIL'}  {k}")
    print("RESULT:", "PASS" if all(marks.values()) else "FAIL")
    return 0 if all(marks.values()) else 1


if __name__ == "__main__":
    sys.exit(main())
