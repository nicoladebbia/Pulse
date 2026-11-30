"""The scorecard: how each agent of the night team did, counted from what it
left behind. Nothing here asks an agent how it went.

It reads three things, all written by the runner and never by a session:

- the closing report of every session, kept in `runs/<date>_<time>/`
  (`<job>-build.json`, `<job>-fixN.json`, `<job>-reviewN.json`,
  `*-market.jsonl`): cost, turns, time, and the answer in its fixed form;
- each run's `report.json`: what became of every job (merged, stopped, ...);
- `ledger.jsonl`: one line for each thing that leaves no file of its own in a
  run folder (an answer to a text; later a release, an undone merge).

Plain functions on plain data, so the same numbers come out for the page, for
`team.py agents` and in the tests.
"""

from __future__ import annotations

import datetime as dt
import html
import json
import re
from pathlib import Path

RUN_DIR = re.compile(r"(\d{4}-\d{2}-\d{2})_\d{4}")
SESSION = re.compile(r"(?P<job>.+)-(?P<part>build|fix|review)(?P<round>\d*)\.json")
SEVERITIES = ("blocker", "major", "minor")
# A stop is the builder handing the job back to Nicola.
STOPS = ("needs_user", "blocked")

ROLES = {
    "builder": "Builder",
    "reviewer": "Reviewer",
    "scout": "Market scout",
    "tester": "Tester",
    "talker": "Telegram agent",
}


def closing(text: str) -> dict:
    """The closing report in a session's output: the whole of it, or the last
    `result` line of a stream. {} when there is none (a timeout, a stop)."""
    try:
        res = json.loads(text)
    except ValueError:
        res = None
    if isinstance(res, dict):
        return res
    for line in reversed(text.splitlines()):
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if isinstance(event, dict) and event.get("type") == "result":
            return event
    return {}


def session_record(day: str, name: str, text: str) -> dict | None:
    """One session as a row of the scorecard, from its file's name and text."""
    m = SESSION.fullmatch(name)
    if m:
        role = "reviewer" if m["part"] == "review" else "builder"
        job, part = m["job"], m["part"]
    elif name.endswith(("-market.jsonl", "-market.json")):
        role, job, part = "scout", "market", "market"
    elif name.endswith("-tester.json"):
        role, job, part = "tester", "tester", "tester"
    else:
        return None
    res = closing(text)
    data = res.get("structured_output")
    data = data if isinstance(data, dict) else {}
    ok = bool(res) and not res.get("is_error") and bool(data)
    if ok:
        outcome = str(data.get("verdict") or data.get("status") or "done")
    elif "[timed out" in text[-300:]:  # the runner's own note ends the output
        outcome = "timeout"
    elif "[stopped" in text[-300:]:
        outcome = "stepped aside"
    else:
        outcome = "error"
    found = dict.fromkeys(SEVERITIES, 0)
    for f in data.get("findings") or []:
        if isinstance(f, dict) and f.get("severity") in found:
            found[f["severity"]] += 1
    usage = res.get("usage") if isinstance(res.get("usage"), dict) else {}
    return {
        "day": day,
        "role": role,
        "job": job,
        "part": part,
        "ok": ok,
        "outcome": outcome,
        "cost": float(res.get("total_cost_usd") or 0),
        "turns": int(res.get("num_turns") or 0),
        "seconds": round((res.get("duration_ms") or 0) / 1000),
        "tokens_out": int(usage.get("output_tokens") or 0),
        "denials": len(res.get("permission_denials") or []),
        **found,
    }


def collect(runs: Path) -> tuple[list[dict], list[dict]]:
    """Every session and every job the run folders hold: (sessions, jobs)."""
    sessions, jobs = [], []
    if not runs.is_dir():
        return sessions, jobs
    for folder in sorted(runs.iterdir()):
        m = RUN_DIR.fullmatch(folder.name)
        if not m or not folder.is_dir():
            continue
        day = m[1]
        for path in sorted(folder.iterdir()):
            try:
                if path.name == "report.json":
                    jobs += job_records(day, json.loads(path.read_text()))
                elif path.suffix in (".json", ".jsonl"):
                    rec = session_record(day, path.name, path.read_text())
                    if rec:
                        sessions.append(rec)
            except Exception:  # noqa: BLE001 - one odd file must not cost the card
                continue  # that session is not counted
    return sessions, jobs


