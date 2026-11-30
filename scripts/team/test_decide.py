"""Decide instead of ask: what a builder may settle itself, the one morning a
week questions go out, and an answer in plain words."""

from __future__ import annotations

import datetime as dt
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import page  # noqa: E402
import rules  # noqa: E402

WAITING = [
    {"key": "idea-a-111111", "title": "Paid live trading", "question": "Sell it?"},
    {"key": "idea-b-222222", "title": "The rest of: Listen", "question": "Which voice?"},
]


class Questions(unittest.TestCase):
    def test_questions_go_out_on_monday_morning(self):
        at = rules.question_time
        self.assertEqual(at(dt.datetime(2026, 12, 2, 3, 0)), dt.datetime(2026, 12, 7, 8, 0))  # a Wednesday night
        self.assertEqual(at(dt.datetime(2026, 12, 7, 2, 45)), dt.datetime(2026, 12, 7, 8, 0))  # Monday's own night
        self.assertEqual(at(dt.datetime(2026, 12, 7, 8, 0)), dt.datetime(2026, 12, 14, 8, 0))
        self.assertEqual(at(dt.datetime(2026, 12, 6, 23, 0)), dt.datetime(2026, 12, 7, 8, 0))

    def test_a_question_is_not_due_before_its_morning(self):
        p = {"kind": "question", "state": "queued", "not_before": "2026-12-07T08:00:00"}
        self.assertEqual(rules.due_proposals([p], dt.datetime(2026, 12, 4, 9)), [])
        self.assertEqual(rules.due_proposals([p], dt.datetime(2026, 12, 7, 8, 1)), [p])

    def test_decisions_are_short_plain_lines(self):
        raw = ["  Named it  Listen. ", "", 3, None, "x" * 400] + [f"d{n}" for n in range(20)]
        got = rules.decisions(raw)
        self.assertEqual(got[0], "Named it Listen.")
        self.assertEqual(len(got[1]), 240)
        self.assertEqual(len(got), rules.DECISIONS_MAX)
        self.assertEqual(rules.decisions("no list"), [])
        self.assertEqual(rules.decisions_text([]), "")
        self.assertIn("### Decided without asking\n\n- Named it Listen.", rules.decisions_text(got[:1]))


class Answers(unittest.TestCase):
    def plan(self, actions, waiting=WAITING):
        return rules.talk_plan(actions, [], False, waiting=waiting)

    def test_an_answer_names_a_stopped_idea_by_its_number(self):
        plan = self.plan([{"kind": "answer", "idea": 2, "text": " A calm  one "}])
        self.assertEqual(
            plan["now"], [{"kind": "answer", "idea": "idea-b-222222", "title": "The rest of: Listen", "text": "A calm one"}]
        )
        self.assertEqual(plan["confirm"], [])

    def test_an_answer_to_nothing_that_waits_is_dropped(self):
        for act in (
            {"kind": "answer", "idea": 3, "text": "x"},
            {"kind": "answer", "idea": 0, "text": "x"},
            {"kind": "answer", "idea": True, "text": "x"},
            {"kind": "answer", "idea": "1", "text": "x"},
            {"kind": "answer", "idea": 1, "text": "  "},
        ):
            self.assertEqual(self.plan([act])["now"], [], act)
        self.assertEqual(self.plan([{"kind": "answer", "idea": 1, "text": "x"}], waiting=None)["now"], [])

    def test_one_answer_an_idea(self):
        acts = [{"kind": "answer", "idea": 1, "text": "yes"}, {"kind": "answer", "idea": 1, "text": "no"}]
        self.assertEqual([a["text"] for a in self.plan(acts)["now"]], ["yes"])


class Runner(unittest.TestCase):
    def setUp(self):
        import importlib, os, tempfile  # noqa: E401

        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        home = Path(self.tmp.name).resolve() / "home"
        home.mkdir()
        saved = os.environ.get("PULSE_TEAM_HOME")
        os.environ["PULSE_TEAM_HOME"] = str(home)
        self.team = importlib.reload(importlib.import_module("team"))
        os.environ.pop("PULSE_TEAM_HOME", None) if saved is None else os.environ.__setitem__("PULSE_TEAM_HOME", saved)
        self.team.log = lambda msg: None

    def test_a_question_with_a_dash_does_not_change_the_idea(self):
        t = self.team
        t.IDEAS.write_text(
            "- [?] Add a dark mode — Should it follow the system — or be a toggle?\n"
            "- [?] His own — with a dash — Which one?\n"
        )
        t.backlog.add(t.BACKLOG, "His own — with a dash", "nicola")
        first, second = t.waiting_ideas()
        self.assertEqual((first["title"], first["question"]), ("Add a dark mode", "Should it follow the system — or be a toggle?"))
        self.assertEqual((second["title"], second["question"]), ("His own — with a dash", "Which one?"))
        text = t.rules.reopen_idea(t.IDEAS.read_text(), first["key"])
        self.assertIn("- [ ] Add a dark mode\n", text)

    def test_only_an_idea_that_stopped_with_a_question_can_be_answered(self):
        t = self.team
        t.IDEAS.write_text("- [?] Asked — Which?\n- [?] Refused — it asked for a secret\n- [?] Broke — 3 nights in a row\n")
        t.backlog.note_try(t.BACKLOG, "Asked", "needs_user", "Which?")
        t.backlog.note_try(t.BACKLOG, "Refused", "blocked", "it asked for a secret")
        t.backlog.note_try(t.BACKLOG, "Broke", "error", "x")
        self.assertEqual([w["title"] for w in t.waiting_ideas()], ["Asked"])

    def test_an_answered_question_is_not_texted_on_monday(self):
        t = self.team
        t.IDEAS.write_text("- [?] Asked — Which?\n")
        (w,) = t.waiting_ideas()
        with t.chat.proposals() as items:
            items.append({"id": "q", "kind": "question", "key": "k", "job": w["key"], "state": "queued", "not_before": "2026-12-07T08:00:00"})
        t.do_now({"kind": "answer", "idea": w["key"], "title": w["title"], "text": "the first"}, False)
        t.from_chat({}, {"notes": []})
        with t.chat.proposals() as items:
            self.assertEqual(items[0]["state"], "consumed")


class Page(unittest.TestCase):
    def test_ideas_that_wait_for_an_answer_are_one_quiet_line(self):
        report = {
            "ideas": [
                {"text": "Paid live trading — Sell it?", "state": "waiting"},
                {"text": "The rest of: Listen — Which voice?", "state": "waiting"},
                {"text": "Open one", "state": "open"},
            ]
        }
        (line,) = page.needs_you(report)
        self.assertIn("2 ideas wait for an answer from you", line)
        self.assertIn("Paid live trading; The rest of: Listen", line)
        self.assertNotIn("Sell it?", line)

    def test_the_brief_tells_the_builder_to_decide(self):
        text = (Path(__file__).resolve().parent / "TEAM.md").read_text().split("# Brief for sessions", 1)[1]
        self.assertIn("Decide, do not ask", text)
        self.assertIn("`decisions`", text)
        self.assertIn("real money or the live broker", text)


if __name__ == "__main__":
    unittest.main()
