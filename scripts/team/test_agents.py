"""The scorecard counts what sessions left behind (agents.py)."""

import datetime as dt
import json
import tempfile
import unittest
from pathlib import Path

import agents

TODAY = dt.date(2026, 11, 30)


def closing(data=None, cost=1.0, turns=10, ms=60000, error=False):
    return json.dumps(
        {
            "type": "result",
            "is_error": error,
            "total_cost_usd": cost,
            "num_turns": turns,
            "duration_ms": ms,
            "usage": {"output_tokens": 500},
            "permission_denials": [{}],
            "structured_output": data,
        }
    )


def review(verdict, *severities):
    return closing({"verdict": verdict, "findings": [{"severity": s} for s in severities]})


class OneSession(unittest.TestCase):
    def test_a_build_a_fix_and_a_review_are_told_apart_by_the_files_name(self):
        b = agents.session_record("2026-11-19", "idea-dark-mode-1a2b3c-build.json", closing({"status": "done"}, 8.5))
        self.assertEqual((b["role"], b["job"], b["part"]), ("builder", "idea-dark-mode-1a2b3c", "build"))
        self.assertEqual((b["ok"], b["outcome"], b["cost"], b["turns"], b["seconds"]), (True, "done", 8.5, 10, 60))
        self.assertEqual((b["tokens_out"], b["denials"]), (500, 1))
        f = agents.session_record("2026-11-19", "pr-53-fix2.json", closing({"status": "done"}))
        self.assertEqual((f["role"], f["job"], f["part"]), ("builder", "pr-53", "fix"))
        r = agents.session_record("2026-11-19", "pr-53-review2.json", review("fail", "major", "minor", "minor", "odd"))
        self.assertEqual((r["role"], r["outcome"]), ("reviewer", "fail"))
        self.assertEqual((r["blocker"], r["major"], r["minor"]), (0, 1, 2))

    def test_the_scouts_stream_is_read_from_its_last_result_line(self):
        stream = '{"type":"system"}\n' + closing({"products": []}, 0.5) + "\n"
        s = agents.session_record("2026-11-30", "1130-023006-market.jsonl", stream)
        self.assertEqual((s["role"], s["ok"], s["cost"]), ("scout", True, 0.5))

    def test_a_session_that_left_no_report_is_a_failure_with_its_reason(self):
        for text, outcome in (
            ("\n[timed out after 75 min]", "timeout"),
            ('{"type":"system"}\n' * 50 + "\n[timed out after 30 min]", "timeout"),
            ("\n[stopped: paused from Telegram]", "stepped aside"),
            ("API Error: 529 Overloaded", "error"),
            (closing({"status": "done"}, error=True), "error"),
            (closing(None), "error"),
        ):
            with self.subTest(text=text[:30]):
                rec = agents.session_record("2026-11-16", "idea-x-build.json", text)
                self.assertEqual((rec["ok"], rec["outcome"]), (False, outcome))

    def test_other_files_are_not_sessions(self):
        for name in ("report.json", "pr-53-1-checks.log", "notes.json"):
            self.assertIsNone(agents.session_record("2026-11-16", name, "{}"))


