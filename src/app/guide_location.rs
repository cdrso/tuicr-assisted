//! Where the assisted-review file lives, and keeping its anchoring in step with the diff (docs/ASSISTED-REVIEW.md).
//!
//! Without `--assisted PATH`, tuicr watches `<git dir>/tuicr-assisted/since/<BASE>.json` for a local review and
//! `<git dir>/tuicr-assisted/pr/<host>/<owner>/<repo>/<number>.json` for a pull request. The location follows the
//! review target as it was opened, so narrowing the commit selector does not move it.
//!
//! Every assignment of `diff_files` ends in `rebuild_annotations`, so the one hook there (`guide_sync_with_diff`)
//! re-anchors the loaded file when the diff changed and re-reads the location when the target changed. It never
//! calls `rebuild_annotations` itself.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use super::*;
use crate::guide::anchor::anchor;
use crate::vcs::traits::VcsType;

/// How the old side of a local review is found.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BaseSpec {
    /// Uncommitted changes: the commit `HEAD` points at (`root` when there is none).
    Head,
    /// The first parent of this commit (`root` when it has none).
    ParentOf(String),
    /// The base the review was opened with: `None` is the empty tree.
    Fixed(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LocationTarget {
    Local(BaseSpec),
    Pr {
        host: String,
        owner: String,
        repo: String,
        number: u64,
    },
}

/// What the location is computed from: cheap to build and compare, so the hook can run on every rebuild.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) struct LocationKey {
    root: PathBuf,
    target: LocationTarget,
}

/// The location computed for the current review target. `path` is `None` without a git directory.
#[derive(Debug, Clone)]
pub struct GuideLocation {
    key: Option<LocationKey>,
    pub path: Option<PathBuf>,
}

/// Content fingerprint of what anchoring reads: display paths, content hashes and hunk positions. A line that
/// moved changes it even when the hunk text did not.
pub(in crate::app) fn diff_fingerprint(files: &[crate::model::DiffFile]) -> u64 {
    let mut h = DefaultHasher::new();
    files.len().hash(&mut h);
    for f in files {
        f.display_path().hash(&mut h);
        f.content_hash.hash(&mut h);
        f.is_binary.hash(&mut h);
        f.hunks.len().hash(&mut h);
        for hunk in &f.hunks {
            (
                hunk.old_start,
                hunk.old_count,
                hunk.new_start,
                hunk.new_count,
            )
                .hash(&mut h);
        }
    }
    h.finish()
}

