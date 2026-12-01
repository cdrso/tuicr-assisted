//! Where tuicr looks for the assisted-review file, the pending state, and re-anchoring on every diff change.

use crate::app::*;
use crate::forge::traits::PrSessionKey;
use crate::input::GuideAction;
use crate::model::{DiffHunk, FileStatus, LineOrigin};
use crate::vcs::traits::{ResolvedRevisionRange, VcsType};
use crate::vcs::{GitBackend, GitBackendPreference, VcsDiffOptions};
use std::path::Path;
use std::sync::{Arc, Mutex};

struct FakeVcs {
    info: VcsInfo,
    files: Arc<Mutex<Vec<DiffFile>>>,
}

impl VcsBackend for FakeVcs {
    fn info(&self) -> &VcsInfo {
        &self.info
    }
    fn get_working_tree_diff(&self, _hl: &SyntaxHighlighter) -> Result<Vec<DiffFile>> {
        Ok(self.files.lock().unwrap().clone())
    }
    fn resolve_revision_range(&self, revisions: &str) -> Result<ResolvedRevisionRange<'static>> {
        GitBackend::discover_from(
            &self.info.root_path,
            GitBackendPreference::Libgit2,
            VcsDiffOptions::default(),
        )?
        .resolve_revision_range(revisions)
    }
    fn get_commit_range_diff(
        &self,
        _range: &ResolvedRevisionRange<'_>,
        _hl: &SyntaxHighlighter,
    ) -> Result<Vec<DiffFile>> {
        Ok(self.files.lock().unwrap().clone())
    }
    fn fetch_context_lines(
        &self,
        _path: &Path,
        _status: FileStatus,
        _ref_commit: Option<&str>,
        _start: u32,
        _end: u32,
    ) -> Result<Vec<DiffLine>> {
        Ok(Vec::new())
    }
    fn file_line_count(
        &self,
        _path: &Path,
        _status: FileStatus,
        _ref_commit: Option<&str>,
    ) -> Result<u32> {
        Ok(0)
    }
}

fn line(origin: LineOrigin, text: &str, old: Option<u32>, new: Option<u32>) -> DiffLine {
    DiffLine {
        origin,
        content: text.to_string(),
        old_lineno: old,
        new_lineno: new,
        raw_content: None,
        highlighted_spans: None,
        stage: None,
    }
}

/// `fn main() {` (context, line 1) then the added `added` (line 2), the hunk starting at line `start`.
fn file_at(path: &str, added: &str, start: u32) -> DiffFile {
    let hunks = vec![DiffHunk {
        header: format!("@@ -{start},1 +{start},2 @@"),
        lines: vec![
            line(LineOrigin::Context, "fn main() {", Some(start), Some(start)),
            line(LineOrigin::Addition, added, None, Some(start + 1)),
        ],
        old_start: start,
        old_count: 1,
        new_start: start,
        new_count: 2,
    }];
    let content_hash = DiffFile::compute_content_hash(&hunks);
    DiffFile {
        old_path: None,
        new_path: Some(PathBuf::from(path)),
        status: FileStatus::Modified,
        hunks,
        is_binary: false,
        is_too_large: false,
        is_commit_message: false,
        content_hash,
    }
}

fn file(path: &str, added: &str) -> DiffFile {
    file_at(path, added, 1)
}

fn two_files() -> Vec<DiffFile> {
    vec![
        file("src/a.rs", "    let x = 1;"),
        file("src/b.rs", "    let y = 1;"),
    ]
}

