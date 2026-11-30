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
| `:guide` | Show the guide status as a message |
| `:guide load <path>` | Load the guide at `<path>`, replacing the current one |
| `:guide reload` | Re-read the guide file now |
| `:guide off` | Hide all guide decorations (the plain diff, as if no guide were loaded) |
| `:guide on` | Show them again |

The header carries a status segment while a guide path is set:

| Segment | Meaning |
|---|---|
| `guide · 3 chunks` | Loaded; 3 chunks |
| `guide · 3 chunks · 1 unanchored` | Loaded; 1 guide item no longer matches the diff |
| `guide off` | Decorations hidden with `:guide off` |
| `guide error` | The file could not be loaded and no earlier guide is kept |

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
- **Reasons and sources travel with levels.** Each level says who gave it (`judge`, `author`, `heuristic`,
  `human`).
- **Judge text is a model's opinion, not a verdict.** Findings say a reviewer flagged something or checked it;
  they never mean the code is safe, verified, or approved. Only you decide, and judge output reaches your export
  only if you turn it into your own comment.
- **Stale is visible.** Items that no longer match the diff are reported as unanchored, never dropped silently.
