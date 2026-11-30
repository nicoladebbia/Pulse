"""Taking things back: an undo of a merged pull request and a rollback of the
installed app. The whole undo job is played in test_team.Jobs."""

from __future__ import annotations

import argparse
import importlib
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import rules  # noqa: E402

SHA = "a" * 40


class Rules(unittest.TestCase):
    def test_an_undo_request_needs_a_number_and_a_full_commit(self):
        job = rules.undo_job({"pr": 9, "sha": SHA, "title": "Bad", "file": "/x/9.json"})
        self.assertEqual((job["kind"], job["key"], job["undo"], job["title"]), ("undo", "undo-9", 9, "Undo #9: Bad"))
        for req in [{"pr": "9", "sha": SHA}, {"pr": True, "sha": SHA}, {"pr": 9, "sha": "abc"}, {"pr": 9}]:
            self.assertIsNone(rules.undo_job(req))

    def test_the_previous_version_is_the_release_right_below(self):
        tags = ["v0.8.7", "v0.8.6", "v0.8.5", "nightly", "v0.9.0"]
        self.assertEqual(rules.previous_version(tags, "0.8.7"), "v0.8.6")
        self.assertEqual(rules.previous_version(tags, "0.8.5"), "")
        self.assertEqual(rules.previous_version(tags, "what"), "")
        self.assertEqual(rules.previous_version(["v0.9.0", "v0.10.0"], "0.11.0"), "v0.10.0")

    def test_an_undo_and_a_rollback_are_only_a_plan(self):
        plan = rules.talk_plan([{"kind": "undo", "pr": 9}, {"kind": "undo", "pr": 9}, {"kind": "rollback"}], [], False)
        self.assertEqual([s["kind"] for s in plan["confirm"]], ["undo", "rollback"])
        self.assertEqual(plan["now"], [])
        self.assertEqual(plan["confirm"][0]["pr"], 9)

    def test_an_undo_comes_before_the_release_that_ships_it(self):
        plan = rules.talk_plan([{"kind": "release"}, {"kind": "undo", "pr": 9}], [], False)
        kinds = [s["kind"] for s in plan["confirm"]]
        if "release" in kinds:  # a release may be refused for other reasons here
            self.assertEqual(kinds, ["undo", "release"])
        else:
            self.assertEqual(kinds, ["undo"])

    def test_a_paused_team_takes_nothing_back_but_may_roll_back(self):
        plan = rules.talk_plan([{"kind": "undo", "pr": 9}, {"kind": "rollback"}], [], True)
        self.assertEqual([s["kind"] for s in plan["confirm"]], ["rollback"])
        self.assertIn("undo #9: the team is paused", plan["refused"])

    def test_junk_undo_numbers_are_ignored(self):
        plan = rules.talk_plan([{"kind": "undo", "pr": "9"}, {"kind": "undo", "pr": True}, {"kind": "undo"}], [], False)
        self.assertEqual(plan["confirm"], [])


class Commands(unittest.TestCase):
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
        self.sent, self.spawned, self.ran = [], [], []
        self.team.chat.send = lambda text, **kw: self.sent.append(text)
        self.team.spawn = lambda args, logname: self.spawned.append(args) or True
        self.team.cmd_run = lambda args: self.ran.append(args) or 0
        self.view = {"state": "MERGED", "title": "Bad", "mergeCommit": {"oid": SHA}, "baseRefName": "main"}
        self.releases = [{"tagName": t} for t in ("v0.8.7", "v0.8.6")]
        self.team.gh_json = lambda *a: self.view if a[:2] == ("pr", "view") else self.releases
        self.team.installed_version = lambda: "0.8.7"
        self.migrations = ""
        self.team.git = lambda *a, **kw: (0, self.migrations if a[0] == "diff" else "")

    def undo(self, **over):
        return self.team.cmd_undo(argparse.Namespace(**{"pr": 9, "later": False, "tell": False, **over}))

    def test_an_undo_is_written_down_and_run_at_once(self):
        self.assertEqual(self.undo(), 0)
        (job,) = self.team.undo_jobs()
        self.assertEqual((job["undo"], job["sha"]), (9, SHA))
        self.assertEqual(self.ran[0].only, "undo-9")

    def test_later_only_writes_it_down(self):
        self.assertEqual(self.undo(later=True), 0)
        self.assertEqual(len(self.team.undo_jobs()), 1)
        self.assertEqual(self.ran, [])

    def test_what_was_never_merged_is_not_taken_back(self):
        self.view["state"] = "OPEN"
        self.assertEqual(self.undo(tell=True), 1)
        self.assertEqual(self.team.undo_jobs(), [])
        self.assertIn("nothing to take back", self.sent[0])

    def test_nothing_is_taken_back_twice(self):
        self.team.agents.note(self.team.LEDGER, {"what": "undone", "pr": "9"})
        self.assertEqual(self.undo(), 1)
        self.assertEqual(self.ran, [])

    def test_a_rollback_goes_one_release_back(self):
        self.assertEqual(self.team.rollback_plan(), ("0.8.7", "v0.8.6", ""))
        ok, said = self.team.rollback_step({})
        self.assertTrue(ok)
        self.assertIn("v0.8.6", said)
        self.assertEqual(self.spawned, [["rollback", "--tell"]])

    def test_no_rollback_across_a_change_of_the_database(self):
        self.migrations = "migrations/050_x.sql\n"
        now, back, why = self.team.rollback_plan()
        self.assertIn("changed the shape of Pulse's database", why)
        ok, said = self.team.rollback_step({})
        self.assertFalse(ok)
        self.assertEqual(self.spawned, [])
        self.assertEqual(self.team.cmd_rollback(argparse.Namespace(dry=False, tell=False)), 1)

    def test_no_rollback_without_an_older_release_or_a_readable_app(self):
        self.releases = [{"tagName": "v0.8.7"}, {"tagName": "v0.8.6", "isDraft": True}]
        self.assertIn("no release older", self.team.rollback_plan()[2])
        self.team.installed_version = lambda: ""
        self.assertIn("could not be read", self.team.rollback_plan()[2])

    def test_a_dry_rollback_changes_nothing(self):
        self.team.install_release = lambda *a, **kw: self.fail("installed")
        self.assertEqual(self.team.cmd_rollback(argparse.Namespace(dry=True, tell=False)), 0)

    def test_an_undo_step_starts_the_undo(self):
        self.assertEqual(self.team.undo_step({"pr": 9})[0], True)
        self.assertEqual(self.spawned, [["undo", "9", "--tell"]])
        self.assertEqual(self.team.undo_step({"pr": "9"})[0], False)


if __name__ == "__main__":
    unittest.main()
