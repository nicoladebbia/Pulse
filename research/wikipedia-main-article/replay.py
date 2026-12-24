"""Replay of the search-trend signal with page views from the right article.
See README.md for the question, the method and the pass mark."""
import bisect, collections, datetime as D, json, math, os, re, sqlite3, sys, time
import urllib.error, urllib.parse, urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
CACHE = os.path.join(HERE, "cache")
START, FIRST_VIEWS = "2026-08-24", "20260701"
W = (0.3411, 0.3411, 0.2636, 0.0543)  # insider, news, government, search
UA = {"User-Agent": "Pulse/1.0 (desktop news app)"}
CLOSED = {"2026-09-07", "2026-11-26"}  # market holidays in the period
BUSINESS = {"Q4830453", "Q6881511", "Q891723", "Q783794"}
SUFFIXES = ["s.a.b. de c.v.", "sab de cv", "incorporated", "corporation", "company", "limited", "l.l.c.",
            "p.l.c.", "inc.", "inc", "corp.", "corp", "co.", "co", "ltd.", "ltd", "llc", "plc", "n.v.", "nv",
            "s.a.", "sa", "ag"]


def get(url):
    for i in range(8):
        try:
            r = json.load(urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=30))
            time.sleep(0.4)
            return r
        except urllib.error.HTTPError as e:
            if e.code == 404:
                time.sleep(0.4)
                return None
            wait = e.headers.get("Retry-After") or ""
            time.sleep(int(wait) + 1 if wait.isdigit() else 15 * (i + 1))
    raise SystemExit("gave up on " + url)


def load(name, default):
    p = os.path.join(CACHE, name)
    return json.load(open(p)) if os.path.exists(p) else default


def save(name, data):
    os.makedirs(CACHE, exist_ok=True)
    json.dump(data, open(os.path.join(CACHE, name), "w"))


# ---- names -> candidate titles (the fetcher's title_candidates + display_name)
def title_case(s):
    return " ".join("-".join(p[:1].upper() + p[1:].lower() for p in w.split("-")) for w in s.split(" "))


def display(n):
    n = n.strip()
    while n.endswith(")") and "(" in n and n[: n.rfind("(")].strip():
        n = n[: n.rfind("(")].rstrip()
    w = n.split()
    if len(w) > 1:
        last = w[-1][:-1] if w[-1].endswith("/") else w[-1]
        head, slash, state = last.rpartition("/")
        if slash and 2 <= len(state) <= 3 and state.isascii() and state.isalpha():
            w = w[:-1] + ([head] if head else [])
    return " ".join(w)


def bare(raw):
    """(name without legal form, had a legal form)"""
    i = raw.find(" (")
    n = (raw if i < 0 else raw[:i]).strip()
    if n.split() and "/" in n.split()[-1]:
        last = n.split()[-1]
        head = last.split("/", 1)[0]
        n = (n[: len(n) - len(last)].rstrip() + " " + head).strip()
    legal = False
    while True:
        t = n.strip().rstrip(",. ")
        low, cut = t.lower(), 0
        for s in SUFFIXES:
            b = s.rstrip(".")
            if low.endswith(b) and (low == b or low[-len(b) - 1] in " ,"):
                cut = len(low[: -len(b)].rstrip(" ,"))
                break
        if not cut:
            return t, legal
        n, legal = t[:cut], True


def candidates(raw):
    """[(title, is it the '(company)' guess)]"""
    n, _ = bare(raw)
    forms = ([title_case(n)] if n and not re.search("[a-z]", n) else []) + ([n] if n else [])
    out = []
    for f in forms:
        out += [(f, False), (f + " (company)", True)]
    if n:
        out.append((display(raw), False))
    return list(dict.fromkeys(out))


# ---- the database
def topics(c):
    """topic key -> [name, tickers, ciks]"""
    out = {}
    for k, n, t, cik in c.execute(
        """SELECT COALESCE('c'||e.canonical_id,'e'||e.id), COALESCE(ec.canonical_name,e.name), et.ticker, et.cik
           FROM entities e LEFT JOIN entity_canonical ec ON ec.id=e.canonical_id
           JOIN entity_tickers et ON et.entity_id=e.id"""):
        r = out.setdefault(k, [n, set(), set()])
        r[1].add(t.upper().replace(".", "-"))
        if cik and cik.strip("0"):
            r[2].add(cik.lstrip("0"))
    return out


