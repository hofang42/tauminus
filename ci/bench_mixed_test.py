# SPDX-FileCopyrightText: 2026 Tauminus contributors
# SPDX-License-Identifier: GPL-3.0-or-later

import copy
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from bench_mixed import check, configure_desktop, main, sample_memory


class WebKitMemoryTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.proc = Path(temp.name)
        self.report = {"samples": [], "webkitMemory": []}
        self.web = {(21, 300): (19, 234, "WebKitWebProces"), (22, 301): (8, 100, "WebKitNetworkPr")}
        for (pid, start), (_, _, name) in self.web.items():
            directory = self.proc / str(pid)
            directory.mkdir()
            (directory / "stat").write_text(f"{pid} ({name}) S " + "0 " * 18 + str(start))
            (directory / "smaps_rollup").write_text(
                "00400000-00500000 ---p 00000000 00:00 0 [rollup]\n"
                "Rss: 250 kB\nPss: 140 kB\nAnonymous: 90 kB\n"
                "Private_Clean: 17 kB\nPrivate_Dirty: 73 kB\nShared_Clean: 150 kB\nShared_Dirty: 10 kB\n"
                "Pss_Anon: 85 kB\nPss_File: 50 kB\nPss_Shmem: 5 kB\n"
            )

    def sample(self, elapsed=0.012, discovery_error=None):
        with (patch("bench_mixed.process_sample", return_value=({(8, 1): (0, 1024, "app")}, self.web),
                    side_effect=discovery_error),
              patch("bench_mixed.time.time", return_value=123.5),
              patch("bench_mixed.time.perf_counter", side_effect=[10.0, 10.0 + elapsed])):
            delay = sample_memory(8, self.report, self.proc)
        return self.report["webkitMemory"][-1], delay

    def test_rollups_keep_the_original_rss_and_cadence(self):
        detail, delay = self.sample()
        self.assertEqual(self.report["samples"], [[123500, 1024, 334, "21/300,22/301"]])
        self.assertEqual(detail["atMs"], self.report["samples"][0][0])
        self.assertAlmostEqual(detail["elapsedMs"], 12)
        self.assertAlmostEqual(delay, .988)
        web, network = detail["processes"]
        self.assertEqual((web["pid"], web["startTicks"], web["name"], web["statRssKiB"]),
                         (21, 300, "WebKitWebProces", 234))
        self.assertEqual(network["statRssKiB"], 100)
        self.assertEqual(web["smapsRollupKiB"]["Rss"], 250)
        self.assertEqual(web["smapsRollupKiB"]["Private_Dirty"], 73)
        self.assertEqual(web["smapsRollupKiB"]["Pss_File"], 50)

    def test_missing_rollup_and_replacement_are_explicit_per_process_gaps(self):
        (self.proc / "21" / "smaps_rollup").unlink()
        stat = self.proc / "22" / "stat"
        stat.write_text(stat.read_text().replace("301", "401"))
        detail, delay = self.sample(1.2)
        missing, replaced = detail["processes"]
        self.assertIn("error", missing)
        self.assertIn("identity", replaced["error"])
        self.assertNotIn("smapsRollupKiB", missing)
        self.assertNotIn("smapsRollupKiB", replaced)
        self.assertEqual(self.report["samples"][0][2], 334)
        self.assertEqual(delay, 0)

    def test_discovery_gap_retains_the_gate_sample_and_diagnostic_reason(self):
        detail, _ = self.sample(discovery_error=RuntimeError("no live WebKit web-content process"))
        self.assertEqual(self.report["samples"], [[123500, 0, 0, ""]])
        self.assertEqual(detail["processes"], [])
        self.assertIn("no live WebKit", detail["error"])

    def test_incomplete_rollup_preserves_other_pid_and_artifact_after_failure(self):
        (self.proc / "21" / "smaps_rollup").write_text("Rss: 7 kB\n")
        detail, _ = self.sample()
        missing, observed = detail["processes"]
        self.assertIn("missing smaps_rollup fields", missing["error"])
        self.assertNotIn("smapsRollupKiB", missing)
        self.assertEqual(observed["smapsRollupKiB"]["Rss"], 250)

        def interrupted(_binary, _xtask, _out, _scratch, report):
            report.update(self.report)
            raise RuntimeError("desktop exited")

        artifact = self.proc / "out"
        args = ["bench_mixed", __file__, __file__, str(artifact)]
        with patch("sys.argv", args), patch("bench_mixed.measure", interrupted), patch("builtins.print"):
            self.assertEqual(main(), 1)
        saved = json.loads((artifact / "mixed.json").read_text())
        self.assertEqual(saved["failed"], ["desktop exited"])
        self.assertEqual(saved["webkitMemory"], [detail])