class FromTheFolders(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.home = Path(self.tmp.name)
        self.put("2026-11-29_0230", "idea-a-build.json", closing({"status": "done"}, 8.0))
        self.put("2026-11-29_0230", "idea-a-review1.json", review("fail", "major"))
        self.put("2026-11-29_0230", "idea-a-fix1.json", closing({"status": "done"}, 2.0))
        self.put("2026-11-29_0230", "idea-a-review2.json", review("pass", "minor"))
        self.put("2026-11-29_0230", "idea-b-build.json", closing({"status": "needs_user"}, 0.5))
        self.put("2026-11-29_0230", "pr-9-review1.json", review("pass"))
        self.put(
            "2026-11-29_0230",
            "report.json",
            json.dumps(
                {
                    "jobs": [
                        {"kind": "idea", "key": "idea-a", "pr": 12, "result": "merged", "minutes": 30},
                        {"kind": "idea", "key": "idea-b", "result": "needs_user"},
                        {"kind": "pr", "pr": 9, "result": "merged"},  # an old report: no key
                    ]
                }
            ),
        )
        self.put("2026-11-10_0230", "idea-old-build.json", closing({"status": "done"}, 5.0))
        self.put("2026-11-10_0230", "report.json", json.dumps({"jobs": [{"key": "idea-old", "result": "merged"}]}))
        self.put("2026-11-29_0230", "idea-cut-build.json", "")  # cut off: counted as a failure
        self.put("not-a-run", "idea-z-build.json", closing({"status": "done"}))
        (self.home / "proposals.json").write_text(
            json.dumps(
                [
                    {"kind": "idea", "key": "market:x", "state": "consumed", "created": "2026-11-25T02:33", "sent_at": "2026-11-25T08:00", "answered_at": "2026-11-25T09:00"},
                    {"kind": "idea", "key": "market:y", "state": "expired", "created": "2026-11-25T02:33", "sent_at": "2026-11-26T08:00"},
                    {"kind": "idea", "key": "market:z", "state": "queued", "created": "2026-11-25T02:33"},
                    {"kind": "question", "key": "idea-b", "state": "sent", "created": "2026-11-29T02:40", "sent_at": "2026-11-29T08:00"},
                ]
            )
        )

    def put(self, folder, name, text):
        d = self.home / "runs" / folder
        d.mkdir(parents=True, exist_ok=True)
        (d / name).write_text(text)

    def test_the_week_counts_each_agent_from_its_own_sessions(self):
        agents.note(self.home / "ledger.jsonl", {"what": "text", "ok": True, "cost": 0.1}, dt.datetime(2026, 11, 28, 9))
        agents.note(self.home / "ledger.jsonl", {"what": "text", "ok": False, "cost": 0}, dt.datetime(2026, 11, 28, 10))
        agents.note(self.home / "ledger.jsonl", {"what": "undone", "pr": "12"}, dt.datetime(2026, 11, 30, 10))
        with open(self.home / "ledger.jsonl", "a") as f:
            f.write("half a li")
        week, month = agents.build(self.home, TODAY)
        self.assertEqual(
            week["builder"],
            {"sessions": 4, "jobs": 3, "merged": 1, "asked": 1, "failed": 1, "fix_rounds": 1, "cost": 10.5, "cost_per_merge": 10.5},
        )
        r = week["reviewer"]
        self.assertEqual((r["sessions"], r["passed"], r["sent_back"], r["major"], r["minor"], r["missed"]), (3, 2, 1, 1, 1, 1))
        self.assertEqual(week["scout"]["ideas"], 3)
        s = week["scout"]
        self.assertEqual((s["taken"], s["put_off"], s["lost"]), (1, 1, 1))
        self.assertEqual(week["talker"], {"sessions": 2, "answered": 1, "failed": 1, "cost": 0.1})
        # The PR that was only finished counts for the team, not the builder.
        self.assertEqual(week["team"]["merged"], 2)
        t = week["team"]
        # The question sent yesterday can still be answered: only one ran out.
        self.assertEqual((t["undone"], t["questions"], t["unanswered"], t["uncounted"]), (1, 3, 1, 0))
        self.assertEqual(month["builder"]["jobs"], 4)  # the month reaches back to the 10th
        self.assertEqual(month["team"]["merged"], 3)

    def test_the_text_and_the_page_say_it_in_words_and_flag_a_bad_sign(self):
        agents.note(self.home / "ledger.jsonl", {"what": "undone", "pr": "12"}, dt.datetime(2026, 11, 30, 10))
        week, month = agents.build(self.home, TODAY)
        text = agents.as_text(week, month)
        self.assertIn("The team, last 7 days: 2 changes merged, 1 undone, 3 questions to you (1 ran out unanswered), $", text)
        self.assertIn("• 7 days: 3 jobs, 1 merged, 1 handed back to you, 1 failed, 1 fix round, $10.50 a merged change of its own", text)
        self.assertIn("Watch out: passed a change that was undone later", text)
        self.assertIn("Telegram agent\n• 7 days: no work", text)
        page = agents.as_html(week, month)
        self.assertIn('<section id="agents">', page)
        self.assertIn("passed a change that was undone later", page)

    def test_an_empty_folder_gives_an_empty_card_not_an_error(self):
        week, _ = agents.build(self.home / "nowhere", TODAY)
        self.assertEqual(
            week["team"],
            {"merged": 0, "undone": None, "questions": 0, "unanswered": 0, "cost": 0, "uncounted": 0},
        )
        # Nothing was ever written about merges: the card does not say "0 undone".
        self.assertNotIn("undone", agents.as_text(week, week))
        self.assertEqual(agents.line("builder", week), "no work")

    def test_few_jobs_raise_no_flag_and_many_stops_do(self):
        card = {"builder": {"jobs": 3, "asked": 2, "fix_rounds": 0}}
        self.assertEqual(agents.warning("builder", card), "")
        card["builder"].update(jobs=6, asked=3)
        self.assertIn("hands back", agents.warning("builder", card))

    def test_page_text_from_a_session_is_escaped(self):
        week, month = agents.build(self.home, TODAY)
        self.assertNotIn("<script", agents.as_html(week, month))


if __name__ == "__main__":
    unittest.main()
