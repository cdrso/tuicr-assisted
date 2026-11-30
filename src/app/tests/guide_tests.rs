use crate::app::*;
use crate::model::{DiffFile, DiffHunk, DiffLine, FileStatus, LineOrigin};
use crate::vcs::traits::{VcsBackend, VcsInfo, VcsType};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Working-tree fake whose diff can be swapped after it moved into `App`.
struct SharedVcs {
    info: VcsInfo,
    files: Arc<Mutex<Vec<DiffFile>>>,
}

impl VcsBackend for SharedVcs {
    fn info(&self) -> &VcsInfo {
        &self.info
    }
    fn get_working_tree_diff(
        &self,
        _hl: &crate::syntax::SyntaxHighlighter,
    ) -> crate::error::Result<Vec<DiffFile>> {
        Ok(self.files.lock().unwrap().clone())
    }
    fn fetch_context_lines(
        &self,
        _path: &std::path::Path,
        _status: FileStatus,
        _ref_commit: Option<&str>,
        _start: u32,
        _end: u32,
    ) -> crate::error::Result<Vec<DiffLine>> {
        Ok(Vec::new())
    }
    fn file_line_count(
        &self,
        _path: &std::path::Path,
        _status: FileStatus,
        _ref_commit: Option<&str>,
    ) -> crate::error::Result<u32> {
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

/// `fn main() {` (context, line 1) then the added `added` (line 2).
fn file(path: &str, added: &str) -> DiffFile {
    let hunks = vec![DiffHunk {
        header: "@@ -1,1 +1,2 @@".to_string(),
        lines: vec![
            line(LineOrigin::Context, "fn main() {", Some(1), Some(1)),
            line(LineOrigin::Addition, added, None, Some(2)),
        ],
        old_start: 1,
        old_count: 1,
        new_start: 1,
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

fn app_with(files: Vec<DiffFile>) -> (App, Arc<Mutex<Vec<DiffFile>>>) {
    let vcs_info = VcsInfo {
        root_path: PathBuf::from("/tmp"),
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
        Box::new(SharedVcs {
            info: vcs_info.clone(),
            files: Arc::clone(&shared),
        }),
        vcs_info,
        crate::theme::Theme::dark(),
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

fn app() -> (App, Arc<Mutex<Vec<DiffFile>>>) {
    app_with(vec![
        file("src/a.rs", "    let x = 1;"),
        file("src/b.rs", "    let y = 1;"),
    ])
}

fn chunk(id: &str, path: &str, anchor_text: &str) -> String {
    format!(
        r#"{{"id":"{id}","title":"T {id}","ranges":[{{"file":"{path}","side":"new","start":2,"end":2,"anchor_text":"{anchor_text}"}}]}}"#
    )
}

fn guide_json(chunks: &[String]) -> String {
    format!(r#"{{"guide_version":1,"chunks":[{}]}}"#, chunks.join(","))
}

fn write(path: &std::path::Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

fn message(app: &App) -> String {
    app.message
        .as_ref()
        .map(|m| m.content.clone())
        .unwrap_or_default()
}

fn two_chunks() -> String {
    guide_json(&[
        chunk("C1", "src/a.rs", "let x = 1;"),
        chunk("C2", "src/b.rs", "let y = 1;"),
    ])
}

#[test]
fn no_guide_path_means_no_status() {
    let (app, _) = app();
    assert!(!app.guide_loaded());
    assert_eq!(app.guide_status_text(), None);
}

#[test]
fn load_valid_guide_sets_status() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &two_chunks());
    app.load_guide(path);
    assert!(app.guide_loaded());
    assert_eq!(app.guide_status_text().as_deref(), Some("guide · 2 chunks"));
}

#[test]
fn load_missing_file_sets_error_and_keeps_running() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    app.load_guide(dir.path().join("nope.json"));
    assert!(!app.guide_loaded());
    assert_eq!(app.guide_status_text().as_deref(), Some("guide error"));
    assert!(message(&app).starts_with("guide: "), "{}", message(&app));
    assert_eq!(app.diff_files.len(), 2);
}

#[test]
fn load_invalid_json_sets_error() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, "{ not json");
    app.load_guide(path);
    assert!(!app.guide_loaded());
    assert_eq!(app.guide_status_text().as_deref(), Some("guide error"));
    assert!(message(&app).starts_with("guide: "), "{}", message(&app));
}

#[test]
fn reload_keeps_previous_guide_on_parse_error() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &two_chunks());
    app.load_guide(path.clone());
    write(&path, &two_chunks()[..20]);
    app.reload_guide();
    assert_eq!(app.guide_status_text().as_deref(), Some("guide · 2 chunks"));
    assert!(
        message(&app).starts_with("guide: reload failed: "),
        "{}",
        message(&app)
    );
    // The next good write loads.
    write(&path, &guide_json(&[chunk("C1", "src/a.rs", "let x = 1;")]));
    app.reload_guide();
    assert_eq!(app.guide_status_text().as_deref(), Some("guide · 1 chunk"));
}

#[test]
fn poll_detects_rewritten_file() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &guide_json(&[chunk("C1", "src/a.rs", "let x = 1;")]));
    app.load_guide(path.clone());
    assert!(!app.guide_file_changed());
    assert!(!app.reload_guide_if_changed());
    // Different length, so (mtime, len) differs even within one timestamp tick.
    write(&path, &two_chunks());
    assert!(app.guide_file_changed());
    assert!(app.reload_guide_if_changed());
    assert_eq!(app.guide_status_text().as_deref(), Some("guide · 2 chunks"));
    assert!(!app.guide_file_changed());
}