def job_records(day: str, report) -> list[dict]:
    if not isinstance(report, dict):
        return []
    out = []
    for j in report.get("jobs") or []:
        if not isinstance(j, dict):
            continue
        out.append(
            {
                "day": day,
                "key": str(j.get("key") or (f"pr-{j['pr']}" if j.get("pr") else "")),
                "kind": str(j.get("kind") or ""),
                "pr": str(j.get("pr") or ""),
                "result": str(j.get("result") or ""),
                "minutes": int(j.get("minutes") or 0),
            }
        )
    return out


def _unanswered(p: dict) -> bool:
    """A text that ran out, also an idea that went back in line for it (until
    he answers it after all)."""
    return p.get("state") == "expired" or (p.get("state") == "queued" and bool(p.get("unanswered")))


def read_ledger(path: Path) -> list[dict]:
    """The ledger's lines that can be read; a broken line is skipped."""
    try:
        lines = path.read_text().splitlines()
    except OSError:
        return []
    out = []
    for line in lines:
        try:
            row = json.loads(line)
        except ValueError:
            continue
        if isinstance(row, dict) and isinstance(row.get("day"), str):
            out.append(row)
    return out


def note(path: Path, row: dict, now: dt.datetime | None = None) -> None:
    """Add one line to the ledger. It never fails the work it is counting."""
    now = now or dt.datetime.now()
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        with open(path, "a") as f:
            f.write(
                json.dumps({"day": f"{now:%Y-%m-%d}", "at": f"{now:%H:%M}", **row})
                + "\n"
            )
    except OSError:
        pass


def _in(rows: list[dict], first: str, last: str) -> list[dict]:
    return [r for r in rows if first <= str(r.get("day", "")) <= last]


def _proposal_day(p: dict, field: str) -> str:
    return str(p.get(field) or "")[:10]