fn app_at(root: &Path, files: Vec<DiffFile>) -> (App, Arc<Mutex<Vec<DiffFile>>>) {
    let vcs_info = VcsInfo {
        root_path: root.to_path_buf(),
        head_commit: "head".into(),
        branch_name: Some("main".into()),
        vcs_type: VcsType::Git,
    };
    let session = ReviewSession::new(
        vcs_info.root_path.clone(),
        vcs_info.head_commit.clone(),
        vcs_info.branch_name.clone(),
        SessionDiffSource::WorkingTree,
    );
    let shared = Arc::new(Mutex::new(files.clone()));
    let mut app = App::build(
        Box::new(FakeVcs {
            info: vcs_info.clone(),
            files: Arc::clone(&shared),
        }),
        vcs_info,
        Theme::dark(),
        None,
        false,
        files,
        session,
        DiffSource::WorkingTree,
        InputMode::Normal,
        Vec::new(),
        None,
        None,
    )
    .expect("build app");
    app.expand_all_dirs();
    (app, shared)
}

fn git_in(root: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(root)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn commit_file(root: &Path, name: &str, text: &str) -> String {
    std::fs::write(root.join(name), text).unwrap();
    git_in(root, &["add", "-A"]);
    git_in(root, &["commit", "-qm", name]);
    git_in(root, &["rev-parse", "HEAD"])
}

/// main: c1 - c2; feature: c1 - f1 (HEAD on main).
struct History {
    dir: tempfile::TempDir,
    c1: String,
    c2: String,
    f1: String,
}

fn history() -> History {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    git_in(r, &["init", "-q", "-b", "main"]);
    let c1 = commit_file(r, "one.txt", "one\n");
    git_in(r, &["checkout", "-q", "-b", "feature"]);
    let f1 = commit_file(r, "feature.txt", "feature\n");
    git_in(r, &["checkout", "-q", "main"]);
    let c2 = commit_file(r, "two.txt", "two\n");
    History { dir, c1, c2, f1 }
}

fn git_dir(root: &Path) -> PathBuf {
    std::fs::canonicalize(root.join(".git")).unwrap()
}

fn since(root: &Path, base: &str) -> PathBuf {
    git_dir(root)
        .join("tuicr-assisted")
        .join("since")
        .join(format!("{base}.json"))
}

fn location(app: &App) -> Option<PathBuf> {
    app.guide.location.as_ref().and_then(|l| l.path.clone())
}

/// Open `revisions` the way `-r` does: the resolved range and its commits.
fn open_range(app: &mut App, root: &Path, revisions: &str) {
    let vcs = GitBackend::discover_from(
        root,
        GitBackendPreference::Libgit2,
        VcsDiffOptions::default(),
    )
    .unwrap();
    let range = vcs.resolve_revision_range(revisions).unwrap();
    app.diff_source = DiffSource::CommitRange(range.commit_ids.to_vec());
    app.revision_review = Some(RevisionReview {
        range,
        draft_paths: Vec::new(),
        spec: Some(revisions.to_string()),
    });
    app.rebuild_annotations();
}

fn commit_row(id: &str) -> CommitInfo {
    CommitInfo {
        id: id.to_string(),
        short_id: id.chars().take(7).collect(),
        branch_name: None,
        summary: "commit".to_string(),
        body: None,
        author: "t".to_string(),
        time: Utc::now(),
    }
}

fn message(app: &App) -> String {
    app.message
        .as_ref()
        .map(|m| m.content.clone())
        .unwrap_or_default()
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn chunk_json(id: &str, path: &str, anchor_text: &str) -> String {
    format!(
        r#"{{"id":"{id}","title":"T {id}","ranges":[{{"file":"{path}","side":"new","start":2,"end":2,"anchor_text":"{anchor_text}"}}]}}"#
    )
}

fn final_guide() -> String {
    format!(
        r#"{{"assisted_version":1,"chunks":[{}]}}"#,
        chunk_json("C1", "src/a.rs", "let x = 1;")
    )
}

// ---- location ----

#[test]
fn location_for_uncommitted_changes_is_since_head() {
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    app.start_guide_location();
    assert_eq!(location(&app), Some(since(h.dir.path(), &h.c2)));
    assert_eq!(app.guide.path, location(&app));
}

#[test]
fn location_for_an_unborn_head_is_since_root() {
    let dir = tempfile::tempdir().unwrap();
    git_in(dir.path(), &["init", "-q", "-b", "main"]);
    let (mut app, _) = app_at(dir.path(), two_files());
    app.start_guide_location();
    assert_eq!(location(&app), Some(since(dir.path(), "root")));
}

#[test]
fn location_for_a_two_dot_range_is_the_resolved_old_side() {
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    open_range(&mut app, h.dir.path(), &format!("{}..{}", h.c1, h.c2));
    assert_eq!(location(&app), Some(since(h.dir.path(), &h.c1)));
}

#[test]
fn location_for_a_three_dot_range_is_the_merge_base() {
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    open_range(&mut app, h.dir.path(), "main...feature");
    assert_eq!(location(&app), Some(since(h.dir.path(), &h.c1)));
    // The two-dot form of the same names has main itself as the old side.
    open_range(&mut app, h.dir.path(), "main..feature");
    assert_eq!(location(&app), Some(since(h.dir.path(), &h.c2)));
}

#[test]
fn location_for_a_single_revision_is_its_first_parent_or_root() {
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    open_range(&mut app, h.dir.path(), &h.f1);
    assert_eq!(location(&app), Some(since(h.dir.path(), &h.c1)));
    open_range(&mut app, h.dir.path(), &h.c1);
    assert_eq!(location(&app), Some(since(h.dir.path(), "root")));
}

#[test]
fn location_for_a_pull_request_is_keyed_by_host_owner_repo_and_number() {
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    app.local_repo_root = Some(h.dir.path().to_path_buf());
    let key = PrSessionKey::new(
        ForgeRepository::github("github.com", "agavra", "tuicr"),
        504,
        "abc123",
    );
    app.diff_source = DiffSource::PullRequest(Box::new(PullRequestDiffSource {
        key,
        base_sha: "def456".to_string(),
        title: "t".to_string(),
        url: "https://github.com/agavra/tuicr/pull/504".to_string(),
        head_ref_name: "topic".to_string(),
        base_ref_name: "main".to_string(),
        state: "OPEN".to_string(),
        closed: false,
        merged: false,
    }));
    app.rebuild_annotations();
    assert_eq!(
        location(&app),
        Some(git_dir(h.dir.path()).join("tuicr-assisted/pr/github.com/agavra/tuicr/504.json"))
    );
}

#[test]
fn no_git_directory_means_no_location() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _) = app_at(dir.path(), two_files());
    app.start_guide_location();
    assert_eq!(location(&app), None);
    assert_eq!(app.guide.path, None);
    app.run_guide_command("path");
    assert_eq!(
        message(&app),
        "no assisted-review location (not a git repository)"
    );

    // Other backends and `--file` / `-A` have no git directory to use either.
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    app.vcs_info.vcs_type = VcsType::Jujutsu;
    app.start_guide_location();
    assert_eq!(location(&app), None);
}