def rows(c):
    q = """SELECT COALESCE('c'||e.canonical_id,'e'||e.id), cs.ticker, date(cs.computed_at), insider_signal,
             news_momentum, government_signal, search_trend, source_diversity, convergence_detected, compound_score
           FROM cross_signals cs JOIN entities e ON e.id=cs.entity_id
           WHERE date(cs.computed_at)>=? AND cs.ticker IS NOT NULL AND cs.ticker!=''
             AND compound_score - search_trend*0.0543 + 0.0543 > 0.3"""
    return c.execute(q, (START,)).fetchall()


def needed(c, tp):
    """Topics in the replay, plus any other name of the same company."""
    keys = {r[0] for r in rows(c)}
    ids = set().union(*(tp[k][1] | tp[k][2] for k in keys if k in tp))
    return {k for k, v in tp.items() if k in keys or (v[1] | v[2]) & ids}


# ---- network steps
def names(db):
    c = sqlite3.connect(db)
    tp = topics(c)
    titles = list(dict.fromkeys(t for k in sorted(needed(c, tp)) for t, _ in candidates(tp[k][0])))
    print(len(titles), "titles", flush=True)
    red, pages = {}, {}
    for i in range(0, len(titles), 50):
        q = get("https://en.wikipedia.org/w/api.php?" + urllib.parse.urlencode(dict(
            action="query", format="json", formatversion=2, redirects=1, prop="pageprops|description",
            ppprop="disambiguation|wikibase_item", titles="|".join(titles[i:i + 50]))))["query"]
        for kind in ("normalized", "redirects"):
            for r in q.get(kind, []):
                red[r["from"]] = [r["to"], bool(r.get("tofragment"))]
        for p in q["pages"]:
            pages[p["title"]] = p
    items = sorted({p["pageprops"]["wikibase_item"] for p in pages.values() if "wikibase_item" in p.get("pageprops", {})})
    facts = {q: dict(cik=[], ticker=[], cls=[]) for q in items}
    for i in range(0, len(items), 200):
        q = ("SELECT ?i ?cik ?ticker ?cls WHERE { VALUES ?i {%s} { ?i wdt:P5531 ?cik } UNION { ?i p:P414/pq:P249 ?ticker }"
             " UNION { ?i wdt:P249 ?ticker } UNION { ?i wdt:P31 ?cls } }" % " ".join("wd:" + x for x in items[i:i + 200]))
        for b in get("https://query.wikidata.org/sparql?format=json&query=" + urllib.parse.quote(q))["results"]["bindings"]:
            for f in ("cik", "ticker", "cls"):
                if f in b:
                    facts[b["i"]["value"].split("/")[-1]][f].append(b[f]["value"])
    save("names.json", dict(red=red, pages=pages, facts=facts))


def article(topic, wiki):
    """The new rule: the company's own article, or None."""
    name, tickers, ciks = topic
    _, legal = bare(name)
    weak = None
    for title, guess in candidates(name):
        dead = False
        for _ in range(4):
            if title in wiki["red"]:
                title, frag = wiki["red"][title]
                dead |= frag
        p = wiki["pages"].get(title, {})
        props = p.get("pageprops", {})
        if dead or p.get("missing") or p.get("invalid") or "disambiguation" in props or "wikibase_item" not in props:
            continue
        f = wiki["facts"][props["wikibase_item"]]
        cik = {x.lstrip("0") for x in f["cik"]}
        tick = {x.upper().replace(".", "-") for x in f["ticker"]}
        if cik & ciks or tick & tickers:
            return title
        about = (p.get("description") or "").lower()
        company = bool({x.split("/")[-1] for x in f["cls"]} & BUSINESS) or "company" in about or "corporation" in about
        if not cik and not tick and company and (legal or not guess):
            weak = weak or title
    return weak


def views(db):
    c = sqlite3.connect(db)
    tp, wiki, got = topics(c), load("names.json", None), load("views.json", {})
    new = {article(tp[k], wiki) for k in needed(c, tp)} - {None}
    old = [u.split("/wiki/")[1] for (u,) in c.execute(
        "SELECT original_url FROM stories WHERE source_name='Wikipedia Pageviews' AND published_at>='2026-12-01' GROUP BY 1 LIMIT 12")]
    print(len(new), "articles", flush=True)
    for t in [urllib.parse.quote(t.replace(" ", "_"), safe="") for t in sorted(new)] + old:
        if t not in got:
            r = get("https://wikimedia.org/api/rest_v1/metrics/pageviews/per-article/en.wikipedia/all-access/all-agents/"
                    f"{t}/daily/{FIRST_VIEWS}/20261222")
            got[t] = {i["timestamp"][:8]: i["views"] for i in r["items"]} if r else {}
            save("views.json", got)


