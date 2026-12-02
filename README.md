# tuicr-assisted

AI-assisted code review for human-in-the-loop agentic development.

This is a tool that helps you understand your coding agent's changes fast, so that you can review them yourself. The AI does not
review the code for you. It prepares a map of the change: what it is for, how it splits into parts, which parts are
risky and why, and which lines deserve a closer look. You read the code in that order and you decide.

`tuicr-assisted` is a fork of [`tuicr`](https://github.com/agavra/tuicr), the terminal code review tool, with one
addition: **assisted review**. It is not affiliated with the `tuicr` project. Please report problems in this repository,
not upstream.

![demo](./public/tuicr-assisted-demo.gif)

## Why

A coding agent can write a thousand-line change in the time it takes to make a coffee. Writing code is no longer the
slow part of building software. Understanding the code well enough to stand behind it is, and that work is still
yours.

Reviewing an agent's change is not like reviewing a colleague's:

- There is no author to ask what they were thinking or which part they were unsure about. The agent presents every
  line with the same confidence, and asking it afterwards is not reliable.
- So you either read every line with the same care, which does not scale to the size of agent changes, or you skim
  and miss the parts most likely to be wrong.

The ideas behind `tuicr-assisted` come from JetBrains Research and Lund University, described in the blog post
[Our Framework for Reviewing AI-Generated Code](https://blog.jetbrains.com/research/2026/10/review-ai-generated/)
(and in the [paper](https://arxiv.org/abs/2606.01969)):

- **Overview first.** Before reading any code, get what an author would normally tell you: what the change is for,
  what it touches, and what the assistant did not look at.
- **Priority before reading.** Split the change into parts and give each part a review priority with reasons, so you
  know where your attention is needed before you read a line.
- **Then the code, part by part,** with the specific concerns shown on the lines they refer to.

This is called trust calibration: spending review effort in proportion to the risk of each part of the change.
`tuicr-assisted` applies it in a terminal code reviewer, so you get to an understanding of the change quickly. The
review itself stays with you.

## How it works

1. Your agent finishes a change, and you ask it for an assisted review.
2. The assistant, a second model run that never saw the conversation that produced the change, reads it and prepares the map: it
   splits the change into chunks in reading order, gives each chunk a review priority with reasons, points at lines worth a
   look (findings, each with a concrete failure scenario), and checks the claims the agent made about its own work.
3. `tuicr-assisted` opens while that runs and shows the map next to the diff: an overview first, then the chunks in
   order with their priority, then the code with the findings under the lines they refer to. You read the code, comment
   and approve chunk by chunk. Nothing is approved or commented for you.
4. You send your comments to the agent. After it fixes them, ask again: round 2 keeps what did not change, with your
   approvals, and maps only the fix, including the agent's replies to your comments.

`tuicr-assisted` never runs a model itself. The review is written by the coding agent you already use (Claude Code,
Codex, OpenCode) through the included skill, into a plain JSON file that any other tool can also write
([format](docs/ASSISTED-REVIEW.md#format-version-1)). Priorities and findings are pointers, not verdicts; only
your own comments reach the exported review.

## Terms

| Term | Meaning |
|---|---|
| Hunk | A block of changed lines in one file, with a few unchanged lines around it. It starts at an `@@` row |
| Chunk | One logical part of the change: the hunks, possibly in several files, that belong together (`C1`, `C2`, …) |
| Stop | One hunk of a chunk. The tour moves stop by stop |
| Tour | All chunks in reading order, then "Not in any chunk" for anything no chunk covers, so nothing is hidden |
| Priority | How closely to read a chunk, from the assistant's estimate of risk (how likely it is to be wrong and how much that matters): `H`, `M`, `L`, or `?` when not assessed, always with reasons |
| Finding | A specific point the assistant attaches to a line, with a concrete failure scenario |
| Claim | Something the agent says about its own work, such as "all callers updated". The assistant checks each one |
| Assistant | The second model run that maps the change without seeing the conversation that produced it. It points; you judge |
| Approve | `a` on any hunk of a chunk marks the whole chunk reviewed |
| Round | One pass of review. After the agent fixes your comments, round 2 reviews only what changed |

All terms and the file format: [docs/ASSISTED-REVIEW.md](docs/ASSISTED-REVIEW.md#terms).

## Install

```sh
cargo install --git https://github.com/cdrso/tuicr-assisted --locked
tuicr-assisted install-skill
```

The first command installs the `tuicr-assisted` binary. It can live next to an upstream `tuicr` install; both use the
same configuration and saved sessions. The second installs the agent skill for each agent you have (Claude Code,
Codex, OpenCode). `tuicr-assisted update` updates both.

## Use

After your agent changes something, ask it for an assisted review: "assisted review", "assisted review of
`main..HEAD`", or "assisted review of PR 125" (GitHub, needs `gh`). The skill opens `tuicr-assisted` in a tmux split, or
prints the command to run:

```sh
tuicr-assisted -w          # uncommitted changes; also -r main..HEAD, -r <commit>, pr 125
```

`tuicr-assisted` finds the review file by itself in the repository's git directory; there is no path to pass.

| Key | Action |
|---|---|
| `>` / `<` | Next / previous stop of the tour (one hunk of a chunk) |
| `a` | Approve the chunk: marks all its hunks reviewed and moves to the next chunk |
| `f` / `F` | Next / previous finding |
| `p` | Copy the finding at the cursor into a comment of your own |
| `Enter` on a chunk row | Open or close all hunks of the chunk |
| `;o` | Open or close the Overview |
| `?` in the Overview | How assisted review works, and the terms it uses |
| `:wq` | Save and export your comments for the agent |

Priority is `H`, `M` or `L`, or `?` when it was not assessed, from the assistant's estimate of risk. Findings are `▲`
(high priority), `△` (worth a look) or `✓` (looks handled). The full reference, including the file format, is [docs/ASSISTED-REVIEW.md](docs/ASSISTED-REVIEW.md).

## What it looks like in practice

The demo above replays two real runs on a small example change (author: Claude Code, assistant: Claude Opus). The agent's
change came with three claims about its own work: transfers never lose money, the daily limit is enforced, and the
tests cover the new behaviour. The assistant contradicted all three, each with a scenario: a transfer to an unknown
account debits the sender and credits nobody, the "daily" limit caps each transfer only, and the tests cover only the
successful case. The agent then rewrote the transfer and replied to the comments. In round 2, the assistant confirmed
the reply "#1: transfer now checks the balance before moving any money" as far as it goes, kept the unknown-account
problem open, found that the reply "#2: added a test for the daily limit" points to a test that only asserts `True`,
and found that the rewrite had dropped the check for zero and negative amounts.

## Limits

- The assistant takes two to six minutes and uses your agent's model quota.
- Its priorities and findings can be wrong in both directions. It tells you where to look first, not what to conclude.
- Pull requests are supported on GitHub only. The automatic file location needs a git repository.
- The skill needs an agent that can run shell commands and, ideally, start a subagent with a fresh context.

## Everything else

Apart from assisted review, `tuicr-assisted` is `tuicr`: reviewing uncommitted changes, commit ranges and pull requests
on GitHub, GitLab, Gitea, Bitbucket, Azure DevOps and Gerrit, comments, export to your agent, themes and
configuration all work as described in [`tuicr`'s documentation](https://github.com/agavra/tuicr#readme), with
`tuicr-assisted` as the command name. The same documents are in [docs/](docs/).

## Credits

- [`tuicr`](https://github.com/agavra/tuicr) by its contributors (MIT): everything here except assisted review.
- Gullstrand Heander, Sergeyuk, Zakharov, Söderberg and Mukhortov, *Trust-Calibrated Code Review: A Participatory
  Design Study of Review Workflows for LLM-Generated Multi-File Changes*, ESEM 2026,
  [arXiv:2606.01969](https://arxiv.org/abs/2606.01969) (CC BY 4.0), and the JetBrains Research post
  [Our Framework for Reviewing AI-Generated Code](https://blog.jetbrains.com/research/2026/10/review-ai-generated/).

## License

MIT, as `tuicr`. See [LICENSE](LICENSE).