/// `--stdin`: a piped diff has no old side to key a file on, so it gets no location, like `--file` and `-A`.
#[test]
fn a_piped_diff_has_no_location_and_the_guide_code_survives_it() {
    let diff = "diff --git a/src/a.rs b/src/a.rs\nindex 111..222 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,2 @@\n fn main() {\n-    let x = 0;\n+    let x = 1;\n";
    let vcs = crate::vcs::stdin::StdinBackend::new(diff.to_string()).unwrap();
    let vcs_info = vcs.info().clone();
    let files = vcs
        .get_working_tree_diff(Theme::dark().syntax_highlighter())
        .unwrap();
    let session = ReviewSession::new(
        vcs_info.root_path.clone(),
        vcs_info.head_commit.clone(),
        vcs_info.branch_name.clone(),
        SessionDiffSource::WorkingTree,
    );
    let mut app = App::build(
        Box::new(vcs),
        vcs_info,
        Theme::dark(),
        None,
        false,
        files,
        session,
        DiffSource::Piped,
        InputMode::Normal,
        Vec::new(),
        None,
        None,
    )
    .expect("build app");

    app.start_guide_location();
    assert_eq!(location(&app), None);
    assert_eq!(app.guide.path, None);
    app.run_guide_command("path");
    assert_eq!(
        message(&app),
        "no assisted-review location (not a git repository)"
    );
    app.rebuild_annotations();
    assert_eq!(location(&app), None);

    // A file loaded by hand still works on a piped diff, and every tour action is safe.
    let _dir = load_text(&mut app, &final_guide());
    assert!(app.guide_loaded());
    app.rebuild_annotations();
    for a in [
        GuideAction::NextStop,
        GuideAction::PrevStop,
        GuideAction::Approve,
        GuideAction::NextFinding,
        GuideAction::PrevFinding,
        GuideAction::Promote,
    ] {
        app.handle_guide_action(a);
    }
    app.run_guide_command("reload");
    app.run_guide_command("");
}