def card(
    sessions: list[dict],
    jobs: list[dict],
    ledger: list[dict],
    proposals: list,
    today: dt.date,
    days: int,
    backlog: list | None = None,
) -> dict:
    """The scorecard for the `days` days that end today."""
    first = f"{today - dt.timedelta(days=days - 1):%Y-%m-%d}"
    last = f"{today:%Y-%m-%d}"
    ses, js, led = (
        _in(sessions, first, last),
        _in(jobs, first, last),
        _in(ledger, first, last),
    )
    props = (
        [p for p in proposals if isinstance(p, dict)]
        if isinstance(proposals, list)
        else []
    )

    def cost(rows):
        return round(sum(r.get("cost") or 0 for r in rows), 2)

    # Merges are written into the ledger since undo exists. Before that
    # nothing could be undone, so "0 undone" would claim what nobody counted.
    tracked = any(r.get("what") in ("merged", "undone") for r in ledger)
    undone = [r for r in led if r.get("what") == "undone"] if tracked else None

    built = [s for s in ses if s["role"] == "builder"]
    # A job is the builder's own when a build of it ran that day (an idea, a
    # red main, an incident). A PR of Nicola's that the team only finished is
    # counted for the reviewer and the team, not the builder.
    own = {(s["day"], s["job"]) for s in built if s["part"] == "build"}
    own_jobs = [j for j in js if (j["day"], j["key"]) in own]
    merged_own = sum(1 for j in own_jobs if j["result"] == "merged")
    own_cost = cost([s for s in built if (s["day"], s["job"]) in own])
    builder = {
        "sessions": len(built),
        "jobs": len(own),
        "merged": merged_own,
        "asked": sum(1 for s in built if s["outcome"] in STOPS),
        "failed": sum(1 for s in built if s["outcome"] in ("timeout", "error")),
        "fix_rounds": sum(1 for s in built if s["part"] == "fix"),
        "cost": cost(built),
    }
    builder["cost_per_merge"] = round(own_cost / merged_own, 2) if merged_own else None

    reviews = [s for s in ses if s["role"] == "reviewer"]
    reviewer = {
        "sessions": len(reviews),
        "passed": sum(1 for s in reviews if s["outcome"] == "pass"),
        "sent_back": sum(1 for s in reviews if s["ok"] and s["outcome"] != "pass"),
        "failed": sum(1 for s in reviews if s["outcome"] in ("timeout", "error")),
        **{sev: sum(s[sev] for s in reviews) for sev in SEVERITIES},
        "missed": None if undone is None else len(undone),
        "cost": cost(reviews),
    }

    scouted = [s for s in ses if s["role"] == "scout"]
    ideas = [p for p in props if p.get("kind") == "idea" and str(p.get("key", "")).startswith("market:")]
    told = [p for p in ideas if first <= _proposal_day(p, "created") <= last]
    scout = {
        "sessions": len(scouted),
        "failed": sum(1 for s in scouted if not s["ok"]),
        "ideas": len(told),
        "taken": sum(1 for p in told if p.get("state") in ("approved", "consumed")),
        "put_off": sum(1 for p in told if p.get("state") == "queued" and not p.get("unanswered")),
        "lost": sum(1 for p in told if _unanswered(p)),
        "cost": cost(scouted),
    }

    looks = [s for s in ses if s["role"] == "tester"]
    # What became of its findings is in the backlog: each entry keeps its tries.
    mine = [
        e
        for e in backlog or []
        if isinstance(e, dict) and e.get("source") == "tester" and first <= str(e.get("added") or "")[:10] <= last
    ]

    def ended(e: dict) -> str:
        tries = [t for t in e.get("tries") or [] if isinstance(t, dict)]
        return str(tries[-1].get("result") or "") if tries else ""

    tester = {
        "sessions": len(looks),
        "failed": sum(1 for s in looks if not s["ok"]),
        "found": sum(int(r.get("found") or 0) for r in led if r.get("what") == "tested"),
        "filed": len(mine),
        "merged": sum(1 for e in mine if ended(e) == "merged"),
        "dropped": sum(1 for e in mine if ended(e) in STOPS),
        "cost": cost(looks),
    }

    texts = [r for r in led if r.get("what") == "text"]
    talker = {
        "sessions": len(texts),
        "answered": sum(1 for r in texts if r.get("ok")),
        "failed": sum(1 for r in texts if not r.get("ok")),
        "cost": cost(texts),
    }

    asked = [p for p in props if first <= _proposal_day(p, "sent_at") <= last]
    team = {
        "merged": sum(1 for j in js if j["result"] == "merged"),
        "undone": None if undone is None else len(undone),
        "questions": len(asked),
        # One sent this morning is not unanswered yet: only one that ran out.
        "unanswered": sum(1 for p in asked if _unanswered(p)),
        "cost": round(builder["cost"] + reviewer["cost"] + scout["cost"] + tester["cost"] + talker["cost"], 2),
        # A session that timed out or was stopped left no cost figure.
        "uncounted": sum(1 for s in ses if s["outcome"] in ("timeout", "stepped aside")),
    }
    return {
        "days": days,
        "team": team,
        "builder": builder,
        "reviewer": reviewer,
        "scout": scout,
        "tester": tester,
        "talker": talker,
    }


def _n(count: int, one: str, many: str | None = None) -> str:
    return f"{count} {one if count == 1 else (many or one + 's')}"


def line(role: str, c: dict) -> str:
    """One agent's period in plain words."""
    r = c[role]
    if not r["sessions"]:
        return "no work"
    if role == "builder":
        parts = [f"{_n(r['jobs'], 'job')}, {r['merged']} merged"]
        if r["asked"]:
            parts.append(f"{r['asked']} handed back to you")
        if r["failed"]:
            parts.append(f"{r['failed']} failed")
        if r["fix_rounds"]:
            parts.append(_n(r["fix_rounds"], "fix round"))
        if r["cost_per_merge"] is not None:
            parts.append(f"${r['cost_per_merge']:.2f} a merged change of its own")
        return ", ".join(parts)
    if role == "reviewer":
        parts = [
            f"{_n(r['sessions'], 'review')}: {r['passed']} passed, {r['sent_back']} sent back"
        ]
        serious = r["blocker"] + r["major"]
        # Each round is counted: a problem still there at the next review counts again.
        parts.append(f"{_n(serious, 'serious finding')} and {r['minor']} small over all rounds")
        if r["failed"]:
            parts.append(f"{r['failed']} failed")
        if r["missed"] is not None:
            parts.append(f"{r['missed']} missed (merges undone)")
        return ", ".join(parts)
    if role == "scout":
        parts = [
            _n(r["sessions"], "look"),
            f"{_n(r['ideas'], 'idea')}: {r['taken']} taken up",
        ]
        if r["put_off"]:
            parts.append(f"{r['put_off']} put off")
        if r["lost"]:
            parts.append(f"{r['lost']} lost unanswered")
        if r["failed"]:
            parts.append(f"{r['failed']} failed")
        return ", ".join(parts)
    if role == "tester":
        parts = [
            _n(r["sessions"], "look"),
            f"{_n(r['filed'], 'finding')} filed: {r['merged']} merged, {r['dropped']} dropped",
        ]
        if r["failed"]:
            parts.append(f"{r['failed']} failed")
        return ", ".join(parts)
    return (
        f"{_n(r['sessions'], 'text')}: {r['answered']} answered, {r['failed']} failed"
    )


