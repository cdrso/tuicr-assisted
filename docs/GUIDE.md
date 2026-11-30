# Review guide

A review guide is a JSON file, produced outside tuicr (by an agent, a script, or a person), that describes a diff:
an ordered tour of the changes grouped into chunks, why each chunk matters, and how risky it is. tuicr renders the
guide next to the diff so you can decide where to spend your attention. tuicr itself never calls a model and never
works out risk: it reads the file, matches it to the diff on screen, and shows what the file says.

## Loading a guide

```sh
tuicr -r HEAD~2..HEAD --guide guide.json
```

`--guide <path>` loads the file at startup. It cannot be combined with the `review` subcommand.

Inside tuicr:

| Command | Effect |
|---|---|
| `:guide` | Toggle the Guide panel (see [The Guide panel](#the-guide-panel)) |
| `:guide load <path>` | Load the guide at `<path>`; a successful load replaces the current guide, a failed load keeps it |
| `:guide reload` | Re-read the guide file now |
| `:guide off` | Hide all guide decorations and turn the guide keys (`>` `<` `a` `;g`) off too (the plain diff, as if no guide were loaded) |
| `:guide on` | Show them again |
| `:guide findings` | Hide / show the finding rows under their diff lines (shown by default; see [Findings in the diff](#findings-in-the-diff)) |
| `:guide help` | Open the Guide panel with the "How this works" section expanded (see [How this works](#how-this-works)) |

The header carries a status segment while a guide path is set:

| Segment | Meaning |
|---|---|
| `guide C1 2/3 · H · 0/3 approved` | The cursor is on stop 2 of 3 of chunk C1, which has high risk (`H`, `M`, `L`, or `?` when the guide gives none); 0 of 3 chunks are approved |
| `guide · not in a chunk · 0/3 approved` | The cursor is not on a stop of the tour |
| `guide — 1/6 · ? · 0/3 approved` | The cursor is in the implicit "Not in any chunk" chunk, shown as `—` |
| `… · 1 unanchored` | Appended when 1 guide item no longer matches the diff |
| `guide off` | Decorations hidden with `:guide off` |
| `guide error` | The file could not be loaded and no earlier guide is kept |

A chunk counts as approved when all of its anchored hunks are reviewed in this session.

Nothing is shown when you did not pass `--guide`.

### Reloading

tuicr checks the guide file (modification time and size) on the same cadence as the session watcher
(`review_watch_interval_ms` in [CONFIG.md](CONFIG.md); `0` turns it off). When it changes, the guide is re-read. If
the new content is invalid, for example a half-written file, tuicr keeps the previous guide and shows
`guide: reload failed: <error>`; the next valid write loads normally. Producers should write to a temporary file and
rename it over the guide. tuicr never writes the guide file.

The guide is matched to the diff again after every diff reload (`:e`, diff watch) and every guide reload. Guide
items whose lines changed since the guide was made are listed as unanchored (`text changed (stale)`,
`lines not in diff`, `file not in diff`) rather than drawn on the wrong lines.

### Errors

A missing file, invalid JSON, an unsupported `guide_version`, or a schema error never stops tuicr and never changes
its exit code. The problem shows as the message `guide: <error>`, and the status segment reads `guide error`.

## The Guide panel

The panel is the orientation view: it replaces the diff pane (the file tree stays) and shows what the guide says
before you read any code. It opens by itself on the first successful load in a tuicr session; reloads and a later
`:guide load` do not reopen it. `;g` (leader, then `g`) and bare `:guide` open and close it at any time; `Esc` and
`q` close it.

```
┌ Guide · AI review by claude-sonnet-5-5 · 13:40 · 74s · model opinions, not verdicts ──────── 1/4 approved ┐
│ Task      Batch-insert records in one transaction                                                 │
│ Summary   Service wraps writes in one transaction.                                                │
│ Touches   dependency manifest                                                                     │
│ Checks    ✓ cargo test -p store (212 passed)                                                      │
│ Not checked by the AI review: did not run tests · did not read generated code                     │
│                                                                                                   │
│   Tour                                      risk        hunks   findings                          │
│ ▸ C1  Transactional batch in AaaaService    H AI review  0/3     ▲1 △1                             │
│   C2  Processor delegates to repo           M AI review  2/2 ✓                                     │
│   —   Not in any chunk                      ?           0/1                                       │
│ ▸ Findings (3)  ▲1 △1 ✓1 — Enter to expand                                                        │
│ ▸ Claims (2) — Enter to expand                                                                    │
│ j/k move · Enter go/expand · > continue tour · Esc close                                          │
└───────────────────────────────────────────────────────────────────────────────────────────────────┘
```

- Rows whose data the guide does not carry are left out (no `task`, no Task row). `✓` / `✗` / `–` in front of a check
  mean pass / fail / not run. The header says whose opinions these are: the producer's model (`unknown model` when the
  guide names none) and when it ran.
- The Tour lists one row per chunk in tour order, then the implicit "Not in any chunk" chunk (`—`, risk `?`). The
  hunks column is reviewed over total stops, with `✓` once the chunk is approved; the findings column counts the
  AI review findings for the chunk (`▲` attention, `△` review, `✓` checked).
- Findings, Claims, Unanchored (with the reason each item no longer matches) and Walkthrough are collapsed sections;
  `Enter` on one expands or collapses it. A finding reads `▲ F1 src/x.rs:17 <title>` with its failure scenario (or
  body) indented below.
- Keys: `j`/`k` move between rows you can act on; `Ctrl-d`/`Ctrl-u` and the mouse wheel scroll. `Enter` on a chunk
  closes the panel and goes to the chunk's first unreviewed stop (its first stop when all are reviewed), as `>` would,
  and sets the tour bookmark. `Enter` on a finding closes the panel and puts the cursor on the finding's line.
  `>` closes the panel and continues the tour. `?` expands or collapses [How this works](#how-this-works).
- Everything shown is the guide's own content, model opinions rather than verdicts; nothing here is computed by tuicr.

### How this works

The first section of the panel is `▸ How this works  ?`, collapsed to one row. It explains the approach (trust
calibration, from the paper Trust-Calibrated Code Review), where the guide comes from, how to read risk and findings,
the suggested workflow and the keys. The text is fixed and does not come from the guide file. `Enter` on the row
expands it. `?` in the panel expands it, selects it and scrolls it to the top; `?` again collapses it. `:guide help`
opens the panel from the diff view and does the same.

## The tour

While a guide is loaded, these keys walk it. They do not exist without a guide.

| Key | Action |
|---|---|
| `>` | Go to the next stop of the tour |
| `<` | Go to the previous stop |
| `a` | Approve the current chunk (see Approving below) |
| `f` / `F` | Go to the next / previous finding in the diff (see [Findings in the diff](#findings-in-the-diff)) |
| `p` | Copy the finding at the cursor into your own comment (see [Findings in the diff](#findings-in-the-diff)) |
| `?` in the Guide panel | Expand / collapse [How this works](#how-this-works) (also `:guide help`) |

The tour is the chunks' stops in guide order, then the implicit "Not in any chunk" chunk. A stop is a hunk (or a
whole file, for a binary or hunk-less file); `>` and `<` put the cursor on its hunk header, honouring
`hunk_jump_align`, and cross files, including in single-file view. Collapsed or reviewed targets are opened first.
`>` goes to the stop after the one under the cursor; if the cursor is not on a stop (you scrolled away), it
continues from the last stop the tour reached (the bookmark); with no bookmark, it goes to the first stop. `<`
mirrors this. A hunk that belongs to several chunks counts as its occurrence at or after the bookmark.

There is no wrap-around: at the end the message is `end of tour · N/M chunks approved`, at the start
`start of tour`. A stop in a file hidden by a filter is skipped with `skipped <path> (hidden by a filter)`.
While a guide is loaded and shown the hint line leads with `> next stop · a approve · ;g guide`; after `:guide off` the keys and the hint are gone.

## Chunk headers in the diff

Every hunk that is a stop gets a header block directly above its `@@` line while a guide is loaded:

```
┄ C1 · Transactional batch in AaaaService · risk H (AI review) · ▲1 △1 · 1/3
  author: Moves the batch commit into one transaction so a mid-batch failure cannot leave the store half written.
```

- Line 1 is the chunk id, its title (cut with `…` to fit), the risk letter `H`/`M`/`L`/`?` with who gave it in
  parentheses (`risk ?` when the guide gives none), and the chunk's open finding counts (`▲` attention, `△` review; zero counts and `✓` checked are left out), and this
  stop's place in the chunk (`1/3`). Colours are a heat scale, red for high, orange for medium, yellow for low, dim
  for `?`; green is never used for risk. A hunk shared by
  several chunks names the others: ` · also C3`. The implicit chunk shows `—` and "Not in any chunk".
- On a chunk's first stop only, up to three rows of its rationale follow, prefixed with their source (`author:` or
  `AI review:`), ending in `…` if cut. The title row is coloured by risk; the letter is always there, so colour is never
  the only signal.
- A reviewed hunk (collapsed by tuicr) shows only the title row, with `✓` after the dashes.
- The rows are read-only context. `:guide off` removes every one of them.

## Findings in the diff

Each AI review finding that is anchored to a diff line shows as read-only rows directly under that line:

```
▲ AI review flagged · bug · Greeting drops the name
  A caller passing a name still sees the fixed greeting.
```

- The first row names the level and the source: `▲ AI review flagged · <category> · <title>` (attention),
  `△ AI review: worth a look · <category> · <title>` (review), `✓ AI review checked · <title>` (checked). The glyph is
  coloured like the chunk header counts (red, orange, dim); the wording carries the level, so colour is never the only
  signal.
- Up to three rows follow, indented two spaces: the failure scenario, or the body when there is none, ending in `…` if
  cut. Rows are pre-wrapped to the width, so they never scroll sideways.
- A finding that is not anchored (file or line not in the diff, or the text changed) shows no rows; it is still listed
  in the Guide panel. A finding whose line has no row in any hunk shows under the file header. Rows inside a reviewed
  (collapsed) hunk are hidden with it.
- `:guide findings` hides and shows the rows (default shown); `:guide off` hides them with everything else.
- `f` / `F` move to the next / previous anchored finding in diff order, landing like a tour stop (the hunk opens, the
  cursor goes to the finding's line). No wrap-around: at the ends the message is `last finding` / `first finding`; with
  no anchored finding, `no findings in the diff`. Like the other guide keys they exist only while a guide is loaded
  and shown.
- The rows are read-only and never reach the export.
- `p` on a finding row, or on the line a finding is anchored to (several: the first), opens the normal comment editor
  where `c` on that line would, pre-filled with `<title> — <failure scenario>` (the body when there is no scenario).
  Edit it freely; saving creates an ordinary comment of your own, which is the only way a finding reaches the export.
  `Esc` cancels and creates nothing. Elsewhere `p` warns `no finding here`.

## Approving a chunk

`a` acts on the current chunk (the chunk of the stop under the cursor, using the same bookmark rule for a hunk shared
by several chunks). If any of its anchored hunks is unreviewed, all of them are marked reviewed; otherwise all are
unmarked. These are the same per-hunk reviewed marks `R` sets, saved with the session. When this leaves every hunk of a
file reviewed, the file itself is marked reviewed too (`Files · n/m`), and unapproving clears it. The cursor does not
move, so pressing `a` twice never approves a chunk you have not seen. The message names the next step:
`approved C1 · > for C2`, `approved C3 · C1 still open (<)`, `approved C3 · tour complete` or `unapproved C1`. Off a stop it
shows `not in a guide chunk`.

## Format, version 1

One UTF-8 JSON object. Unknown fields are ignored.

| Field | Required | Meaning |
|---|---|---|
| `guide_version` | yes | Must be `1` |
| `producer` | no | `name`, `model`, `created_at`, `duration_s` of whatever made the guide |
| `task` | no | The request the change was made for |
| `summary` | no | At most three sentences |
| `walkthrough` | no | Longer plain-text explanation |
| `claims`, `touches`, `checks`, `judge_limits` | no | The author's claims, sensitive areas touched, check results, what the judge did not check |
| `chunks` | yes (may be empty) | The tour, in order |
| `chunks[].id`, `title` | yes | Unique id; one-line title |
| `chunks[].rationale` | no | Why the chunk matters |
| `chunks[].risk` | no | `level` (`high`, `medium`, `low`), `source` (`judge`, `author`, `heuristic`, `human`), `reasons` |
| `chunks[].ranges` | yes (at least one) | `file`, optional `side` (`new` default, or `old`), `start`, `end`, `anchor_text`; no `start`/`end` means the whole file |
| `files` | no | Per-file `path`, `examined`, `facts`, `risk` |
| `findings` | no | Judge findings: `id`, `level` (`attention`, `review`, `checked`), `category`, `title`, `body`, `failure_scenario`, `file`, `line`, `anchor_text` |

`file` is the path tuicr displays: the new path for a rename, the old path for a deletion. `anchor_text` is the
exact text of line `start` on that side (compared after trimming whitespace); when it differs from the diff, the
range is stale.

```json
{
  "guide_version": 1,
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

- **It never hides code.** A guide changes order and emphasis, never visibility. Changes no chunk covers are kept
  and form an explicit last stop, "Not in any chunk". `:guide off` returns the plain diff.
- **Unknown risk shows `?`.** A missing risk is not low risk; tuicr never fills it in.
- **Reasons and sources travel with levels.** Each level says who gave it (`AI review`, `author`, `heuristic`,
  `you`; the file format spells the first `judge`).
- **AI review text is a model's opinion, not a verdict.** Findings say a reviewer flagged something or checked it;
  they never mean the code is safe, verified, or approved. Only you decide, and AI review output reaches your export
  only if you turn it into your own comment.
- **Stale is visible.** Items that no longer match the diff are reported as unanchored, never dropped silently.
