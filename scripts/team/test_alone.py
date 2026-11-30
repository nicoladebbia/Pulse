"""Working without a yes, and its limits: the switch, the proof a trading
change needs, the day's money and the team's own brake."""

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
import rules  # noqa: E402

TRADE = "crates/pulse-fetcher/src/entry_filters.rs"
TEST = "research/x/README.md"
TODAY = dt.date(2026, 11, 30)


class Rules(unittest.TestCase):
    def test_the_backtest_comes_before_the_trading_code(self):
        self.assertTrue(rules.trading_violations([("M", TRADE)]))
        self.assertTrue(rules.proof_first([[TEST], ["src/a.ts"], [TRADE]]))
        self.assertFalse(rules.proof_first([[TRADE], [TEST]]))
        self.assertFalse(rules.proof_first([[TEST, TRADE]]))  # one commit proves no order
        self.assertFalse(rules.proof_first([[TRADE]]))
        self.assertFalse(rules.proof_first([[TEST]]))
        self.assertFalse(rules.proof_first([]))

    def test_proof_needs_all_three(self):
        good = [[TEST], [TRADE]]
        self.assertEqual(rules.trading_proof(good, "t 2.4 vs 2", True), "")
        self.assertIn("before the trading code", rules.trading_proof([[TRADE]], "t 2.4", True))
        self.assertIn("no account", rules.trading_proof(good, "  ", True))
        for said in (False, None, "true", 1):
            self.assertIn("did not confirm", rules.trading_proof(good, "t 2.4", said))

    def test_two_merges_taken_back_in_a_week_put_the_brake_on(self):
        rows = [
            {"day": "2026-11-30", "what": "undone"},
            {"day": "2026-11-24", "what": "undone"},
            {"day": "2026-11-23", "what": "undone"},  # eight days ago
            {"day": "2026-11-29", "what": "merged"},
        ]
        self.assertIn("2 merged changes were taken back", rules.brake(rows, TODAY))
        self.assertEqual(rules.brake(rows[1:], TODAY), "")
        # what was taken back before it was switched on does not count
        at = [{"day": "2026-11-30", "at": "09:00", "what": "undone"}, {"day": "2026-11-30", "at": "11:00", "what": "undone"}]
        self.assertEqual(rules.brake(at, TODAY, "2026-11-30 10:00"), "")
        self.assertTrue(rules.brake(at, TODAY, "2026-11-30 09:00"))

    def test_a_mark_moved_after_the_trading_code_is_no_proof(self):
        self.assertFalse(rules.proof_first([[TEST], [TRADE], [TEST]]))
        self.assertTrue(rules.proof_first([[TEST], [TRADE], ["src/a.ts"], [TRADE]]))

    def test_alone_only_after_an_undo_and_a_rollback_were_tried(self):
        self.assertIn("an undo and a rollback", rules.rehearsed([]))
        self.assertIn("a rollback has not", rules.rehearsed([{"what": "undone"}]))
        self.assertEqual(rules.rehearsed([{"what": "undone"}, {"what": "rolled_back"}]), "")