/// A path segment (or `/`-separated run of them) that cannot leave the directory it is joined to.
fn safe_segments(s: &str) -> bool {
    !s.is_empty()
        && !s.contains(['\\', '\0'])
        && s.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

fn is_hex_sha(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn resolve_base(repo: &git2::Repository, spec: &BaseSpec) -> Option<String> {
    match spec {
        BaseSpec::Head => match repo.head() {
            Ok(head) => Some(head.peel_to_commit().ok()?.id().to_string()),
            Err(e) if e.code() == git2::ErrorCode::UnbornBranch => Some("root".to_string()),
            Err(_) => None,
        },
        BaseSpec::ParentOf(id) => {
            let commit = repo.find_commit(git2::Oid::from_str(id).ok()?).ok()?;
            Some(
                commit
                    .parent_id(0)
                    .map_or_else(|_| "root".to_string(), |p| p.to_string()),
            )
        }
        BaseSpec::Fixed(None) => Some("root".to_string()),
        BaseSpec::Fixed(Some(sha)) => is_hex_sha(sha).then(|| sha.to_ascii_lowercase()),
    }
}

/// The file's path for `key`, or `None` without a git directory (or for a name that is not a safe path).
fn resolve_location_path(key: &LocationKey) -> Option<PathBuf> {
    let repo = git2::Repository::open(&key.root).ok()?;
    let git_dir = std::fs::canonicalize(repo.path()).unwrap_or_else(|_| repo.path().to_path_buf());
    let dir = git_dir.join("tuicr-assisted");
    match &key.target {
        LocationTarget::Pr {
            host,
            owner,
            repo,
            number,
        } => {
            if ![host, owner, repo].iter().all(|s| safe_segments(s)) {
                return None;
            }
            Some(
                dir.join("pr")
                    .join(host)
                    .join(owner)
                    .join(repo)
                    .join(format!("{number}.json")),
            )
        }
        LocationTarget::Local(spec) => {
            let base = resolve_base(&repo, spec)?;
            Some(dir.join("since").join(format!("{base}.json")))
        }
    }
}

impl App {
    /// The old side of the local review as it was opened. The inline commit selector narrows `diff_source` and
    /// `commit_selection_range`, never `revision_review` or `review_commits`, so this does not move with it.
    fn guide_base_spec(&self) -> BaseSpec {
        use crate::vcs::RevisionDiffTarget;
        if let Some(review) = &self.revision_review {
            return match &review.range.diff_target {
                RevisionDiffTarget::Explicit { base, .. } => BaseSpec::Fixed(base.clone()),
                RevisionDiffTarget::CommitList => review
                    .range
                    .commit_ids
                    .first()
                    .map_or(BaseSpec::Head, |id| BaseSpec::ParentOf(id.clone())),
            };
        }
        // `review_commits` is newest first: the oldest real commit is the last one that is not a worktree row.
        if let Some(oldest) = self
            .review_commits
            .iter()
            .rev()
            .find(|c| !Self::is_special_commit(c))
        {
            return BaseSpec::ParentOf(oldest.id.clone());
        }
        match &self.diff_source {
            DiffSource::CommitRange(ids) | DiffSource::StagedUnstagedAndCommits(ids) => ids
                .first()
                .map_or(BaseSpec::Head, |id| BaseSpec::ParentOf(id.clone())),
            _ => BaseSpec::Head,
        }
    }

    /// `None` when the review has no git directory to keep a file in: jj, hg, `--file`, `-A`.
    fn guide_location_key(&self) -> Option<LocationKey> {
        if let DiffSource::PullRequest(pr) = &self.diff_source {
            let repository = &pr.key.repository;
            return Some(LocationKey {
                root: self.local_repo_root.clone()?,
                target: LocationTarget::Pr {
                    host: repository.host.clone(),
                    owner: repository.owner.clone(),
                    repo: repository.name.clone(),
                    number: pr.key.number,
                },
            });
        }
        if self.is_pristine_mode || self.vcs_info.vcs_type != VcsType::Git {
            return None;
        }
        Some(LocationKey {
            root: self.vcs_info.root_path.clone(),
            target: LocationTarget::Local(self.guide_base_spec()),
        })
    }

    /// Recompute the location when the review target changed. A new path drops the loaded file and watches the
    /// new one. Returns true when a loaded file was dropped (the annotations need a rebuild unless the caller is
    /// `rebuild_annotations`). An explicit path (`--assisted`, `:assisted load`) is never replaced.
    pub(in crate::app) fn refresh_guide_location(&mut self) -> bool {
        if self.guide.explicit {
            return false;
        }
        let key = self.guide_location_key();
        if self.guide.location.as_ref().is_some_and(|l| l.key == key) {
            return false;
        }
        let path = key.as_ref().and_then(resolve_location_path);
        self.guide.location = Some(GuideLocation {
            key,
            path: path.clone(),
        });
        if self.guide.path == path {
            return false;
        }
        let had_guide = self.guide.loaded.is_some();
        self.guide.path = path;
        self.guide.loaded = None;
        self.guide.error = None;
        self.guide.tour_pos = None;
        self.guide.stamp = None;
        self.guide.anchored_for = None;
        self.guide.panel_sel = None;
        self.guide.panel_scroll = 0;
        if self.input_mode == InputMode::Guide {
            self.input_mode = InputMode::Normal;
        }
        had_guide
    }

    /// Startup, without `--assisted`: find the location and load the file if it is already there.
    pub fn start_guide_location(&mut self) {
        self.refresh_guide_location();
        if let Some(path) = self.guide.path.clone()
            && self.guide_file_changed()
        {
            self.load_guide_from(path, false);
        }
    }

    /// The `rebuild_annotations` hook: keep the location and the anchoring in step with the diff on screen.
    pub(in crate::app) fn guide_sync_with_diff(&mut self) {
        self.refresh_guide_location();
        let Some(loaded) = &self.guide.loaded else {
            return;
        };
        let fingerprint = diff_fingerprint(&self.diff_files);
        if self.guide.anchored_for == Some(fingerprint) {
            return;
        }
        let anchored = anchor(&loaded.guide, &self.diff_files);
        self.guide.anchored_for = Some(fingerprint);
        if let Some(loaded) = &mut self.guide.loaded {
            loaded.anchored = anchored;
        }
    }
}