def moves(db):
    c = sqlite3.connect(db)
    tp, wiki, got = topics(c), load("names.json", None), load("moves.json", {})
    for t in sorted({article(tp[k], wiki) for k in needed(c, tp)} - {None}):
        if t in got:
            continue
        found, more = [], {}
        while True:
            r = get("https://en.wikipedia.org/w/api.php?" + urllib.parse.urlencode(dict(
                action="query", format="json", formatversion=2, prop="revisions", rvprop="timestamp|comment", rvlimit=500,
                rvend="2026-07-15T00:00:00Z", titles=t, **more)))
            for v in r["query"]["pages"][0].get("revisions", []):
                if " moved page [[" in " " + v.get("comment", ""):
                    found.append(v["timestamp"][:10])
            more = r.get("continue")
            if not more:
                break
        got[t] = found
        save("moves.json", got)


# ---- the replay
def day(s, n=0):
    return (D.date.fromisoformat(s) + D.timedelta(n)).isoformat()


def delta(series, today, lag):
    """views_delta_pct as the fetcher computes it on `today`, or 0."""
    lo, hi = day(today, -37).replace("-", ""), day(today, -lag).replace("-", "")
    v = [series[d] for d in sorted(series) if lo <= d <= hi]
    if len(v) < 10:
        return 0.0
    recent, prior = sum(v[-7:]) / 7, sum(v[:-7]) / (len(v) - 7)
    pct = (recent - prior) / prior * 100 if prior > 10 else 0.0
    return pct if abs(pct) >= 20 else 0.0


def norm(x):
    return 1 - math.exp(-x / 50) if x > 0 else 0.0


def grade(ins, news, gov, search, div):
    dims = (ins, news, gov, search)
    s = min(1.0, sum(a * b for a, b in zip(dims, W)))
    return s > 0.3 and ((sum(d > 0.3 for d in dims) >= 2 and div >= 2) or s >= 0.40)


def episodes(days):
    out = []
    for t, ds in days.items():
        last = None
        for d in sorted(ds):
            if last is None or (D.date.fromisoformat(d) - D.date.fromisoformat(last)).days > 10:
                out.append((t, d))
            last = d
    return sorted(out, key=lambda e: (e[1], e[0]))


