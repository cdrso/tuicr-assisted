"""Tests for assisted.py. Run: python3 -I skills/tuicr-assisted-trust-calibration/test_assisted.py (hermetic: throwaway repos, no user git config)."""

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))  # -I drops the script directory from sys.path

ASSISTED_PY = HERE / "assisted.py"
EXAMPLE = HERE / "examples" / "basic.json"

GIT_ENV = dict(
    os.environ,
    GIT_CONFIG_GLOBAL="/dev/null",
    GIT_CONFIG_NOSYSTEM="1",
    GIT_AUTHOR_NAME="T",
    GIT_AUTHOR_EMAIL="t@example.invalid",
    GIT_COMMITTER_NAME="T",
    GIT_COMMITTER_EMAIL="t@example.invalid",
)


def git(d, *args):
    return subprocess.run(["git", "-C", str(d), *args], check=True, env=GIT_ENV, capture_output=True, text=True).stdout


def write(p, data):
    p = Path(p)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(data if isinstance(data, bytes) else data.encode())


def init(d):
    git(d, "init", "-q", "-b", "main")


def cli(*args):
    p = subprocess.run(
        [sys.executable, "-I", str(ASSISTED_PY), *args], env=GIT_ENV, capture_output=True, text=True, stdin=subprocess.DEVNULL
    )
    return p.returncode, p.stdout, p.stderr


def build_fixture(d):
    """Mirror of e2e/lib/e2e/repos.py::_build_git_repo (committed part only)."""
    init(d)
    d = Path(d)
    write(d / "README.md", "# demo\n\nfirst line\n")
    write(d / "src/main.rs", 'fn main() {\n    println!("hi");\n}\n')
    write(d / "src/lib.rs", "pub fn a() -> u32 { 1 }")
    write(d / "old_name.txt", "old name\nto be deleted\n")
    write(d / "gone.txt", "delete me\nline\n")
    write(d / "data.bin", b"\x00\x01\x02binary\x00")
    git(d, "add", "-A")
    git(d, "commit", "-qm", "base")
    write(d / "README.md", "# demo\n\nfirst line\nsecond line\n")
    write(d / "src/lib.rs", "pub fn a() -> u32 { 2 }\n")
    write(d / "notes_cjk.txt", "日本語のテキスト\n中文内容 mixed with ascii\n")
    write(d / "tabs.txt", "a\tb\tc\n\tindented\twith\ttabs\n")
    git(d, "rm", "-q", "gone.txt")
    git(d, "mv", "old_name.txt", "new_name.txt")
    write(d / "data.bin", b"\x00\x01\x03changed\x00")
    git(d, "add", "-A")
    git(d, "commit", "-qm", "feat: touch every file kind")
    write(d / "src/main.rs", 'fn main() {\n    println!("hello");\n}\n')
    git(d, "commit", "-qam", "fix: greeting")