#[test]
fn poll_guide_changes_honours_the_watch_interval() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &guide_json(&[chunk("C1", "src/a.rs", "let x = 1;")]));
    app.load_guide(path.clone());
    app.review_watch_interval = None;
    write(&path, &two_chunks());
    assert!(!app.poll_guide_changes(), "disabled watch must not poll");
    app.review_watch_interval = Some(std::time::Duration::from_millis(1));
    assert!(app.poll_guide_changes());
    assert_eq!(app.guide_status_text().as_deref(), Some("guide · 2 chunks"));
}

#[test]
fn reanchor_after_diff_reload_updates_stops() {
    let (mut app, shared) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &two_chunks());
    app.load_guide(path);
    // Chunks that anchored (`Some(i)`), plus the implicit "Not in any chunk" (`None`).
    let anchored_chunks = |app: &App| -> Vec<Option<usize>> {
        app.guide
            .loaded
            .as_ref()
            .unwrap()
            .anchored
            .chunks
            .iter()
            .map(|c| c.chunk_idx)
            .collect()
    };
    assert_eq!(anchored_chunks(&app), vec![Some(0), Some(1)]);
    assert_eq!(
        app.guide.loaded.as_ref().unwrap().anchored.unanchored.len(),
        0
    );

    // The agent edits the guided line in a.rs after the guide was made.
    *shared.lock().unwrap() = vec![
        file("src/a.rs", "    let x = 99;"),
        file("src/b.rs", "    let y = 1;"),
    ];
    app.reload_diff_files().expect("reload");

    assert_eq!(
        anchored_chunks(&app),
        vec![Some(1), None],
        "the stale range loses its stop and its hunk falls into 'Not in any chunk'"
    );
    let unanchored = &app.guide.loaded.as_ref().unwrap().anchored.unanchored;
    assert_eq!(unanchored.len(), 1);
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide · 2 chunks · 1 unanchored")
    );
}

#[test]
fn reanchor_keeps_the_cursor_on_its_line() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &two_chunks());
    let target = app
        .line_annotations
        .iter()
        .position(|a| {
            matches!(
                a,
                AnnotatedLine::DiffLine {
                    new_lineno: Some(2),
                    ..
                }
            )
        })
        .expect("added line annotation");
    app.move_cursor_to_annotation(target);
    app.load_guide(path);
    assert!(matches!(
        app.line_annotations[app.diff_state.cursor_line],
        AnnotatedLine::DiffLine {
            new_lineno: Some(2),
            ..
        }
    ));
}

#[test]
fn guide_off_and_on_toggle_decorations() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &two_chunks());
    app.load_guide(path);
    assert!(app.guide.decorations);
    app.run_guide_command("off");
    assert!(!app.guide.decorations);
    assert_eq!(app.guide_status_text().as_deref(), Some("guide off"));
    assert!(app.guide_loaded(), "off keeps the guide, only hides it");
    app.run_guide_command("on");
    assert!(app.guide.decorations);
    assert_eq!(app.guide_status_text().as_deref(), Some("guide · 2 chunks"));
}

#[test]
fn guide_load_and_reload_commands() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &two_chunks());
    app.run_guide_command(&format!("load {}", path.display()));
    assert_eq!(app.guide_status_text().as_deref(), Some("guide · 2 chunks"));
    write(&path, &guide_json(&[chunk("C1", "src/a.rs", "let x = 1;")]));
    app.run_guide_command("reload");
    assert_eq!(app.guide_status_text().as_deref(), Some("guide · 1 chunk"));
}

#[test]
fn bare_guide_command_shows_status_text() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &two_chunks());
    app.load_guide(path);
    app.run_guide_command("");
    assert_eq!(message(&app), "guide · 2 chunks");
}

#[test]
fn unknown_guide_subcommand_warns() {
    let (mut app, _) = app();
    app.run_guide_command("frobnicate now");
    assert_eq!(message(&app), "unknown :guide command: frobnicate now");
    assert!(matches!(
        app.message.as_ref().map(|m| &m.message_type),
        Some(MessageType::Warning)
    ));
}

#[test]
fn header_shows_guide_status_only_with_a_guide() {
    use ratatui::{Terminal, backend::TestBackend};
    let (mut app, _) = app();
    let render = |app: &App| -> String {
        let mut terminal = Terminal::new(TestBackend::new(160, 1)).unwrap();
        terminal
            .draw(|f| crate::ui::status_bar::render_header(f, app, f.area()))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect()
    };
    assert!(!render(&app).contains("guide"));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &two_chunks());
    app.load_guide(path);
    assert!(
        render(&app).contains("guide · 2 chunks"),
        "{}",
        render(&app)
    );
}
