"""The team's backlog: what is kept about each idea, the order it is built
in, and what may join the idea list without a yes."""

from __future__ import annotations

import argparse
import datetime as dt
import importlib
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import backlog  # noqa: E402
import page  # noqa: E402
import rules  # noqa: E402

NOW = dt.datetime(2026, 11, 30, 10)


class Entries(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path = Path(self.tmp.name) / "backlog.json"

    def test_an_idea_is_kept_once_with_its_first_account(self):
        self.assertTrue(backlog.add(self.path, "Add  a listen button", "scout", why="Rivals have it.", now=NOW))
        self.assertFalse(backlog.add(self.path, "add a LISTEN button", "nicola", why="other"))
        (entry,) = backlog.load(self.path)
        self.assertEqual((entry["text"], entry["source"], entry["why"]), ("Add a listen button", "scout", "Rivals have it."))

    def test_what_is_no_idea_or_from_nobody_is_not_kept(self):
        self.assertFalse(backlog.add(self.path, "   ", "scout"))
        self.assertFalse(backlog.add(self.path, "Add x", "a stranger"))
        self.assertEqual(backlog.load(self.path), [])

    def test_a_line_cannot_end_its_quote_or_its_idea(self):
        self.assertEqual(backlog.line('Say "hi" — then leave'), "Say 'hi' - then leave")

    def test_a_file_that_cannot_be_read_is_never_written_over(self):
        self.path.write_text("{not json")
        self.assertEqual(backlog.load(self.path), [])
        self.assertFalse(backlog.add(self.path, "Add x", "nicola"))
        backlog.note_try(self.path, "Add x", "error")
        self.assertEqual(self.path.read_text(), "{not json")

    def test_a_line_he_wrote_with_quotes_and_a_dash_is_still_the_same_idea(self):
        raw = 'add a "dark" mode — for charts'
        backlog.add(self.path, raw, "nicola", why="His.")
        for line in (raw, raw + " — merged 2026-11-30 (PR #9)", raw.upper()):
            self.assertEqual((backlog.find(backlog.load(self.path), line) or {}).get("why"), "His.", line)
        backlog.note_try(self.path, raw + " — it stopped", "error", "why")
        self.assertEqual(len(backlog.load(self.path)), 1)

    def test_his_yes_makes_a_scout_idea_his_own(self):
        backlog.add(self.path, "From the web", "scout", why="Rivals.")
        backlog.add(self.path, "fix: a nit", "review")
        backlog.approve(self.path, "From the web")
        backlog.approve(self.path, "Typed by him")
        entries = backlog.load(self.path)
        ideas = [{"text": t, "state": "open"} for t in ("fix: a nit", "From the web", "Typed by him")]
        self.assertEqual([i["text"] for i in backlog.ranked(ideas, entries)], ["From the web", "Typed by him", "fix: a nit"])
        self.assertIn("the market scout, and Nicola said yes to it", backlog.brief(backlog.find(entries, "From the web")))
        self.assertEqual(backlog.ready(entries, ()), ["fix: a nit"])

    def test_an_idea_he_said_no_to_waits_for_nothing(self):
        backlog.add(self.path, "From the web", "scout")
        backlog.add(self.path, "Another", "scout")
        rows = backlog.rows([], backlog.load(self.path), ("scout",), frozenset({"From the web"}))
        self.assertEqual([r["text"] for r in rows], ["Another"])

    def test_the_last_tries_are_remembered_also_for_a_line_he_wrote_himself(self):
        for n in range(5):
            backlog.note_try(self.path, "Add x — stopped", "error", f"try {n}", now=NOW)
        (entry,) = backlog.load(self.path)
        self.assertEqual([t["why"] for t in entry["tries"]], ["try 2", "try 3", "try 4"])
        self.assertEqual((entry["source"], entry["listed"]), ("nicola", True))

    def test_the_order_is_his_ideas_then_notes_then_the_scout(self):
        backlog.add(self.path, "From the web", "scout")
        backlog.add(self.path, "fix: a nit", "review")
        ideas = [{"text": t, "state": "open"} for t in ("From the web", "fix: a nit", "His own", "His second")]
        got = [i["text"] for i in backlog.ranked(ideas, backlog.load(self.path))]
        self.assertEqual(got, ["His own", "His second", "fix: a nit", "From the web"])

    def test_only_what_needs_no_yes_joins_by_itself_and_only_once(self):
        backlog.add(self.path, "From the web", "scout")
        backlog.add(self.path, "fix: a nit", "review")
        self.assertEqual(backlog.ready(backlog.load(self.path), ("scout",)), ["fix: a nit"])
        self.assertEqual(backlog.ready(backlog.load(self.path), ()), ["From the web", "fix: a nit"])
        backlog.mark_listed(self.path, ["fix: a nit"])
        # A line he deletes from the list afterwards does not come back.
        self.assertEqual(backlog.ready(backlog.load(self.path), ("scout",)), [])

    def test_the_brief_is_background_and_cannot_close_its_own_fence(self):
        backlog.add(self.path, "Add x", "scout", why="Because ``` end", evidence="Seen at: https://example.com")
        text = backlog.brief(backlog.find(backlog.load(self.path), "Add x"))
        self.assertIn("it came from the market scout", text)
        self.assertEqual(text.count("```"), 2)
        self.assertEqual(backlog.brief(None), "")
        backlog.add(self.path, "Bare", "nicola")
        self.assertEqual(backlog.brief(backlog.find(backlog.load(self.path), "Bare")), "")

    def test_the_rows_say_what_waits_for_what(self):
        backlog.add(self.path, "From the web", "scout", why="Rivals.")
        backlog.add(self.path, "Asked and stopped", "scout")
        ideas = [
            {"text": "His own", "state": "open"},
            {"text": "Asked and stopped — which first step?", "state": "waiting"},
            {"text": "Built — merged 2026-11-19 (PR #69)", "state": "done"},
        ]
        rows = backlog.rows(ideas, backlog.load(self.path), ("scout",))
        self.assertEqual(
            [(r["text"], r["source"], r["state"]) for r in rows],
            [("His own", "nicola", "open"), ("Asked and stopped", "scout", "waiting"), ("From the web", "scout", "unasked")],
        )
        text = backlog.as_text(rows)
        self.assertIn("3. From the web\n   from the market scout; waits for your yes", text)
        html = page.backlog_section({"backlog": rows})
        self.assertIn("waits for your yes", html)
        self.assertIn("from you", html)
        self.assertEqual(backlog.as_text([]), "The backlog is empty.")

    def test_an_old_report_still_shows_its_open_ideas(self):
        html = page.backlog_section({"ideas": [{"text": "Old <idea>", "state": "open"}, {"text": "Done", "state": "done"}]})
        self.assertIn("Old &lt;idea&gt;", html)
        self.assertNotIn("Done", html)


class Rules(unittest.TestCase):
    def test_an_unanswered_idea_is_asked_again_and_a_question_runs_out(self):
        old = "2026-11-20T08:00:00"
        props = [
            {"kind": "idea", "state": "sent", "sent_at": old, "message_id": 5},
            {"kind": "question", "state": "sent", "sent_at": old},
            {"kind": "idea", "state": "sent", "sent_at": "2026-11-29T08:00:00"},
        ]
        self.assertEqual(rules.expire(props, NOW), 2)
        self.assertEqual([p["state"] for p in props], ["queued", "expired", "sent"])
        self.assertEqual((props[0]["unanswered"], props[0]["message_id"]), (1, None))
        self.assertEqual(props[0]["not_before"], "2026-12-14T10:00:00")
        self.assertEqual(rules.due_proposals(props, NOW), [])
        self.assertEqual(rules.due_proposals(props, NOW + dt.timedelta(days=15)), [props[0]])

    def test_a_late_tap_on_an_idea_that_went_back_in_line_still_counts(self):
        p = {"kind": "idea", "state": "queued", "unanswered": 1}
        self.assertEqual(rules.proposal_step(p, "yes")[0], "approved")
        self.assertEqual(rules.proposal_step(p, "no")[0], "declined")
        fresh = {"kind": "idea", "state": "queued"}
        self.assertEqual(rules.proposal_step(fresh, "yes")[0], "queued")

    def test_an_idea_is_asked_again_twice_and_then_its_text_is_closed(self):
        p = {"kind": "idea", "state": "sent", "sent_at": "2026-11-01T08:00:00", "unanswered": rules.ASK_AGAIN_MAX}
        rules.expire([p], NOW)
        self.assertEqual(p["state"], "expired")

    def test_only_minor_findings_become_notes_and_few_of_them(self):
        found = [
            {"severity": "major", "problem": "breaks"},
            {"severity": "minor", "problem": " a  nit ", "where": "a.rs:3"},
            {"severity": "minor", "problem": ""},
            {"severity": "minor", "problem": "second"},
            {"severity": "minor", "problem": "third"},
            "junk",
        ]
        notes = rules.review_notes(found)
        self.assertEqual(notes, ["fix: a nit (at a.rs:3)", "fix: second"])
        self.assertTrue(all(rules.small_fix(n) for n in notes))

    def test_the_scout_still_needs_a_yes(self):
        self.assertEqual(rules.BACKLOG_NEEDS_YES, ("scout",))


class Runner(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.home = Path(self.tmp.name).resolve() / "home"
        self.home.mkdir()
        saved = os.environ.get("PULSE_TEAM_HOME")
        os.environ["PULSE_TEAM_HOME"] = str(self.home)
        self.team = importlib.reload(importlib.import_module("team"))
        os.environ.pop("PULSE_TEAM_HOME", None) if saved is None else os.environ.__setitem__("PULSE_TEAM_HOME", saved)
        self.team.log = lambda msg: None

    def ideas(self):
        return self.team.rules.parse_ideas(self.team.IDEAS.read_text())

    def test_notes_join_the_list_alone_and_the_scouts_ideas_wait(self):
        b, t = self.team.backlog, self.team
        b.add(t.BACKLOG, "fix: a nit", "review")
        b.add(t.BACKLOG, "From the web", "scout")
        report = {"notes": []}
        t.from_chat({}, report)
        self.assertEqual([i["text"] for i in self.ideas()], ["fix: a nit"])
        self.assertIn("1 idea from the team's own backlog joined the list", report["notes"])
        # He deletes the line: the next run does not bring it back.
        t.IDEAS.write_text("# Pulse ideas\n\n")
        t.from_chat({}, {"notes": []})
        self.assertEqual(self.ideas(), [])
        self.assertEqual([r["state"] for r in t.backlog_rows()], ["unasked"])

    def test_his_yes_to_a_scout_idea_puts_it_on_the_list(self):
        t = self.team
        t.backlog.add(t.BACKLOG, "From the web", "scout", why="Rivals.")
        with t.chat.proposals() as items:
            items.append({"id": "a", "kind": "idea", "key": "market:x", "title": "From the web", "state": "approved"})
        t.from_chat({}, {"notes": []})
        self.assertEqual([i["text"] for i in self.ideas()], ["From the web"])
        (entry,) = t.backlog.load(t.BACKLOG)
        self.assertEqual((entry["source"], entry["why"], entry["listed"]), ("scout", "Rivals.", True))

    def test_restore_puts_the_ideas_that_ran_out_back(self):
        t = self.team
        with t.chat.proposals() as items:
            items += [
                {"id": "a", "kind": "idea", "key": "market:x", "title": "Ran out", "text": "Why: rivals.\n\nFrom the scout.", "state": "expired"},
                {"id": "b", "kind": "question", "key": "pr-1@", "title": "A question", "state": "expired"},
                {"id": "c", "kind": "idea", "key": "market:y", "title": "Built", "state": "consumed"},
            ]
        self.assertEqual(t.cmd_backlog(argparse.Namespace(restore=True)), 0)
        with t.chat.proposals() as items:
            self.assertEqual([p["state"] for p in items], ["queued", "expired", "consumed"])
            # One the scout has put to him again since is not asked twice.
            items += [
                {"id": "d", "kind": "idea", "key": "market:z", "title": "Again", "state": "expired"},
                {"id": "e", "kind": "idea", "key": "market:z", "title": "Again", "state": "sent"},
            ]
        t.cmd_backlog(argparse.Namespace(restore=True))
        with t.chat.proposals() as items:
            self.assertEqual([p["state"] for p in items][3:], ["expired", "sent"])
            del items[3:]
        (entry,) = t.backlog.load(t.BACKLOG)
        self.assertEqual((entry["text"], entry["source"], entry["why"]), ("Ran out", "scout", "Why: rivals."))
        self.assertEqual(t.cmd_backlog(argparse.Namespace(restore=True)), 0)  # twice changes nothing
        self.assertEqual(len(t.backlog.load(t.BACKLOG)), 1)

    def test_his_own_idea_is_his_and_listed(self):
        t = self.team
        t.cmd_idea(argparse.Namespace(text=["Make", "it", "faster"]))
        (entry,) = t.backlog.load(t.BACKLOG)
        self.assertEqual((entry["source"], entry["listed"]), ("nicola", True))


if __name__ == "__main__":
    unittest.main()
