#!/usr/bin/env python3
"""Producer tooling for tuicr assisted-review files (format: docs/ASSISTED-REVIEW.md): facts, numbered-diff, location,
pending, check, show, merge, worktree, round-start.

Python stdlib only; run as `python3 -I skills/tuicr-assisted-trust-calibration/assisted.py <command>`. Git only. Paths and
statuses come from `git diff --name-status -z -M`; patch text is used only for hunk line numbers (AGENTS.md invariant 1).
"""

from __future__ import annotations

import argparse
import difflib
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from urllib.parse import urlparse
from dataclasses import dataclass, field

DIFF_FLAGS = ["--no-color", "--no-ext-diff", "--no-textconv", "--src-prefix=a/", "--dst-prefix=b/", "-M"]
HUNK_RE = re.compile(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@")
RISK_LETTER = {"high": "H", "medium": "M", "low": "L"}
FINDING_GLYPH = {"attention": "▲", "review": "△", "checked": "✓"}
FINDING_WORDS = {"attention": "high priority", "review": "worth a look", "checked": "looks handled"}
MAX_CHUNKS, MAX_FINDINGS, MAX_TEXT = 200, 500, 64 * 1024


class Fail(Exception):
    """A usage or environment problem (exit 2)."""


# ---- git ---------------------------------------------------------------------------------------------------------
def run_git(repo, *args):
    return subprocess.run(
        ["git", "-C", repo, "-c", "core.quotePath=false", *args],
        check=False,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )


def git(repo, *args, check=True):
    p = run_git(repo, *args)
    if check and p.returncode != 0:
        raise Fail(f"git {' '.join(args[:2])} failed: {p.stderr.decode('utf-8', 'replace').strip()}")
    return p.stdout.decode("utf-8", "replace") if p.returncode == 0 else ""


def rev_sha(repo, rev, what="revision"):
    """Full SHA of a commit-ish, or Fail."""
    if rev.startswith("-"):
        raise Fail(f"bad {what} {rev!r}")
    p = run_git(repo, "rev-parse", "--verify", "--quiet", f"{rev}^{{commit}}")
    if p.returncode != 0:
        raise Fail(f"cannot resolve {what} {rev!r}")
    return p.stdout.decode().strip()


def has_commit(repo, sha):
    return run_git(repo, "cat-file", "-e", f"{sha}^{{commit}}").returncode == 0


def empty_tree(repo):
    return git(repo, "hash-object", "-t", "tree", "/dev/null").strip()


# ---- pull requests (GitHub, through gh) --------------------------------------------------------------------------
PR_FIELDS = "url,number,headRefOid,baseRefOid,baseRefName"
NAME_RE = re.compile(r"^[A-Za-z0-9._-]+$")
OID_RE = re.compile(r"^[0-9a-f]{40}([0-9a-f]{24})?$")
REMOTE_RE = re.compile(r"^(?:[A-Za-z][A-Za-z0-9+.-]*://)?(?:[^@/]+@)?([^/:]+)(?::\d+)?[:/]([^/]+)/([^/]+?)(?:\.git)?/?$")


def pr_info(repo, number):
    """`gh pr view` for the PR, run in the repo. -> dict(host, owner, repo, number, head, base, base_ref)."""
    try:
        p = subprocess.run(
            ["gh", "pr", "view", str(number), "--json", PR_FIELDS],
            cwd=repo,
            check=False,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
    except OSError as e:
        raise Fail(f"cannot run gh (is the GitHub CLI installed?): {e}")
    if p.returncode != 0:
        raise Fail(f"gh pr view {number} failed: {p.stderr.decode('utf-8', 'replace').strip()}")
    try:
        j = json.loads(p.stdout)
        u = urlparse(j["url"])
        parts = u.path.strip("/").split("/")
        owner, name, kind, num = parts[:4]
        info = {"host": (u.hostname or "").lower(), "owner": owner, "repo": name, "number": int(num),
                "head": j["headRefOid"], "base": j["baseRefOid"], "base_ref": j["baseRefName"]}  # fmt: skip
        assert kind == "pull" and len(parts) == 4
    except (ValueError, KeyError, TypeError, AssertionError):
        raise Fail("unexpected `gh pr view` output; expected a GitHub pull request URL and the commit ids")
    if not all(NAME_RE.match(x) and x not in (".", "..") for x in (info["host"], owner, name)):
        raise Fail(f"unusable pull request URL {j['url']!r}")
    if not (OID_RE.match(info["head"]) and OID_RE.match(info["base"])) or info["base_ref"].startswith("-"):
        raise Fail("unexpected commit ids or base branch in `gh pr view` output")
    return info


def pr_remote(repo, info):
    """The remote whose URL is the PR's repository, else that repository's URL."""
    want = (info["host"], info["owner"].lower(), info["repo"].lower())
    for name in git(repo, "remote").split():
        m = REMOTE_RE.match(git(repo, "config", "--get", f"remote.{name}.url", check=False).strip())
        if m and (m.group(1).lower(), m.group(2).lower(), m.group(3).lower()) == want:
            return name
    return f"https://{info['host']}/{info['owner']}/{info['repo']}"


def pr_fetch(repo, info):
    """Make the PR head and its base commit available locally (no network when both are already there)."""
    if not (has_commit(repo, info["head"]) and has_commit(repo, info["base"])):
        git(repo, "fetch", "--quiet", pr_remote(repo, info), f"refs/pull/{info['number']}/head",
            f"refs/heads/{info['base_ref']}")  # fmt: skip
    for sha in (info["head"], info["base"]):
        if not has_commit(repo, sha):
            raise Fail(f"commit {sha} is not available after fetching the pull request")


@dataclass
class Resolved:
    args: list  # arguments after `git diff`
    base_ref: str | None  # old side as a revision for `git log`; None when there is no history
    key: str  # BASE in the assisted-review file location
    head: str | None = None  # new-side commit of a -r or --pr target; None for -w


@dataclass
class Target:
    worktree: bool = False
    spec: str = ""
    untracked: bool = True  # worktree only; tuicr's include_untracked defaults to true
    pr: int | None = None
    cache: dict = field(default_factory=dict, compare=False, repr=False)

    def pr_info(self, repo):
        if "pr" not in self.cache:
            self.cache["pr"] = pr_info(repo, self.pr)
        return self.cache["pr"]

    def resolve(self, repo):
        if repo in self.cache:
            return self.cache[repo]
        if self.pr is not None:
            info = self.pr_info(repo)
            pr_fetch(repo, info)
            mb = git(repo, "merge-base", info["base"], info["head"], check=False).strip()
            if not mb:
                raise Fail("the pull request head and its base branch have no merge base")
            r = Resolved([mb, info["head"]], mb, mb, info["head"])
        elif self.worktree:
            if run_git(repo, "rev-parse", "--verify", "--quiet", "HEAD^{commit}").returncode == 0:
                r = Resolved(["HEAD"], "HEAD", rev_sha(repo, "HEAD"))
            else:  # unborn HEAD: everything is new
                r = Resolved([empty_tree(repo)], None, "root")
        elif "..." in self.spec:
            a, b = self.spec.split("...", 1)
            a, b = a or "HEAD", b or "HEAD"
            mb = git(repo, "merge-base", rev_sha(repo, a), rev_sha(repo, b), check=False).strip()
            if not mb:
                raise Fail(f"{a!r} and {b!r} have no merge base")
            r = Resolved([self.spec], mb, mb, rev_sha(repo, b))
        elif ".." in self.spec:
            a, b = self.spec.split("..", 1)
            a, b = a or "HEAD", b or "HEAD"
            r = Resolved([a, b], a, rev_sha(repo, a), rev_sha(repo, b))
        elif self.spec:
            x = rev_sha(repo, self.spec)
            parents = git(repo, "rev-list", "--parents", "-n", "1", x).split()[1:]
            if parents:
                r = Resolved([parents[0], x], parents[0], parents[0], x)
            else:  # root commit: against the empty tree
                r = Resolved([empty_tree(repo), x], None, "root", x)
        else:
            raise Fail("empty revision")
        self.cache[repo] = r
        return r


def target_base(repo, target):
    """Full SHA of the old side of the review (`root` when there is none): what a later run compares to see
    whether the base moved. For uncommitted changes it is the SHA HEAD resolves to, as in the location key."""
    r = target.resolve(repo)
    return rev_sha(repo, r.base_ref, "base") if r.base_ref else "root"


@dataclass
class Hunk:
    header: str
    rows: list = field(default_factory=list)  # ("line", old|None, new|None, origin, content) | ("raw", text)

    def lines(self, side):
        for r in self.rows:
            if r[0] == "line":
                n = r[2] if side == "new" else r[1]
                if n is not None and r[3] in (" ", "+" if side == "new" else "-"):
                    yield n, r[4]


@dataclass
class DFile:
    path: str  # display path: new path, old path for deletions
    status: str
    old_path: str | None = None
    headers: list = field(default_factory=list)
    hunks: list = field(default_factory=list)

    def shown(self, side):
        return {n: t for h in self.hunks for n, t in h.lines(side)}

    def counts(self):
        add = sum(1 for h in self.hunks for r in h.rows if r[0] == "line" and r[3] == "+")
        rem = sum(1 for h in self.hunks for r in h.rows if r[0] == "line" and r[3] == "-")
        return add, rem


def parse_name_status(out):
    toks = out.split("\0")
    entries, i = [], 0
    while i < len(toks) and toks[i]:
        st = toks[i]
        if st[0] in "RC":
            entries.append((st, toks[i + 1], toks[i + 2]))
            i += 3
        else:
            entries.append((st, toks[i + 1], toks[i + 1]))
            i += 2
    return entries


def parse_patch(text):
    """-> list of (headers, hunks); hunks consumed by their declared counts (invariant 1)."""
    lines = text.split("\n")
    if lines and lines[-1] == "":
        lines.pop()
    sections, i = [], 0
    while i < len(lines):
        l = lines[i]
        if l.startswith("diff --git "):
            sections.append(([l], []))
            i += 1
            continue
        m = HUNK_RE.match(l)
        if not m or not sections:
            if sections:
                sections[-1][0].append(l)
            i += 1
            continue
        oc = int(m.group(2)) if m.group(2) is not None else 1
        nc = int(m.group(4)) if m.group(4) is not None else 1
        old, new = int(m.group(1)), int(m.group(3))
        h = Hunk(l)
        i += 1
        while i < len(lines) and (oc > 0 or nc > 0):
            c, rest = lines[i][:1], lines[i][1:]
            if c == "\\":
                h.rows.append(("raw", lines[i]))
            elif c == "-":
                h.rows.append(("line", old, None, "-", rest))
                old += 1
                oc -= 1
            elif c == "+":
                h.rows.append(("line", None, new, "+", rest))
                new += 1
                nc -= 1
            else:  # context (a blank line means an empty context line)
                h.rows.append(("line", old, new, " ", rest))
                old += 1
                new += 1
                oc -= 1
                nc -= 1
            i += 1
        while i < len(lines) and lines[i].startswith("\\"):
            h.rows.append(("raw", lines[i]))
            i += 1
        sections[-1][1].append(h)
    return sections


def untracked_file(repo, rel):
    full = os.path.join(repo, rel)
    try:
        with open(full, "rb") as fh:
            data = fh.read()
    except OSError:
        return None
    f = DFile(rel, "A")
    f.headers = [f"diff --git a/{rel} b/{rel}", "new file mode 100644"]
    if b"\0" in data[:8000]:
        f.headers.append(f"Binary files /dev/null and b/{rel} differ")
        return f
    text = data.decode("utf-8", "replace")
    f.headers += ["--- /dev/null", f"+++ b/{rel}"]
    body = text.split("\n")
    nonl = body[-1] != ""
    if not nonl:
        body.pop()
    if body:
        h = Hunk(f"@@ -0,0 +1,{len(body)} @@")
        for n, c in enumerate(body, 1):
            h.rows.append(("line", None, n, "+", c))
        if nonl:
            h.rows.append(("raw", "\\ No newline at end of file"))
        f.hunks.append(h)
    return f


def load_diff(repo, target):
    base = ["diff", *DIFF_FLAGS, *target.resolve(repo).args]
    entries = parse_name_status(git(repo, "diff", "--name-status", "-z", *DIFF_FLAGS, *target.resolve(repo).args))
    sections = parse_patch(git(repo, *base[:1], "--patience", *base[1:]))
    if len(entries) != len(sections):
        raise Fail(f"git reported {len(entries)} files but the patch has {len(sections)} sections")
    files = []
    for (st, old, new), (hdr, hunks) in zip(entries, sections):
        files.append(DFile(old if st[0] == "D" else new, st, old if old != new else None, hdr, hunks))
    if target.worktree and target.untracked:
        for rel in git(repo, "ls-files", "--others", "--exclude-standard", "-z").split("\0"):
            if rel and not rel.endswith("/"):
                f = untracked_file(repo, rel)
                if f:
                    files.append(f)
    return files


def has_target(args):
    return bool(args.w or args.r or args.pr is not None)


def target_from(args):
    if args.pr is not None:
        return Target(pr=args.pr)
    if args.w:
        return Target(True, untracked=not args.no_untracked)
    return Target(False, args.r)


# ---- numbered-diff -----------------------------------------------------------------------------------------------
def plain_diff(files):
    """The unified diff the other commands assess (what `numbered_diff` numbers)."""
    out = []
    for f in files:
        out += f.headers
        for h in f.hunks:
            out.append(h.header)
            out += [r[1] if r[0] == "raw" else r[3] + r[4] for r in h.rows]
    return "\n".join(out) + ("\n" if out else "")


def numbered_diff(files):
    out = []
    for f in files:
        out += f.headers
        for h in f.hunks:
            out.append(h.header)
            for r in h.rows:
                if r[0] == "raw":
                    out.append(r[1])
                else:
                    o = "" if r[1] is None else r[1]
                    n = "" if r[2] is None else r[2]
                    out.append(f"{o:>5} {n:>5} {r[3]} {r[4]}")
    return "\n".join(out) + ("\n" if out else "")


# ---- facts -------------------------------------------------------------------------------------------------------
TAGS = [
    ("ci", "CI configuration", r"(^|/)(\.github/workflows/|\.gitlab-ci\.yml$|\.circleci/|Jenkinsfile$|\.travis\.yml$|azure-pipelines)"),
    ("deps", "dependency manifest", r"(^|/)(Cargo\.(toml|lock)|package(-lock)?\.json|yarn\.lock|pnpm-lock\.yaml|go\.(mod|sum)|"
     r"requirements[^/]*\.txt|pyproject\.toml|poetry\.lock|uv\.lock|Gemfile(\.lock)?|flake\.lock|composer\.(json|lock))$"),
    ("build", "build system", r"(^|/)(Makefile|justfile|build\.rs|CMakeLists\.txt|Dockerfile[^/]*|build\.gradle[^/]*|BUILD(\.bazel)?|"
     r"WORKSPACE|setup\.py|meson\.build)$"),
    ("env", "environment or secrets config", r"(^|/)(\.env[^/]*|[^/]*\.env|secrets?[^/]*)$"),
    ("migration", "database migration", r"(^|/)(migrations?|db/migrate)/|\.sql$"),
    ("auth", "authentication or permissions", r"(?i)(auth|oauth|login|password|credential|permission)"),
]
TEST_RE = re.compile(r"(^|/)(tests?|__tests__|e2e|spec)/|(^|/)test_[^/]*$|_test\.[^/]*$|\.(test|spec)\.[^/]*$")


def facts(repo, target):
    files = load_diff(repo, target)
    tests = any(TEST_RE.search(f.path) for f in files)
    base = target.resolve(repo).base_ref
    now = time.time()
    out, touches = [], []
    for f in files:
        tags = [t for t, _, rx in TAGS if re.search(rx, f.path)]
        for t, label, _ in TAGS:
            if t in tags and label not in touches:
                touches.append(label)
        hist = f.old_path or f.path
        n90, authors, days = 0, set(), None
        if f.status[0] != "A" and base:
            log = git(repo, "log", "--since=90.days.ago", "--format=%an <%ae>", base, "--", hist, check=False)
            rows = [x for x in log.split("\n") if x]
            n90, authors = len(rows), set(rows)
            last = git(repo, "log", "-1", "--format=%at", base, "--", hist, check=False).strip()
            if last.isdigit():
                days = int((now - int(last)) // 86400)
        a, r = f.counts()
        out.append(
            {
                "path": f.path,
                "status": f.status,
                "added": a,
                "removed": r,
                "commits_90d": n90,
                "days_since_prev_change": days,
                "authors_90d": len(authors),
                "tags": tags,
                "tests_changed_in_diff": tests,
            }
        )
    return {"touches": touches, "files": out}


# ---- check -------------------------------------------------------------------------------------------------------
LEVELS, SOURCES, SIDES = {"high", "medium", "low"}, {"judge", "author", "heuristic", "human"}, {"new", "old"}
FLEVELS = {"attention", "review", "checked"}
STATUSES, DELTAS, FSTATUSES = {"pending"}, {"unchanged", "changed", "new"}, {"open", "resolved"}
CATEGORIES = {"bug", "security", "claim", "missing", "test", "perf", "intent", "other"}
RESULTS = {"pass", "fail", "not_run"}
WSRC = {"author", "judge"}


class Report:
    def __init__(self):
        self.errors, self.warnings, self.unanchored = [], [], []

    def err(self, where, msg):
        self.errors.append({"where": where, "message": msg})

    def warn(self, where, msg):
        self.warnings.append({"where": where, "message": msg})

    def out(self):
        return {"ok": not self.errors, "errors": self.errors, "warnings": self.warnings, "unanchored": self.unanchored}


def is_int(v):
    return isinstance(v, int) and not isinstance(v, bool)


class Validator:
    def __init__(self, rep):
        self.r = rep

    def obj(self, v, where, known, required=()):
        if not isinstance(v, dict):
            self.r.err(where, "must be an object")
            return None
        for k in v:
            if k not in known:
                self.r.warn(where, f"unknown field {k}")
        for k in required:
            if k not in v:
                self.r.err(f"{where}.{k}" if where != "$" else k, "required")
        return v

    def typed(self, d, key, where, typ, name, enum=None):
        if key not in d:
            return
        v, w = d[key], f"{where}.{key}" if where != "$" else key
        if typ is int:
            ok = is_int(v)
        else:
            ok = isinstance(v, typ)
        if not ok:
            self.r.err(w, f"must be {name}")
        elif enum is not None and v not in enum:
            self.r.err(w, f"must be one of {'|'.join(sorted(enum))}, got {v!r}")

    def strlist(self, d, key, where):
        self.typed(d, key, where, list, "an array of strings")
        if isinstance(d.get(key), list):
            for i, x in enumerate(d[key]):
                if not isinstance(x, str):
                    self.r.err(f"{where}.{key}[{i}]" if where != "$" else f"{key}[{i}]", "must be a string")

    def level_obj(self, d, key, where, reasons):
        if key not in d:
            return
        w = f"{where}.{key}"
        o = self.obj(d[key], w, {"level", "source"} | ({"reasons"} if reasons else set()), ("level",))
        if o is None:
            return
        self.typed(o, "level", w, str, "a string", LEVELS)
        self.typed(o, "source", w, str, "a string", SOURCES)
        if "source" not in o:
            self.r.err(f"{w}.source", "required")
        if reasons:
            self.strlist(o, "reasons", w)

    def assisted(self, g):
        o = self.obj(g, "$", {"assisted_version", "status", "round", "producer", "target", "task", "summary", "walkthrough", "walkthrough_source",
                            "claims", "touches", "checks", "judge_limits", "chunks", "files", "findings"},
                     ("assisted_version", "chunks"))
        if o is None:
            return
        if "assisted_version" in o and o["assisted_version"] != 1:
            self.r.err("assisted_version", "must be 1")
        self.typed(o, "status", "$", str, "a string", STATUSES)
        self.typed(o, "round", "$", int, "an integer")
        if is_int(o.get("round")) and o["round"] < 1:
            self.r.err("round", "rounds start at 1")
        for k in ("task", "summary", "walkthrough"):
            self.typed(o, k, "$", str, "a string")
        self.typed(o, "walkthrough_source", "$", str, "a string", WSRC)
        for k in ("claims", "touches", "judge_limits"):
            self.strlist(o, k, "$")
        if "producer" in o and self.obj(o["producer"], "producer", {"name", "model", "created_at", "duration_s"}):
            for k in ("name", "model", "created_at"):
                self.typed(o["producer"], k, "producer", str, "a string")
        if "target" in o and self.obj(o["target"], "target", {"vcs", "scope", "base"}):
            for k in ("vcs", "scope", "base"):
                self.typed(o["target"], k, "target", str, "a string")
        self.checks(o)
        self.chunks(o)
        self.files(o)
        self.findings(o)

    def checks(self, o):
        self.typed(o, "checks", "$", list, "an array")
        for i, c in enumerate(o.get("checks") if isinstance(o.get("checks"), list) else []):
            w = f"checks[{i}]"
            c = self.obj(c, w, {"name", "result", "detail"}, ("name", "result"))
            if c:
                for k in ("name", "detail"):
                    self.typed(c, k, w, str, "a string")
                self.typed(c, "result", w, str, "a string", RESULTS)

    def chunks(self, o):
        self.typed(o, "chunks", "$", list, "an array")
        chunks = o.get("chunks") if isinstance(o.get("chunks"), list) else []
        if len(chunks) > MAX_CHUNKS:
            self.r.warn("chunks", f"more than {MAX_CHUNKS} chunks; the loader truncates")
        seen = {}
        for i, c in enumerate(chunks):
            w = f"chunks[{i}]"
            c = self.obj(c, w, {"id", "title", "rationale", "rationale_source", "prompt_ref", "confidence", "risk",
                                "depends_on", "ranges", "delta"}, ("id", "ranges"))
            if c is None:
                continue
            self.typed(c, "id", w, str, "a string")
            if isinstance(c.get("id"), str):
                if not c["id"]:
                    self.r.err(f"{w}.id", "must be non-empty")
                elif c["id"] in seen:
                    self.r.err(f"{w}.id", f"duplicate id {c['id']}")
                seen.setdefault(c["id"], i)
            for k in ("title", "rationale", "prompt_ref"):
                self.typed(c, k, w, str, "a string")
            if not c.get("title"):
                self.r.warn(f"{w}.title", "missing title")
            self.typed(c, "rationale_source", w, str, "a string", WSRC)
            self.typed(c, "delta", w, str, "a string", DELTAS)
            self.level_obj(c, "confidence", w, False)
            self.level_obj(c, "risk", w, True)
            self.strlist(c, "depends_on", w)
            for j, d in enumerate(c.get("depends_on") if isinstance(c.get("depends_on"), list) else []):
                if isinstance(d, str) and not (d in seen and seen[d] < i):
                    self.r.err(f"{w}.depends_on[{j}]", f"{d!r} is not an earlier chunk")
            self.typed(c, "ranges", w, list, "an array")
            rs = c.get("ranges") if isinstance(c.get("ranges"), list) else []
            if "ranges" in c and isinstance(c["ranges"], list) and not rs:
                self.r.err(f"{w}.ranges", "needs at least one range")
            for j, rg in enumerate(rs):
                self.range(rg, f"{w}.ranges[{j}]")

    def range(self, rg, w):
        rg = self.obj(rg, w, {"file", "side", "start", "end", "anchor_text"}, ("file",))
        if rg is None:
            return
        self.typed(rg, "file", w, str, "a string")
        if rg.get("file") == "":
            self.r.err(f"{w}.file", "must be non-empty")
        self.typed(rg, "side", w, str, "a string", SIDES)
        self.typed(rg, "anchor_text", w, str, "a string")
        for k in ("start", "end"):
            self.typed(rg, k, w, int, "an integer")
            if is_int(rg.get(k)) and rg[k] < 1:
                self.r.err(f"{w}.{k}", "lines are 1-based")
        if "end" in rg and "start" not in rg:
            self.r.err(w, "end given without start")
        if is_int(rg.get("start")) and is_int(rg.get("end")) and rg["start"] > rg["end"]:
            self.r.err(w, "start must be <= end")

    def files(self, o):
        self.typed(o, "files", "$", list, "an array")
        for i, f in enumerate(o.get("files") if isinstance(o.get("files"), list) else []):
            w = f"files[{i}]"
            f = self.obj(f, w, {"path", "examined", "facts", "risk"}, ("path",))
            if f:
                self.typed(f, "path", w, str, "a string")
                self.typed(f, "examined", w, bool, "a boolean")
                self.strlist(f, "facts", w)
                self.level_obj(f, "risk", w, True)

    def findings(self, o):
        self.typed(o, "findings", "$", list, "an array")
        fs = o.get("findings") if isinstance(o.get("findings"), list) else []
        if len(fs) > MAX_FINDINGS:
            self.r.warn("findings", f"more than {MAX_FINDINGS} findings; the loader truncates")
        ids = {c.get("id") for c in o.get("chunks", []) if isinstance(c, dict)} if isinstance(o.get("chunks"), list) else set()
        for i, f in enumerate(fs):
            w = f"findings[{i}]"
            f = self.obj(f, w, {"id", "level", "category", "title", "body", "failure_scenario", "file", "side", "line",
                                "end_line", "anchor_text", "chunk", "source", "status"}, ("id", "level", "title", "file"))
            if f is None:
                continue
            if "line" not in f and f.get("status") != "resolved":  # resolved findings may be history without a place
                self.r.err(f"{w}.line", "required")
            for k in ("id", "title", "body", "failure_scenario", "file", "anchor_text"):
                self.typed(f, k, w, str, "a string")
            self.typed(f, "level", w, str, "a string", FLEVELS)
            self.typed(f, "category", w, str, "a string", CATEGORIES)
            self.typed(f, "side", w, str, "a string", SIDES)
            self.typed(f, "source", w, str, "a string", SOURCES)
            self.typed(f, "status", w, str, "a string", FSTATUSES)
            self.typed(f, "chunk", w, str, "a string")
            if isinstance(f.get("chunk"), str) and f["chunk"] not in ids:
                self.r.err(f"{w}.chunk", f"unknown chunk {f['chunk']!r}")
            for k in ("line", "end_line"):
                self.typed(f, k, w, int, "an integer")
                if is_int(f.get(k)) and f[k] < 1:
                    self.r.err(f"{w}.{k}", "lines are 1-based")
            if is_int(f.get("line")) and is_int(f.get("end_line")) and f["end_line"] < f["line"]:
                self.r.err(f"{w}.end_line", "must be >= line")
            if f.get("level") == "attention" and not f.get("failure_scenario"):
                self.r.warn(w, "attention finding without failure_scenario")


def walk_text(v, where, rep):
    if isinstance(v, str):
        if len(v.encode("utf-8")) > MAX_TEXT:
            rep.warn(where, "text field over 64 KiB; the loader truncates")
    elif isinstance(v, list):
        for i, x in enumerate(v):
            walk_text(x, f"{where}[{i}]", rep)
    elif isinstance(v, dict):
        for k, x in v.items():
            walk_text(x, f"{where}.{k}" if where != "$" else k, rep)


def usable_range(rg):
    return isinstance(rg, dict) and isinstance(rg.get("file"), str) and rg.get("file")


def span(d, a, b):
    s, e = d.get(a), d.get(b)
    s, e = (s if is_int(s) else None), (e if is_int(e) else None)
    if s is None and e is None:
        return None
    return (s or e, e or s)


def anchor_item(item, where, files, rep, fix, kind):
    """Check one range or finding. Returns the DFile when it anchors, else None."""
    path = item.get("file")
    f = files.get(path)
    side = item.get("side") if item.get("side") in SIDES else "new"
    sp = span(item, "start", "end") if kind == "range" else span(item, "line", "end_line")
    label = f"{path}" + (f" {side} {sp[0]}-{sp[1]}" if sp else "")

    history = kind == "finding" and item.get("status") == "resolved"  # a resolved finding may point at code that is gone

    def bad(msg):
        if history:
            rep.warn(where, f"{msg}: {label}")
            return
        rep.err(where, f"{msg}: {label}")
        rep.unanchored.append({"where": where, "message": f"{msg}: {label}"})

    if f is None:
        bad("file not in diff")
        return None
    if sp is None:
        return f
    shown = f.shown(side)
    if not any(sp[0] <= n <= sp[1] for n in shown):
        bad("lines not in diff")
        return None
    anchor = item.get("anchor_text")
    if isinstance(anchor, str) and sp[0] in shown and shown[sp[0]].strip() != anchor.strip():
        bad("text changed (stale)")
        return None
    if fix is not None and not history and "anchor_text" not in item and sp[0] in shown:
        item["anchor_text"] = shown[sp[0]]
        fix.append(where)
    return f


def anchor_assisted(g, files, rep, fix):
    by = {f.path: f for f in files}
    shared = {}
    for ci, c in enumerate(g.get("chunks") if isinstance(g.get("chunks"), list) else []):
        if not isinstance(c, dict) or not isinstance(c.get("ranges"), list):
            continue
        for ri, rg in enumerate(c["ranges"]):
            if not usable_range(rg):
                continue
            f = anchor_item(rg, f"chunks[{ci}].ranges[{ri}]", by, rep, fix, "range")
            if f is None:
                continue
            side = rg.get("side") if rg.get("side") in SIDES else "new"
            sp = span(rg, "start", "end")
            for hi, h in enumerate(f.hunks):
                if sp is None or any(sp[0] <= n <= sp[1] for n, _ in h.lines(side)):
                    ids = shared.setdefault((f.path, hi), [])
                    if isinstance(c.get("id"), str) and c["id"] not in ids:
                        ids.append(c["id"])
    for (path, hi), ids in shared.items():
        if len(ids) > 1:
            hdr = by[path].hunks[hi].header.split(" @@")[0] + " @@"
            rep.warn(path, f"hunk split across {', '.join(ids)} ({hdr})")
    for fi, fd in enumerate(g.get("findings") if isinstance(g.get("findings"), list) else []):
        if isinstance(fd, dict) and isinstance(fd.get("file"), str) and fd["file"] and "line" in fd:
            anchor_item(fd, f"findings[{fi}]", by, rep, fix, "finding")


def atomic_write(path, text):
    d = os.path.dirname(os.path.abspath(path))
    fd, tmp = tempfile.mkstemp(dir=d, prefix=".assisted-", suffix=".tmp")
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write(text)
        os.chmod(tmp, os.stat(path).st_mode & 0o7777 if os.path.exists(path) else 0o644)
        os.replace(tmp, path)
    except BaseException:
        if os.path.exists(tmp):
            os.unlink(tmp)
        raise


def cmd_check(args):
    rep = Report()
    if args.fix and not has_target(args):
        raise Fail("--fix needs a target (--repo R with -w, -r SPEC or --pr N)")
    try:
        with open(args.file, encoding="utf-8") as fh:
            g = json.load(fh)
    except (OSError, ValueError) as e:
        rep.err("$", f"cannot read assisted-review file: {e}")
        print(json.dumps(rep.out(), indent=2, ensure_ascii=False))
        return 1
    Validator(rep).assisted(g)
    walk_text(g, "$", rep)
    if has_target(args):
        if not args.repo:
            raise Fail("a target needs --repo")
        fixed = []
        anchor_assisted(g, load_diff(args.repo, target_from(args)), rep, fixed if args.fix else None)
        if fixed:
            atomic_write(args.file, json.dumps(g, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps(rep.out(), indent=2, ensure_ascii=False))
    return 1 if rep.errors else 0


# ---- show --------------------------------------------------------------------------------------------------------
def letter(o):
    lv = o.get("level") if isinstance(o, dict) else None
    return RISK_LETTER.get(lv, "?")


SRC_LABEL = {"judge": "assistant", "author": "author", "heuristic": "heuristic", "human": "you"}


def src(x):
    """On-screen name of a source (same mapping as the tuicr UI); the file format keeps "judge"."""
    return SRC_LABEL.get(x, x)


def loc(file, side, a, b=None):
    t = "~" if side == "old" else ""
    return f"{file}:{t}{a}" + (f"-{t}{b}" if b is not None else "")


def cmd_show(args):
    with open(args.file, encoding="utf-8") as fh:
        g = json.load(fh)
    L = ["Assisted review · pointers, not verdicts (the assistant points at what to read; you decide)"]
    p = g.get("producer")
    if isinstance(p, dict):
        model = str(p["model"]).strip() if p.get("model") else ""
        L.append("Prepared by " + " · ".join([model or "unknown model"] + ([str(p["created_at"])] if p.get("created_at") else [])))
    for label, key in (("Task", "task"), ("Summary", "summary")):
        if g.get(key):
            L += ["", f"{label}: {g[key]}"]
    if g.get("touches"):
        L += ["", "Touches: " + "; ".join(g["touches"])]
    if g.get("checks"):
        L += ["", "Checks run:"]
        for c in g["checks"]:
            L.append(f"  [{c.get('result', '?')}] {c.get('name', '')}" + (f" - {c['detail']}" if c.get("detail") else ""))
    if g.get("judge_limits"):
        L += ["", "The assistant did not look at:"] + [f"  - {x}" for x in g["judge_limits"]]
    if g.get("walkthrough"):
        L += ["", f"Walkthrough ({src(g.get('walkthrough_source', 'source unknown'))}):"]
        L += ["  " + x for x in g["walkthrough"].split("\n")]
    L += ["", "Tour"]
    for c in g.get("chunks", []):
        risk = c.get("risk")
        r = f"priority {letter(risk)}" + (f" ({src(risk['source'])})" if isinstance(risk, dict) and risk.get("source") else "")
        L.append(f"{c.get('id', '?')} · {c.get('title', '')} · {r}")
        reasons = risk.get("reasons") if isinstance(risk, dict) else None
        if isinstance(risk, dict):
            L.append("    reasons: " + ("; ".join(reasons) if reasons else "(no reason given)"))
        conf = c.get("confidence")
        if isinstance(conf, dict):
            L.append(f"    confidence {letter(conf)}" + (f" ({src(conf['source'])})" if conf.get("source") else ""))
        for rg in c.get("ranges", []):
            sp = span(rg, "start", "end")
            L.append("    " + (loc(rg.get("file", "?"), rg.get("side"), *sp) if sp else f"{rg.get('file', '?')} (whole file)"))
        if c.get("rationale"):
            L.append(f"    {c['rationale']} ({src(c.get('rationale_source', 'source unknown'))})")
        if c.get("prompt_ref"):
            L.append(f"    task link: {c['prompt_ref']}")
    if g.get("findings"):
        L += ["", "Findings (pointers, not verdicts)"]
        for f in g["findings"]:
            sp = span(f, "line", "end_line")
            at = " " + loc(f["file"], f.get("side"), *(sp if sp and sp[0] != sp[1] else (sp[0],))) if f.get("file") and sp else (
                f" {f['file']}" if f.get("file") else "")
            L.append(f"{FINDING_GLYPH.get(f.get('level'), '?')} {FINDING_WORDS.get(f.get('level'), '?')} · {f.get('id', '?')}{at} {f.get('title', '')}")
            if f.get("failure_scenario"):
                L.append(f"    failure scenario: {f['failure_scenario']}")
            if f.get("body"):
                L.append(f"    {f['body']}")
            if f.get("category"):
                L.append(f"    ({f['category']})")
    print("\n".join(L))
    return 0


# ---- merge -------------------------------------------------------------------------------------------------------
def load_json(path, what):
    try:
        with open(path, encoding="utf-8") as fh:
            return json.load(fh)
    except (OSError, ValueError) as e:
        raise Fail(f"cannot read {what} {path}: {e}")


def fact_strings(f):
    s = ["new file"] if f["status"][0] == "A" else [f"{f['commits_90d']} commits in 90 days"]
    if f["status"][0] != "A" and f.get("days_since_prev_change") is not None:
        s.append(f"previous change {f['days_since_prev_change']} days earlier")
    if f.get("tags"):
        s.append("tags: " + ", ".join(f["tags"]))
    return s


def cmd_merge(args):
    judge, facts_ = load_json(args.judge, "judge output"), load_json(args.facts, "facts")
    author = load_json(args.author, "author notes") if args.author else {}
    if args.round:
        return merge_round(args, judge, facts_, author)
    g = {"assisted_version": 1, "target": {"vcs": "git", "scope": args.scope}}
    if args.repo and has_target(args):
        g["target"]["base"] = target_base(args.repo, target_from(args))
    for k in ("task", "summary", "claims"):
        if k in author:
            g[k] = author[k]
    if "walkthrough" in author:
        g["walkthrough"], g["walkthrough_source"] = author["walkthrough"], "author"
    elif "walkthrough" in judge:  # author notes without a walkthrough still get the judge's
        g["walkthrough"], g["walkthrough_source"] = judge["walkthrough"], "judge"
    if facts_.get("touches"):
        g["touches"] = facts_["touches"]
    for k in ("judge_limits", "chunks", "findings"):
        if k in judge:
            g[k] = judge[k]
    files = {f["path"]: f for f in judge.get("files", [])}
    for f in facts_["files"]:
        files.setdefault(f["path"], {"path": f["path"], "examined": False})["facts"] = fact_strings(f)
    g["files"] = list(files.values())
    g["producer"] = {
        "name": "tuicr-assisted-trust-calibration",
        "model": args.model,
        "created_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "duration_s": max(0, int(time.time()) - args.started),
    }
    if args.diff_out:  # the diff that was assessed; written before the JSON so the pair is never newer than its diff
        if not (args.repo and has_target(args)):
            raise Fail("--diff-out needs --repo and a target")
        os.makedirs(os.path.dirname(os.path.abspath(args.diff_out)), exist_ok=True)
        atomic_write(args.diff_out, plain_diff(load_diff(args.repo, target_from(args))))
    atomic_write(args.output, json.dumps(g, indent=2, ensure_ascii=False) + "\n")
    print(f"merged: {len(g.get('chunks', []))} chunks, {len(g.get('findings', []))} findings, {len(g['files'])} files")
    return 0


# ---- rounds ------------------------------------------------------------------------------------------------------
def hunk_key(path, h):
    """Content key of a hunk: path and rows, never line numbers (the notion tuicr's review marks use)."""
    body = [(r[3], r[4]) for r in h.rows if r[0] == "line"]
    return hashlib.sha1(json.dumps([path, body]).encode()).hexdigest()


def hunk_first(h, side):
    return next((n for n, _ in h.lines(side)), None)


def hunk_text(h):
    return "\n".join([h.header] + [r[1] if r[0] == "raw" else r[3] + r[4] for r in h.rows]) + "\n"


def hunk_range(h):
    """(side, first, last) changed line of a hunk, as judge.md aligns chunk ranges: new side, old side for pure removals."""
    for side, mark, i in (("new", "+", 2), ("old", "-", 1)):
        ns = [r[i] for r in h.rows if r[0] == "line" and r[3] == mark]
        if ns:
            return side, min(ns), max(ns)
    ns = [n for n, _ in h.lines("new")]
    return "new", min(ns, default=1), max(ns, default=1)


def header_path(headers):
    """Display path of a file section of a saved diff. Only used on our own `.diff`; unquoted names only."""
    for l in headers:
        if l.startswith("rename to "):
            return l[10:]
    s = headers[0][len("diff --git "):]
    n = (len(s) - 5) // 2
    if n > 0 and s == f"a/{s[2:2 + n]} b/{s[2:2 + n]}":
        return s[2:2 + n]
    plus = next((l[4:] for l in headers if l.startswith("+++ ")), None)
    minus = next((l[4:] for l in headers if l.startswith("--- ")), None)
    p = plus if plus and plus != "/dev/null" else minus
    return p[2:].rstrip("\t") if p and p[:2] in ("a/", "b/") else None


def parse_saved_diff(text):
    files = {}
    for headers, hunks in parse_patch(text):
        path = header_path(headers)
        if path:
            files[path] = DFile(path, "", None, headers, hunks)
    return files


def hunkless_same(p, f):
    """A file without hunks (binary, mode change, pure rename) is unchanged when its headers are, unless they cannot show it."""
    blind = any(l.startswith(("Binary files", "GIT binary patch")) for l in f.headers) and not any(l.startswith("index ") for l in f.headers)
    return not p.hunks and not f.hunks and p.headers == f.headers and not blind


def classify(prev, cur):
    """Compare current hunks with the previous diff by content. -> (kinds, match, pmatch):
    kinds[(path, i)] = unchanged|changed|new; match[(path, i)] = previous hunk index; pmatch is the inverse."""
    kinds, match, pmatch = {}, {}, {}
    for f in cur:
        p = prev.get(f.path)
        avail = {}
        for pi, h in enumerate(p.hunks if p else []):
            avail.setdefault(hunk_key(f.path, h), []).append(pi)
        for i, h in enumerate(f.hunks):
            q = avail.get(hunk_key(f.path, h))
            if q:
                pi = q.pop(0)
                kinds[(f.path, i)], match[(f.path, i)], pmatch[(f.path, pi)] = "unchanged", pi, i
            else:
                kinds[(f.path, i)] = "changed" if p and p.hunks else "new"
    return kinds, match, pmatch


def side_of(item):
    return item.get("side") if item.get("side") in SIDES else "new"


def shift_of(p, pi, f, ci, side):
    a, b = hunk_first(p.hunks[pi], side), hunk_first(f.hunks[ci], side)
    return b - a if a is not None and b is not None else 0


def carry_chunk(c, prev, cur_by, pmatch):
    """The chunk moved to the current line numbers when everything it covers is unchanged, else None.
    -> (chunk, covered) with covered = {(path, current hunk index)}."""
    if not isinstance(c.get("ranges"), list) or not c["ranges"]:
        return None
    out, covered = dict(c), set()
    out["ranges"] = []
    for rg in c["ranges"]:
        if not usable_range(rg):
            return None
        p, f = prev.get(rg["file"]), cur_by.get(rg["file"])
        if p is None or f is None:
            return None
        new = dict(rg)
        sp = span(rg, "start", "end")
        if sp is None:
            if p.hunks:
                if len(p.hunks) != len(f.hunks) or any((p.path, pi) not in pmatch for pi in range(len(p.hunks))):
                    return None
                covered |= {(f.path, i) for i in range(len(f.hunks))}
            elif not hunkless_same(p, f):
                return None
        else:
            side = side_of(rg)
            hit = [pi for pi, h in enumerate(p.hunks) if any(sp[0] <= n <= sp[1] for n, _ in h.lines(side))]
            if not hit or any((p.path, pi) not in pmatch for pi in hit):
                return None
            covered |= {(f.path, pmatch[(p.path, pi)]) for pi in hit}
            if "start" in rg:
                new["start"] = rg["start"] + shift_of(p, hit[0], f, pmatch[(p.path, hit[0])], side)
            if "end" in rg:
                new["end"] = rg["end"] + shift_of(p, hit[-1], f, pmatch[(p.path, hit[-1])], side)
        out["ranges"].append(new)
    out["delta"] = "unchanged"
    return out, covered


def relocate(fd, prev, cur_by, pmatch):
    """Where a previous finding is in the current diff: {side, line[, end_line]} or None. By the shift of its
    unchanged hunk, else by finding its anchor text again in the same file (nearest to the old line)."""
    path, line = fd.get("file"), fd.get("line")
    p, f = prev.get(path), cur_by.get(path)
    if p is None or f is None or not is_int(line):
        return None, None
    side, end = side_of(fd), fd.get("end_line")
    span_ = end - line if is_int(end) else None

    def at(n):
        loc = {"side": side, "line": n}
        if span_ is not None:
            loc["end_line"] = n + span_
        return loc

    for pi, h in enumerate(p.hunks):
        if any(n == line for n, _ in h.lines(side)):
            ci = pmatch.get((path, pi))
            if ci is not None:
                return at(line + shift_of(p, pi, f, ci, side)), "shift"
            break
    text = fd.get("anchor_text")
    if isinstance(text, str) and text.strip():
        near = sorted((abs(n - line), n) for n, t in f.shown(side).items() if t.strip() == text.strip())
        if near:
            return at(near[0][1]), "search"
    return None, None


def next_number(ids, letter_):
    top = 0
    for i in ids:
        m = re.fullmatch(r"[A-Za-z]*(\d+)", i) if isinstance(i, str) else None
        top = max(top, int(m.group(1))) if m else top
    return f"{letter_}{top + 1}"


def natural(i):
    m = re.fullmatch(r"([A-Za-z]*)(\d+)", i)
    return (m.group(1), int(m.group(2))) if m else (i, 0)


def pair_old_hunks(prev, cur, pmatch, kinds):
    """For each changed current hunk (path, i) the previous hunk it most likely replaced: (path, i) -> Hunk."""
    pairs = []
    for f in cur:
        p = prev.get(f.path)
        if not p:
            continue
        left = [pi for pi in range(len(p.hunks)) if (f.path, pi) not in pmatch]
        for i, h in enumerate(f.hunks):
            if kinds[(f.path, i)] != "changed":
                continue
            b = [r[3] + r[4] for r in h.rows if r[0] == "line"]
            for pi in left:
                a = [r[3] + r[4] for r in p.hunks[pi].rows if r[0] == "line"]
                pairs.append((difflib.SequenceMatcher(None, a, b, autojunk=False).quick_ratio(), f.path, i, pi))
    out, used = {}, set()
    for ratio, path, i, pi in sorted(pairs, key=lambda x: -x[0]):
        if ratio >= 0.3 and (path, i) not in out and (path, pi) not in used:
            out[(path, i)] = prev[path].hunks[pi]
            used.add((path, pi))
    return out


def cmd_round_start(args):
    """Carry over what a fix did not touch, write the instant round file, and write the judge's input (round.json).
    Exit 3 (and nothing written) means: do the normal full run."""
    t = target_from(args)

    def full(reason):
        print(f"round 1 (full review): {reason}")
        return 3

    if args.fresh:
        return full("--fresh given")
    if not os.path.isfile(args.out):
        return full("no previous file")
    try:
        with open(args.out, encoding="utf-8") as fh:
            old = json.load(fh)
        assert isinstance(old, dict) and isinstance(old.get("chunks"), list)
    except (OSError, ValueError, AssertionError):
        return full("the previous file cannot be read")
    if old.get("status") == "pending":
        return full("the previous file is still pending (an earlier run did not finish)")
    diff_p = os.path.splitext(args.out)[0] + ".diff"
    try:
        with open(diff_p, encoding="utf-8") as fh:
            diff_text = fh.read()
    except OSError:
        return full("no previous diff next to the previous file")
    base = target_base(args.repo, t)
    prev_base = old.get("target", {}).get("base") if isinstance(old.get("target"), dict) else None
    if prev_base != base:
        return full("the previous file records no base" if prev_base is None else "the base moved since the previous round")
    prev = parse_saved_diff(diff_text)
    if diff_text.strip() and not prev:
        return full("the previous diff cannot be parsed")

    cur = load_diff(args.repo, t)
    cur_by = {f.path: f for f in cur}
    kinds, match, pmatch = classify(prev, cur)
    chunks = [c for c in old["chunks"] if isinstance(c, dict) and isinstance(c.get("id"), str)]
    carried, covered, dropped = [], set(), []
    for c in chunks:
        r = carry_chunk(c, prev, cur_by, pmatch)
        if r:
            carried.append(r[0])
            covered |= r[1]
        else:
            dropped.append(c)
    carried_ids = {c["id"] for c in carried}

    all_findings = [f for f in old.get("findings", []) if isinstance(f, dict) and isinstance(f.get("id"), str)]
    open_findings = [f for f in all_findings if f.get("status") != "resolved"]
    carried_f, to_judge = [], []
    for f in open_findings:
        loc, how = relocate(f, prev, cur_by, pmatch)
        if how == "shift" and (f.get("chunk") in carried_ids or not f.get("chunk")):
            carried_f.append({**f, **{k: v for k, v in loc.items() if k != "side" or "side" in f}})
        elif f.get("level") != "checked":  # a checked finding describes code that changed: the judge re-issues it if it holds
            to_judge.append({**f, "current": ({"file": f["file"], **loc} if loc else None)})

    olds = pair_old_hunks(prev, cur, pmatch, kinds)
    hunks = []
    for f in cur:
        for i, h in enumerate(f.hunks):
            if (f.path, i) in covered:
                continue
            side, a, b = hunk_range(h)
            e = {"file": f.path, "side": side, "start": a, "end": b, "status": kinds[(f.path, i)]}
            if e["status"] == "changed":
                e["old_text"] = hunk_text(olds[(f.path, i)]) if (f.path, i) in olds else None
                e["new_text"] = hunk_text(h)
            hunks.append(e)
    whole = []
    for f in cur:
        if f.hunks:
            continue
        p = prev.get(f.path)
        if p is not None and hunkless_same(p, f) and any(c for c in carried if any(r.get("file") == f.path for r in c["ranges"])):
            continue
        whole.append({"file": f.path, "status": "unchanged" if p is not None and hunkless_same(p, f) else ("changed" if p else "new")})
    carried_files = []
    for fe in old.get("files", []):
        f = cur_by.get(fe.get("path")) if isinstance(fe, dict) else None
        p = prev.get(f.path) if f else None
        if f is not None and p is not None and ((f.hunks and all(kinds[(f.path, i)] == "unchanged" for i in range(len(f.hunks))) and len(p.hunks) == len(f.hunks))
                                                or hunkless_same(p, f)):
            carried_files.append(fe)

    n = old["round"] + 1 if is_int(old.get("round")) and old["round"] >= 1 else 2
    notes = load_json(args.notes, "author notes") if args.notes else {}
    top = {k: old[k] for k in ("task", "summary", "walkthrough", "walkthrough_source", "judge_limits") if k in old}
    state = {
        "round": n, "previous_round": n - 1, "base": base,
        "hunks": hunks, "whole_files": whole,
        "changed_chunks": [
            {"id": c["id"], "title": c.get("title"), "rationale": c.get("rationale"), "risk": c.get("risk"),
             "files": sorted({r["file"] for r in c.get("ranges", []) if usable_range(r)}),
             "findings": [f["id"] for f in open_findings if f.get("chunk") == c["id"]]}
            for c in dropped
        ],
        "previous_findings": to_judge,
        "carried_chunks": carried, "carried_findings": carried_f, "carried_files": carried_files,
        "chunk_order": [c["id"] for c in chunks],
        "used_finding_ids": [f["id"] for f in all_findings],
        "next_ids": {"chunk": next_number([c["id"] for c in chunks], "C"), "finding": next_number([f["id"] for f in all_findings], "F")},
        "top": top,
    }  # fmt: skip
    pending = {"assisted_version": 1, "status": "pending", "round": n,
               "producer": {"name": "tuicr-assisted-trust-calibration", "created_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())},
               "target": {"vcs": "git", "scope": scope_of(t), "base": base}}  # fmt: skip
    for k in ("task", "summary"):
        if k in notes or k in top:
            pending[k] = notes.get(k, top.get(k))
    if "claims" in notes:
        pending["claims"] = notes["claims"]
    if "walkthrough" in notes:
        pending["walkthrough"], pending["walkthrough_source"] = notes["walkthrough"], "author"
    elif "walkthrough" in top:
        pending["walkthrough"], pending["walkthrough_source"] = top["walkthrough"], top.get("walkthrough_source", "judge")
    pending["chunks"] = carried
    if carried_f:
        pending["findings"] = carried_f
    os.makedirs(os.path.dirname(os.path.abspath(args.round_out)), exist_ok=True)
    atomic_write(args.round_out, json.dumps(state, indent=2, ensure_ascii=False) + "\n")
    atomic_write(args.out, json.dumps(pending, indent=2, ensure_ascii=False) + "\n")
    print(f"round {n}: {len(carried)} unchanged chunks carried, {len(hunks) + len(whole)} hunks to assess")
    return 0


def scope_of(t):
    return "pr" if t.pr is not None else "worktree" if t.worktree else "range"


def order_chunks(final, preferred):
    """Tour order: preferred order, but a chunk only after the chunks it depends on; unknown dependencies are dropped."""
    out, state = [], {}

    def visit(i):
        if state.get(i):
            return
        state[i] = 1
        c = final[i]
        deps = [d for d in c.get("depends_on", []) if d in final and d != i and state.get(d) != 1]
        for d in deps:
            visit(d)
        if "depends_on" in c:
            c["depends_on"] = deps
        out.append(c)

    for i in preferred:
        visit(i)
    return out


def merge_round(args, judge, facts_, author):
    if not (args.repo and has_target(args)):
        raise Fail("--round needs --repo and a target")
    st = load_json(args.round, "round file")
    t = target_from(args)
    base = target_base(args.repo, t)
    if st.get("base") != base:
        raise Fail("the base moved since round-start; run a full review (round-start --fresh)")
    n = st["round"]
    carried = {c["id"]: c for c in st["carried_chunks"]}
    prev_ids = set(carried) | {c["id"] for c in st["changed_chunks"]}
    jchunks = [c for c in judge.get("chunks", []) if isinstance(c, dict) and isinstance(c.get("id"), str)]
    jids = {c["id"] for c in jchunks}
    reopen = [i for i in judge.get("reopen", []) if isinstance(i, str)]
    for i in reopen:
        if i not in carried:
            raise Fail(f"the judge reopened {i}, which is not a carried chunk")
        if i not in jids:
            raise Fail(f"the judge reopened {i} but returned no chunk {i}")
    for i in jids & (set(carried) - set(reopen)):
        raise Fail(f"the judge returned chunk {i}, which was carried over; reopen it or use another id")

    final = {i: c for i, c in carried.items() if i not in reopen}
    for c in jchunks:
        final[c["id"]] = {**c, "delta": "changed" if c["id"] in prev_ids else "new"}
    preferred = [i for i in st["chunk_order"] if i in final] + [c["id"] for c in jchunks if c["id"] not in st["chunk_order"]]
    chunks = order_chunks(final, preferred)

    # Answers count only for the problems the judge was asked about, and for those of a chunk it reopened.
    # Checked findings of a reopened chunk describe code that is assessed again: dropped.
    carried_f = [f for f in st["carried_findings"] if not (f.get("chunk") in reopen and f.get("level") == "checked")]
    asked = {f["id"] for f in st["previous_findings"] if f.get("level") != "checked"}
    asked |= {f["id"] for f in carried_f if f.get("chunk") in reopen and f.get("level") != "checked"}
    given = [a for a in judge.get("previous_findings", []) if isinstance(a, dict) and isinstance(a.get("id"), str)]
    answers = {a["id"]: a for a in given if a["id"] in asked}
    ignored = len(given) - len(answers)
    pool = [("carried", f) for f in carried_f] + [("judge", f) for f in st["previous_findings"] if f.get("level") != "checked"]
    findings, unanswered = [], 0
    for kind, f in sorted(pool, key=lambda kf: natural(kf[1]["id"])):
        f = dict(f)
        cur = f.pop("current", None)
        a = answers.get(f["id"])
        note = str(a.get("note", "")).strip() if a else ""
        if a is None and kind == "judge":
            unanswered += 1
        if a and a.get("status") == "resolved":
            if kind == "judge" and is_int(a.get("line")):
                f.update({k: a[k] for k in ("file", "side", "line", "end_line") if k in a})
                f.pop("anchor_text", None)
            elif cur:
                f.update({k: v for k, v in cur.items() if k != "file"})
            elif kind == "judge":  # history: whatever sits at the old line number now is not what the finding was about
                for k in ("line", "end_line", "anchor_text"):
                    f.pop(k, None)
            f["status"] = "resolved"
            f["body"] = " ".join(x for x in (f.get("body", ""), f"Resolved in round {n}: {note}" if note else f"Resolved in round {n}.") if x)
        elif kind == "judge":
            if a and is_int(a.get("line")):
                f.update({k: a[k] for k in ("file", "side", "line", "end_line") if k in a})
                f.pop("anchor_text", None)
            elif cur:
                f.update({k: v for k, v in cur.items() if k != "file"})
            else:
                for k in ("line", "end_line", "anchor_text"):
                    f.pop(k, None)
                f["status"] = "resolved"
                f["body"] = " ".join(x for x in (f.get("body", ""), f"(code removed in round {n})") if x)
        findings.append(f)
    used = set(st["used_finding_ids"])
    for f in judge.get("findings", []):
        if isinstance(f, dict) and isinstance(f.get("id"), str):
            f = dict(f)
            if f["id"] in used:
                f["id"] = next_number(list(used) + [x["id"] for x in judge["findings"] if isinstance(x, dict) and isinstance(x.get("id"), str)], "F")
            used.add(f["id"])
            findings.append(f)

    top = st.get("top", {})
    g = {"assisted_version": 1, "target": {"vcs": "git", "scope": args.scope, "base": base}, "round": n}
    for k in ("task", "summary"):
        if k in author or k in top:
            g[k] = author.get(k, top.get(k))
    if "claims" in author:
        g["claims"] = author["claims"]
    if "walkthrough" in author:
        g["walkthrough"], g["walkthrough_source"] = author["walkthrough"], "author"
    elif "walkthrough" in top:
        g["walkthrough"], g["walkthrough_source"] = top["walkthrough"], top.get("walkthrough_source", "judge")
    if facts_.get("touches"):
        g["touches"] = facts_["touches"]
    g["judge_limits"] = list(dict.fromkeys(top.get("judge_limits", []) + [x for x in judge.get("judge_limits", []) if isinstance(x, str)]))
    g["chunks"], g["findings"] = chunks, findings
    files = {f["path"]: f for f in st["carried_files"] if isinstance(f, dict) and isinstance(f.get("path"), str)}
    files.update({f["path"]: f for f in judge.get("files", []) if isinstance(f, dict) and isinstance(f.get("path"), str)})
    for f in facts_["files"]:
        files.setdefault(f["path"], {"path": f["path"], "examined": False})["facts"] = fact_strings(f)
    g["files"] = [files[p] for p in files if p in {f["path"] for f in facts_["files"]}]
    g["producer"] = {
        "name": "tuicr-assisted-trust-calibration",
        "model": args.model,
        "created_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "duration_s": max(0, int(time.time()) - args.started),
    }
    if args.diff_out:
        os.makedirs(os.path.dirname(os.path.abspath(args.diff_out)), exist_ok=True)
        atomic_write(args.diff_out, plain_diff(load_diff(args.repo, t)))
    atomic_write(args.output, json.dumps(g, indent=2, ensure_ascii=False) + "\n")
    print(f"merged: {len(chunks)} chunks, {len(findings)} findings, {len(g['files'])} files")
    by = lambda d: sum(1 for c in chunks if c["delta"] == d)  # noqa: E731
    print(f"round {n}: {by('unchanged')} unchanged, {by('changed')} changed, {by('new')} new chunks; "
          f"{sum(1 for f in findings if f.get('status') == 'resolved')} findings resolved; {unanswered} previous findings unanswered, kept open"
          + (f"; {ignored} answers ignored (finding not asked about)" if ignored else ""))  # fmt: skip
    return 0


# ---- location, pending, worktree ----------------------------------------------------------------------------------
def cmd_location(args):
    """Print the absolute path where tuicr looks for this review's file, and create its directory."""
    t = target_from(args)
    root = os.path.join(git(args.repo, "rev-parse", "--absolute-git-dir").strip(), "tuicr-assisted")
    if t.pr is not None:
        i = t.pr_info(args.repo)
        path = os.path.join(root, "pr", i["host"], i["owner"], i["repo"], f"{i['number']}.json")
    else:
        path = os.path.join(root, "since", f"{t.resolve(args.repo).key}.json")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    print(path)
    return 0


def cmd_pending(args):
    """Write a valid assisted-review file with `status: pending`, so tuicr can show the author notes at once."""
    g = {"assisted_version": 1, "status": "pending",
         "producer": {"name": "tuicr-assisted-trust-calibration", "created_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())},
         "chunks": []}  # fmt: skip
    notes = load_json(args.notes, "author notes") if args.notes else {}
    for k in ("task", "summary", "claims"):
        if k in notes:
            g[k] = notes[k]
    if "walkthrough" in notes:
        g["walkthrough"], g["walkthrough_source"] = notes["walkthrough"], "author"
    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    atomic_write(args.out, json.dumps(g, indent=2, ensure_ascii=False) + "\n")
    return 0


def worktree_parent(repo):
    """Where the judge worktrees of this repository live: a predictable place, so a leftover can be found again."""
    gd = git(repo, "rev-parse", "--absolute-git-dir").strip()
    return os.path.join(os.path.realpath(os.environ.get("TMPDIR") or "/tmp"), "tuicr-assisted-worktrees",
                        hashlib.sha1(gd.encode()).hexdigest()[:16])  # fmt: skip


def clean_leftover_worktrees(repo, parent):
    """Remove the worktrees of this repository registered under `parent` (left by a run that died), then prune."""
    for line in git(repo, "worktree", "list", "--porcelain").split("\n"):
        if line.startswith("worktree ") and os.path.realpath(line[9:]).startswith(parent + os.sep):
            path = line[9:]
            run_git(repo, "worktree", "remove", "--force", path)
            shutil.rmtree(path, ignore_errors=True)
            try:
                os.rmdir(os.path.dirname(path))  # the empty temp directory that held it
            except OSError:
                pass
    run_git(repo, "worktree", "prune")


def cmd_worktree(args):
    """Check the target's head commit out into a new detached worktree, so the judge reads the code under review
    without touching the user's checkout. For --pr the head is the fetched pull request head. Without DIR it is
    created under `${TMPDIR:-/tmp}/tuicr-assisted-worktrees/<hash of the git dir>/`, after removing any worktree
    of this repository left there by a run that did not finish."""
    t = target_from(args)
    if t.worktree:
        raise Fail("worktree needs -r or --pr (uncommitted changes are in the checkout itself)")
    parent = worktree_parent(args.repo)
    clean_leftover_worktrees(args.repo, parent)
    if args.dir:
        d = args.dir
    else:
        os.makedirs(parent, exist_ok=True)
        d = os.path.join(tempfile.mkdtemp(dir=parent), "judge")
    git(args.repo, "worktree", "add", "--detach", "--quiet", d, t.resolve(args.repo).head)
    print(os.path.abspath(d))
    return 0


def cmd_worktree_remove(args):
    """Remove a worktree made by `worktree`. Safe to call again and after a failure."""
    run_git(args.repo, "worktree", "remove", "--force", args.dir)
    run_git(args.repo, "worktree", "prune")
    try:
        os.rmdir(args.dir)  # only an empty leftover (a failed add into a fresh temp dir), never a directory with files
    except OSError:
        pass
    return 0


# ---- CLI ---------------------------------------------------------------------------------------------------------
def add_target(p, required):
    grp = p.add_mutually_exclusive_group(required=required)
    grp.add_argument("-w", action="store_true", help="working tree vs HEAD (git diff HEAD) plus untracked files")
    grp.add_argument("-r", metavar="SPEC", help="A..B (git diff A B), A...B (merge base against B) or one revision X (X^ against X)")
    grp.add_argument("--pr", type=int, metavar="N", help="GitHub pull request N: merge base of its base branch against its head (needs gh)")
    p.add_argument("--no-untracked", action="store_true",
                   help="with -w, leave untracked files out (for tuicr's include_untracked = false)")


def main(argv=None):
    ap = argparse.ArgumentParser(prog="assisted.py", description=__doc__.split("\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("facts", "numbered-diff", "location"):
        p = sub.add_parser(name)
        p.add_argument("--repo", required=True)
        add_target(p, True)
    p = sub.add_parser("check")
    p.add_argument("file")
    p.add_argument("--repo")
    add_target(p, False)
    p.add_argument("--fix", action="store_true")
    sub.add_parser("show").add_argument("file")
    p = sub.add_parser("merge")
    p.add_argument("--judge", required=True)
    p.add_argument("--facts", required=True)
    p.add_argument("--author")
    p.add_argument("--scope", required=True, choices=["worktree", "range", "pr"])
    p.add_argument("--model", required=True)
    p.add_argument("--started", required=True, type=int, metavar="EPOCH")
    p.add_argument("-o", "--output", required=True)
    p.add_argument("--repo")
    add_target(p, False)
    p.add_argument("--diff-out", metavar="PATH", help="also save the assessed unified diff here (needs --repo and a target)")
    p.add_argument("--round", metavar="ROUND.json", help="merge a re-review round: the file written by round-start (needs --repo and a target)")
    p = sub.add_parser("pending")
    p.add_argument("--out", required=True)
    p.add_argument("--notes", metavar="AUTHOR.json")
    p = sub.add_parser("round-start", help="exit 0: round file written; exit 3: do a full review")
    p.add_argument("--repo", required=True)
    add_target(p, True)
    p.add_argument("--out", required=True, metavar="LOC", help="the assisted-review file's location (as `location` prints it)")
    p.add_argument("--round-out", required=True, metavar="ROUND.json", help="where to write the judge's input")
    p.add_argument("--notes", metavar="AUTHOR.json")
    p.add_argument("--fresh", action="store_true", help="skip the round logic; do a full review")
    p = sub.add_parser("worktree")
    p.add_argument("--repo", required=True)
    add_target(p, True)
    p.add_argument("dir", nargs="?", help="default: a new directory under ${TMPDIR:-/tmp}/tuicr-assisted-worktrees/<hash>/")
    p = sub.add_parser("worktree-remove")
    p.add_argument("--repo", required=True)
    p.add_argument("dir")
    args = ap.parse_args(argv)
    try:
        if args.cmd == "check":
            return cmd_check(args)
        if args.cmd == "show":
            return cmd_show(args)
        if args.cmd == "merge":
            return cmd_merge(args)
        if args.cmd == "pending":
            return cmd_pending(args)
        if args.cmd == "worktree":
            return cmd_worktree(args)
        if args.cmd == "worktree-remove":
            return cmd_worktree_remove(args)
        if args.cmd == "location":
            return cmd_location(args)
        if args.cmd == "round-start":
            return cmd_round_start(args)
        files_target = target_from(args)
        if args.cmd == "facts":
            print(json.dumps(facts(args.repo, files_target), indent=2, ensure_ascii=False))
        else:
            sys.stdout.write(numbered_diff(load_diff(args.repo, files_target)))
        return 0
    except Fail as e:
        print(f"assisted.py: {e}", file=sys.stderr)
        return 2
    except BrokenPipeError:
        return 0


if __name__ == "__main__":
    sys.exit(main())
