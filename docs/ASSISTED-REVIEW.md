# Assisted review

Assisted review helps you decide where to spend your attention when you review a change, typically one written by
an AI agent. It reads an assisted-review file: a JSON file, produced outside tuicr (by an agent, a script, or a
person), that describes the diff as an ordered tour of the changes grouped into chunks, with why each chunk matters,
how much attention it needs, and findings from a separate assistant. tuicr shows the file next to the diff. It never calls a model
and never works out risk: it reads the file, matches it to the diff on screen, and shows what the file says.

## Trust calibration

An AI agent presents every line of a change with the same confidence, and it cannot reliably say afterwards which
parts it was unsure about. A reviewer then either reads every line with the same care, which is slow and tiring on a
large change, or skims, which misses the parts most likely to be wrong. Trust calibration means spending review
effort in proportion to the risk of each part of the change: read the risky parts closely, check the routine parts
quickly, and know which is which before you start.

## The approach

Assisted review goes from the whole change down to single lines:

1. **Overview.** What the change is for, what it touches, what the author claims about it, and what the assistant did
   not look at. This is the Overview panel, the first thing you see.
2. **Chunks with priority.** The change is split into chunks, each with a review priority and the reasons for it, so
   you can decide where to spend time before you read any code.
3. **Code.** You read the code chunk by chunk, in tour order, with the assistant's findings under the lines they
   refer to, and approve each chunk when you are done with it.

The chunks, priorities and findings come from a separate assistant, a second model run that never saw the
conversation that produced the change, so the author does not grade its own work. They are pointers, not verdicts:
they tell you where to look first, never what to conclude. Every hunk stays on the tour, including the ones no chunk covers, and only your
own comments reach the export.

