# tuicr

**A code review TUI with vim keybindings: review any diff like a GitHub pull request, right from your terminal.**

Your own changes, a teammate's PR, or your coding agent's work: comment on lines, ranges and files,
then post the review to GitHub, GitLab, Gitea, Bitbucket, Azure DevOps or Gerrit, or copy it to the
clipboard for your agent.

[![Crates.io](https://img.shields.io/crates/v/tuicr)](https://crates.io/crates/tuicr)
[![License](https://img.shields.io/crates/l/tuicr)](./LICENSE)
[![Website](https://img.shields.io/badge/website-tuicr.dev-green)](https://tuicr.dev)

![demo](./public/tuicr-demo.gif)

> [!TIP]
> Pronounced "tweaker".

## Why tuicr

- **One continuous diff.** Every changed file scrolls past in one stream, as on a GitHub PR page.
- **Untracked files beside code.** Include local notes or checklists in a Git revision review with `-r` and `--file`.
- **Generated files collapse by default.** Press `Space` to expand them in the diff.
- **PR-style comments.** Comment on a line, a range, a file or the whole review, and suggest code changes.
- **Review tracking.** Mark files or hunks reviewed. The marks persist across sessions.
- **git, jj and Mercurial.** Uncommitted changes, commit ranges, or a forge PR/MR.
- **Two ways out.** Copy numbered, agent-ready markdown, or push a real inline review to six forges.

## Install

```bash
curl -fsSL tuicr.dev/install.sh | sh
# or
brew install tuicr
# or
sudo pacman -S tuicr
```

<details>
<summary>Other install methods (cargo, mise, nix, Home Manager, binaries, source)</summary>

```bash
cargo install tuicr                 # Cargo
mise use github:agavra/tuicr        # Mise
nix run github:agavra/tuicr         # Nix (temporary; `nix profile install` to keep it)
programs.tuicr.enable = true;       # Home Manager, see docs/CONFIG.md
```

Pre-built binaries: [GitHub Releases](https://github.com/agavra/tuicr/releases). Linux releases
include dynamically linked GNU and static musl variants.

From source: `git clone https://github.com/agavra/tuicr.git && cd tuicr && cargo install --path .`

</details>

`tuicr update` upgrades the active installation. See [docs/CLI.md](docs/CLI.md#updating) for
which install methods it supports.

## 60-second walkthrough

```bash
tuicr -w                    # review uncommitted changes (plain `tuicr` opens a target picker)
tuicr -r main..HEAD         # or a commit range
tuicr pr 125                # or a PR/MR/change on any supported forge
```

1. Scroll with `j` / `k`; jump between files with `{` / `}`.
2. Press `c` on a line, type your comment, and press `Enter` to save it. `v` selects a range first.
3. Press `r` to mark the file reviewed. The sidebar tracks progress.
4. Press `y` to copy the review, then paste it into your coding agent.
   In a PR, run `:submit` instead to post the review on the forge.
5. `:wq` saves and quits (with comments, it first offers to copy the review). Reopen the same target later and your comments and marks are still there.

Press `?` at any time for the full key reference.

## Using it with a coding agent

`y` (or `:clip`) copies a numbered markdown review. After `tuicr -r main..HEAD`, with the
default settings, it looks like this:

```markdown
## Session: acme/app@feature-login/commits/1a2b3c4..9f8e7d6

I reviewed your code and have the following comments. Please address them.

Reviewing commits: 9f8e7d6, 1a2b3c4

## Local tuicr Comments

1. `src/auth.rs` - Consider adding unit tests
2. `src/auth.rs:42` - Magic number should be a named constant
3. `src/auth.rs:50-55` - This block could be refactored
```

Paste it into any coding agent (Claude, Codex, Cursor, etc.). `tuicr --stdout` prints the same
markdown to stdout. The `[export]` config section rewords or drops every line except the numbered
comments, and `comment_types` adds `**[ISSUE]**`-style tags ([docs/CONFIG.md](docs/CONFIG.md)).

- **Agent-launched panes.** The [tuicr skill](skills/tuicr/SKILL.md) lets your agent open tuicr in
  a cmux, Rex, tmux, Zellij or Herdr split pane, then read your comments when you are done.
- **Scripting saved reviews.** `tuicr review` lists, reads, adds and deletes comments without
  opening the TUI, for example
  `tuicr review add --session <slug> --target-file src/main.rs --line 42 "Handle the empty case"`.
  See [docs/REVIEW_CLI.md](docs/REVIEW_CLI.md). Rust tools can use the
  [library API](docs/LIBRARY.md).

## Reviewing pull requests

`tuicr pr` reviews the PR for the current branch, and `tuicr pr <number|owner/repo#N|URL>` any
other one (`tuicr mr` is an alias). `:submit` opens a picker with Comment, Approve, Request changes
and Draft. Inline comments land on their lines; review-level comments become the review summary.

| Forge | Tool / auth | Submit notes | Guide |
|---|---|---|---|
| GitHub | [`gh`](https://cli.github.com/) (`gh auth login`) | Draft leaves a pending review | [docs/GITHUB.md](docs/GITHUB.md) |
| GitLab | [`glab`](https://gitlab.com/gitlab-org/cli) | Draft posts draft notes; Request changes needs you as an assigned reviewer | [docs/GITLAB.md](docs/GITLAB.md) |
| Gitea | [`tea`](https://gitea.com/gitea/tea) (`tea logins add`) | Draft leaves a pending review; ranges collapse to their last line | [docs/GITEA.md](docs/GITEA.md) |
| Bitbucket Cloud | `bkt` | Draft posts pending comments; Data Center unsupported | [docs/BITBUCKET.md](docs/BITBUCKET.md) |
| Azure DevOps | `AZURE_DEVOPS_EXT_PAT`, or `az login` | Approve / Request changes cast a vote; no drafts, so Draft posts like Comment; needs a local clone | [docs/AZURE.md](docs/AZURE.md) |
| Gerrit | `GERRIT_USERNAME` / `GERRIT_PASSWORD` | Approve votes Code-Review +2, Request changes -1; Draft keeps Gerrit drafts; needs a local clone | [docs/GERRIT.md](docs/GERRIT.md) |

## Assisted review

An AI agent presents every line of a change with the same confidence, so a reviewer either reads every line with the
same care or skims and misses the risky parts. Assisted review applies trust calibration, from the paper
[Trust-Calibrated Code Review](https://arxiv.org/abs/2606.01969): spend review effort in proportion to the risk of
each part of the change. The ratings tell you where to look first; you still judge the code.

An assisted-review file is a JSON file that splits a diff into chunks in reading order, rates the risk of each
chunk, and lists findings from a separate AI review of the change. tuicr displays the file and records what you do
with it; it never runs a model. The
[tuicr-assisted-trust-calibration skill](skills/tuicr-assisted-trust-calibration/SKILL.md) writes the file with the
coding agent you already use (Claude Code, Codex, OpenCode), and any other tool can write the format
([docs/ASSISTED-REVIEW.md](docs/ASSISTED-REVIEW.md)).

| Term | Meaning |
|---|---|
| Hunk | A block of changed lines in one file, with the unchanged lines around it; its header row starts with `@@` |
| Chunk | One logical part of the change: the hunks, possibly in several files, that belong together |
| Stop | One hunk of a chunk; the tour moves stop by stop, chunk by chunk |
| Risk | Likelihood of a defect times its impact, with reasons and who rated it |
| Finding | A specific concern the AI review attaches to a line |
| AI review | A second model run that reviews the change without seeing the conversation that produced it |
| Approve | `a` on any hunk of a chunk marks all of its hunks reviewed at once; no need for `R` on each hunk |

All terms: [docs/ASSISTED-REVIEW.md](docs/ASSISTED-REVIEW.md#terms).

Ask your coding agent for an assisted review after it finished a change ("assisted review", "assisted review of
main..HEAD", "assisted review of PR 125"). The skill opens tuicr in a tmux split, or prints the command to run:

```bash
tuicr -w             # uncommitted changes; also -r main..HEAD, -r <commit>, pr 125
```

tuicr finds the file by itself in the repository's git directory, so there is no path to pass. It opens before the AI
review has finished: the status bar shows `AI review running` until the assessment arrives, and you can read the
summary and the code meanwhile.

1. The Overview panel opens first. It shows the task, a summary, what the AI review did not check, each chunk with its
   risk and progress, the findings, and the claims made by the agent that wrote the change.
2. Press `Enter` on a chunk to start there, or `>` to start at the first one. Each stop has a header above its hunk
   with the chunk title, the risk, who rated it, and the reasoning.
3. Read the code and comment with `c` as usual. Press `a` to approve the chunk, which marks its hunks reviewed and
   moves to the next unapproved chunk.
4. `>` and `<` move between stops. Hunks that no chunk covers form the last stop, so every change is still shown.
5. `<leader>o` reopens the panel. `:wq` saves; the exported review contains only your own comments.
6. After the agent fixes your comments, ask for the assisted review again. Round 2 keeps the chunks that did not
   change, with your approvals, and the AI review looks only at what changed and checks the agent's replies to your
   comments.

Risk is `H`, `M` or `L` (red, orange, yellow), or `?` when it was not assessed. Findings are marked `▲` (likely a
problem), `△` (worth a look) or `✓` (checked). Both come from the AI review and are opinions, not verdicts.

| Key | Action |
|---|---|
| `>` / `<` | Next / previous stop |
| `a` | Approve the chunk under the cursor; press again to undo |
| `Enter` on a chunk row | Open or close all hunks of the chunk |
| `f` / `F` | Next / previous finding (findings are shown under the line they refer to) |
| `p` | Copy the finding at the cursor into a comment of your own |
| `?` in the Overview panel, `:assisted help` | Explain how assisted review works |
| `<leader>o` | Open or close the Overview panel |
| `:assisted findings` | Hide or show the finding rows in the diff |
| `:assisted path` | Show where tuicr looks for the file |
| `:assisted load <path>`, `:assisted reload` | Load a file from elsewhere, or re-read it now (tuicr also reloads it when the file changes) |
| `:assisted off`, `:assisted on` | Hide or show assisted review; `off` returns the plain diff and disables these keys |

## Essential keys

| Key | Action |
|---|---|
| `j` / `k`, `Ctrl-d` / `Ctrl-u` | Scroll a line / half a page |
| `{` / `}`, `[` / `]` | Previous / next file, hunk |
| `<leader>p` | Jump to a file by path (leader is `;` by default) |
| `c` / `C` | Comment on the line / file |
| `v` / `V` | Visual mode for a range comment (`s` suggests a code change) |
| `r` / `R` | Toggle file / hunk reviewed |
| `/`, `n` / `N` | Search the diff, next / previous match |
| `y` | Copy the review to the clipboard |
| `:submit` | Post the review to the PR's forge |
| `:w`, `:wq`, `:q` | Save, save and quit, quit |
| `?` | Full help |

Every key and `:` command: [docs/KEYBINDINGS.md](docs/KEYBINDINGS.md).

## Configuration

Path: `~/.config/tuicr/config.toml` on Linux/macOS, `%APPDATA%\tuicr\config.toml` on Windows.

```toml
theme = "catppuccin-mocha"   # 24 bundled themes, or your own
diff_view = "side-by-side"   # or "unified"
editor = "nvim"              # for `e` / `:edit`; overrides $EDITOR
leader = ";"                 # prefix for leader shortcuts

[[comment_types]]            # optional; reviews are untyped by default
id = "issue"
color = "red"
definition = "must fix before merge"
```

All options, the theme list, local themes, Home Manager settings and `.tuicrignore`:
[docs/CONFIG.md](docs/CONFIG.md).

## How it compares

| | tuicr | [hunk](https://github.com/modem-dev/hunk) | [lumen](https://github.com/jnsahaj/lumen) | `gh pr review` | `git diff` |
|---|:---:|:---:|:---:|:---:|:---:|
| TUI diff viewer | ✅ | ✅ | ✅ | ❌ | ❌ |
| Write comments in the TUI | ✅ | ✅ | ✅ | ❌ | ❌ |
| Vim keybindings | ✅ | ❌ | partial¹ | ❌ | ❌ |
| Push inline review to GitHub | ✅ | ❌ | ❌ | partial² | ❌ |
| Push inline review to GitLab, Gitea, Bitbucket, Azure DevOps, Gerrit | ✅ | ❌ | ❌ | ❌ | ❌ |
| Agent-ready markdown export | ✅ | via CLI skill | ❌ | ❌ | ❌ |
| git | ✅ | ✅ | ✅ | ❌ | ✅ |
| jj | ✅ | ✅ | ✅ | ❌ | ❌ |
| Mercurial (hg) | ✅ | ❌ | ❌ | ❌ | ❌ |
| Standalone binary, no runtime needed | ✅ | ✅ | ✅ | ✅ | ✅ |

¹ Lumen has `j`/`k` navigation but no broader vim model (visual mode, `{N}G`, `Ctrl-d`/`Ctrl-u`,
etc.).

² `gh pr review` posts approve/comment/request-changes at the review level only. No inline line
comments.

## Documentation

| Page | Covers |
|---|---|
| [docs/CLI.md](docs/CLI.md) | Commands, flags, environment variables, exit codes, `tuicr update`, VCS backends |
| [docs/KEYBINDINGS.md](docs/KEYBINDINGS.md) | Every key and `:` command, the target selector and the Sessions tab |
| [docs/CONFIG.md](docs/CONFIG.md) | `config.toml` options, themes, comment types, export format, `.tuicrignore` |
| [docs/REVIEW_CLI.md](docs/REVIEW_CLI.md) | `tuicr review` for scripts and agents |
| [docs/LIBRARY.md](docs/LIBRARY.md) | The Rust library API (`ReviewStore`) |
| [docs/GITHUB.md](docs/GITHUB.md), [docs/GITLAB.md](docs/GITLAB.md), [docs/GITEA.md](docs/GITEA.md) | Forge setup, submit behaviour, limitations |
| [docs/BITBUCKET.md](docs/BITBUCKET.md), [docs/AZURE.md](docs/AZURE.md), [docs/GERRIT.md](docs/GERRIT.md) | Forge setup, submit behaviour, limitations |
| [skills/tuicr/SKILL.md](skills/tuicr/SKILL.md) | The agent skill and its split-pane wrappers |
| [docs/ASSISTED-REVIEW.md](docs/ASSISTED-REVIEW.md) | Assisted review: the file format, the Overview panel and its keys |
| [skills/tuicr-assisted-trust-calibration/SKILL.md](skills/tuicr-assisted-trust-calibration/SKILL.md) | The agent skill that writes an assisted-review file for a diff |

## Sponsors

Thanks to the folks below for keeping tuicr development going, it means a lot to have the
work I'm doing here appreciated!

<p>
  <a href="https://www.coderabbit.ai/">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="./public/sponsors/coderabbit-dark.svg">
      <img src="./public/sponsors/coderabbit-light.svg" alt="CodeRabbit" height="40">
    </picture>
  </a>
</p>

## License

MIT licensed. Contribution notes in [CONTRIBUTING.md](CONTRIBUTING.md).
