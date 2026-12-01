"""Tests for assisted.py. Run: python3 -I skills/tuicr-assisted-trust-calibration/test_assisted.py (hermetic: throwaway repos, no user git config)."""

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

    def test_location_worktree_is_since_head(self):
        self.a_txt_repo()
        self.assertEqual(self.loc("-w"), self.since("HEAD"))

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
        self.assertEqual(in_wt, self.since("HEAD", repo=wt))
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


if __name__ == "__main__":
    unittest.main()