The approach and most of the terms below come from the paper *Trust-Calibrated Code Review: A Participatory Design
Study of Review Workflows for LLM-Generated Multi-File Changes* (Gullstrand Heander et al., Lund University and
JetBrains Research, ESEM 2026, [arXiv:2606.01969](https://arxiv.org/abs/2606.01969)).

## Terms

| Term | Meaning |
|---|---|
| Diff | The changes under review: the working tree (`-w`), a commit range (`-r`), or a pull request |
| Hunk | A block of changed lines in one file, with a few unchanged lines around it. Its header row, for example `@@ -12,7 +12,9 @@`, gives the first line number and the line count on the old and the new side. `R` marks a hunk reviewed, which collapses it to its header; `Enter` on the header opens or closes it, reviewed or not, without changing the mark |
| Context | The unchanged lines between hunks. tuicr hides them; `Enter` on an `↑ expand` or `↓ expand` row shows up to 20 more |
| Author | The agent that made the change. It may add the task, a summary, a walkthrough and claims to the file |
| Assistant | A second model run, separate from the author, that maps the diff without seeing the conversation that produced it. It writes the chunks, the priorities and the findings; it points, you judge. The file format calls it `judge` |
| Chunk | One logical part of the change: the hunks, possibly in several files, that belong together. Each chunk has an id (`C1`), a title, a rationale and a priority. `Enter` on its header row opens or closes all its hunks at once |
| Stop | One hunk of a chunk, or a whole file for a binary or hunk-less file. A chunk with three hunks has three stops |
| Tour | All stops in reading order, chunk by chunk, ending with "Not in any chunk" (`—`), which holds every hunk that no chunk covers |
| Priority | How closely to read a chunk: `H` read closely (do not merge without a human reading it), `M` careful read, `L` quick check, `?` not assessed. It is the assistant's estimate of risk, the likelihood of a defect times its impact. Each priority carries its reasons and its source: `assistant`, `author`, `heuristic` or `you`. The file format calls it `risk` |
| Finding | A specific point the assistant attaches to a line: `▲` high priority, `△` worth a look, `✓` looks handled (a concern a reviewer would have, and why it is handled). `▲` and `△` findings carry a failure scenario: the input or state under which the code does the wrong thing, and what goes wrong |
| Claim | A statement the author makes about its own work, for example "all callers updated". The assistant checks each one; a contradicted claim becomes a `▲` finding |
| Not looked at | What the assistant did not examine, for example files it did not read or tests it did not run. Read those parts yourself |
| Approve | `a` on any hunk of a chunk marks all of its hunks reviewed at once, which makes the chunk approved; `a` again undoes it. You do not need `R` on each hunk |
| Unanchored | An item in the file that no longer matches the diff, because the code changed after the file was written. It is listed in the Overview panel, never drawn on the wrong lines |

## Where tuicr finds the file

You do not pass a path. tuicr looks for the file in a fixed place inside the repository's git directory, named after
the change under review:

| Review | File |
|---|---|
| Uncommitted changes (`tuicr-assisted -w`, staged, unstaged) | `<git dir>/tuicr-assisted/since/<HEAD>.json` |
| A range or a commit (`tuicr-assisted -r A..B`, `-r A...B`, `-r X`) | `<git dir>/tuicr-assisted/since/<base>.json` |
| A pull request (`tuicr-assisted pr N`) | `<git dir>/tuicr-assisted/pr/<host>/<owner>/<repo>/<N>.json` |

`<git dir>` is what `git rev-parse --absolute-git-dir` prints in the repository or worktree under review (each linked
worktree has its own). `<HEAD>` and `<base>` are full commit SHAs. `<base>` is the old side of the diff: `A` for
`A..B`, the merge base of `A` and `B` for `A...B`, the first parent of `X` for `-r X`, and `root` when there is none (a
root commit, or a repository without commits). Narrowing the commit selector does not change the path; the file is
matched to the narrower diff instead. For a pull request, `<host>`, `<owner>` and `<repo>` are those of the pull
request's repository, for example `pr/github.com/agavra/tuicr/504.json`. Any tool can compute the path with these
rules; tuicr ignores other files in the directory.

tuicr watches the path for the whole session (see [Reloading](#reloading)). While there is no file, nothing is shown
and the assisted-review keys are not bound. When a file appears, it loads, and the Overview panel opens on the first
successful load of the session. The path stays the same for every round of the same change, so the file the agent
writes after fixing review comments replaces the previous one (see [Re-review rounds](#re-review-rounds)).
`:assisted path` shows the path tuicr watches. The location exists only in a git repository (not for jj-only or
Mercurial repositories, nor for `--file` and `-A`).

To use a file from anywhere else, pass it explicitly; tuicr then uses that file for the rest of the session:

```sh
tuicr-assisted -r HEAD~2..HEAD --assisted review.json
```

`--assisted <path>` cannot be combined with the `review` subcommand.

Inside tuicr:

| Command | Effect |
|---|---|
| `:assisted` | Toggle the Overview panel (see [The Overview panel](#the-overview-panel)) |
| `:assisted load <path>` | Load the file at `<path>`; a successful load replaces the current file, a failed load keeps it |
| `:assisted reload` | Re-read the file now |
| `:assisted off` | Hide all assisted-review decorations and turn its keys (`>` `<` `a` `;o`) off too (the plain diff, as if no file were loaded) |
| `:assisted on` | Show them again |
| `:assisted findings` | Hide / show the finding rows under their diff lines (shown by default; see [Findings in the diff](#findings-in-the-diff)) |
| `:assisted help` | Open the Overview panel with the "How does this work?" section expanded (see [How does this work?](#how-does-this-work)) |
| `:assisted path` | Show the path tuicr watches for this review |

The header carries a status segment while a file path is set:

| Segment | Meaning |
|---|---|
| `assisted · preparing (2 min)` | The producer is still working (see [While the assistant prepares](#while-the-assistant-prepares)) |
| `assisted C1 2/3 · H · 0/3 approved` | The cursor is on stop 2 of 3 of chunk C1, which has high priority (`H`, `M`, `L`, or `?` when the file gives none); 0 of 3 chunks are approved |
| `assisted · not in a chunk · 0/3 approved` | The cursor is not on a stop of the tour |
| `assisted — 1/6 · ? · 0/3 approved` | The cursor is in the implicit "Not in any chunk" chunk, shown as `—` |
| `… · 1 unanchored` | Appended when 1 item no longer matches the diff |
| `assisted off` | Decorations hidden with `:assisted off` |
| `assisted error` | The file could not be loaded and no earlier file is kept |

A chunk counts as approved when all of its anchored hunks are reviewed in this session.

Nothing is shown while there is no file. `:assisted` then answers
`no assisted review for this diff yet · ask your coding agent for one`.

### While the assistant prepares

A producer can write the file before the assistant has finished, with the top-level field `"status": "pending"`. The
status segment then reads `assisted · preparing (2 min)`, counted from `producer.created_at` (or the file's
modification time), the Overview title reads `Overview · preparing · pointers, not verdicts`, and the
panel shows what the file already holds, typically the task, summary, claims and walkthrough from the agent that made
the change, with a row `preparing · started 14:02` (local time, as the time in the title). When the final
file replaces it, the message is `assisted review: ready · 5 chunks`. The tuicr-assisted-trust-calibration
skill writes the pending file and opens tuicr before it starts the assistant, so you can read the summary and the code
while it works.

### Reloading

tuicr checks the file (modification time and size) on the same cadence as the session watcher
(`review_watch_interval_ms` in [CONFIG.md](CONFIG.md); `0` turns it off). When it changes, it is re-read. If the new
content is invalid, for example a half-written file, tuicr keeps the previous one and shows `assisted review: reload
failed: <error>`; the next valid write loads normally. Producers should write to a temporary file and rename it over
the file. tuicr never writes the file.

The file is matched to the diff again whenever the diff changes (`:e`, diff watch, the commit selector, a pull
request reload) and after every reload of the file.
Items whose lines changed since the file was made are listed as unanchored (`text changed (stale)`,
`lines not in diff`, `file not in diff`) rather than drawn on the wrong lines.

### Errors

A missing file, invalid JSON, an unsupported `assisted_version`, or a schema error never stops tuicr and never changes
its exit code. The problem shows as the message `assisted review: <error>`, and the status segment reads `assisted
error`.

## The Overview panel

The panel is the orientation view: it replaces the diff pane (the file tree stays) and shows what the file says
before you read any code. It opens by itself on the first successful load in a tuicr session; reloads and a later
`:assisted load` do not reopen it. `;o` (leader, then `o`) and bare `:assisted` open and close it at any time; `Esc` and
`q` close it.

```
┌ Overview · prepared by claude-sonnet-5-5 · 13:40 · 74s · pointers, not verdicts ──── 1/4 approved ┐
│ Task      Batch-insert records in one transaction                                                 │
│ Summary   Service wraps writes in one transaction.                                                │
│ Touches   dependency manifest                                                                     │
│ Checks    ✓ cargo test -p store (212 passed)                                                      │
│ The assistant did not look at: did not run tests · did not read generated code                    │
│                                                                                                   │
│   Tour                                      priority    hunks   findings                          │
│ ▸ C1  Transactional batch in AaaaService    H assistant 0/3     ▲1 △1                             │
│   C2  Processor delegates to repo           M assistant 2/2 ✓                                     │
│   —   Not in any chunk                      ?           0/1                                       │
│ ▸ Findings (3)  ▲1 △1 ✓1 — Enter to expand                                                        │
│ ▸ Claims (2) — Enter to expand                                                                    │
│ j/k move · Enter go/expand · > continue tour · Esc close                                          │
└───────────────────────────────────────────────────────────────────────────────────────────────────┘
```

- Rows whose data the file does not carry are left out (no `task`, no Task row). `✓` / `✗` / `–` in front of a check
  mean pass / fail / not run. The header says who prepared it: the producer's model (`unknown model` when the
  file names none) and when it ran.
- The Tour lists one row per chunk in tour order, then the implicit "Not in any chunk" chunk (`—`, priority `?`). The
  hunks column is reviewed over total stops, with `✓` once the chunk is approved; the findings column counts the
  assistant findings for the chunk (`▲` attention, `△` review, `✓` checked).
- Findings, Claims, Unanchored (with the reason each item no longer matches) and Walkthrough are collapsed sections;
  `Enter` on one expands or collapses it. A finding reads `▲ F1 src/x.rs:17 <title>` with its failure scenario (or
  body) indented below.
- Keys: `j`/`k` move between rows you can act on; `Ctrl-d`/`Ctrl-u` and the mouse wheel scroll. `Enter` on a chunk
  closes the panel and goes to the chunk's first unreviewed stop (its first stop when all are reviewed), as `>` would,
  and sets the tour bookmark. `Enter` on a finding closes the panel and puts the cursor on the finding's line.
  `>` closes the panel and continues the tour. `?` expands or collapses [How does this work?](#how-does-this-work).
- Everything shown is the file's own content, pointers rather than verdicts; nothing here is computed by tuicr.

### How does this work?

The first section of the panel is `▸ How does this work?  ?`, collapsed to one row. It explains trust calibration
and the approach (see [Trust calibration](#trust-calibration) and [The approach](#the-approach)), where the file comes
from, the main [terms](#terms), how to read priorities and findings, the suggested workflow and the keys. The text is fixed
and does not come from the assisted-review file. `Enter` on the row expands it. `?` in the panel expands it, selects
it and scrolls it to the top; `?` again collapses it. `:assisted help` opens the panel from the diff view and does the
same.

## The tour

While a file is loaded, these keys walk the tour. They do not exist without a file.

| Key | Action |
|---|---|
| `>` | Go to the next stop of the tour |
| `<` | Go to the previous stop |
| `a` | Approve the current chunk (see Approving below) |
| `Enter` on a chunk row | Open or close all hunks of the chunk (see Chunk headers in the diff) |
| `f` / `F` | Go to the next / previous finding in the diff (see [Findings in the diff](#findings-in-the-diff)) |
| `p` | Copy the finding at the cursor into your own comment (see [Findings in the diff](#findings-in-the-diff)) |
| `?` in the Overview panel | Expand / collapse [How does this work?](#how-does-this-work) (also `:assisted help`) |

The tour is the chunks' stops in file order, then the implicit "Not in any chunk" chunk. A stop is a hunk (or a
whole file, for a binary or hunk-less file); `>` and `<` put the cursor on its hunk header, honouring
`hunk_jump_align`, and cross files, including in single-file view. Moving along the tour never opens anything: a stop
that is collapsed (reviewed, or closed with `Enter`) stays collapsed and the cursor lands on its header row; when the
stop's whole file is collapsed (reviewed, generated, or closed with `Space`), the cursor lands on that file's header
row. `Enter` on the header opens it. The same holds for `a` moving on to the next chunk and for `Enter` on a chunk in
the Overview panel. `f` / `F` and `Enter` on a finding do open the hunk, because they go to a line inside it.
Every `>` / `<` press moves the cursor: a stop that would land on the row the cursor is already on (several stops
behind one collapsed file header) is passed over.
`>` goes to the stop after the one under the cursor; if the cursor is not on a stop (you scrolled away), it
continues from the last stop the tour reached (the bookmark); with no bookmark, it goes to the first stop. `<`
mirrors this. A hunk that belongs to several chunks counts as its occurrence at or after the bookmark.

There is no wrap-around: at the end the message is `end of tour · N/M chunks approved`, at the start `start of tour`.
A stop in a file hidden by a filter is skipped with `skipped <path> (hidden by a filter)`. While a file is loaded and
shown the hint line leads with `> next stop · a approve · ;o overview`; after `:assisted off` the keys and the hint
are gone.

## Chunk headers in the diff

Every hunk that is a stop gets a header block directly above its `@@` line while an assisted-review file is loaded:

```
┄ C1 · Transactional batch in AaaaService · priority H (assistant) · ▲1 △1 · 1/3
  author: Moves the batch commit into one transaction so a mid-batch failure cannot leave the store half written.
```

- Line 1 is the chunk id, its title (cut with `…` to fit), the priority letter `H`/`M`/`L`/`?` with who gave it in
  parentheses (`priority ?` when the file gives none), and the chunk's open finding counts (`▲` attention, `△` review;
  zero counts and `✓` checked are left out), and this stop's place in the chunk (`1/3`). Colours are a heat scale, red
  for high, orange for medium, yellow for low, dim for `?`; green is never used for priority. A hunk shared by several
  chunks names the others: ` · also C3`. The implicit chunk shows `—` and "Not in any chunk".
- On a chunk's first stop only, up to three rows of its rationale follow, prefixed with their source (`author:` or
  `assistant:`), ending in `…` if cut. The title row is coloured by priority; the letter is always there, so colour is never
  the only signal.
- A reviewed hunk (collapsed by tuicr) shows only the title row, with `✓` after the dashes.
- `Enter` on any row of the header block closes every hunk of that chunk, in all its files, when any of them is open,
  and opens them all otherwise; the message is `C1 collapsed` or `C1 expanded`, and the cursor stays on the row. It
  never changes a reviewed mark, so an approved chunk (collapsed by default) opens whole and stays approved. To open
  or close one hunk of the chunk, press `Enter` on its `@@` row.
- The rows are read-only context. `:assisted off` removes every one of them.

## Findings in the diff

Each assistant finding that is anchored to a diff line shows as read-only rows directly under that line:

```
▲ high priority · bug · Greeting drops the name
  A caller passing a name still sees the fixed greeting.
```

- The first row names the level: `▲ high priority · <category> · <title>` (attention), `△ worth a look · <category> ·
  <title>` (review), `✓ looks handled · <title>` (checked). The glyph is
  coloured like the chunk header counts (red, orange, dim); the wording carries the level, so colour is never the only
  signal.
- Up to three rows follow, indented two spaces: the failure scenario, or the body when there is none, ending in `…` if
  cut. Rows are pre-wrapped to the width, so they never scroll sideways.
- A finding that is not anchored (file or line not in the diff, or the text changed) shows no rows; it is still listed
  in the Overview panel. A finding whose line has no row in any hunk shows under the file header. Rows inside a
  reviewed (collapsed) hunk are hidden with it.
- `:assisted findings` hides and shows the rows (default shown); `:assisted off` hides them with everything else.
- `f` / `F` move to the next / previous anchored finding in diff order, landing like a tour stop, except that the hunk
  opens (the cursor goes to the finding's line). No wrap-around: at the ends the message is `last finding` / `first finding`;
  with no anchored finding, `no findings in the diff`. Like the other assisted-review keys they exist only while a
  file is loaded and shown.
- The rows are read-only and never reach the export.
- `p` on a finding row, or on the line a finding is anchored to (several: the first), opens the normal comment editor
  where `c` on that line would, pre-filled with `<title> — <failure scenario>` (the body when there is no scenario).
  Edit it freely; saving creates an ordinary comment of your own, which is the only way a finding reaches the export.
  `Esc` cancels and creates nothing. Elsewhere `p` warns `no finding here`.

## Approving a chunk

`a` acts on the current chunk (the chunk of the stop under the cursor, using the same bookmark rule for a hunk shared
by several chunks). If any of its anchored hunks is unreviewed, all of them are marked reviewed; otherwise all are
unmarked. These are the same per-hunk reviewed marks `R` sets, saved with the session. When this leaves every hunk of
a file reviewed, the file itself is marked reviewed too (`Files · n/m`), and unapproving clears it. When the approved
chunk is followed by an unapproved chunk with stops, the cursor moves to it, exactly as `Enter` on that chunk in the
Overview panel does: its first unreviewed stop, with the tour bookmark set. The tour does not wrap, so with no
unapproved chunk after it the cursor stays. Unapproving never moves the cursor. The message names the result:
`approved C1 · now at C2`, `approved C3 · C1 still open (<)`, `approved C3 · tour complete` or `unapproved C1`. Off a
stop it shows `not in a chunk`.

## Re-review rounds

After you export your comments, the agent fixes them and you review again. Ask the agent for the assisted review
again: the skill compares the new diff with the one it assessed last time, hunk by hunk and by content, and writes
round 2 to the same path.

- Chunks whose hunks did not change carry over with their priority and findings, at their new line numbers. tuicr keeps
  your reviewed marks on unchanged hunks by itself (they are keyed by content), so approved chunks stay approved.
- Changed and new hunks get a new assistant run that looks only at them, with the previous assessment of their chunks and
  the old and new text of each changed hunk. Until it finishes, they are listed under "Not in any chunk".
- The agent's replies to your numbered comments (for example `#3: added the missing test`) are the claims of the
  round. The assistant checks each reply against the change; a contradicted reply is flagged like any contradicted
  claim.

From round 2 on, tuicr shows `round 2 · 2 changed · 1 new · 3 unchanged` under the Overview title, `changed` or `new`
after the chunk id in the Tour, and ` · changed since round 1` or ` · new in round 2` on the chunk headers in the
diff. A finding the fix resolved reads `✓ resolved since round 1 · <title>`; it is not counted, and `f` / `F` skip it.
`>` from a fresh start goes to the first stop you have not reviewed. When the base of the change moved (a rebase, or a
new `HEAD` under uncommitted changes), the skill starts again at round 1.

## Format, version 1

One UTF-8 JSON object. Unknown fields are ignored.

| Field | Required | Meaning |
|---|---|---|
| `assisted_version` | yes | Must be `1` |
| `producer` | no | `name`, `model`, `created_at`, `duration_s` of whatever made the file |
| `status` | no | `"pending"` while the producer is still working; absent when the file is complete |
| `round` | no | The re-review round, `1` when absent (see [Re-review rounds](#re-review-rounds)) |
| `target` | no | What the file assessed: `vcs`, `scope` (`worktree`, `range`, `pr`), `base` (full SHA of the old side) |
| `task` | no | The request the change was made for |
| `summary` | no | At most three sentences |
| `walkthrough` | no | Longer plain-text explanation |
| `claims`, `touches`, `checks`, `judge_limits` | no | The author's claims, sensitive areas touched, check results, what the judge did not look at (shown as "The assistant did not look at") |
| `chunks` | yes (may be empty) | The tour, in order |
| `chunks[].id`, `title` | yes | Unique id; one-line title |
| `chunks[].rationale` | no | Why the chunk matters |
| `chunks[].risk` | no | Shown as the chunk's priority. `level` (`high`, `medium`, `low`), `source` (`judge`, `author`, `heuristic`, `human`), `reasons` |
| `chunks[].delta` | no | From round 2: `unchanged`, `changed` or `new` since the previous round |
| `chunks[].ranges` | yes (at least one) | `file`, optional `side` (`new` default, or `old`), `start`, `end`, `anchor_text`; no `start`/`end` means the whole file |
| `files` | no | Per-file `path`, `examined`, `facts`, `risk` |
| `findings` | no | Judge findings: `id`, `level` (`attention`, `review`, `checked`), `category`, `title`, `body`, `failure_scenario`, `file`, `line`, `anchor_text`, `status` (`open` by default, `resolved` when fixed since the previous round). `line` is optional: a resolved finding whose code is gone has none and is kept as history; an open finding without one is listed as unanchored (`no line`) |

`file` is the path tuicr displays: the new path for a rename, the old path for a deletion. `anchor_text` is the
exact text of line `start` on that side (compared after trimming whitespace); when it differs from the diff, the
range is stale.

```json
{
  "assisted_version": 1,
  "summary": "Greeting changed; README gained a line.",
  "chunks": [
    {
      "id": "C1",
      "title": "Greeting text",
      "rationale": "Changes the printed greeting.",
      "risk": { "level": "low", "source": "author", "reasons": ["output text only"] },
      "ranges": [
        { "file": "src/main.rs", "side": "new", "start": 2, "end": 2, "anchor_text": "println!(\"hello\");" }
      ]
    }
  ]
}
```

## What you can rely on

- **It never hides code.** Assisted review changes order and emphasis, never visibility. Changes no chunk covers are
  kept and form an explicit last stop, "Not in any chunk". `:assisted off` returns the plain diff.
- **Unknown priority shows `?`.** A missing priority is not low priority; tuicr never fills it in.
- **Reasons and sources travel with levels.** Each level says who gave it (`assistant`, `author`, `heuristic`, `you`;
  the file format spells the first `judge`).
- **The assistant's text is a pointer, not a verdict.** Findings say where to look or that a concern looks handled;
  they never mean the code is safe, verified, or approved. Only you decide, and the assistant's output reaches your export
  only if you turn it into your own comment.
- **Stale is visible.** Items that no longer match the diff are reported as unanchored, never dropped silently.