def warning(role: str, c: dict) -> str:
    """What to worry about in this agent's period, or ''."""
    r = c[role]
    # Under five jobs one stop is a third of them: too few to call a habit.
    if role == "builder" and r["jobs"] >= 5 and r["asked"] * 3 > r["jobs"]:
        return "hands back more than a third of its jobs"
    if role == "builder" and r["jobs"] >= 5 and r["fix_rounds"] >= 2 * r["jobs"]:
        return "needs two fix rounds on most jobs"
    if role == "reviewer" and r["missed"]:
        return "passed a change that was undone later"
    if role == "scout" and r["ideas"] >= 3 and not r["taken"]:
        return "many ideas, none taken up"
    # The same bar as tester.room, which then lets it file one finding a night.
    if role == "tester" and r["merged"] + r["dropped"] >= 6 and r["merged"] * 3 < r["merged"] + r["dropped"]:
        return "most of its findings come to nothing: it files one a night until that changes"
    if role == "talker" and r["failed"]:
        return "a text went unanswered"
    return ""


def team_line(c: dict) -> str:
    t = c["team"]
    asked = _n(t["questions"], "question") + " to you"
    if t["unanswered"]:
        asked += f" ({t['unanswered']} ran out unanswered)"
    undone = "" if t["undone"] is None else f"{t['undone']} undone, "
    usage = f"${t['cost']:.2f} usage"
    if t["uncounted"]:
        usage += f" (without {_n(t['uncounted'], 'session')} that left no figure)"
    return f"{_n(t['merged'], 'change')} merged, {undone}{asked}, {usage}"


def as_text(week: dict, month: dict) -> str:
    out = [
        "How each agent did (counted from its sessions and what became of them)",
        "",
        f"The team, last 7 days: {team_line(week)}",
        f"The team, last 30 days: {team_line(month)}",
    ]
    for role, name in ROLES.items():
        out += [
            "",
            name,
            f"• 7 days: {line(role, week)}",
            f"• 30 days: {line(role, month)}",
        ]
        warn = warning(role, week) or warning(role, month)
        if warn:
            out.append(f"• Watch out: {warn}")
    return "\n".join(out)


def as_html(week: dict, month: dict) -> str:
    """The scorecard as the page's section."""
    e = html.escape
    rows = ""
    for role, name in ROLES.items():
        warn = warning(role, week) or warning(role, month)
        flag = f'<br><span class="pill bad">{e(warn)}</span>' if warn else ""
        usage = f"${month[role]['cost']:.2f}"
        rows += (
            f"<tr><td>{e(name)}{flag}</td><td>{e(line(role, week))}</td>"
            f"<td>{e(line(role, month))}</td><td>{usage}</td></tr>"
        )
    return (
        '<section id="agents"><h2>How each agent did</h2>'
        f"<p>Last 7 days: {e(team_line(week))}.<br>Last 30 days: {e(team_line(month))}.</p>"
        '<div class="scroll"><table><thead><tr><th>Agent</th><th>7 days</th><th>30 days</th>'
        f"<th>Usage, 30 days</th></tr></thead><tbody>{rows}</tbody></table></div>"
        '<p class="sub">Counted from each session\'s own closing report and from what became of '
        "its work, never from what an agent says about itself.</p></section>"
    )


def build(home: Path, today: dt.date) -> tuple[dict, dict]:
    """The 7-day and the 30-day card from the team's folder."""
    sessions, jobs = collect(home / "runs")
    ledger = read_ledger(home / "ledger.jsonl")
    try:
        proposals = json.loads((home / "proposals.json").read_text())
    except (OSError, ValueError):
        proposals = []
    try:
        entries = json.loads((home / "backlog.json").read_text())
    except (OSError, ValueError):
        entries = []
    args = (sessions, jobs, ledger, proposals, today)
    entries = entries if isinstance(entries, list) else []
    return card(*args, 7, entries), card(*args, 30, entries)
