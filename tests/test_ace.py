from __future__ import annotations

import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
from pathlib import Path

from ace.__main__ import main


class AceCliTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        (self.root / "auth").mkdir()
        (self.root / "tests").mkdir()
        (self.root / "auth" / "session.rs").write_text(
            """
pub struct SessionTimeoutPolicy {
    idle_seconds: u64,
}

impl SessionTimeoutPolicy {
    pub fn is_expired(&self, last_activity_at: u64, now: u64) -> bool {
        now - last_activity_at > self.idle_seconds
    }
}
""".strip()
            + "\n",
            encoding="utf-8",
        )
        (self.root / "auth" / "middleware.rs").write_text(
            """
use crate::auth::session::SessionTimeoutPolicy;

pub fn check_timeout(policy: &SessionTimeoutPolicy, last_activity_at: u64, now: u64) -> bool {
    policy.is_expired(last_activity_at, now)
}
""".strip()
            + "\n",
            encoding="utf-8",
        )
        (self.root / "auth" / "oauth.rs").write_text(
            """
// idle session timeout appears in this comment but the file is unrelated.
pub fn oauth_callback() {}
""".strip()
            + "\n",
            encoding="utf-8",
        )
        (self.root / "tests" / "session_timeout.rs").write_text(
            """
use auth::session::SessionTimeoutPolicy;

#[test]
fn test_idle_session_timeout() {
    assert!(true);
}
""".strip()
            + "\n",
            encoding="utf-8",
        )

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def run_main(self, argv: list[str]) -> int:
        with redirect_stdout(StringIO()), redirect_stderr(StringIO()):
            return main(argv)

    def test_index_and_find_symbol(self) -> None:
        self.assertEqual(self.run_main(["--repo", str(self.root), "index"]), 0)
        self.assertEqual(self.run_main(["--repo", str(self.root), "find-symbol", "SessionTimeoutPolicy"]), 0)

    def test_context_bundle_contains_implementation_and_tests(self) -> None:
        self.assertEqual(self.run_main(["--repo", str(self.root), "index"]), 0)
        from ace.__main__ import build_context, namespace_from

        bundle = build_context(
            namespace_from(
                {"repo": str(self.root)},
                task="fix idle session timeout",
                budget=12000,
                focus_path=None,
                memory_budget=2000,
            )
        )
        paths = set(bundle["suggested_edit_scope"])
        self.assertIn("auth/session.rs", paths)
        self.assertIn("tests/session_timeout.rs", paths)
        self.assertGreater(bundle["budget"]["estimated_tokens"], 0)

    def test_test_summary_extracts_failure_location(self) -> None:
        failing = self.root / "fail.py"
        failing.write_text(
            "import sys\nprint('FAILED test_idle_session_timeout')\nprint('tests/session_timeout.rs:4 expected true')\nsys.exit(1)\n",
            encoding="utf-8",
        )
        from ace.__main__ import compress_log

        summary = compress_log(["python", "fail.py"], 1, failing.read_text(encoding="utf-8"), 1000)
        self.assertEqual(summary["status"], "failed")
        self.assertEqual(summary["locations"][0]["path"], "tests/session_timeout.rs")

    def test_mcp_dispatch_context(self) -> None:
        self.assertEqual(self.run_main(["--repo", str(self.root), "index"]), 0)
        from ace.__main__ import dispatch_tool

        result = dispatch_tool(
            "build_context_bundle",
            {"repo": str(self.root), "task": "fix idle session timeout", "token_budget": 12000},
        )
        self.assertEqual(result["interpretation"]["intent"], "bugfix")
        self.assertTrue(result["primary_evidence"])


if __name__ == "__main__":
    unittest.main()