#[test]
fn narrowing_the_commit_selector_keeps_the_path() {
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    open_range(&mut app, h.dir.path(), &format!("{}..{}", h.c1, h.c2));
    let opened = location(&app);
    assert_eq!(opened, Some(since(h.dir.path(), &h.c1)));
    // The selector narrows `diff_source` to the newest commit; the opened range stays.
    app.diff_source = DiffSource::CommitRange(vec![h.c2.clone()]);
    app.rebuild_annotations();
    assert_eq!(location(&app), opened);
}

#[test]
fn narrowing_a_selector_opened_range_keeps_the_path() {
    // No `-r`: the range was picked in the target selector, so only `review_commits` records what was opened.
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    app.review_commits = vec![commit_row(&h.c2), commit_row(&h.c1)];
    app.diff_source = DiffSource::CommitRange(vec![h.c1.clone(), h.c2.clone()]);
    app.rebuild_annotations();
    let opened = location(&app);
    assert_eq!(
        opened,
        Some(since(h.dir.path(), "root")),
        "c1 is a root commit"
    );
    app.diff_source = DiffSource::CommitRange(vec![h.c2.clone()]);
    app.rebuild_annotations();
    assert_eq!(location(&app), opened);
}

#[test]
fn a_target_change_switches_the_path_and_drops_the_old_file() {
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    app.start_guide_location();
    let head_path = since(h.dir.path(), &h.c2);
    write(&head_path, &final_guide());
    assert!(app.poll_guide_changes());
    assert!(app.guide_loaded());
    assert_eq!(app.input_mode, InputMode::Guide, "the Overview opens");

    open_range(&mut app, h.dir.path(), &format!("{}..{}", h.c1, h.c2));

    assert_eq!(app.guide.path, Some(since(h.dir.path(), &h.c1)));
    assert!(!app.guide_loaded(), "the old target's file is dropped");
    assert_eq!(app.guide_status_text(), None);
    assert_eq!(
        app.input_mode,
        InputMode::Normal,
        "the panel of the dropped file closes"
    );
}

