"""Releasing without a yes: when the team may, the check of the new app, and
the way back when the check or the first briefing fails."""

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

NOW = dt.datetime(2026, 11, 30, 9, 0)
SHA = "a" * 40


class Rules(unittest.TestCase):
    def test_a_release_alone_needs_a_merge_a_green_main_and_a_new_day(self):
        ok = dict(merged=2, new=3, main_ok=True, released="2026-11-29", today="2026-11-30", paused=False)
        self.assertEqual(rules.release_alone(**ok), "")
        self.assertIn("paused", rules.release_alone(**{**ok, "paused": True}))
        self.assertIn("merged nothing", rules.release_alone(**{**ok, "merged": 0}))
        self.assertIn("checks", rules.release_alone(**{**ok, "main_ok": False}))
        for new in (0, None):
            self.assertIn("nothing new", rules.release_alone(**{**ok, "new": new}))
        self.assertIn("one release a day", rules.release_alone(**{**ok, "released": "2026-11-30"}))

    def test_one_briefing_made_clears_a_release_and_one_not_made_does_not_blame_it(self):
        since = NOW - dt.timedelta(hours=5)
        fail = lambda h: ("brief_fail", since + dt.timedelta(hours=h), "morning 1")  # noqa: E731
        before = ("brief_fail", since - dt.timedelta(hours=1), "morning 1")
        self.assertEqual(rules.briefing_since([before], since, NOW), "wait")
        self.assertEqual(rules.briefing_since([before, ("brief_done", NOW, "morning")], since, NOW), "done")
        self.assertEqual(rules.briefing_since([fail(1), fail(2)], since, NOW), "wait")  # no network at 08:00
        self.assertEqual(rules.briefing_since([fail(1), fail(2), ("brief_done", NOW, "y")], since, NOW), "done")
        self.assertEqual(rules.briefing_since([fail(1), fail(2), fail(3)], since, NOW), "failed")
        self.assertEqual(rules.briefing_since([("manage_ok", NOW, "")], since, NOW), "wait")
        old = NOW - dt.timedelta(hours=37)
        self.assertEqual(rules.briefing_since([], old, NOW), "gone")
        self.assertEqual(rules.briefing_since([("brief_fail", NOW, "x")], old, NOW), "failed")
        self.assertEqual(rules.briefing_since(None, since, NOW), "gone")