def run(db):
    c = sqlite3.connect(db)
    tp, wiki, seen, moved = topics(c), load("names.json", None), load("views.json", {}), load("moves.json", {})
    use = needed(c, tp)
    art = {k: article(tp[k], wiki) for k in use}

    stories = collections.defaultdict(list)  # topic -> [(day, delta)] as stored
    lags, run_days = collections.defaultdict(list), set()
    for k, d, pct, url in c.execute(
        """SELECT COALESCE('c'||e.canonical_id,'e'||e.id), em.mentioned_at, json_extract(s.financial_metadata,'$.views_delta_pct'), s.original_url
           FROM stories s JOIN entity_mentions em ON em.story_id=s.id JOIN entities e ON e.id=em.entity_id
           WHERE s.source_name='Wikipedia Pageviews' AND s.source_type='financial'"""):
        stories[k].append((d[:10], pct))
        run_days.add(d[:10])
        s = seen.get(url.split("/wiki/")[1])
        if s and d[:10] >= START:
            for lag in (0, 1, 2, 3):
                lags[lag].append(abs(delta(s, d[:10], lag) - pct) < 1)
    fit = {k: sum(v) / len(v) for k, v in lags.items()}
    lag = max(fit, key=lambda k: (fit[k], k))
    print("stored change rebuilt from the views, by days of lag:", {k: round(v, 3) for k, v in fit.items()}, "-> lag", lag)

    # which topics the fetcher asked about each day, most recently mentioned first
    mentions = collections.defaultdict(list)
    for k, d in c.execute("""SELECT DISTINCT COALESCE('c'||e.canonical_id,'e'||e.id), substr(em.mentioned_at,1,10)
                             FROM entity_mentions em JOIN entities e ON e.id=em.entity_id"""):
        if k in tp:
            mentions[k].append(d)
    for v in mentions.values():
        v.sort()
    fixed = collections.defaultdict(list)
    for d in sorted(x for x in run_days if x >= day(START, -31)):
        last = []
        for k, v in mentions.items():
            i = bisect.bisect_left(v, d)
            if i:
                last.append((v[i - 1], tp[k][0], k))
        last.sort(key=lambda x: x[1])
        last.sort(key=lambda x: x[0], reverse=True)
        taken = set()
        for _, _, k in last[:300]:
            a = art.get(k)
            if not a or a in taken:
                continue
            taken.add(a)
            pct = delta(seen.get(urllib.parse.quote(a.replace(" ", "_"), safe=""), {}), d, lag)
            if pct and not any(day(d, -37) <= m <= d for m in moved.get(a, [])):
                fixed[k].append((d, pct))

    ok_s = ok_g = n = 0
    now, new = collections.defaultdict(set), collections.defaultdict(set)
    for k, t, d, ins, news, gov, search, div, conv, score in rows(c):
        n += 1
        week = lambda src: norm(sum(p for x, p in src.get(k, []) if day(d, -7) <= x <= d))
        month = lambda src: any(day(d, -30) <= x <= d for x, _ in src.get(k, []))
        ok_s += abs(week(stories) - search) <= 0.02
        was = bool(conv) and score > 0.3
        ok_g += grade(ins, news, gov, search, div) == was
        if was:
            now[t].add(d)
        if grade(ins, news, gov, week(fixed), div - month(stories) + month(fixed)):
            new[t].add(d)
    print(f"{n} rows; search value reproduced {ok_s / n:.1%}, buy-grade flag {ok_g / n:.1%}")

    bars, by_day = collections.defaultdict(list), collections.defaultdict(dict)
    for t, d, close in c.execute("SELECT ticker,date,close FROM entity_prices WHERE date>='2026-08-01' AND close>0 ORDER BY date"):
        if d in CLOSED or D.date.fromisoformat(d).weekday() > 4:
            continue
        bars[t].append((d, close))
        by_day[d][t] = close
    cap = lambda r: max(-0.5, min(0.5, r))

    def excess(t, d):
        b = bars.get(t, [])
        i = bisect.bisect_right([x[0] for x in b], d)
        if i + 10 >= len(b):
            return None
        (d0, p0), (d1, p1) = b[i], b[i + 10]
        if d0 > day(d, 5) or d1 > day(d0, 18):
            return None  # holes in the prices
        peers = [cap(by_day[d1][x] / p - 1) for x, p in by_day[d0].items() if p >= 5 and x in by_day[d1]]
        return (cap(p1 / p0 - 1) - sum(peers) / len(peers)) * 100 if len(peers) >= 50 else None

    def describe(label, eps):
        r = [(t, d, excess(t, d)) for t, d in eps]
        x = [e for *_, e in r if e is not None]
        m = sum(x) / len(x) if x else float("nan")
        sd = math.sqrt(sum((v - m) ** 2 for v in x) / (len(x) - 1)) if len(x) > 1 else float("nan")
        t = m / (sd / math.sqrt(len(x))) if len(x) > 1 and sd else float("nan")
        print(f"{label}: {len(eps)} episodes, {len(x)} measured, mean {m:+.2f}%, beat the market {sum(v > 0 for v in x)}/{len(x)}, t {t:+.2f}")
        return r, len(x), m

    a, b = episodes(now), episodes(new)
    _, _, ma = describe("current  ", a)
    _, nb, mb = describe("corrected", b)
    for label, eps in (("only in current", sorted({e for e in a if e[0] not in new})), ("only in corrected", sorted({e for e in b if e[0] not in now}))):
        r, *_ = describe(label, eps)
        print("   ", ", ".join(f"{t} {d} {'n/a' if e is None else f'{e:+.1f}%'}" for t, d, e in r))
    marks = [("replay reproduces the stored values", ok_s / n >= 0.97 and ok_g / n >= 0.99), ("10+ measured episodes", nb >= 10),
             ("mean no more than 0.5 points lower", mb >= ma - 0.5), ("at most 25% more episodes", len(b) <= 1.25 * len(a))]
    for m, ok in marks:
        print("PASS" if ok else "FAIL", m)
    print("RESULT:", "PASS" if all(ok for _, ok in marks) else "FAIL")


if __name__ == "__main__":
    {"names": names, "views": views, "moves": moves, "run": run}[sys.argv[1]](sys.argv[2])