/// `:reload` re-resolves a symbolic range (#1010). BASE stays the old side of the range as opened: the
/// resolved A of `A..B`. When A moved, the location changes like any target change; when only B moved it does not.
#[test]
fn reload_of_a_symbolic_range_keeps_base_as_the_resolved_old_side() {
    let reviews = tempfile::tempdir().unwrap();
    crate::persistence::storage::set_test_reviews_dir(Some(reviews.path().to_path_buf()));
    let h = history();
    let root = h.dir.path();
    let (mut app, _) = app_at(root, two_files());
    app.start_guide_location();
    open_range(&mut app, root, "main..feature");
    assert_eq!(location(&app), Some(since(root, &h.c2)), "A is main");
    write(&since(root, &h.c2), &final_guide());
    assert!(app.poll_guide_changes());
    assert!(app.guide_loaded());

    // Only B moves: the old side is still A, so the file stays.
    git_in(root, &["checkout", "-q", "feature"]);
    commit_file(root, "feature2.txt", "more\n");
    git_in(root, &["checkout", "-q", "main"]);
    app.refresh_revision_range().unwrap();
    assert_eq!(location(&app), Some(since(root, &h.c2)));
    assert!(app.guide_loaded(), "B moved, BASE did not");

    // A moves: the new resolved A is the base, the old file is dropped and the new path is watched.
    let c3 = commit_file(root, "three.txt", "three\n");
    assert!(matches!(
        app.refresh_revision_range().unwrap(),
        RevisionRefresh::Reloaded { .. }
    ));
    assert_eq!(location(&app), Some(since(root, &c3)));
    assert_eq!(app.guide.path, location(&app));
    assert!(!app.guide_loaded(), "the old target's file is dropped");

    crate::persistence::storage::set_test_reviews_dir(None);
}

#[test]
fn explicit_path_wins_over_the_location() {
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    app.start_guide_location();
    write(&since(h.dir.path(), &h.c2), &final_guide());
    let explicit = tempfile::tempdir().unwrap();
    let path = explicit.path().join("mine.json");
    write(&path, &final_guide());
    app.load_guide(path.clone());

    open_range(&mut app, h.dir.path(), &format!("{}..{}", h.c1, h.c2));

    assert!(app.guide_loaded());
    assert_eq!(app.guide.path, Some(path.clone()));
    app.run_guide_command("path");
    assert_eq!(
        message(&app),
        format!("assisted review: {}", path.display())
    );
}

#[test]
fn a_missing_file_shows_nothing_and_keys_stay_unbound() {
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    app.start_guide_location();
    assert!(location(&app).is_some());
    assert_eq!(app.guide_status_text(), None);
    assert_eq!(message(&app), "");
    assert!(!crate::input::guide_keys::guide_keys_active(&app));
    assert!(!app.poll_guide_changes(), "nothing to reload");
    assert_eq!(app.guide_status_text(), None);
    assert_eq!(message(&app), "");
}

#[test]
fn bare_command_without_a_file_points_at_the_agent() {
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    app.start_guide_location();
    app.run_guide_command("");
    assert_eq!(
        message(&app),
        "no assisted review for this diff yet \u{b7} ask your coding agent for one"
    );
    assert_eq!(app.input_mode, InputMode::Normal);
    app.message = None;
    app.run_guide_command("reload");
    assert_eq!(
        message(&app),
        "no assisted review for this diff yet \u{b7} ask your coding agent for one"
    );
}

#[test]
fn a_file_that_appears_later_loads_and_opens_the_overview() {
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    app.start_guide_location();
    assert!(!app.guide_loaded());

    write(&since(h.dir.path(), &h.c2), &final_guide());
    assert!(app.poll_guide_changes());

    assert!(app.guide_loaded());
    assert_eq!(
        app.input_mode,
        InputMode::Guide,
        "first load of the session"
    );
    assert!(
        app.guide_status_text()
            .unwrap()
            .starts_with("assisted \u{b7} not in a chunk"),
        "{:?}",
        app.guide_status_text()
    );
}

#[test]
fn the_file_at_startup_loads_at_once() {
    let h = history();
    write(&since(h.dir.path(), &h.c2), &final_guide());
    let (mut app, _) = app_at(h.dir.path(), two_files());
    app.start_guide_location();
    assert!(app.guide_loaded());
    assert_eq!(app.input_mode, InputMode::Guide);
}

#[test]
fn a_file_for_another_target_stays_unread() {
    let h = history();
    write(&since(h.dir.path(), &h.c1), &final_guide());
    let (mut app, _) = app_at(h.dir.path(), two_files());
    app.start_guide_location();
    assert!(
        !app.guide_loaded(),
        "uncommitted changes read since/<HEAD>.json only"
    );
}