class Alone(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.home = Path(self.tmp.name).resolve() / "home"
        self.home.mkdir()
        saved = os.environ.get("PULSE_TEAM_HOME")
        os.environ["PULSE_TEAM_HOME"] = str(self.home)
        self.team = t = importlib.reload(importlib.import_module("team"))
        os.environ.pop("PULSE_TEAM_HOME", None) if saved is None else os.environ.__setitem__("PULSE_TEAM_HOME", saved)
        t.log = lambda msg: None
        self.sent = []
        real = t.chat.send  # the chat module is shared with the other tests
        self.addCleanup(setattr, t.chat, "send", real)
        t.chat.send = lambda text, **kw: self.sent.append(text)
        self.spawned = []
        t.spawn = lambda args, logname: self.spawned.append(args) or True
        t.paused = lambda: False
        t.main_checks = lambda sha: "pass"
        t.release_facts = lambda: {"last": "v0.8.7", "next": "v0.8.8", "sha": SHA, "new": 4}
        self.migrations = ""
        t.git = lambda *a, **kw: (0, self.migrations if a[0] == "diff" else "")
        self.rolled = []
        t.cmd_rollback = lambda args: self.rolled.append(args) or 0

    def night(self, *results):
        return {"jobs": [{"result": r} for r in results], "notes": []}

    def test_a_night_with_a_merge_starts_one_release(self):
        t, state = self.team, {}
        report = self.night("merged", "stopped")
        t.auto_release(report, state)
        self.assertEqual(self.spawned, [["release-finish", "v0.8.8", SHA, "--auto"]])
        self.assertEqual(state["released"], dt.date.today().isoformat())
        self.assertIn("releasing v0.8.8 by itself", report["notes"][0])
        t.auto_release(report, state)  # one a day
        self.assertEqual(len(self.spawned), 1)
        self.assertIn("one release a day", report["notes"][-1])

    def test_no_release_without_a_merge_or_on_a_red_main(self):
        t = self.team
        report = self.night("stopped")
        t.auto_release(report, {})
        self.assertEqual((self.spawned, report["notes"]), ([], []))
        t.main_checks = lambda sha: "fail"
        report = self.night("merged")
        t.auto_release(report, {})
        self.assertEqual(self.spawned, [])
        self.assertIn("no release tonight", report["notes"][0])

    def test_a_change_to_the_databases_shape_is_never_released_alone(self):
        self.migrations = "migrations/050_x.sql\n"
        report, state = self.night("merged"), {}
        self.team.auto_release(report, state)
        self.assertEqual((self.spawned, state), ([], {}))
        self.assertIn("shape of Pulse's database", report["notes"][0])

    def test_a_release_that_fails_its_check_goes_back_and_switches_itself_off(self):
        t = self.team
        t.save_json(t.AUTONOMY, {"features": True, "releases": True})
        said = t.back_after("v0.8.8", "the new app did not stay open")
        self.assertEqual(len(self.rolled), 1)
        self.assertIn("put the previous version back", said)
        self.assertFalse(t.releases_alone())
        self.assertTrue(t.features_alone())
        t.cmd_rollback = lambda args: 1
        self.assertIn("needs a look now", t.back_after("v0.8.8", "x"))

    def followup(self, events, installed="0.8.8"):
        t = self.team
        t.save_json(t.RELEASE_CHECK, {"tag": "v0.8.8", "at": (dt.datetime.now() - dt.timedelta(hours=2)).isoformat()})
        t.watch.read_events = lambda path, **kw: events
        t.installed_version = lambda: installed
        t.release_followup()

    def test_the_first_briefing_is_waited_for_then_judged(self):
        t = self.team
        real = t.watch.read_events
        self.addCleanup(setattr, t.watch, "read_events", real)
        self.followup([])
        self.assertTrue(t.RELEASE_CHECK.exists())  # still waiting
        self.followup([("brief_done", dt.datetime.now(), "morning")])
        self.assertFalse(t.RELEASE_CHECK.exists())
        self.assertEqual((self.rolled, self.sent), ([], []))
        self.assertTrue(any(r.get("what") == "release_ok" for r in t.agents.read_ledger(t.LEDGER)))
        self.followup([("brief_fail", dt.datetime.now(), "morning 1")])
        self.assertEqual(self.rolled, [])  # one try not made is routine
        self.followup([("brief_fail", dt.datetime.now(), "morning 1")] * 3)
        self.assertEqual(len(self.rolled), 1)
        self.assertIn("no briefing was made", self.sent[0])
        self.assertFalse(t.RELEASE_CHECK.exists())

    def test_a_failed_briefing_on_another_version_rolls_nothing_back(self):
        t = self.team
        real = t.watch.read_events
        self.addCleanup(setattr, t.watch, "read_events", real)
        self.followup([("brief_fail", dt.datetime.now(), "morning 1")] * 3, installed="0.8.9")
        self.assertEqual((self.rolled, self.sent), ([], []))

    def check(self, codes, installed="0.8.8"):
        t = self.team
        t.installed_version = lambda: installed
        t.app_running = lambda: True
        t.sh = lambda *a, **kw: (0, "", "")
        self.addCleanup(setattr, t.time, "sleep", t.time.sleep)
        t.time.sleep = lambda s: None
        fetcher = self.home / "pulse-fetcher"
        fetcher.write_text("")
        real = (t.watch.FETCHER, t.watch.exit_code)
        self.addCleanup(lambda: (setattr(t.watch, "FETCHER", real[0]), setattr(t.watch, "exit_code", real[1])))
        t.watch.FETCHER = fetcher
        left = list(codes)
        t.watch.exit_code = lambda cmd, **kw: left.pop(0)
        return t.self_check("v0.8.8")

    def test_the_check_blames_the_release_only_for_what_is_the_releases(self):
        self.assertEqual(self.check([0]), "")
        self.assertEqual(self.check([3]), "")  # the market is closed: an answer
        self.assertEqual(self.check([1, None, 1]), "")  # the broker was not reachable
        self.assertEqual(self.check([1, 0]), "")
        self.assertIn("did not start", self.check([2]))
        self.assertIn("not v0.8.8", self.check([0], installed="0.8.7"))
        self.team.installed_version = lambda: "0.8.8"
        self.team.app_running = lambda: False
        self.assertIn("did not stay open", self.team.self_check("v0.8.8"))

    def test_a_release_built_after_the_switch_went_off_is_not_installed(self):
        t = self.team
        said = []
        self.addCleanup(setattr, t.chat, "bot", t.chat.bot)
        t.chat.bot = lambda: type("L", (), {"say": lambda self, text: said.append(text)})()
        t.tag_release = lambda tag, sha: ""
        t.release_outcome = lambda tag: "success"
        t.install_release = lambda tag, app=None: self.fail("installed")
        t.cmd_release_finish(argparse.Namespace(tag="v0.8.8", sha=SHA, auto=True))
        self.assertIn("did not install it", said[0])

    def test_the_switch_needs_the_rehearsal_and_keeps_the_other_switch(self):
        t = self.team
        on = argparse.Namespace(what="releases", to="on")
        self.assertEqual(t.cmd_autonomy(on), 1)
        for what in ("undone", "rolled_back"):
            t.agents.note(t.LEDGER, {"what": what, "pr": "1"}, dt.datetime(2026, 10, 1))
        t.cmd_autonomy(argparse.Namespace(what="features", to="on"))
        self.assertEqual(t.cmd_autonomy(on), 0)
        self.assertTrue(t.releases_alone() and t.features_alone())
        now = t.autonomy()
        self.assertTrue(now["on_at"] and now["releases_since"])
        stamp = now["on_at"]
        t.save_json(t.AUTONOMY, {**now, "on_at": "2026-01-01 00:00"})
        t.cmd_autonomy(on)  # the other switch's stamp stays
        self.assertEqual(t.autonomy()["on_at"], "2026-01-01 00:00", stamp)
        t.cmd_autonomy(argparse.Namespace(what="releases", to="off"))
        self.assertFalse(t.releases_alone())
        self.assertTrue(t.features_alone())


if __name__ == "__main__":
    unittest.main()