class Switch(unittest.TestCase):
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
        self.sent = []
        real = self.team.chat.send  # the chat module is shared with the other tests
        self.addCleanup(setattr, self.team.chat, "send", real)
        self.team.chat.send = lambda text, **kw: self.sent.append(text)

    def switch(self, to):
        return self.team.cmd_autonomy(argparse.Namespace(what="features", to=to))

    def rehearse(self):
        for what in ("undone", "rolled_back"):
            self.team.agents.note(self.team.LEDGER, {"what": what, "pr": "1"}, dt.datetime(2026, 10, 1))

    def ideas(self):
        ideas = self.team.IDEAS
        return [i["text"] for i in self.team.rules.parse_ideas(ideas.read_text())] if ideas.exists() else []

    def test_it_asks_first_until_switched_and_cannot_be_switched_unrehearsed(self):
        self.assertFalse(self.team.features_alone())
        self.assertEqual(self.team.needs_yes(), ("scout",))
        self.assertEqual(self.switch("on"), 1)
        self.assertFalse(self.team.features_alone())
        self.rehearse()
        self.assertEqual(self.switch("on"), 0)
        self.assertTrue(self.team.features_alone())
        self.assertEqual(self.team.needs_yes(), ())
        self.assertEqual(self.switch("off"), 0)
        self.assertFalse(self.team.features_alone())
        self.assertEqual(self.team.cmd_autonomy(argparse.Namespace(what=None, to=None)), 0)

    def test_switched_on_the_scouts_ideas_join_the_list_alone(self):
        t = self.team
        t.backlog.add(t.BACKLOG, "From the web", "scout")
        t.from_chat({}, {"notes": []})
        self.assertEqual(self.ideas(), [])
        self.rehearse()
        self.switch("on")
        t.from_chat({}, {"notes": []})
        self.assertEqual(self.ideas(), ["From the web"])

    def test_an_unreadable_backlog_vouches_for_no_idea(self):
        t = self.team
        job = {"kind": "idea", "title": "Anything"}
        self.assertTrue(t.his_own(job))  # no backlog yet: the list is his
        t.BACKLOG.write_text("{broken")
        self.assertFalse(t.his_own(job))
        self.assertTrue(t.his_own({"kind": "main", "title": "fix main"}))

    def test_an_undo_still_gets_its_sessions_when_the_money_is_spent(self):
        t = self.team
        run = {"spent_before": t.COST_CAP, "cost": 0.0, "shift": "night", "job": {"kind": "idea"}}
        self.assertIn("was spent", t.session("p", self.home, {}, 1, "x", run)["error"])
        t.subprocess.Popen = t.subprocess.run = lambda *a, **kw: (_ for _ in ()).throw(OSError("started"))
        self.addCleanup(importlib.reload, t.subprocess)
        run["job"] = {"kind": "undo"}
        try:
            out = t.session("p", self.home, {}, 1, "x", run)
        except (OSError, KeyError):  # it got past the cap and began to start one
            out = {"error": "started"}
        self.assertNotIn("was spent", out.get("error") or "")

    def test_a_file_that_says_anything_but_true_is_no(self):
        for text in ('{"features": "yes"}', '{"features": 1}', "[true]", "junk"):
            self.team.AUTONOMY.write_text(text)
            self.assertFalse(self.team.features_alone(), text)

    def test_the_brake_switches_it_off_and_says_so(self):
        self.rehearse()
        self.switch("on")
        report = {"notes": []}
        self.team.apply_brake(report)
        self.assertTrue(self.team.features_alone())  # the old rehearsal is no reason
        for pr in ("8", "9"):
            self.team.agents.note(self.team.LEDGER, {"what": "undone", "pr": pr})
        self.team.apply_brake(report)
        self.assertFalse(self.team.features_alone())
        self.assertIn("put its own brake on", report["notes"][0])
        self.assertEqual(len(self.sent), 1)
        self.team.apply_brake(report)  # once
        self.assertEqual(len(self.sent), 1)

    def test_no_session_starts_once_the_days_money_is_spent(self):
        def no(*a, **kw):
            self.fail("a session was started")

        self.team.sh = no
        run = {"cost": 5.0, "spent_before": self.team.COST_CAP - 5, "dir": self.home}
        got = self.team.session("p", self.home, {}, 1, "x-build", run)
        self.assertEqual((got["ok"], got["error"]), (False, "the day's $25 for AI was spent"))

    def test_the_days_spend_is_todays_only(self):
        today = dt.date.today().isoformat()
        self.assertEqual(self.team.spent_today({"spent": {"2020-01-01": 9.0}}), 0)
        self.assertEqual(self.team.spent_today({"spent": {today: 9.5}}), 9.5)
        self.assertEqual(self.team.spent_today({}), 0)


if __name__ == "__main__":
    unittest.main()