// ---- pending ----

fn pending_json(created_at: Option<&str>) -> String {
    let producer = created_at.map_or(String::new(), |t| {
        format!(r#","producer":{{"name":"p","created_at":"{t}"}}"#)
    });
    format!(r#"{{"assisted_version":1,"status":"pending","task":"Do it"{producer},"chunks":[]}}"#)
}

fn parse_utc(t: &str) -> chrono::DateTime<Utc> {
    chrono::DateTime::parse_from_rfc3339(t)
        .unwrap()
        .with_timezone(&Utc)
}

fn load_text(app: &mut App, text: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, text);
    app.load_guide(path);
    dir
}

#[test]
fn pending_status_names_the_running_review_and_its_age() {
    let (mut app, _) = app_at(Path::new("/tmp"), two_files());
    let _dir = load_text(&mut app, &pending_json(Some("2026-01-02T13:40:00Z")));
    assert!(app.guide_pending());
    let at = |t: &str| app.guide_pending_status(parse_utc(t));
    assert_eq!(
        at("2026-01-02T13:40:20Z"),
        "assisted \u{b7} preparing (<1 min)"
    );
    assert_eq!(
        at("2026-01-02T13:43:30Z"),
        "assisted \u{b7} preparing (3 min)"
    );
    assert_eq!(
        at("2026-01-02T15:40:00Z"),
        "assisted \u{b7} preparing (120 min)"
    );
    assert_eq!(
        at("2026-01-02T13:39:00Z"),
        "assisted \u{b7} preparing (<1 min)",
        "a clock behind the producer's reads as just started"
    );
    // The live status carries the same words (the age is whatever it is now).
    let text = app.guide_status_text().unwrap();
    assert!(text.starts_with("assisted \u{b7} preparing ("), "{text}");
}

#[test]
fn pending_age_falls_back_to_the_file_modification_time() {
    let (mut app, _) = app_at(Path::new("/tmp"), two_files());
    let _dir = load_text(&mut app, &pending_json(None));
    let (mtime, _) = app.guide.stamp.expect("stamp");
    let now: chrono::DateTime<Utc> = mtime.into();
    assert_eq!(
        app.guide_pending_status(now + chrono::Duration::seconds(5)),
        "assisted \u{b7} preparing (<1 min)"
    );
    assert_eq!(
        app.guide_pending_status(now + chrono::Duration::minutes(7)),
        "assisted \u{b7} preparing (7 min)"
    );
}

#[test]
fn pending_overview_shows_the_file_and_a_started_row() {
    let (mut app, _) = app_at(Path::new("/tmp"), two_files());
    let _dir = load_text(&mut app, &pending_json(Some("2026-01-02T13:40:12Z")));
    // The system time zone, not UTC.
    let local = chrono::DateTime::parse_from_rfc3339("2026-01-02T13:40:12Z")
        .unwrap()
        .with_timezone(&chrono::Local)
        .format("%H:%M");
    let rows: Vec<String> = app
        .guide_panel_rows(80)
        .into_iter()
        .map(|r| r.text)
        .collect();
    assert!(
        rows.iter()
            .any(|r| *r == format!("preparing \u{b7} started {local}")),
        "{rows:?}"
    );
    assert!(
        rows.iter().any(|r| r.contains("Do it")),
        "the task: {rows:?}"
    );
}

#[test]
fn final_file_has_no_running_row_or_segment() {
    let (mut app, _) = app_at(Path::new("/tmp"), two_files());
    let _dir = load_text(&mut app, &final_guide());
    assert!(!app.guide_pending());
    assert!(
        !app.guide_panel_rows(80)
            .iter()
            .any(|r| r.text.contains("preparing"))
    );
    assert!(!app.guide_status_text().unwrap().contains("preparing"));
}

#[test]
fn the_reload_that_drops_pending_says_the_review_finished() {
    let (mut app, _) = app_at(Path::new("/tmp"), two_files());
    let dir = load_text(&mut app, &pending_json(Some("2026-01-02T13:40:00Z")));
    let path = dir.path().join("assisted.json");
    assert!(app.guide_pending());

    app.message = None;
    write(&path, &final_guide());
    app.reload_guide();

    assert!(!app.guide_pending());
    assert_eq!(message(&app), "assisted review: ready \u{b7} 1 chunk");

    // An ordinary reload keeps saying "reloaded".
    write(
        &path,
        &format!(
            r#"{{"assisted_version":1,"chunks":[{},{}]}}"#,
            chunk_json("C1", "src/a.rs", "let x = 1;"),
            chunk_json("C2", "src/b.rs", "let y = 1;")
        ),
    );
    app.reload_guide();
    assert_eq!(message(&app), "assisted review: reloaded");

    // And a pending file turning into a bigger final one counts its chunks.
    write(&path, &pending_json(None));
    app.reload_guide();
    assert!(app.guide_pending());
    write(
        &path,
        &format!(
            r#"{{"assisted_version":1,"chunks":[{},{}]}}"#,
            chunk_json("C1", "src/a.rs", "let x = 1;"),
            chunk_json("C2", "src/b.rs", "let y = 1;")
        ),
    );
    app.reload_guide();
    assert_eq!(message(&app), "assisted review: ready \u{b7} 2 chunks");
}

#[test]
fn pending_to_final_through_the_poll_says_finished() {
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    let path = since(h.dir.path(), &h.c2);
    write(&path, &pending_json(None));
    app.start_guide_location();
    assert!(app.guide_pending());
    app.guide.panel_seen = true;
    app.input_mode = InputMode::Normal;

    // The stamp (mtime, len) must differ: the final file is longer.
    write(&path, &final_guide());
    assert!(app.poll_guide_changes());
    assert_eq!(message(&app), "assisted review: ready \u{b7} 1 chunk");
}

// ---- re-anchoring ----

#[test]
fn a_changed_diff_re_anchors_on_the_next_rebuild() {
    let (mut app, _) = app_at(Path::new("/tmp"), two_files());
    let _dir = load_text(&mut app, &final_guide());
    let unanchored = |app: &App| app.guide.loaded.as_ref().unwrap().anchored.unanchored.len();
    assert_eq!(unanchored(&app), 0);

    // What `apply_same_head_pr_reload` and the commit selector do: assign `diff_files`, then rebuild.
    app.diff_files = vec![
        file("src/a.rs", "    let x = 2;"),
        file("src/b.rs", "    let y = 1;"),
    ];
    app.rebuild_annotations();

    assert_eq!(
        unanchored(&app),
        1,
        "the chunk's line text changed: it is stale, not drawn on the wrong line"
    );
    assert!(
        app.guide_header_rows(0, 0, 80)
            .iter()
            .all(|r| !r.text.contains("T C1")),
        "no chunk header over the changed hunk"
    );
}

#[test]
fn a_moved_hunk_re_anchors_even_when_its_text_did_not_change() {
    let (mut app, _) = app_at(Path::new("/tmp"), two_files());
    let _dir = load_text(&mut app, &final_guide());
    let anchored_for = app.guide.anchored_for;

    // Same text, hunk now at line 11: the range 2..2 is no longer in the diff.
    app.diff_files = vec![
        file_at("src/a.rs", "    let x = 1;", 11),
        file("src/b.rs", "    let y = 1;"),
    ];
    app.rebuild_annotations();

    assert_ne!(app.guide.anchored_for, anchored_for);
    assert_eq!(
        app.guide.loaded.as_ref().unwrap().anchored.unanchored.len(),
        1
    );
}

#[test]
fn an_unchanged_diff_does_not_re_anchor_again() {
    let (mut app, _) = app_at(Path::new("/tmp"), two_files());
    let _dir = load_text(&mut app, &final_guide());
    let before = app.guide.anchored_for;
    assert!(before.is_some());
    app.rebuild_annotations();
    assert_eq!(app.guide.anchored_for, before);
}

#[test]
fn pr_reload_with_a_changed_diff_re_anchors() {
    let h = history();
    let (mut app, _) = app_at(h.dir.path(), two_files());
    app.local_repo_root = Some(h.dir.path().to_path_buf());
    app.diff_source = DiffSource::PullRequest(Box::new(PullRequestDiffSource {
        key: PrSessionKey::new(ForgeRepository::github("github.com", "o", "r"), 7, "abc"),
        base_sha: "def".to_string(),
        title: "t".to_string(),
        url: "https://github.com/o/r/pull/7".to_string(),
        head_ref_name: "topic".to_string(),
        base_ref_name: "main".to_string(),
        state: "OPEN".to_string(),
        closed: false,
        merged: false,
    }));
    app.start_guide_location();
    let path = git_dir(h.dir.path()).join("tuicr-assisted/pr/github.com/o/r/7.json");
    assert_eq!(location(&app), Some(path.clone()));
    write(&path, &final_guide());
    assert!(app.poll_guide_changes());
    assert_eq!(
        app.guide.loaded.as_ref().unwrap().anchored.unanchored.len(),
        0
    );

    // A reload with the same head path keeps the file and re-anchors it on the new diff.
    app.diff_files = vec![
        file("src/a.rs", "    let x = 9;"),
        file("src/b.rs", "    let y = 1;"),
    ];
    app.rebuild_annotations();
    assert_eq!(location(&app), Some(path));
    assert!(app.guide_loaded());
    assert_eq!(
        app.guide.loaded.as_ref().unwrap().anchored.unanchored.len(),
        1
    );
}

#[test]
fn commit_selector_change_re_anchors_instead_of_drawing_on_the_wrong_hunk() {
    let h = history();
    let (mut app, files) = app_at(h.dir.path(), two_files());
    let _tmp = TestReviewsDir::new();
    app.start_guide_location();
    // Pick c1..c2 in the target selector: `commit_list` rows are newest first.
    app.commit_list = vec![commit_row(&h.c2), commit_row(&h.c1)];
    app.commit_selection_range = Some((0, 1));
    *files.lock().unwrap() = two_files();
    app.confirm_commit_selection().unwrap();
    assert_eq!(app.review_commits.len(), 2);
    let opened = location(&app);
    assert_eq!(opened, Some(since(h.dir.path(), "root")));
    write(opened.as_ref().unwrap(), &final_guide());
    assert!(app.poll_guide_changes());
    assert_eq!(
        app.guide.loaded.as_ref().unwrap().anchored.unanchored.len(),
        0
    );

    // Narrow to the newest commit; its diff has other text on the line the chunk points at.
    *files.lock().unwrap() = vec![file("src/a.rs", "    let x = 5;")];
    app.commit_selection_range = Some((0, 0));
    app.reload_inline_selection().unwrap();

    assert_eq!(location(&app), opened, "narrowing keeps the path");
    assert!(app.guide_loaded(), "and the file");
    assert_eq!(
        app.guide.loaded.as_ref().unwrap().anchored.unanchored.len(),
        1,
        "the stale chunk is unanchored"
    );
}

/// Reviews are saved under a per-thread test directory.
struct TestReviewsDir {
    _dir: tempfile::TempDir,
}

impl TestReviewsDir {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        crate::persistence::storage::set_test_reviews_dir(Some(dir.path().to_path_buf()));
        Self { _dir: dir }
    }
}

impl Drop for TestReviewsDir {
    fn drop(&mut self) {
        crate::persistence::storage::set_test_reviews_dir(None);
    }
}