class ScratchDesktopTest(unittest.TestCase):
    def test_saved_host_matches_the_issued_endpoint(self):
        with tempfile.TemporaryDirectory() as temp:
            home = Path(temp) / "home"
            configure_desktop(home, "benchuser", 49173, Path(temp) / "client")
            config = home / "config/io.github.kkloudtarus.tauminus"
            host, = json.loads((config / "hosts.json").read_text())["hosts"]
            self.assertEqual((host["id"], host["address"]), ("mixed-sftp", "127.0.0.1"))
            self.assertEqual(host["settings"]["user"], "benchuser")
            self.assertEqual(host["settings"]["port"], 49173)
            self.assertEqual(host["settings"]["identityFiles"], [str(Path(temp) / "client")])


class MixedBudgetTest(unittest.TestCase):
    def setUp(self):
        self.panes = [1, 2, 3, 4]
        self.report = {
            "baseline": [0, 6000],
            "scenario": {"startedAt": 8000, "endedAt": 68000, "completed": True,
                         "frames": 3421, "droppedShare": 179 / 3600, "maxGapMs": 50,
                         "coverage": {"droppedFrames": 179, "frameTailMs": 0, "emptyRefreshSlots": 179,
                                      "firstInputAt": 8050, "lastInputAt": 67900,
                                      "maxInputGapMs": 310, "observedInputs": 210},
                         "latencyMs": {"n": 210, "p99": 49.99}},
            "panes": self.panes, "agent": "fixture-key", "transfer": 9,
            "overlap": [[t, t + 1, t * 100, 1, t, t, t, t, t, t] for t in range(8000, 68001, 2000)],
            "samples": [[t, 1024, 2048, "wk/7"] for t in range(0, 68001, 1000)],
            "downloadVerified": True,
        }

    def test_observed_load_within_all_budgets(self):
        self.assertEqual(check(self.report), [])

    def test_faster_callbacks_cannot_replace_earlier_empty_slots(self):
        s = self.report["scenario"]
        s.update(frames=3600, droppedShare=0, maxGapMs=20)
        s["coverage"].update(droppedFrames=0, emptyRefreshSlots=200)
        self.assertIn("no callback in 200/3600 complete 60 Hz intervals, budget <5%", check(self.report))

    def test_nine_ms_does_not_add_a_complete_refresh_deadline(self):
        s = self.report["scenario"]
        s.update(endedAt=68009, frames=3600, droppedShare=180 / 3780)
        s["coverage"].update(droppedFrames=180, emptyRefreshSlots=180)
        self.assertIn("stalls lost 180/3600 fixed 60 Hz frames, budget <5%", check(self.report))

    def test_faults_are_independent(self):
        changes = {
            "five percent": lambda r: r["scenario"].update(droppedShare=.05),
            "fifty ms": lambda r: r["scenario"]["latencyMs"].update(p99=50),
            "mid-flood RSS spike": lambda r: r["samples"][35].__setitem__(2, 2048 + 48829),
            "missing webview": lambda r: r["samples"][35].__setitem__(2, 0),
            "replacement webview": lambda r: r["samples"][35].__setitem__(3, "wk/8"),
            "RSS sampling gap": lambda r: r["samples"].__delitem__(slice(11, 21)),
            "static transfer": lambda r: [s.__setitem__(2, 100) for s in r["overlap"]],
            "silent agent": lambda r: [s.__setitem__(1, 100) for s in r["overlap"]],
            "flood never reached a pane": lambda r: [s.__setitem__(3, 0) for s in r["overlap"]],
            "missing pane": lambda r: r.update(panes=[1, 2, 3, 3]),
            "only outside interval": lambda r: r.update(overlap=[[7000, 1, 1, 1], [69000, 9, 9, 1]]),
            "corrupt download": lambda r: r.update(downloadVerified=False),
            "one frame": lambda r: r["scenario"].update(frames=1, droppedShare=0),
            "tail hides a stall": lambda r: r["scenario"]["coverage"].update(frameTailMs=4000),
            "one probe": lambda r: r["scenario"]["latencyMs"].update(n=1),
            "late probes": lambda r: r["scenario"]["coverage"].update(firstInputAt=35000),
            "missing mid-run probes": lambda r: r["scenario"]["coverage"].update(maxInputGapMs=10000),
            "frozen second flood": lambda r: [s.__setitem__(5, 22) for s in r["overlap"]],
            "third flood parsed but never painted": lambda r: [s.__setitem__(9, 0) for s in r["overlap"]],
        }
        for name, change in changes.items():
            with self.subTest(name=name):
                report = copy.deepcopy(self.report)
                change(report)
                self.assertTrue(check(report))

    def test_alternating_agent_and_transfer_progress_is_not_a_shared_interval(self):
        for i, point in enumerate(self.report["overlap"]):
            point[1] = 10 + i // 2
            point[2] = 10 + (i + 1) // 2
        self.assertTrue(check(self.report))

    def test_six_isolated_joint_intervals_do_not_cover_a_minute(self):
        for i, point in enumerate(self.report["overlap"]):
            point[5] = i // 5
        self.assertTrue(check(self.report))
        self.assertEqual(self.report["jointWindow"]["longestMs"], 2000)
        self.assertEqual(self.report["jointWindow"]["totalMs"], 12000)

    def test_steady_slow_refreshes_count_the_missing_60_hz_slots(self):
        for gap, shown, lost in ((20, 3000, 600), (24, 2500, 1100)):
            with self.subTest(gap=gap):
                report = copy.deepcopy(self.report)
                report["scenario"].update(frames=shown, maxGapMs=gap, droppedShare=0)
                report["scenario"]["coverage"]["droppedFrames"] = 0
                self.assertTrue(check(report))
                self.assertEqual(report["frameBudget"]["elapsedMissing"], lost)
                self.assertAlmostEqual(report["frameBudget"]["droppedShare"], lost / 3600)

    def test_fast_callbacks_cannot_hide_stalls_against_the_fixed_60_hz_budget(self):
        scenario = self.report["scenario"]
        scenario.update(frames=4254, maxGapMs=1100, droppedShare=195 / (4254 + 195))
        scenario["coverage"]["droppedFrames"] = 195
        self.assertTrue(check(self.report))
        self.assertAlmostEqual(self.report["frameBudget"]["stalledShareAt60Hz"], 195 / 3600)

    def test_terminal_refresh_deadline_and_exact_five_percent_budget(self):
        for tail, lost, invalid in ((249.999, 14, False), (250, 14, True),
                                    (249.999, 179, False), (250, 180, True)):
            with self.subTest(tail=tail, lost=lost):
                report = copy.deepcopy(self.report)
                scenario = report["scenario"]
                scenario.update(frames=3600, maxGapMs=250, droppedShare=lost / (3600 + lost))
                scenario["coverage"].update(frameTailMs=tail, droppedFrames=lost)
                self.assertEqual(bool(check(report)), invalid)


if __name__ == "__main__":
    unittest.main()
