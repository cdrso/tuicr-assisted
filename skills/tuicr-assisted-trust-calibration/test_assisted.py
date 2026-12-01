"""Tests for assisted.py. Run: python3 -I skills/tuicr-assisted-trust-calibration/test_assisted.py (hermetic: throwaway repos, no user git config)."""

import hashlib
import json
import os
import shutil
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


def cli(*args, env=None):
    p = subprocess.run(
        [sys.executable, "-I", str(ASSISTED_PY), *args],
        env=env or GIT_ENV,
        capture_output=True,
        text=True,
        stdin=subprocess.DEVNULL,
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
        self.assertIn("priority H (assistant)", out)
        self.assertIn("C2 · Second · priority ?", out)
        self.assertIn("a.txt:2-4", out)
        self.assertIn("▲ high priority · F1 a.txt:2 Boom", out)
        self.assertIn("pointers, not verdicts", out.splitlines()[0])
        for bad in ("safe", "verified"):
            self.assertNotIn(bad, out.lower())

    def test_show_uses_assistant_wording(self):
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
        for want in ("priority H (assistant)", "△ worth a look · F1 a.txt:2 T", "(claim)",
                     "The assistant did not look at:", "pointers, not verdicts", "Prepared by m",
                     "Walkthrough (assistant)", "why (assistant)"):
            self.assertIn(want, out)
        for bad in ("AI review", "model opinion", "Not checked", "risk H"):
            self.assertNotIn(bad, out)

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


def commit_file(d, name, content, msg):
    write(Path(d) / name, content)
    git(d, "add", "-A")
    git(d, "commit", "-qm", msg)
    return git(d, "rev-parse", "HEAD").strip()


def gitdir(d):
    return git(d, "rev-parse", "--absolute-git-dir").strip()


class TestLocation(Base):
    def loc(self, *target, repo=None, env=None):
        rc, out, err = cli("location", "--repo", str(repo or self.repo), *target, env=env)
        self.assertEqual(rc, 0, out + err)
        path = out.strip()
        self.assertTrue(os.path.isabs(path), path)
        self.assertTrue(os.path.isdir(os.path.dirname(path)), path)
        return path

    def since(self, base, repo=None):
        return os.path.join(gitdir(repo or self.repo), "tuicr-assisted", "since", f"{base}.json")

    def history(self):
        init(self.repo)
        self.c1 = commit_file(self.repo, "a.txt", "one\n", "c1")
        self.c2 = commit_file(self.repo, "a.txt", "one\ntwo\n", "c2")
        self.c3 = commit_file(self.repo, "a.txt", "one\ntwo\nthree\n", "c3")

    def saved_diff(self, *target, env=None):
        """Run facts + merge --diff-out for the target and return the saved companion diff text."""
        rc, out, err = cli("facts", "--repo", str(self.repo), *target, env=env)
        self.assertEqual(rc, 0, err)
        (self.dir / "facts.json").write_text(out)
        (self.dir / "judge.json").write_text(json.dumps({"chunks": [], "judge_limits": ["x"]}))
        diff_p = self.dir / "out" / "x.diff"
        diff_p.parent.mkdir(exist_ok=True)
        rc, out, err = cli(
            "merge", "--judge", str(self.dir / "judge.json"), "--facts", str(self.dir / "facts.json"),
            "--scope", "range", "--model", "m", "--started", "0", "-o", str(self.dir / "out" / "x.json"),
            "--repo", str(self.repo), *target, "--diff-out", str(diff_p), env=env,
        )  # fmt: skip
        self.assertEqual(rc, 0, out + err)
        return diff_p.read_text()

    def test_location_worktree_is_since_the_head_sha(self):
        self.a_txt_repo()
        head = git(self.repo, "rev-parse", "HEAD").strip()
        self.assertEqual(len(head), 40)
        self.assertEqual(self.loc("-w"), self.since(head))
        first = self.loc("-w")
        git(self.repo, "commit", "-qam", "moves HEAD")
        second = self.loc("-w")
        self.assertEqual(second, self.since(git(self.repo, "rev-parse", "HEAD").strip()))
        self.assertNotEqual(first, second)

    def test_location_range_uses_resolved_a(self):
        self.history()
        self.assertEqual(self.loc("-r", "HEAD~2..HEAD"), self.since(self.c1))
        self.assertRegex(self.since(self.c1), r"since/[0-9a-f]{40}\.json$")
        self.assertEqual(self.loc("-r", f"{self.c2}..{self.c3}"), self.since(self.c2))

    def test_location_three_dot_uses_merge_base(self):
        init(self.repo)
        m0 = commit_file(self.repo, "a.txt", "base\n", "m0")
        git(self.repo, "checkout", "-qb", "feature")
        commit_file(self.repo, "f.txt", "f\n", "f1")
        git(self.repo, "checkout", "-q", "main")
        m1 = commit_file(self.repo, "a.txt", "base\nmain moved\n", "m1")
        self.assertNotEqual(m0, m1)
        self.assertEqual(self.loc("-r", "main...feature"), self.since(m0))

    def test_location_single_revision_uses_first_parent(self):
        self.history()
        self.assertEqual(self.loc("-r", self.c3), self.since(self.c2))
        self.assertEqual(self.loc("-r", "HEAD~1"), self.since(self.c1))

    def test_location_root_commit_and_unborn_head(self):
        self.history()
        self.assertEqual(self.loc("-r", self.c1), self.since("root"))
        unborn = self.dir / "unborn"
        unborn.mkdir()
        init(unborn)
        self.assertEqual(self.loc("-w", repo=unborn), self.since("root", repo=unborn))

    def test_location_linked_worktree_has_its_own_git_dir(self):
        self.history()
        wt = self.dir / "wt"
        git(self.repo, "worktree", "add", "-q", "--detach", str(wt))
        in_wt = self.loc("-w", repo=wt)
        self.assertEqual(in_wt, self.since(git(wt, "rev-parse", "HEAD").strip(), repo=wt))
        self.assertNotEqual(in_wt, self.loc("-w"))
        self.assertIn(os.path.join("worktrees", "wt", "tuicr-assisted"), in_wt)

    def test_single_revision_diff_equals_git_diff(self):
        self.history()
        self.assertEqual(self.saved_diff("-r", self.c3), git(self.repo, "diff", f"{self.c3}^", self.c3))
        rc, out, err = cli("numbered-diff", "--repo", str(self.repo), "-r", self.c3)
        self.assertEqual(rc, 0, err)
        self.assertIn("    2     2   two", out.splitlines())
        self.assertIn("          3 + three", out.splitlines())

    def test_single_revision_root_commit_diffs_against_empty_tree(self):
        self.history()
        empty = git(self.repo, "hash-object", "-t", "tree", "/dev/null").strip()
        self.assertEqual(self.saved_diff("-r", self.c1), git(self.repo, "diff", empty, self.c1))

    def worktree(self, *target):
        wt = self.dir / "judge-wt"
        rc, out, err = cli("worktree", "--repo", str(self.repo), *target, str(wt))
        return rc, wt, out + err

    def test_worktree_for_a_range_is_at_its_head_commit(self):
        self.history()
        before = git(self.repo, "status", "--porcelain") + git(self.repo, "rev-parse", "HEAD")
        rc, wt, msg = self.worktree("-r", f"{self.c1}..{self.c2}")  # B is not HEAD
        self.assertEqual(rc, 0, msg)
        self.assertEqual(git(wt, "rev-parse", "HEAD").strip(), self.c2)
        self.assertEqual((wt / "a.txt").read_text(), "one\ntwo\n")
        self.assertEqual(git(self.repo, "status", "--porcelain") + git(self.repo, "rev-parse", "HEAD"), before)
        self.assertEqual((self.repo / "a.txt").read_text(), "one\ntwo\nthree\n")  # the checkout is untouched
        for _ in range(2):  # removing twice is fine
            rc, out, err = cli("worktree-remove", "--repo", str(self.repo), str(wt))
            self.assertEqual(rc, 0, out + err)
            self.assertFalse(wt.exists())
        self.assertNotIn(str(wt), git(self.repo, "worktree", "list"))

    def test_worktree_without_a_dir_lives_under_a_predictable_parent_and_cleans_leftovers(self):
        self.history()
        tmpd = self.dir / "tmpd"
        tmpd.mkdir()
        env = dict(GIT_ENV, TMPDIR=str(tmpd))
        parent = tmpd / "tuicr-assisted-worktrees" / hashlib.sha1(gitdir(self.repo).encode()).hexdigest()[:16]
        other = self.dir / "other"  # an unrelated worktree of the same repo
        git(self.repo, "worktree", "add", "-q", "--detach", str(other))
        target = ("-r", f"{self.c1}..{self.c2}")
        rc, out, err = cli("worktree", "--repo", str(self.repo), *target, env=env)
        self.assertEqual(rc, 0, out + err)
        first = Path(out.strip())
        self.assertEqual(git(first, "rev-parse", "HEAD").strip(), self.c2)
        self.assertTrue(str(first).startswith(str(parent) + os.sep), first)
        # the run dies here: no worktree-remove. The next run cleans up before it creates its own.
        rc, out, err = cli("worktree", "--repo", str(self.repo), *target, env=env)
        self.assertEqual(rc, 0, out + err)
        second = Path(out.strip())
        self.assertNotEqual(first, second)
        self.assertFalse(first.exists())
        listing = git(self.repo, "worktree", "list", "--porcelain")
        self.assertNotIn(str(first), listing)
        self.assertIn(str(second), listing)
        self.assertIn(str(other), listing)  # unrelated worktree untouched
        self.assertIn(str(self.repo), listing)  # so is the user's checkout
        self.assertEqual((self.repo / "a.txt").read_text(), "one\ntwo\nthree\n")
        cli("worktree-remove", "--repo", str(self.repo), str(second), env=env)

    def test_worktree_cleanup_ignores_worktrees_outside_the_parent(self):
        self.history()
        tmpd = self.dir / "tmpd2"
        tmpd.mkdir()
        env = dict(GIT_ENV, TMPDIR=str(tmpd))
        stray = self.dir / "stray"
        rc, out, err = cli("worktree", "--repo", str(self.repo), "-r", f"{self.c1}..{self.c2}", str(stray), env=env)
        self.assertEqual(rc, 0, out + err)  # an explicit dir elsewhere is not ours to clean
        rc, out, err = cli("worktree", "--repo", str(self.repo), "-r", f"{self.c1}..{self.c2}", env=env)
        self.assertEqual(rc, 0, out + err)
        self.assertTrue(stray.exists())
        cli("worktree-remove", "--repo", str(self.repo), out.strip(), env=env)
        cli("worktree-remove", "--repo", str(self.repo), str(stray), env=env)

    def test_worktree_for_three_dot_and_single_revision(self):
        self.history()
        rc, wt, msg = self.worktree("-r", f"{self.c1}...{self.c2}")
        self.assertEqual(rc, 0, msg)
        self.assertEqual(git(wt, "rev-parse", "HEAD").strip(), self.c2)
        cli("worktree-remove", "--repo", str(self.repo), str(wt))
        rc, wt, msg = self.worktree("-r", self.c2)
        self.assertEqual(rc, 0, msg)
        self.assertEqual(git(wt, "rev-parse", "HEAD").strip(), self.c2)
        cli("worktree-remove", "--repo", str(self.repo), str(wt))

    def test_worktree_needs_a_commit_target(self):
        self.history()
        rc, wt, msg = self.worktree("-w")
        self.assertEqual(rc, 2, msg)
        self.assertIn("needs -r or --pr", msg)
        self.assertFalse(wt.exists())

    def test_check_accepts_single_revision(self):
        self.history()
        g = self.assisted()
        g["chunks"][0]["ranges"] = [{"file": "a.txt", "side": "new", "start": 3, "end": 3}]
        p = self.write_assisted(g)
        rc, out, err = cli("check", str(p), "--repo", str(self.repo), "-r", self.c3)
        self.assertEqual(rc, 0, out + err)
        g["chunks"][0]["ranges"] = [{"file": "a.txt", "side": "new", "start": 40, "end": 40}]
        rc, out, err = cli("check", str(self.write_assisted(g)), "--repo", str(self.repo), "-r", self.c3)
        self.assertEqual(rc, 1, out + err)


class TestPullRequest(Base):
    def setUp(self):
        super().setUp()
        src = self.dir / "src"
        src.mkdir()
        init(src)
        self.m0 = commit_file(src, "a.txt", "base\n", "m0")
        git(src, "checkout", "-qb", "pr")
        self.p1 = commit_file(src, "feature.txt", "feature\n", "p1")
        git(src, "checkout", "-q", "main")
        self.m1 = commit_file(src, "main_only.txt", "main moved\n", "m1")
        self.bare = self.dir / "bare.git"
        git(self.dir, "init", "-q", "--bare", str(self.bare))
        git(src, "push", "-q", str(self.bare), "main:refs/heads/main", f"{self.p1}:refs/pull/7/head")
        git(self.dir, "clone", "-q", "--no-local", "--branch", "main", str(self.bare), str(self.repo))
        # origin looks like GitHub; the url rewrite sends the fetch to the local bare repository.
        git(self.repo, "remote", "set-url", "origin", "https://github.com/acme/widgets.git")
        git(self.repo, "config", f"url.{self.bare}.insteadOf", "https://github.com/acme/widgets.git")
        has_head = subprocess.run(["git", "-C", str(self.repo), "cat-file", "-e", self.p1], env=GIT_ENV, capture_output=True)
        self.assertNotEqual(has_head.returncode, 0, "the clone must not have the PR head yet")
        bin_dir = self.dir / "bin"
        bin_dir.mkdir()
        self.gh_args = self.dir / "gh-args.txt"
        gh = bin_dir / "gh"
        info = {"url": "https://github.com/acme/widgets/pull/7", "number": 7, "headRefOid": self.p1,
                "baseRefOid": self.m1, "baseRefName": "main"}  # fmt: skip
        gh.write_text(f"#!/bin/sh\necho \"$@\" > {self.gh_args}\ncat <<'EOF'\n{json.dumps(info)}\nEOF\n")
        gh.chmod(0o755)
        self.env = dict(GIT_ENV, PATH=f"{bin_dir}{os.pathsep}{os.environ['PATH']}")

    def test_pr_location(self):
        rc, out, err = cli("location", "--repo", str(self.repo), "--pr", "7", env=self.env)
        self.assertEqual(rc, 0, out + err)
        want = os.path.join(gitdir(self.repo), "tuicr-assisted", "pr", "github.com", "acme", "widgets", "7.json")
        self.assertEqual(out.strip(), want)
        self.assertTrue(os.path.isdir(os.path.dirname(want)))
        self.assertIn("pr view 7 --json", self.gh_args.read_text())
        for field in ("url", "number", "headRefOid", "baseRefOid", "baseRefName"):
            self.assertIn(field, self.gh_args.read_text())

    def merged_diff(self, *target):
        rc, out, err = cli("facts", "--repo", str(self.repo), *target, env=self.env)
        self.assertEqual(rc, 0, err)
        (self.dir / "facts.json").write_text(out)
        (self.dir / "judge.json").write_text(json.dumps({"chunks": [], "judge_limits": ["x"]}))
        rc, out, err = cli(
            "merge", "--judge", str(self.dir / "judge.json"), "--facts", str(self.dir / "facts.json"),
            "--scope", "pr", "--model", "m", "--started", "0", "-o", str(self.dir / "o.json"),
            "--repo", str(self.repo), *target, "--diff-out", str(self.dir / "o.diff"), env=self.env,
        )  # fmt: skip
        self.assertEqual(rc, 0, out + err)
        return (self.dir / "o.diff").read_text()

    def test_pr_diff_is_merge_base_to_head(self):
        diff = self.merged_diff("--pr", "7")
        self.assertEqual(git(self.repo, "cat-file", "-t", self.p1).strip(), "commit")  # fetched
        self.assertEqual(diff, git(self.repo, "diff", self.m0, self.p1))
        self.assertIn("feature.txt", diff)
        self.assertNotIn("main_only.txt", diff)  # not the two-dot diff against the moved base
        rc, out, err = cli("numbered-diff", "--repo", str(self.repo), "--pr", "7", env=self.env)
        self.assertEqual(rc, 0, err)
        self.assertIn("          1 + feature", out.splitlines())

    def test_pr_check_anchors_against_pr_diff(self):
        g = self.assisted()
        g["chunks"][0]["ranges"] = [{"file": "feature.txt", "side": "new", "start": 1, "end": 1}]
        p = self.write_assisted(g)
        rc, out, err = cli("check", str(p), "--repo", str(self.repo), "--pr", "7", env=self.env)
        self.assertEqual(rc, 0, out + err)

    def test_pr_worktree_is_at_the_fetched_head(self):
        wt = self.dir / "pr-wt"
        rc, out, err = cli("worktree", "--repo", str(self.repo), "--pr", "7", str(wt), env=self.env)
        self.assertEqual(rc, 0, out + err)
        self.assertEqual((wt / "feature.txt").read_text(), "feature\n")
        self.assertFalse((wt / "main_only.txt").exists())
        self.assertEqual(git(wt, "rev-parse", "HEAD").strip(), self.p1)
        self.assertIn(str(wt), git(self.repo, "worktree", "list"))
        self.assertEqual(git(self.repo, "status", "--porcelain"), "")  # the user's checkout is untouched
        rc, out, err = cli("worktree-remove", "--repo", str(self.repo), str(wt), env=self.env)
        self.assertEqual(rc, 0, out + err)
        self.assertFalse(wt.exists())
        self.assertNotIn(str(wt), git(self.repo, "worktree", "list"))

    def test_pr_without_gh_fails_cleanly(self):
        only_git = self.dir / "only-git"
        only_git.mkdir()
        (only_git / "git").symlink_to(shutil.which("git"))
        env = dict(GIT_ENV, PATH=str(only_git))  # git, but no gh
        rc, out, err = cli("location", "--repo", str(self.repo), "--pr", "7", env=env)
        self.assertEqual(rc, 2, out + err)
        self.assertIn("gh", err)


class TestPending(Base):
    def pending(self, *extra):
        out = self.dir / "sub" / "p.json"
        rc, so, err = cli("pending", "--out", str(out), *extra)
        self.assertEqual(rc, 0, so + err)
        return out, json.loads(out.read_text())

    def test_pending_file_without_notes(self):
        out, g = self.pending()
        self.assertEqual((g["assisted_version"], g["status"], g["chunks"]), (1, "pending", []))
        self.assertRegex(g["producer"]["created_at"], r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$")
        rc, so, err = cli("check", str(out))
        self.assertEqual(rc, 0, so + err)
        self.assertEqual(json.loads(so)["warnings"], [])
        self.assertEqual([f.name for f in out.parent.iterdir()], ["p.json"])

    def test_pending_file_carries_author_notes(self):
        notes = self.dir / "author.json"
        notes.write_text(json.dumps({"task": "t", "summary": "s", "claims": ["c"], "walkthrough": "w", "extra": 1}))
        out, g = self.pending("--notes", str(notes))
        self.assertEqual((g["task"], g["summary"], g["claims"], g["walkthrough"]), ("t", "s", ["c"], "w"))
        self.assertEqual(g["walkthrough_source"], "author")
        self.assertNotIn("extra", g)
        rc, so, err = cli("check", str(out))
        self.assertEqual(rc, 0, so + err)

    def errs(self, g):
        rc, out, err = cli("check", str(self.write_assisted(g)))
        return rc, [(e["where"], e["message"]) for e in json.loads(out)["errors"]]

    def test_check_status_must_be_pending(self):
        rc, errs = self.errs(self.assisted(status="done"))
        self.assertEqual(rc, 1)
        self.assertIn("status", [w for w, _ in errs])
        rc, errs = self.errs(self.assisted(status="pending"))
        self.assertEqual((rc, errs), (0, []))

    def test_check_round_is_a_positive_integer(self):
        rc, errs = self.errs(self.assisted(round=0))
        self.assertEqual(rc, 1)
        self.assertIn("round", [w for w, _ in errs])
        rc, errs = self.errs(self.assisted(round="2"))
        self.assertEqual(rc, 1)
        self.assertEqual(self.errs(self.assisted(round=2)), (0, []))

    def test_check_chunk_delta_enum(self):
        g = self.assisted(round=2)
        g["chunks"][0]["delta"] = "moved"
        rc, errs = self.errs(g)
        self.assertEqual(rc, 1)
        self.assertIn("chunks[0].delta", [w for w, _ in errs])
        for ok in ("unchanged", "changed", "new"):
            g["chunks"][0]["delta"] = ok
            self.assertEqual(self.errs(g), (0, []))

    def test_check_finding_status_enum(self):
        f = {"id": "F1", "level": "review", "title": "t", "file": "a.txt", "line": 1}
        rc, errs = self.errs(self.assisted(findings=[dict(f, status="fixed")]))
        self.assertEqual(rc, 1)
        self.assertIn("findings[0].status", [w for w, _ in errs])
        for ok in ("open", "resolved"):
            self.assertEqual(self.errs(self.assisted(findings=[dict(f, status=ok)])), (0, []))


def lines40(over=None):
    """a.txt for the round tests: l01..l40 with some lines replaced (over: {3: "text"})."""
    over = over or {}
    return "".join(over.get(n, f"l{n:02d}") + "\n" for n in range(1, 41))


class TestRounds(Base):
    """Re-review rounds: base recording, round-start, round merge."""

    def setUp(self):
        super().setUp()
        init(self.repo)
        write(self.repo / "a.txt", lines40())
        write(self.repo / "b.txt", "b1\nb2\nb3\n")
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-qm", "base")
        self.head = git(self.repo, "rev-parse", "HEAD").strip()
        write(self.repo / "a.txt", lines40({3: "L03 edit", 4: "L04 edit", 5: "L05 edit", 30: "L30 edit"}))
        write(self.repo / "b.txt", "b1\nB2\nb3\n")
        rc, out, err = cli("location", "--repo", str(self.repo), "-w")
        self.assertEqual(rc, 0, err)
        self.loc = Path(out.strip())
        self.tmp = self.dir / "tmp"
        self.tmp.mkdir()
        self.round1()

    def run_cli(self, *args, ok=0):
        rc, out, err = cli(*args)
        self.assertEqual(rc, ok, out + err)
        return out

    def jfile(self, name, obj):
        p = self.tmp / name
        p.write_text(json.dumps(obj))
        return p

    def merge1(self, judge, final=True):
        facts = self.run_cli("facts", "--repo", str(self.repo), "-w")
        (self.tmp / "facts.json").write_text(facts)
        jp = self.jfile("judge1.json", judge)
        self.run_cli("merge", "--judge", str(jp), "--facts", str(self.tmp / "facts.json"), "--scope", "worktree",
                     "--model", "m", "--started", "0", "--repo", str(self.repo), "-w",
                     "--diff-out", str(self.loc.with_suffix(".diff")), "-o", str(self.loc))  # fmt: skip

    def round1(self):
        risk = lambda lv: {"level": lv, "source": "judge", "reasons": ["why"]}  # noqa: E731
        fnd = lambda i, lv, f, line, ch: {"id": i, "level": lv, "category": "bug", "title": f"t{i}", "body": f"body {i}",  # noqa: E731
                                          "failure_scenario": "x", "file": f, "line": line, "chunk": ch, "source": "judge"}  # fmt: skip
        self.merge1({
            "chunks": [
                {"id": "C1", "title": "A edit", "rationale": "r1", "risk": risk("high"), "ranges": [{"file": "a.txt", "start": 3, "end": 5}]},
                {"id": "C2", "title": "B edit", "rationale": "r2", "risk": risk("medium"), "ranges": [{"file": "a.txt", "start": 30, "end": 30}]},
                {"id": "C3", "title": "b file", "rationale": "r3", "risk": risk("low"), "ranges": [{"file": "b.txt"}]},
            ],
            "files": [{"path": "a.txt", "examined": True}, {"path": "b.txt", "examined": True}],
            "findings": [fnd("F1", "attention", "a.txt", 4, "C1"), fnd("F2", "review", "a.txt", 30, "C2"),
                         fnd("F3", "checked", "b.txt", 2, "C3"), fnd("F4", "review", "a.txt", 3, "C1"),
                         fnd("F5", "review", "a.txt", 5, "C1")],
            "judge_limits": ["did not run tests"],
        })  # fmt: skip
        self.run_cli("check", str(self.loc), "--repo", str(self.repo), "-w", "--fix")

    def fix(self):
        """The agent's fix: edit hunk A, add a line above hunk B (same file, shifts it), add a new file."""
        a = lines40({3: "L03 fixed", 4: "L04 edit", 30: "L30 edit"}).split("\n")
        a.insert(12, "extra")
        write(self.repo / "a.txt", "\n".join(a))
        write(self.repo / "c.txt", "c\n")

    def start(self, *extra, ok=0, notes=None):
        args = ["round-start", "--repo", str(self.repo), "-w", "--out", str(self.loc),
                "--round-out", str(self.tmp / "round.json"), *extra]  # fmt: skip
        if notes:
            args += ["--notes", str(self.jfile("author.json", notes))]
        return self.run_cli(*args, ok=ok)

    def loaded(self, p=None):
        return json.loads(Path(p or self.loc).read_text())

    def rj(self):
        return json.loads((self.tmp / "round.json").read_text())

    def merge2(self, judge, author=None):
        facts = self.run_cli("facts", "--repo", str(self.repo), "-w")
        (self.tmp / "facts2.json").write_text(facts)
        jp = self.jfile("judge2.json", judge)
        args = ["merge", "--judge", str(jp), "--facts", str(self.tmp / "facts2.json"), "--scope", "worktree",
                "--model", "m", "--started", "0", "--repo", str(self.repo), "-w", "--round", str(self.tmp / "round.json"),
                "--diff-out", str(self.loc.with_suffix(".diff")), "-o", str(self.loc) + ".tmp"]  # fmt: skip
        if author is not None:
            args += ["--author", str(self.jfile("author2.json", author))]
        out = self.run_cli(*args)
        os.replace(str(self.loc) + ".tmp", self.loc)
        return self.loaded(), out

    # -- base ----------------------------------------------------------------------------------------------------
    def test_merge_records_the_base_sha(self):
        g = self.loaded()
        self.assertEqual(g["target"]["base"], self.head)
        self.assertEqual(g["target"]["scope"], "worktree")

    def test_base_is_root_without_history(self):
        d = self.dir / "fresh"
        d.mkdir()
        init(d)
        write(d / "x.txt", "x\n")
        (self.tmp / "f.json").write_text(self.run_cli("facts", "--repo", str(d), "-w"))
        jp = self.jfile("jx.json", {"chunks": [], "judge_limits": ["x"]})
        self.run_cli("merge", "--judge", str(jp), "--facts", str(self.tmp / "f.json"), "--scope", "worktree", "--model", "m",
                     "--started", "0", "--repo", str(d), "-w", "-o", str(self.tmp / "x.out"))  # fmt: skip
        self.assertEqual(json.loads((self.tmp / "x.out").read_text())["target"]["base"], "root")

    # -- round-start ---------------------------------------------------------------------------------------------
    def test_round_start_classifies_hunks_and_prints_counts(self):
        self.fix()
        out = self.start()
        self.assertEqual(out.strip(), "round 2: 2 unchanged chunks carried, 3 hunks to assess")
        kinds = {(h["file"], h["status"]) for h in self.rj()["hunks"]}
        self.assertEqual(kinds, {("a.txt", "changed"), ("c.txt", "new")})
        self.assertEqual(sorted(h["status"] for h in self.rj()["hunks"]), ["changed", "changed", "new"])

    def test_round_start_carries_unchanged_chunks_shifted(self):
        self.fix()
        self.start()
        g = self.loaded()
        self.assertEqual((g["status"], g["round"]), ("pending", 2))
        self.assertEqual([c["id"] for c in g["chunks"]], ["C2", "C3"])
        c2, c3 = g["chunks"]
        self.assertEqual((c2["title"], c2["risk"]["level"], c2["rationale"], c2["delta"]), ("B edit", "medium", "r2", "unchanged"))
        self.assertEqual(c2["ranges"][0]["start"], 31)
        self.assertEqual(c2["ranges"][0]["end"], 31)
        self.assertEqual(c3["ranges"], [{"file": "b.txt"}])
        self.assertEqual(c3["delta"], "unchanged")
        by = {f["id"]: f for f in g["findings"]}
        self.assertEqual(sorted(by), ["F2", "F3"])
        self.assertEqual(by["F2"]["line"], 31)
        self.assertEqual(by["F3"]["line"], 2)
        self.assertEqual(g["target"]["base"], self.head)

    def test_round_start_file_passes_check_with_fix(self):
        self.fix()
        self.start()
        out = self.run_cli("check", str(self.loc), "--repo", str(self.repo), "-w", "--fix")
        self.assertTrue(json.loads(out)["ok"], out)

    def test_round_start_writes_judge_input(self):
        self.fix()
        self.start()
        r = self.rj()
        self.assertEqual(r["round"], 2)
        self.assertEqual([c["id"] for c in r["changed_chunks"]], ["C1"])
        self.assertEqual(r["changed_chunks"][0]["title"], "A edit")
        self.assertEqual(r["changed_chunks"][0]["risk"]["level"], "high")
        self.assertEqual(sorted(f["id"] for f in r["previous_findings"]), ["F1", "F4", "F5"])
        f1 = next(f for f in r["previous_findings"] if f["id"] == "F1")
        self.assertEqual(f1["current"]["line"], 4)  # found again by its text
        f4 = next(f for f in r["previous_findings"] if f["id"] == "F4")
        self.assertIsNone(f4["current"])  # the line was edited
        ch = [h for h in r["hunks"] if h["status"] == "changed" and h["file"] == "a.txt"]
        self.assertEqual(len(ch), 2)
        first = min(ch, key=lambda h: h["start"])
        self.assertEqual((first["side"], first["start"], first["end"]), ("new", 3, 4))
        self.assertIn("+L03 edit", first["old_text"])
        self.assertIn("+L03 fixed", first["new_text"])
        self.assertEqual([c["id"] for c in r["carried_chunks"]], ["C2", "C3"])

    def test_round_start_uses_new_author_notes(self):
        self.fix()
        self.start(notes={"claims": ["#1: fixed L03"], "summary": "new summary"})
        g = self.loaded()
        self.assertEqual(g["claims"], ["#1: fixed L03"])
        self.assertEqual(g["summary"], "new summary")

    def test_round_start_nothing_changed_carries_everything(self):
        out = self.start()
        self.assertEqual(out.strip(), "round 2: 3 unchanged chunks carried, 0 hunks to assess")

    def test_round_start_full_review_cases(self):
        def full(*extra, reason):
            rc, out, err = cli("round-start", "--repo", str(self.repo), "-w", "--out", str(self.loc),
                               "--round-out", str(self.tmp / "round.json"), *extra)  # fmt: skip
            self.assertEqual(rc, 3, out + err)
            self.assertTrue(out.startswith("round 1 (full review): "), out)
            self.assertIn(reason, out)

        before = self.loc.read_text()
        full("--fresh", reason="--fresh")
        self.assertEqual(self.loc.read_text(), before)  # exit 3 leaves the file alone
        # pending previous
        g = json.loads(before)
        g["status"] = "pending"
        self.loc.write_text(json.dumps(g))
        full(reason="pending")
        self.loc.write_text(before)
        # no .diff
        self.loc.with_suffix(".diff").rename(self.tmp / "keep.diff")
        full(reason="diff")
        (self.tmp / "keep.diff").rename(self.loc.with_suffix(".diff"))
        # base moved
        git(self.repo, "commit", "-q", "--allow-empty", "-m", "moved")
        full(reason="base")
        # no previous file
        self.loc.unlink()
        full(reason="no previous")

    def test_round_start_whole_file_chunk_of_a_binary_file(self):
        write(self.repo / "data.bin", b"\x00\x01v1")
        git(self.repo, "add", "-N", "data.bin")
        g = self.loaded()
        g["chunks"].append({"id": "C4", "title": "bin", "risk": {"level": "low", "source": "judge"}, "ranges": [{"file": "data.bin"}]})
        self.merge1({"chunks": g["chunks"], "judge_limits": ["x"]})
        out = self.start()
        self.assertEqual(out.strip(), "round 2: 4 unchanged chunks carried, 0 hunks to assess")
        self.merge2({})
        write(self.repo / "data.bin", b"\x00\x01v2")
        out = self.start()
        self.assertEqual(out.strip(), "round 3: 3 unchanged chunks carried, 1 hunks to assess")
        self.assertEqual(self.rj()["whole_files"], [{"file": "data.bin", "status": "changed"}])

    # -- merge --round ---------------------------------------------------------------------------------------------
    def test_merge_round_marks_findings_and_deltas(self):
        self.fix()
        self.start()
        judge = {
            "chunks": [
                {"id": "C1", "title": "A edit (fixed)", "rationale": "r1b", "risk": {"level": "low", "source": "judge", "reasons": ["ok"]},
                 "ranges": [{"file": "a.txt", "start": 3, "end": 3}, {"file": "a.txt", "start": 13, "end": 13}]},
                {"id": "C4", "title": "c file", "rationale": "r4", "ranges": [{"file": "c.txt"}]},
            ],
            "files": [{"path": "a.txt", "examined": True}, {"path": "c.txt", "examined": True}],
            "findings": [{"id": "F6", "level": "review", "category": "test", "title": "new", "body": "b", "failure_scenario": "s",
                          "file": "c.txt", "line": 1, "chunk": "C4", "source": "judge"}],
            "previous_findings": [
                {"id": "F1", "status": "open", "note": "still there"},
                {"id": "F4", "status": "resolved", "note": "added the missing test"},
                {"id": "F5", "status": "open", "note": "x"},
            ],
            "judge_limits": ["did not run the fix"],
        }  # fmt: skip
        g, out = self.merge2(judge)
        self.assertNotIn("status", g)
        self.assertEqual(g["round"], 2)
        self.assertEqual([c["id"] for c in g["chunks"]], ["C1", "C2", "C3", "C4"])
        self.assertEqual([c["delta"] for c in g["chunks"]], ["changed", "unchanged", "unchanged", "new"])
        by = {f["id"]: f for f in g["findings"]}
        self.assertEqual(sorted(by), ["F1", "F2", "F3", "F4", "F5", "F6"])
        self.assertEqual(by["F1"].get("status", "open"), "open")
        self.assertEqual(by["F1"]["line"], 4)
        self.assertEqual(by["F2"]["line"], 31)
        self.assertEqual(by["F4"]["status"], "resolved")
        self.assertIn("added the missing test", by["F4"]["body"])
        self.assertEqual(by["F5"]["status"], "resolved")  # open, but its code is gone and the judge gave no new place
        self.assertTrue(by["F5"]["body"].endswith("(code removed in round 2)"), by["F5"]["body"])
        self.assertEqual(g["target"]["base"], self.head)
        self.assertIn("did not run tests", g["judge_limits"])
        self.assertIn("did not run the fix", g["judge_limits"])
        self.assertIn("round 2", out)
        self.assertIn("L03 fixed", self.loc.with_suffix(".diff").read_text())
        rep = json.loads(self.run_cli("check", str(self.loc), "--repo", str(self.repo), "-w", "--fix"))
        self.assertTrue(rep["ok"], rep)

    def test_merge_round_judge_gives_a_new_place_for_an_open_finding(self):
        self.fix()
        self.start()
        judge = {"chunks": [{"id": "C1", "title": "t", "ranges": [{"file": "a.txt", "start": 3, "end": 3}, {"file": "a.txt", "start": 13, "end": 13}]},
                            {"id": "C4", "title": "c", "ranges": [{"file": "c.txt"}]}],
                 "previous_findings": [{"id": "F1", "status": "open", "note": "n"}, {"id": "F4", "status": "resolved", "note": "n"},
                                       {"id": "F5", "status": "open", "note": "n", "file": "a.txt", "line": 3}]}  # fmt: skip
        g, _ = self.merge2(judge)
        f5 = next(f for f in g["findings"] if f["id"] == "F5")
        self.assertEqual((f5.get("status", "open"), f5["line"]), ("open", 3))

    def with_checked_finding(self):
        """Round 1 again, with a `checked` finding in C1 (the chunk the fix changes)."""
        g = self.loaded()
        chk = {"id": "F6", "level": "checked", "category": "other", "title": "Bad input rejected before the write", "body": "validated",
               "file": "a.txt", "line": 4, "chunk": "C1", "source": "judge"}  # fmt: skip
        self.merge1({"chunks": g["chunks"], "files": g["files"], "findings": g["findings"] + [chk], "judge_limits": ["x"]})
        self.run_cli("check", str(self.loc), "--repo", str(self.repo), "-w", "--fix")

    C1_JUDGE = {"id": "C1", "title": "t", "ranges": [{"file": "a.txt", "start": 3, "end": 3}, {"file": "a.txt", "start": 13, "end": 13}]}
    C4_JUDGE = {"id": "C4", "title": "c", "ranges": [{"file": "c.txt"}]}

    def test_checked_finding_of_a_changed_chunk_is_dropped_not_resolved(self):
        self.with_checked_finding()
        self.fix()
        self.start()
        self.assertEqual(sorted(f["id"] for f in self.rj()["previous_findings"]), ["F1", "F4", "F5"])  # problems only
        judge = {"chunks": [self.C1_JUDGE, self.C4_JUDGE],
                 "previous_findings": [{"id": "F6", "status": "resolved", "note": "validation moved"},
                                       {"id": "F1", "status": "open", "note": "n"}, {"id": "F4", "status": "resolved", "note": "n"},
                                       {"id": "F5", "status": "resolved", "note": "n"}]}  # fmt: skip
        g, out = self.merge2(judge)
        self.assertNotIn("F6", [f["id"] for f in g["findings"]])
        self.assertIn("1 answers ignored", out)

    def test_reopened_chunk_drops_its_checked_findings_and_can_resolve_its_problems(self):
        self.fix()
        self.start()
        judge = {"chunks": [self.C1_JUDGE, self.C4_JUDGE, {"id": "C2", "title": "B again", "ranges": [{"file": "a.txt", "start": 31, "end": 31}]},
                            {"id": "C3", "title": "b again", "ranges": [{"file": "b.txt"}]}],
                 "reopen": ["C2", "C3"],
                 "previous_findings": [{"id": "F2", "status": "resolved", "note": "fixed"}, {"id": "F3", "status": "resolved", "note": "x"},
                                       {"id": "F1", "status": "open", "note": "n"}, {"id": "F4", "status": "resolved", "note": "n"},
                                       {"id": "F5", "status": "resolved", "note": "n"}]}  # fmt: skip
        g, out = self.merge2(judge)
        by = {f["id"]: f for f in g["findings"]}
        self.assertEqual(by["F2"]["status"], "resolved")  # a problem of a reopened chunk may be answered
        self.assertNotIn("F3", by)  # the checked finding described code that is assessed again
        self.assertIn("1 answers ignored", out)  # F3: checked, so never asked

    def test_merge_round_ignores_answers_for_ids_not_asked(self):
        self.fix()
        self.start()
        judge = {"chunks": [self.C1_JUDGE, self.C4_JUDGE],
                 "previous_findings": [{"id": "F99", "status": "resolved", "note": "?"}, {"id": "F2", "status": "resolved", "note": "carried, not reopened"},
                                       {"id": "F1", "status": "open", "note": "n"}, {"id": "F4", "status": "resolved", "note": "n"},
                                       {"id": "F5", "status": "resolved", "note": "n"}]}  # fmt: skip
        g, out = self.merge2(judge)
        by = {f["id"]: f for f in g["findings"]}
        self.assertEqual(by["F2"].get("status", "open"), "open")
        self.assertIn("2 answers ignored", out)

    def test_merge_round_unanswered_finding_stays_open(self):
        self.fix()
        self.start()
        judge = {"chunks": [{"id": "C1", "title": "t", "ranges": [{"file": "a.txt", "start": 3, "end": 3}, {"file": "a.txt", "start": 13, "end": 13}]},
                            {"id": "C4", "title": "c", "ranges": [{"file": "c.txt"}]}]}  # fmt: skip
        g, out = self.merge2(judge)
        f1 = next(f for f in g["findings"] if f["id"] == "F1")
        self.assertEqual(f1.get("status", "open"), "open")
        self.assertIn("unanswered", out)

    def test_merge_round_renumbers_clashing_finding_ids(self):
        self.fix()
        self.start()
        judge = {"chunks": [{"id": "C1", "title": "t", "ranges": [{"file": "a.txt", "start": 3, "end": 3}, {"file": "a.txt", "start": 13, "end": 13}]},
                            {"id": "C4", "title": "c", "ranges": [{"file": "c.txt"}]}],
                 "findings": [{"id": "F1", "level": "review", "title": "new one", "file": "c.txt", "line": 1, "chunk": "C4"}],
                 "previous_findings": [{"id": "F1", "status": "open", "note": "n"}, {"id": "F4", "status": "resolved", "note": "n"},
                                       {"id": "F5", "status": "resolved", "note": "n"}]}  # fmt: skip
        g, _ = self.merge2(judge)
        ids = [f["id"] for f in g["findings"]]
        self.assertEqual(len(ids), len(set(ids)))
        self.assertEqual(next(f for f in g["findings"] if f["title"] == "new one")["id"], "F6")
        self.assertEqual(next(f for f in g["findings"] if f["id"] == "F1")["title"], "tF1")

    def test_merge_round_reopen_replaces_a_carried_chunk(self):
        self.fix()
        self.start()
        judge = {"chunks": [{"id": "C1", "title": "t", "ranges": [{"file": "a.txt", "start": 3, "end": 3}, {"file": "a.txt", "start": 13, "end": 13}]},
                            {"id": "C2", "title": "B again", "ranges": [{"file": "a.txt", "start": 31, "end": 31}]},
                            {"id": "C4", "title": "c", "ranges": [{"file": "c.txt"}]}],
                 "reopen": ["C2"]}  # fmt: skip
        g, _ = self.merge2(judge)
        by = {c["id"]: c for c in g["chunks"]}
        self.assertEqual((by["C2"]["title"], by["C2"]["delta"]), ("B again", "changed"))
        self.assertNotIn("risk", by["C2"])

    def test_merge_round_reopen_without_a_chunk_is_an_error(self):
        self.fix()
        self.start()
        jp = self.jfile("judge2.json", {"chunks": [], "reopen": ["C2"]})
        (self.tmp / "facts2.json").write_text(self.run_cli("facts", "--repo", str(self.repo), "-w"))
        rc, out, err = cli("merge", "--judge", str(jp), "--facts", str(self.tmp / "facts2.json"), "--scope", "worktree", "--model", "m",
                           "--started", "0", "--repo", str(self.repo), "-w", "--round", str(self.tmp / "round.json"), "-o", str(self.tmp / "o.json"))  # fmt: skip
        self.assertEqual(rc, 2)
        self.assertIn("C2", err)

    def test_merge_round_author_replies_become_claims_and_task_is_kept(self):
        self.fix()
        self.start()
        g, _ = self.merge2({}, author={"claims": ["#2: added the test"]})
        self.assertEqual(g["claims"], ["#2: added the test"])
        self.assertEqual([c["id"] for c in g["chunks"]], ["C2", "C3"])

    def test_merge_round_refuses_a_moved_base(self):
        self.fix()
        self.start()
        git(self.repo, "commit", "-q", "--allow-empty", "-m", "moved")
        jp = self.jfile("judge2.json", {})
        (self.tmp / "facts2.json").write_text(self.run_cli("facts", "--repo", str(self.repo), "-w"))
        rc, out, err = cli("merge", "--judge", str(jp), "--facts", str(self.tmp / "facts2.json"), "--scope", "worktree", "--model", "m",
                           "--started", "0", "--repo", str(self.repo), "-w", "--round", str(self.tmp / "round.json"), "-o", str(self.tmp / "o.json"))  # fmt: skip
        self.assertEqual(rc, 2)
        self.assertIn("base", err)

    def test_ids_stay_stable_over_three_rounds(self):
        self.fix()
        self.start()
        judge = {"chunks": [{"id": "C1", "title": "t", "ranges": [{"file": "a.txt", "start": 3, "end": 3}, {"file": "a.txt", "start": 13, "end": 13}]},
                            {"id": "C4", "title": "c", "ranges": [{"file": "c.txt"}]}],
                 "previous_findings": [{"id": "F1", "status": "open", "note": "n"}, {"id": "F4", "status": "resolved", "note": "n"},
                                       {"id": "F5", "status": "resolved", "note": "n"}]}  # fmt: skip
        self.merge2(judge)
        write(self.repo / "d.txt", "d\n")  # round 3: only a new file
        out = self.start()
        self.assertEqual(out.strip(), "round 3: 4 unchanged chunks carried, 1 hunks to assess")
        g = self.loaded()
        self.assertEqual([c["id"] for c in g["chunks"]], ["C1", "C2", "C3", "C4"])
        self.assertEqual(g["round"], 3)
        self.assertEqual(sorted(f["id"] for f in g["findings"]), ["F1", "F2", "F3"])  # resolved ones are history, not carried

    def test_merge_round_resolved_without_a_place_becomes_history_without_a_line(self):
        self.fix()
        self.start()
        judge = {"chunks": [{"id": "C1", "title": "t", "ranges": [{"file": "a.txt", "start": 3, "end": 3}, {"file": "a.txt", "start": 13, "end": 13}]},
                            {"id": "C4", "title": "c", "ranges": [{"file": "c.txt"}]}],
                 "previous_findings": [{"id": "F1", "status": "open", "note": "n"}, {"id": "F4", "status": "resolved", "note": "fixed it"},
                                       {"id": "F5", "status": "open", "note": "n"}]}  # fmt: skip
        self.merge2(judge)
        rep = json.loads(self.run_cli("check", str(self.loc), "--repo", str(self.repo), "-w", "--fix"))
        self.assertTrue(rep["ok"], rep)
        self.assertEqual([w for w in rep["warnings"] if "findings" in w["where"]], [])
        by = {f["id"]: f for f in self.loaded()["findings"]}
        for i in ("F4", "F5"):  # F4 judged resolved, F5 gone: both are history, not pinned to whatever sits at the old line
            self.assertEqual(by[i]["status"], "resolved")
            self.assertEqual(by[i]["file"], "a.txt")
            for k in ("line", "end_line", "anchor_text"):
                self.assertNotIn(k, by[i])
        self.assertIn("fixed it", by["F4"]["body"])
        self.assertEqual(by["F1"]["anchor_text"], "L04 edit")  # an open finding is still anchored

    def test_merge_round_resolved_with_a_known_place_moves_with_it(self):
        self.fix()
        self.start()
        judge = {"chunks": [{"id": "C1", "title": "t", "ranges": [{"file": "a.txt", "start": 3, "end": 3}, {"file": "a.txt", "start": 13, "end": 13}]},
                            {"id": "C4", "title": "c", "ranges": [{"file": "c.txt"}]}],
                 "previous_findings": [{"id": "F1", "status": "resolved", "note": "n"}, {"id": "F4", "status": "resolved", "note": "n"},
                                       {"id": "F5", "status": "resolved", "note": "n"}]}  # fmt: skip
        g, _ = self.merge2(judge)
        self.assertEqual(next(f for f in g["findings"] if f["id"] == "F1")["line"], 4)

    def test_check_fix_never_touches_anchor_text_of_a_resolved_finding(self):
        g = self.loaded()
        g["findings"][0].update(status="resolved")
        g["findings"][0].pop("anchor_text", None)
        g["findings"][1].pop("line")
        g["findings"][1].pop("anchor_text", None)
        g["findings"][1]["status"] = "resolved"
        p = self.dir / "r.json"
        p.write_text(json.dumps(g))
        rc, out, err = cli("check", str(p), "--repo", str(self.repo), "-w", "--fix")
        rep = json.loads(out)
        self.assertEqual(rc, 0, out)
        self.assertEqual(rep["warnings"], [])
        fs = json.loads(p.read_text())["findings"]
        self.assertNotIn("anchor_text", fs[0])
        self.assertNotIn("anchor_text", fs[1])
        self.assertIn("anchor_text", fs[2])  # open findings are still filled

    # -- check -----------------------------------------------------------------------------------------------------
    def test_check_resolved_finding_that_no_longer_anchors_is_a_warning(self):
        g = self.loaded()
        g["findings"][0].update(status="resolved", line=90, end_line=90)
        g["findings"][0].pop("anchor_text", None)
        p = self.dir / "r.json"
        p.write_text(json.dumps(g))
        rc, out, err = cli("check", str(p), "--repo", str(self.repo), "-w")
        rep = json.loads(out)
        self.assertEqual(rc, 0, out)
        self.assertEqual(rep["unanchored"], [])
        self.assertTrue(any("findings[0]" in w["where"] for w in rep["warnings"]), rep)


if __name__ == "__main__":
    unittest.main()