class Base(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.dir = Path(self._tmp.name)
        self.repo = self.dir / "repo"
        self.repo.mkdir()

    def a_txt_repo(self):
        init(self.repo)
        write(self.repo / "a.txt", "alpha\nbeta\ngamma\n")
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-qm", "base")
        write(self.repo / "a.txt", "alpha\nBETA\ngamma\ndelta\n")

    def assisted(self, **over):
        g = {
            "assisted_version": 1,
            "chunks": [
                {
                    "id": "C1",
                    "title": "Edit a.txt",
                    "risk": {"level": "high", "source": "judge", "reasons": ["why"]},
                    "ranges": [{"file": "a.txt", "side": "new", "start": 2, "end": 2}],
                }
            ],
        }
        g.update(over)
        return g

    def write_assisted(self, g):
        p = self.dir / "assisted.json"
        p.write_text(json.dumps(g))
        return p

    def check(self, g, *extra, target=True):
        p = self.write_assisted(g)
        args = ["check", str(p)]
        if target:
            args += ["--repo", str(self.repo), "-w"]
        rc, out, err = cli(*args, *extra)
        return rc, (json.loads(out) if out.strip() else None), err


class TestAssisted(Base):
    def test_numbered_diff_line_numbers(self):
        self.a_txt_repo()
        rc, out, err = cli("numbered-diff", "--repo", str(self.repo), "-w")
        self.assertEqual(rc, 0, err)
        for want in ("    2       - beta", "          2 + BETA", "    3     3   gamma", "          4 + delta"):
            self.assertIn(want, out.splitlines())
        self.assertIn("@@ -1,3 +1,4 @@", out)
        self.assertIn("diff --git a/a.txt b/a.txt", out)

    def test_check_flags_lines_not_in_diff(self):
        self.a_txt_repo()
        g = self.assisted()
        g["chunks"][0]["ranges"] = [{"file": "a.txt", "start": 40, "end": 41}]
        rc, rep, _ = self.check(g)
        self.assertEqual(rc, 1)
        self.assertTrue(any("lines not in diff" in e["message"] for e in rep["errors"]), rep)

    def test_check_flags_unknown_file(self):
        self.a_txt_repo()
        g = self.assisted()
        g["chunks"][0]["ranges"] = [{"file": "nope.txt", "start": 1, "end": 1}]
        rc, rep, _ = self.check(g)
        self.assertEqual(rc, 1)
        self.assertTrue(any("file not in diff" in e["message"] for e in rep["errors"]), rep)

    def test_check_rejects_bad_enum(self):
        g = self.assisted()
        g["chunks"][0]["risk"]["level"] = "critical"
        rc, rep, _ = self.check(g, target=False)
        self.assertEqual(rc, 1)
        self.assertIn("chunks[0].risk.level", [e["where"] for e in rep["errors"]])

    def test_check_fix_fills_anchor_text(self):
        self.a_txt_repo()
        p = self.write_assisted(self.assisted())
        rc, out, err = cli("check", str(p), "--repo", str(self.repo), "-w", "--fix")
        self.assertEqual(rc, 0, out + err)
        fixed = json.loads(p.read_text())
        self.assertEqual(fixed["chunks"][0]["ranges"][0]["anchor_text"], "BETA")
        self.assertEqual([f.name for f in self.dir.iterdir() if f.name != "repo"], ["assisted.json"])

    def test_check_stale_anchor_text_is_error(self):
        self.a_txt_repo()
        g = self.assisted()
        g["chunks"][0]["ranges"][0]["anchor_text"] = "beta"
        rc, rep, _ = self.check(g)
        self.assertEqual(rc, 1)
        self.assertTrue(any("text changed (stale)" in e["message"] for e in rep["errors"]), rep)

    def test_check_warns_split_hunk(self):
        self.a_txt_repo()
        g = self.assisted()
        g["chunks"] = [
            {"id": "C1", "title": "one", "ranges": [{"file": "a.txt", "start": 1, "end": 1}]},
            {"id": "C2", "title": "two", "ranges": [{"file": "a.txt", "start": 3, "end": 3}]},
        ]
        rc, rep, _ = self.check(g)
        self.assertEqual(rc, 0, rep)
        self.assertTrue(any("hunk split across C1, C2" in w["message"] for w in rep["warnings"]), rep)

    def test_check_warns_unknown_field(self):
        g = self.assisted(colour=1)
        rc, rep, _ = self.check(g, target=False)
        self.assertEqual(rc, 0, rep)
        self.assertTrue(any("unknown field colour" in w["message"] for w in rep["warnings"]), rep)

    def test_check_requires_risk_source(self):
        g = self.assisted()
        del g["chunks"][0]["risk"]["source"]
        g["chunks"][0]["confidence"] = {"level": "low"}
        rc, rep, _ = self.check(g, target=False)
        self.assertEqual(rc, 1)
        errs = [(e["where"], e["message"]) for e in rep["errors"]]
        self.assertIn(("chunks[0].risk.source", "required"), errs)
        self.assertIn(("chunks[0].confidence.source", "required"), errs)

    def test_check_rejects_end_without_start(self):
        g = self.assisted()
        g["chunks"][0]["ranges"] = [{"file": "a.txt", "end": 3}]
        rc, rep, _ = self.check(g, target=False)
        self.assertEqual(rc, 1)
        self.assertIn(("chunks[0].ranges[0]", "end given without start"), [(e["where"], e["message"]) for e in rep["errors"]])
        g["chunks"][0]["ranges"] = [{"file": "a.txt", "start": 3}]
        rc, rep, _ = self.check(g, target=False)
        self.assertEqual(rc, 0, rep)

    def test_check_requires_finding_file_and_line(self):
        g = self.assisted(findings=[{"id": "F1", "level": "review", "title": "t"}])
        rc, rep, _ = self.check(g, target=False)
        self.assertEqual(rc, 1)
        errs = [(e["where"], e["message"]) for e in rep["errors"]]
        self.assertIn(("findings[0].file", "required"), errs)
        self.assertIn(("findings[0].line", "required"), errs)

    def test_check_warns_missing_chunk_title(self):
        g = self.assisted()
        del g["chunks"][0]["title"]
        g["chunks"].append({"id": "C2", "title": "", "ranges": [{"file": "a.txt"}]})
        rc, rep, _ = self.check(g, target=False)
        self.assertEqual(rc, 0, rep)
        warns = [(w["where"], w["message"]) for w in rep["warnings"]]
        self.assertIn(("chunks[0].title", "missing title"), warns)
        self.assertIn(("chunks[1].title", "missing title"), warns)

    def test_facts_tags_sensitive_paths(self):
        init(self.repo)
        write(self.repo / "README.md", "x\n")
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-qm", "base")
        write(self.repo / ".github/workflows/ci.yml", "on: push\n")
        write(self.repo / "Cargo.lock", "# lock\n")
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-qm", "more")
        rc, out, err = cli("facts", "--repo", str(self.repo), "-r", "HEAD~1..HEAD")
        self.assertEqual(rc, 0, err)
        facts = json.loads(out)
        tags = {f["path"]: f["tags"] for f in facts["files"]}
        self.assertIn("ci", tags[".github/workflows/ci.yml"])
        self.assertIn("deps", tags["Cargo.lock"])
        self.assertEqual(len(facts["touches"]), 2, facts["touches"])
        self.assertTrue(all(f["added"] == 1 for f in facts["files"]))

    def test_facts_untracked_and_rename(self):
        build_fixture(self.repo)
        write(self.repo / "new.txt", "u\n")
        rc, out, _ = cli("facts", "--repo", str(self.repo), "-r", "HEAD~2..HEAD")
        paths = {f["path"]: f["status"] for f in json.loads(out)["files"]}
        self.assertEqual(paths["new_name.txt"][0], "R")
        self.assertEqual(paths["gone.txt"], "D")
        rc, out, _ = cli("facts", "--repo", str(self.repo), "-w")
        self.assertIn("new.txt", [f["path"] for f in json.loads(out)["files"]])
        rc, out, _ = cli("facts", "--repo", str(self.repo), "-r", "HEAD~1..HEAD")
        self.assertNotIn("new.txt", [f["path"] for f in json.loads(out)["files"]])

    def untracked_repo(self):
        self.a_txt_repo()
        write(self.repo / "new.py", "def f():\n    return 1\n")
        g = self.assisted()
        g["chunks"].append({"id": "C2", "title": "New file", "ranges": [{"file": "new.py", "side": "new", "start": 1,
                                                                          "end": 2}]})
        return g

    def test_worktree_includes_untracked_files_like_tuicr(self):
        # tuicr's include_untracked defaults to true, so a -w assisted-review file must cover the change's new files.
        g = self.untracked_repo()
        rc, out, err = cli("facts", "--repo", str(self.repo), "-w")
        self.assertEqual(rc, 0, err)
        self.assertIn("new.py", [f["path"] for f in json.loads(out)["files"]])
        rc, out, err = cli("numbered-diff", "--repo", str(self.repo), "-w")
        self.assertEqual(rc, 0, err)
        self.assertIn("2 +     return 1", out)
        rc, rep, err = self.check(g)
        self.assertEqual(rc, 0, (rep, err))
        self.assertEqual(rep["unanchored"], [], rep)

    def test_no_untracked_leaves_new_files_out(self):
        g = self.untracked_repo()
        for cmd in ("facts", "numbered-diff"):
            rc, out, err = cli(cmd, "--repo", str(self.repo), "-w", "--no-untracked")
            self.assertEqual(rc, 0, err)
            self.assertNotIn("new.py", out)
        rc, rep, err = self.check(g, "--no-untracked")
        self.assertIn("file not in diff", json.dumps(rep), (rep, err))

    def test_show_lists_tour_in_order(self):
        g = self.assisted(task="t", summary="s")
        g["chunks"][0]["ranges"] = [{"file": "a.txt", "start": 2, "end": 4}]
        g["chunks"].append({"id": "C2", "title": "Second", "ranges": [{"file": "b.txt"}]})
        g["findings"] = [
            {"id": "F1", "level": "attention", "title": "Boom", "file": "a.txt", "line": 2,
             "failure_scenario": "it panics"}
        ]
        p = self.write_assisted(g)
        rc, out, err = cli("show", str(p))
        self.assertEqual(rc, 0, err)
        self.assertLess(out.index("C1 · "), out.index("C2 · "))
        self.assertIn("risk H (AI review)", out)
        self.assertIn("C2 · Second · risk ?", out)
        self.assertIn("a.txt:2-4", out)
        self.assertIn("▲ F1 a.txt:2 Boom", out)
        self.assertIn("model opinions, not verdicts", out.splitlines()[0])
        for bad in ("safe", "verified"):
            self.assertNotIn(bad, out.lower())

    def test_show_uses_ai_review_label(self):
        g = self.assisted(task="t", summary="s")
        g["producer"] = {"name": "judge", "model": "m"}
        g["judge_limits"] = ["no tests"]
        g["walkthrough"], g["walkthrough_source"] = "w", "judge"
        g["chunks"][0]["rationale"], g["chunks"][0]["rationale_source"] = "why", "judge"
        g["findings"] = [{"id": "F1", "level": "review", "title": "T", "file": "a.txt", "line": 2,
                          "source": "judge", "category": "claim"}]
        rc, out, err = cli("show", str(self.write_assisted(g)))
        self.assertEqual(rc, 0, err)
        self.assertNotIn("judge", out.lower())
        for want in ("risk H (AI review)", "(AI review, claim)", "Not checked by the AI review:",
                     "model opinions, not verdicts"):
            self.assertIn(want, out)

    def test_example_anchors_to_fixture(self):
        build_fixture(self.repo)
        rc, out, err = cli("check", str(EXAMPLE), "--repo", str(self.repo), "-r", "HEAD~2..HEAD")
        self.assertEqual(rc, 0, out + err)
        self.assertEqual(json.loads(out)["ok"], True)
        rc, out, err = cli("check", str(EXAMPLE))
        self.assertEqual(rc, 0, out + err)
        self.assertEqual(json.loads(out)["warnings"], [])


class TestMerge(Base):
    def setup_merge(self, author=None, judge=None):
        self.a_txt_repo()
        write(self.repo / "b.txt", "new\n")
        git(self.repo, "add", "-N", "b.txt")
        rc, out, err = cli("facts", "--repo", str(self.repo), "-w")
        self.assertEqual(rc, 0, err)
        self.facts_p = self.dir / "facts.json"
        self.facts_p.write_text(out)
        j = judge if judge is not None else {
            "walkthrough": "judge says",
            "chunks": self.assisted()["chunks"],
            "files": [{"path": "a.txt", "examined": True}],
            "findings": [],
            "judge_limits": ["limit"],
        }
        self.judge_p = self.dir / "judge.json"
        self.judge_p.write_text(json.dumps(j))
        self.author_p = self.dir / "author.json"
        if author is not None:
            self.author_p.write_text(json.dumps(author))
        self.out_p = self.dir / "out.json"

    def merge(self, with_author=False, scope="worktree"):
        args = ["merge", "--judge", str(self.judge_p), "--facts", str(self.facts_p), "--scope", scope,
                "--model", "claude-sonnet-5-5", "--started", "0", "-o", str(self.out_p)]
        if with_author:
            args += ["--author", str(self.author_p)]
        rc, out, err = cli(*args)
        self.assertEqual(rc, 0, out + err)
        return json.loads(self.out_p.read_text()), out

    def test_merge_author_fields_and_walkthrough_source(self):
        self.setup_merge(author={"task": "t", "summary": "s", "claims": ["c"], "walkthrough": "author says"})
        g, out = self.merge(with_author=True, scope="range")
        self.assertEqual(g["assisted_version"], 1)
        self.assertEqual(g["target"], {"vcs": "git", "scope": "range"})
        self.assertEqual((g["task"], g["summary"], g["claims"]), ("t", "s", ["c"]))
        self.assertEqual((g["walkthrough"], g["walkthrough_source"]), ("author says", "author"))
        self.assertEqual(g["judge_limits"], ["limit"])
        self.assertEqual(g["producer"]["name"], "tuicr-assisted-trust-calibration")
        self.assertEqual(g["producer"]["model"], "claude-sonnet-5-5")
        self.assertRegex(g["producer"]["created_at"], r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$")
        self.assertGreater(g["producer"]["duration_s"], 0)

    def test_merge_uses_judge_walkthrough_without_author(self):
        self.setup_merge()
        g, _ = self.merge()
        self.assertEqual((g["walkthrough"], g["walkthrough_source"]), ("judge says", "judge"))
        self.assertNotIn("task", g)
        self.assertEqual(g["target"]["scope"], "worktree")

    def test_merge_uses_judge_walkthrough_when_author_has_none(self):
        self.setup_merge(author={"task": "do x", "claims": ["c"]})
        g, _ = self.merge(with_author=True)
        self.assertEqual(g["task"], "do x")
        self.assertEqual((g.get("walkthrough"), g.get("walkthrough_source")), ("judge says", "judge"))

    def test_merge_adds_missing_files_unexamined(self):
        self.setup_merge()
        g, out = self.merge()
        by = {f["path"]: f for f in g["files"]}
        self.assertEqual(by["b.txt"]["examined"], False)
        self.assertTrue(by["a.txt"]["examined"])
        self.assertEqual(out.strip(), "merged: 1 chunks, 0 findings, 2 files")

    def test_merge_fact_strings(self):
        self.setup_merge()
        g, _ = self.merge()
        by = {f["path"]: f for f in g["files"]}
        self.assertEqual(by["b.txt"]["facts"], ["new file"])
        self.assertEqual(by["a.txt"]["facts"][0], "1 commits in 90 days")
        self.assertIn("previous change 0 days earlier", by["a.txt"]["facts"])

    def test_merge_output_passes_check(self):
        self.setup_merge()
        self.merge()
        rc, out, err = cli("check", str(self.out_p))
        self.assertEqual(rc, 0, out + err)


if __name__ == "__main__":
    unittest.main()
