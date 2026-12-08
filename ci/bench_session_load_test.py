# SPDX-FileCopyrightText: 2026 Tauminus contributors
# SPDX-License-Identifier: GPL-3.0-or-later

from contextlib import nullcontext, redirect_stdout
import io
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from bench_session_load import CPU_BUDGET, EXPECTED_MISSES, RESOURCE_ISSUE, RSS_BUDGET, check, cpu_percent, main


class LoadBudgetTest(unittest.TestCase):
    def setUp(self):
        self.report = {
            "attached": 64, "detached": 500, "hosts": 20, "journal_readers": 20,
            "backend_idle_peak_rss_kib": 128 * 1024 - 1, "webview_idle_peak_rss_kib": 1,
            "idle_seconds": 60, "idle_cpu_pct": 0.99,
            "status_ms": [1] * 37 + [99, 100, 101],
            "cap_reason": "at most 64 agent sessions can be attached at once: detach one first",
            "terminal_cap_reason": "cannot open more than 64 sessions",
        }

    @patch.dict(EXPECTED_MISSES, clear=True)
    def test_strict_budgets_and_nearest_rank(self):
        self.assertEqual(check(self.report), [])
        self.assertEqual(self.report["status_p95_ms"], 99)
        for key, limit in (
            ("backend_idle_peak_rss_kib", 128 * 1024), ("idle_cpu_pct", 1),
            ("status_ms", [1] * 37 + [100] * 3),
            ("journal_readers", 19), ("webview_idle_peak_rss_kib", 0),
        ):
            with self.subTest(key=key):
                self.assertEqual(len(check({**self.report, key: limit})), 1)
        with self.assertRaises(ValueError):
            check({**self.report, "status_ms": [1] * 39})

    def run_report(self, **changes):
        measured = {**self.report, "backend_idle_peak_rss_kib": 128 * 1024, "idle_cpu_pct": 1.0, **changes}
        with tempfile.TemporaryDirectory() as tmp, redirect_stdout(io.StringIO()) as output:
            with (
                patch("sys.argv", ["bench", "desktop", tmp]),
                patch("bench_session_load.measure", side_effect=lambda _app, _out, _scratch, report: report.update(measured)),
            ):
                status = main()
            saved = json.loads((Path(tmp) / "session-load.json").read_text())
        return status, saved, output.getvalue()

    def test_two_known_misses_warn_and_keep_measurements(self):
        status, report, log = self.run_report()
        self.assertEqual(status, 0)
        self.assertEqual(report["failed"], [])
        self.assertEqual(report["expected_misses"], {RSS_BUDGET: RESOURCE_ISSUE, CPU_BUDGET: RESOURCE_ISSUE})
        self.assertEqual(report["backend_idle_peak_rss_kib"], 128 * 1024)
        self.assertEqual(report["idle_cpu_pct"], 1.0)
        for name in (RSS_BUDGET, CPU_BUDGET):
            self.assertIn(f"::warning::{name} missed ({RESOURCE_ISSUE})", log)

    def test_passing_a_tracked_budget_requires_removing_its_expectation(self):
        for key, value, passed, missed in (
            ("backend_idle_peak_rss_kib", 128 * 1024 - 1, RSS_BUDGET, CPU_BUDGET),
            ("idle_cpu_pct", 0.99, CPU_BUDGET, RSS_BUDGET),
        ):
            with self.subTest(key=key):
                status, report, _ = self.run_report(**{key: value})
                self.assertEqual(status, 1)
                self.assertEqual(report["expected_misses"], {missed: RESOURCE_ISSUE})
                self.assertEqual(report["failed"], [f"{passed} passed: remove the expected miss ({RESOURCE_ISSUE})"])

    def test_known_resource_misses_do_not_mask_fixture_cap_or_latency_failures(self):
        for key, value, failure in (
            ("journal_readers", 19, "fixture population"),
            ("webview_idle_peak_rss_kib", 0, "webview RSS observed"),
            ("cap_reason", "", "65th stream refused"),
            ("terminal_cap_reason", "", "65th stream refused"),
            ("status_ms", [100] * 40, "event to Agents list p95 < 100 ms"),
        ):
            with self.subTest(key=key):
                status, report, _ = self.run_report(**{key: value})
                self.assertEqual(status, 1)
                self.assertEqual(report["failed"], [failure])
                self.assertEqual(set(report["expected_misses"]), {RSS_BUDGET, CPU_BUDGET})

    def test_invalid_resource_observations_are_not_expected_budget_misses(self):
        for key, value in (("idle_seconds", 59.999), ("idle_cpu_pct", -1), ("backend_idle_peak_rss_kib", 0)):
            with self.subTest(key=key):
                status, report, log = self.run_report(**{key: value})
                self.assertEqual(status, 1)
                self.assertTrue(report["failed"])
                self.assertNotIn("::warning::", log)

    def test_timeout_keeps_the_completed_one_tab_sample(self):
        baseline = {"idle_seconds": 60.2, "backend_idle_peak_rss_kib": 180_000}

        process = SimpleNamespace(pid=12)
        user = SimpleNamespace(pw_name="tester")
        pwd = SimpleNamespace(getpwuid=lambda uid: user)

        def reach_phase(path, proc, seconds):
            if path.name == "sshd.pid":
                path.write_text(str(proc.pid))
            elif path.name == "idle":
                self.assertTrue((path.parent / "baseline-sampled").exists())
                (path.parent / "native.json").write_text(json.dumps({"error": "fixture stopped"}))
                raise RuntimeError("idle missing")

        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            with (
                patch("sys.argv", ["bench", "desktop", tmp]),
                patch.dict("sys.modules", {"pwd": pwd}),
                patch("os.getuid", return_value=1000, create=True),
                patch("bench_session_load.sshd_fixture", return_value=(home / "config", home)),
                patch("bench_session_load.running", side_effect=lambda *a, **kw: nullcontext(process)),
                patch("bench_session_load.wait_for", side_effect=reach_phase),
                patch("bench_session_load.idle_window", return_value=baseline) as sample,
                patch("builtins.print"),
            ):
                self.assertEqual(main(), 1)
                sample.assert_called_once_with(process.pid)
            report = json.loads((home / "session-load.json").read_text())

        self.assertEqual(report["one_tab_baseline"], baseline)
        self.assertEqual(report["failed"], ["idle missing"])
        self.assertEqual(report["native"], {"error": "fixture stopped"})
        self.assertNotIn("backend_idle_peak_rss_kib", report)

    def test_one_core_and_pid_reuse(self):
        self.assertEqual(cpu_percent({(1, 8): (5, 1)}, {(1, 8): (65, 1)}, 60, 100), 1)
        with self.assertRaises(RuntimeError):
            cpu_percent({(1, 8): (5, 1)}, {(1, 9): (65, 1)}, 60, 100)


if __name__ == "__main__":
    unittest.main()
