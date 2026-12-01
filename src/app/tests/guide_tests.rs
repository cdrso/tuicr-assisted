use crate::app::guide::GuideHeaderRow;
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
    format!(
        r#"{{"assisted_version":1,"chunks":[{}]}}"#,
        chunks.join(",")
    )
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
    let path = dir.path().join("assisted.json");
    write(&path, &two_chunks());
    app.load_guide(path);
    assert!(app.guide_loaded());
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted · not in a chunk · 0/2 approved")
    );
}

#[test]
fn load_missing_file_sets_error_and_keeps_running() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    app.load_guide(dir.path().join("nope.json"));
    assert!(!app.guide_loaded());
    assert_eq!(app.guide_status_text().as_deref(), Some("assisted error"));
    assert!(
        message(&app).starts_with("assisted review: "),
        "{}",
        message(&app)
    );
    assert_eq!(app.diff_files.len(), 2);
}

#[test]
fn load_invalid_json_sets_error() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, "{ not json");
    app.load_guide(path);
    assert!(!app.guide_loaded());
    assert_eq!(app.guide_status_text().as_deref(), Some("assisted error"));
    assert!(
        message(&app).starts_with("assisted review: "),
        "{}",
        message(&app)
    );
}

#[test]
fn reload_keeps_previous_guide_on_parse_error() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &two_chunks());
    app.load_guide(path.clone());
    write(&path, &two_chunks()[..20]);
    app.reload_guide();
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted · not in a chunk · 0/2 approved")
    );
    assert!(
        message(&app).starts_with("assisted review: reload failed: "),
        "{}",
        message(&app)
    );
    // The next good write loads.
    write(&path, &guide_json(&[chunk("C1", "src/a.rs", "let x = 1;")]));
    app.reload_guide();
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted · not in a chunk · 0/2 approved")
    );
}

#[test]
fn poll_detects_rewritten_file() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &guide_json(&[chunk("C1", "src/a.rs", "let x = 1;")]));
    app.load_guide(path.clone());
    assert!(!app.guide_file_changed());
    assert!(!app.reload_guide_if_changed());
    // Different length, so (mtime, len) differs even within one timestamp tick.
    write(&path, &two_chunks());
    assert!(app.guide_file_changed());
    assert!(app.reload_guide_if_changed());
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted · not in a chunk · 0/2 approved")
    );
    assert!(!app.guide_file_changed());
}

#[test]
fn poll_guide_changes_honours_the_watch_interval() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &guide_json(&[chunk("C1", "src/a.rs", "let x = 1;")]));
    app.load_guide(path.clone());
    app.review_watch_interval = None;
    write(&path, &two_chunks());
    assert!(!app.poll_guide_changes(), "disabled watch must not poll");
    app.review_watch_interval = Some(std::time::Duration::from_millis(1));
    assert!(app.poll_guide_changes());
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted · not in a chunk · 0/2 approved")
    );
}

#[test]
fn reanchor_after_diff_reload_updates_stops() {
    let (mut app, shared) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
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
        Some("assisted · not in a chunk · 0/2 approved · 1 unanchored")
    );
}

#[test]
fn reanchor_keeps_the_cursor_on_its_line() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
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
    let path = dir.path().join("assisted.json");
    write(&path, &two_chunks());
    app.load_guide(path);
    assert!(app.guide.decorations);
    app.run_guide_command("off");
    assert!(!app.guide.decorations);
    assert_eq!(app.guide_status_text().as_deref(), Some("assisted off"));
    assert!(app.guide_loaded(), "off keeps the guide, only hides it");
    app.run_guide_command("on");
    assert!(app.guide.decorations);
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted · not in a chunk · 0/2 approved")
    );
}

#[test]
fn guide_load_and_reload_commands() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &two_chunks());
    app.run_guide_command(&format!("load {}", path.display()));
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted · not in a chunk · 0/2 approved")
    );
    write(&path, &guide_json(&[chunk("C1", "src/a.rs", "let x = 1;")]));
    app.run_guide_command("reload");
    // b's hunk is now outside every chunk: the implicit chunk makes it 2.
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted · not in a chunk · 0/2 approved")
    );
}

#[test]
fn bare_guide_command_toggles_the_panel_not_the_status() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &two_chunks());
    app.load_guide(path);
    assert_eq!(app.input_mode, InputMode::Guide, "opened by the first load");
    app.run_guide_command("");
    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted · not in a chunk · 0/2 approved")
    );
}

#[test]
fn unknown_guide_subcommand_warns() {
    let (mut app, _) = app();
    app.run_guide_command("frobnicate now");
    assert_eq!(message(&app), "unknown :assisted command: frobnicate now");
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
    assert!(!render(&app).contains("assisted"));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &two_chunks());
    app.load_guide(path);
    assert!(
        render(&app).contains("assisted · not in a chunk · 0/2 approved"),
        "{}",
        render(&app)
    );
}

// ---- T4: tour navigation (`>` / `<`), bookmark, status segment, hint line ----

use crate::input::{Action, GuideAction, guide_keys::map_guide_normal_key};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The Guide panel opens on the first load (T7) and takes the keys; the T3-T6 tests navigate the diff,
/// so they close it the way a user does.
fn close_panel(app: &mut App) {
    if app.input_mode == InputMode::Guide {
        crate::handler::handle_key(app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    }
}

fn load_two(app: &mut App) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &two_chunks());
    app.load_guide(path);
    close_panel(app);
    dir
}

/// (file_idx, hunk_idx) when the cursor is on a hunk header.
fn cursor_hunk(app: &App) -> Option<(usize, usize)> {
    match app.line_annotations.get(app.diff_state.cursor_line)? {
        AnnotatedLine::HunkHeader { file_idx, hunk_idx } => Some((*file_idx, *hunk_idx)),
        _ => None,
    }
}

fn key(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::SHIFT)
}

#[test]
fn next_stop_from_top_goes_to_first_stop() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((0, 0)));
    assert_eq!(app.guide.tour_pos, Some(0));
}

#[test]
fn next_stop_crosses_files_in_guide_order() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    // Guide order is b before a, the opposite of diff order.
    write(
        &path,
        &guide_json(&[
            chunk("C1", "src/b.rs", "let y = 1;"),
            chunk("C2", "src/a.rs", "let x = 1;"),
        ]),
    );
    app.load_guide(path);
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((1, 0)));
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((0, 0)));
}

/// `src/long.rs`: a 31-row first hunk (new lines 1–31, line 31 added), then a second hunk at new lines 100–101.
fn two_far_hunks() -> DiffFile {
    let mut first: Vec<DiffLine> = (1..=30)
        .map(|n| line(LineOrigin::Context, "ctx", Some(n), Some(n)))
        .collect();
    first.push(line(LineOrigin::Addition, "first add", None, Some(31)));
    let second = vec![
        line(LineOrigin::Context, "fn later() {", Some(99), Some(100)),
        line(LineOrigin::Addition, "    let z = 2;", None, Some(101)),
    ];
    let hunks = vec![
        DiffHunk {
            header: "@@ -1,30 +1,31 @@".into(),
            lines: first,
            old_start: 1,
            old_count: 30,
            new_start: 1,
            new_count: 31,
        },
        DiffHunk {
            header: "@@ -99,1 +100,2 @@".into(),
            lines: second,
            old_start: 99,
            old_count: 1,
            new_start: 100,
            new_count: 2,
        },
    ];
    let content_hash = DiffFile::compute_content_hash(&hunks);
    DiffFile {
        old_path: None,
        new_path: Some(PathBuf::from("src/long.rs")),
        status: FileStatus::Modified,
        hunks,
        is_binary: false,
        is_too_large: false,
        is_commit_message: false,
        content_hash,
    }
}

/// Approving a chunk whose file stays open (another chunk still has hunks there) lands on the next chunk's hunk
/// header in the same file (T16); going back to the approved hunk, a second `a` unapproves.
#[test]
fn approve_lands_on_the_next_hunk_when_the_file_stays_open() {
    let (mut app, _) = app_with(vec![two_far_hunks()]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(
        &path,
        &guide_json(&[
            r#"{"id":"C1","title":"T C1","ranges":[{"file":"src/long.rs","side":"new","start":31,"end":31}]}"#.to_string(),
            r#"{"id":"C2","title":"T C2","ranges":[{"file":"src/long.rs","side":"new","start":100,"end":101}]}"#.to_string(),
        ]),
    );
    app.load_guide(path);
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((0, 0)));
    app.guide_approve_current_chunk();
    assert_eq!(
        cursor_hunk(&app),
        Some((0, 1)),
        "cursor moves to the next chunk's hunk"
    );
    app.guide_prev_stop();
    assert_eq!(app.guide_current_chunk(), Some(0));
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "unapproved C1");
}

/// D27: under the default `hunk_jump_align = "visible"`, a tour stop lands like a file jump: its chunk header
/// block at the top of the view, so the stop's code is on screen (not pinned to the bottom edge).
#[test]
fn tour_stop_lands_with_its_header_block_at_the_top() {
    // The guide's only chunk is the second hunk, so the stop sits far below the file header (the case
    // `jump_to_file` alone doesn't cover).
    let (mut app, _) = app_with(vec![two_far_hunks()]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(
        &path,
        &guide_json(&[r#"{"id":"C1","title":"T C1","ranges":[{"file":"src/long.rs","side":"new","start":100,"end":101}]}"#.to_string()]),
    );
    app.load_guide(path);
    app.diff_state.viewport_height = 10;
    app.guide_next_stop();
    let cursor = app.diff_state.cursor_line;
    let mut top = cursor;
    while top > 0
        && matches!(
            app.line_annotations.get(top - 1),
            Some(AnnotatedLine::GuideChunkHeader { .. })
        )
    {
        top -= 1;
    }
    assert!(
        top < cursor,
        "the stop has a header block above its hunk header"
    );
    assert_eq!(
        app.diff_state.scroll_offset, top,
        "header block at the top of the view"
    );
}

#[test]
fn prev_stop_at_first_stop_shows_start_message() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    app.guide_next_stop();
    app.guide_prev_stop();
    assert_eq!(message(&app), "start of tour");
    assert_eq!(cursor_hunk(&app), Some((0, 0)), "cursor stays put");
}

#[test]
fn next_stop_at_end_shows_end_of_tour_without_wrapping() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    app.guide_next_stop();
    app.guide_next_stop();
    app.guide_next_stop();
    assert_eq!(message(&app), "end of tour · 0/2 chunks approved");
    assert_eq!(cursor_hunk(&app), Some((1, 0)), "no wrap-around");
    assert_eq!(app.guide.tour_pos, Some(1));
}

#[test]
fn stop_in_filtered_file_is_skipped_with_message() {
    let (mut app, _) = app_with(vec![
        file("src/a.rs", "    let x = 1;"),
        file("src/b.rs", "    let y = 1;"),
        file("src/c.rs", "    let z = 1;"),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(
        &path,
        &guide_json(&[
            chunk("C1", "src/a.rs", "let x = 1;"),
            chunk("C2", "src/b.rs", "let y = 1;"),
            chunk("C3", "src/c.rs", "let z = 1;"),
        ]),
    );
    app.load_guide(path);
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((0, 0)));
    app.begin_file_tree_prompt(FileTreePrompt::Exclude);
    app.file_tree_prompt_insert_str("src/b");
    app.commit_file_tree_prompt();
    assert!(!app.file_idx_passes_filter(1));
    app.guide_next_stop();
    assert_eq!(
        cursor_hunk(&app),
        Some((2, 0)),
        "lands on the next visible stop"
    );
    assert_eq!(message(&app), "skipped src/b.rs (hidden by a filter)");
    assert_eq!(app.guide.tour_pos, Some(2));
}

#[test]
fn next_stop_in_single_file_view_switches_file() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    app.toggle_single_file_view();
    app.guide_next_stop();
    assert_eq!(app.diff_state.current_file_idx, 1);
    assert_eq!(cursor_hunk(&app), Some((1, 0)));
    app.guide_prev_stop();
    assert_eq!(app.diff_state.current_file_idx, 0);
    assert_eq!(cursor_hunk(&app), Some((0, 0)));
}

// ---- T24: the tour never opens what is collapsed ----

/// `src/long.rs` with two far-apart hunks, C1 on hunk 0 and C2 on hunk 1, plus `extra` top-level JSON members.
fn far_guide(extra: &str) -> String {
    format!(
        r#"{{"assisted_version":1,"chunks":[
          {{"id":"C1","title":"T C1","ranges":[{{"file":"src/long.rs","side":"new","start":31,"end":31}}]}},
          {{"id":"C2","title":"T C2","ranges":[{{"file":"src/long.rs","side":"new","start":100,"end":101}}]}}]{extra}}}"#
    )
}

/// Hunk 1 of `src/long.rs` folded by hand (an `Enter` override, not reviewed).
fn fold_far_hunk(app: &mut App, hunk_idx: usize) {
    let key = app.diff_files[0].hunk_review_key(hunk_idx).unwrap();
    let path = app.diff_files[0].display_path().clone();
    app.hunk_collapse_override.insert((path, key), true);
    app.rebuild_annotations();
}

/// True when the hunk shows no code row.
fn hunk_body_hidden(app: &App, file: usize, hunk: usize) -> bool {
    !app.line_annotations.iter().any(|a| {
        matches!(
            a,
            AnnotatedLine::DiffLine { file_idx, hunk_idx, .. }
                | AnnotatedLine::SideBySideLine { file_idx, hunk_idx, .. }
                if (*file_idx, *hunk_idx) == (file, hunk)
        )
    })
}

/// The user's report of 12-02: `>` takes the cursor to a reviewed hunk's `@@` row and leaves the hunk shut.
#[test]
fn next_stop_keeps_a_reviewed_hunk_collapsed() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    let key = app.diff_files[1].hunk_review_key(0).unwrap();
    let path = app.diff_files[1].display_path().clone();
    app.session
        .get_file_mut(&path)
        .unwrap()
        .reviewed_hunks
        .insert(key);
    app.rebuild_annotations();
    assert!(app.should_collapse_hunk(1, 0));
    app.guide_next_stop();
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((1, 0)), "cursor on the @@ row");
    assert!(app.should_collapse_hunk(1, 0), "still collapsed");
    assert!(app.revealed_reviewed_hunk.is_none(), "nothing was revealed");
    assert!(hunk_body_hidden(&app, 1, 0), "no code row is shown");
    app.guide_prev_stop();
    assert_eq!(cursor_hunk(&app), Some((0, 0)));
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((1, 0)));
    assert!(app.should_collapse_hunk(1, 0), "also going back and forth");
}

/// A hunk folded with `Enter` (not reviewed) stays folded when the tour lands on it.
#[test]
fn next_stop_keeps_a_hand_collapsed_hunk_collapsed() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    let key = app.diff_files[1].hunk_review_key(0).unwrap();
    let path = app.diff_files[1].display_path().clone();
    app.hunk_collapse_override.insert((path, key), true);
    app.rebuild_annotations();
    assert!(app.should_collapse_hunk(1, 0));
    assert!(!app.is_hunk_reviewed(1, 0));
    app.guide_next_stop();
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((1, 0)));
    assert!(app.should_collapse_hunk(1, 0), "still collapsed");
    assert!(app.revealed_reviewed_hunk.is_none());
    assert!(hunk_body_hidden(&app, 1, 0));
    assert!(!app.is_hunk_reviewed(1, 0), "and not reviewed by the jump");
}

/// A stop in a collapsed file lands on the file's header row; the file stays collapsed.
#[test]
fn next_stop_into_a_collapsed_file_lands_on_the_file_header() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    let path = app.diff_files[1].display_path().clone();
    app.session.get_file_mut(&path).unwrap().reviewed = true;
    app.rebuild_annotations();
    assert!(app.should_collapse_file(1));
    app.guide_next_stop();
    app.guide_next_stop();
    assert!(matches!(
        app.line_annotations.get(app.diff_state.cursor_line),
        Some(AnnotatedLine::FileHeader { file_idx: 1 })
    ));
    assert!(app.should_collapse_file(1), "the file stays collapsed");
    assert!(app.revealed_reviewed_file.is_none());
    assert_eq!(app.guide.tour_pos, Some(1), "the bookmark is still set");
}

/// Several stops behind one collapsed file header share a landing row. Each `>` / `<` press must visibly move, so a
/// stop that would land on the row the cursor is already on is passed over, and the bookmark goes past it.
#[test]
fn tour_steps_past_stops_that_land_on_the_cursor_row() {
    let (mut app, _) = app_with(vec![two_far_hunks(), file("src/b.rs", "    let y = 1;")]);
    let c1 = r#"{"id":"C1","title":"T C1","ranges":[{"file":"src/long.rs","side":"new","start":31,"end":31},{"file":"src/long.rs","side":"new","start":100,"end":101}]}"#;
    let _dir = load_json(
        &mut app,
        &guide_json(&[c1.to_string(), chunk("C2", "src/b.rs", "let y = 1;")]),
    );
    let path = app.diff_files[0].display_path().clone();
    app.session.get_file_mut(&path).unwrap().reviewed = true;
    app.rebuild_annotations();
    assert!(app.should_collapse_file(0));
    let on_header = |app: &App| {
        matches!(
            app.line_annotations.get(app.diff_state.cursor_line),
            Some(AnnotatedLine::FileHeader { file_idx: 0 })
        )
    };
    app.guide_next_stop();
    assert!(on_header(&app), "first stop: the file header");
    let header_row = app.diff_state.cursor_line;
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((1, 0)), "next press moves on to C2");
    assert_eq!(app.guide.tour_pos, Some(2));
    app.guide_prev_stop();
    assert!(on_header(&app), "back on the file header, once");
    assert_eq!(app.guide.tour_pos, Some(1));
    app.guide_prev_stop();
    assert_eq!(message(&app), "start of tour");
    assert_eq!(app.diff_state.cursor_line, header_row, "cursor unchanged");
    assert_eq!(
        app.guide.tour_pos,
        Some(0),
        "the bookmark went past the skipped stop"
    );
    // And at the other end: past the last stop behind the header nothing follows.
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((1, 0)));
    app.guide_next_stop();
    assert_eq!(message(&app), "end of tour \u{b7} 0/2 chunks approved");
}

/// `a` moves to the next chunk like `>`: a collapsed stop there stays collapsed.
#[test]
fn approve_moving_to_a_collapsed_stop_keeps_it_collapsed() {
    let (mut app, _) = app_with(vec![two_far_hunks()]);
    let _dir = load_json(&mut app, &far_guide(""));
    fold_far_hunk(&mut app, 1);
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((0, 0)));
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "approved C1 \u{b7} now at C2");
    assert_eq!(cursor_hunk(&app), Some((0, 1)), "cursor on C2's @@ row");
    assert!(app.should_collapse_hunk(0, 1), "C2 stays collapsed");
    assert!(app.revealed_reviewed_hunk.is_none());
    assert!(hunk_body_hidden(&app, 0, 1));
}

/// `Enter` on a chunk in the Overview panel lands on its stop without opening it.
#[test]
fn panel_enter_on_a_chunk_keeps_collapsed_hunks() {
    let (mut app, _) = app_with(vec![two_far_hunks()]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &far_guide(""));
    app.load_guide(path);
    assert_eq!(app.input_mode, InputMode::Guide, "the panel is open");
    fold_far_hunk(&mut app, 1);
    select(&mut app, PanelTarget::Chunk(1));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(cursor_hunk(&app), Some((0, 1)), "cursor on the @@ row");
    assert!(app.should_collapse_hunk(0, 1), "still collapsed");
    assert!(app.revealed_reviewed_hunk.is_none());
    assert!(hunk_body_hidden(&app, 0, 1));
    assert_eq!(app.guide.tour_pos, Some(1));
}

/// `f` / `F` and `Enter` on a finding go to a line, so they open the hunk that holds it.
#[test]
fn finding_jump_still_opens_a_collapsed_hunk() {
    let finding = r#","findings":[{"id":"F1","level":"attention","category":"bug","title":"T","failure_scenario":"S","file":"src/long.rs","side":"new","line":101,"source":"judge"}]"#;
    let cursor_on_101 = |app: &App| {
        matches!(
            app.line_annotations.get(app.diff_state.cursor_line),
            Some(AnnotatedLine::DiffLine {
                file_idx: 0,
                new_lineno: Some(101),
                ..
            }) | Some(AnnotatedLine::SideBySideLine {
                file_idx: 0,
                new_lineno: Some(101),
                ..
            })
        )
    };
    // `f`
    let (mut app, _) = app_with(vec![two_far_hunks()]);
    let _dir = load_json(&mut app, &far_guide(finding));
    fold_far_hunk(&mut app, 1);
    assert!(hunk_body_hidden(&app, 0, 1));
    press(&mut app, KeyCode::Char('f'));
    assert!(!app.should_collapse_hunk(0, 1), "f opens the hunk");
    assert!(cursor_on_101(&app), "and lands on the line");
    // `Enter` on the finding in the panel
    let (mut app, _) = app_with(vec![two_far_hunks()]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &far_guide(finding));
    app.load_guide(path);
    fold_far_hunk(&mut app, 1);
    app.guide.panel_expanded = vec![PanelSection::Findings];
    select(&mut app, PanelTarget::Finding(0));
    press(&mut app, KeyCode::Enter);
    assert!(!app.should_collapse_hunk(0, 1), "Enter opens the hunk");
    assert!(cursor_on_101(&app));
}

/// Help rows: the text never touches its label, however wide the label is (user report 12-02: "Not looked atfiles").
/// Checked at width 40, the narrowest the panel is tested at, for every `Row` of the help copy.
#[test]
fn help_row_text_starts_after_its_label() {
    use crate::app::guide::{HELP_COPY, HelpLine};
    let mut app = three_file_app();
    let _dir = load_value(&mut app, rich_guide());
    app.guide.panel_expanded = vec![PanelSection::Help];
    for width in [40, 60, 100] {
        let rows = row_texts(&app, width);
        for line in HELP_COPY {
            let HelpLine::Row(label, text, _) = line else {
                continue;
            };
            if label.is_empty() {
                continue;
            }
            let label = label.replace("<leader>", &app.leader_key.to_string());
            let first_word = text.split_whitespace().next().unwrap();
            let found = rows.iter().any(|r| {
                r.strip_prefix(&format!("  {label}")).is_some_and(|rest| {
                    rest.starts_with(' ') && rest.trim_start().starts_with(first_word)
                })
            });
            assert!(
                found,
                "width {width}: no row for {label:?} with a gap before {first_word:?}"
            );
        }
    }
}

#[test]
fn guide_keys_unbound_without_guide() {
    let (mut app, _) = app();
    assert_eq!(map_guide_normal_key(&app, key('>')), None);
    assert_eq!(map_guide_normal_key(&app, key('<')), None);
    let _dir = load_two(&mut app);
    assert_eq!(
        map_guide_normal_key(&app, key('>')),
        Some(Action::Guide(GuideAction::NextStop))
    );
    assert_eq!(
        map_guide_normal_key(&app, key('<')),
        Some(Action::Guide(GuideAction::PrevStop))
    );
    assert_eq!(map_guide_normal_key(&app, key('x')), None);
}

#[test]
fn status_shows_chunk_stop_and_risk() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(
        &path,
        r#"{"assisted_version":1,"chunks":[
          {"id":"C1","title":"T","risk":{"level":"high","source":"judge"},
           "ranges":[{"file":"src/a.rs","side":"new","start":2,"end":2,"anchor_text":"let x = 1;"}]},
          {"id":"C2","title":"U",
           "ranges":[{"file":"src/b.rs","side":"new","start":2,"end":2,"anchor_text":"let y = 1;"}]}]}"#,
    );
    app.load_guide(path);
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted · not in a chunk · 0/2 approved")
    );
    app.guide_next_stop();
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted C1 1/1 · H · 0/2 approved")
    );
    app.guide_next_stop();
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted C2 1/1 · ? · 0/2 approved")
    );
    assert_eq!(app.guide_current_chunk(), Some(1));
}

#[test]
fn status_names_implicit_chunk_with_dash() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &guide_json(&[chunk("C1", "src/a.rs", "let x = 1;")]));
    app.load_guide(path);
    app.guide_next_stop();
    app.guide_next_stop();
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted — 1/1 · ? · 0/2 approved")
    );
}

#[test]
fn next_stop_from_a_stop_under_cursor_goes_to_the_following_stop() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    // No bookmark yet, but the cursor sits on the first stop.
    let header = app.hunk_header_line(0, 0).unwrap();
    app.move_cursor_to_annotation(header);
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((1, 0)));
}

#[test]
fn next_stop_after_manual_scroll_continues_from_bookmark() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    app.guide_next_stop();
    app.guide_next_stop();
    app.move_cursor_to_annotation(0); // a's file header: not a stop
    assert_eq!(cursor_hunk(&app), None);
    app.guide_next_stop();
    assert_eq!(
        message(&app),
        "end of tour · 0/2 chunks approved",
        "continues after the bookmark, does not restart"
    );
    app.guide_prev_stop();
    assert_eq!(
        cursor_hunk(&app),
        Some((0, 0)),
        "`<` mirrors from the bookmark"
    );
}

#[test]
fn hint_line_shows_next_stop_only_with_guide() {
    use ratatui::{Terminal, backend::TestBackend};
    let (mut app, _) = app();
    let render = |app: &App| -> String {
        let mut terminal = Terminal::new(TestBackend::new(200, 1)).unwrap();
        terminal
            .draw(|f| crate::ui::status_bar::render_status_bar(f, app, f.area()))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect()
    };
    app.message = None;
    assert!(!render(&app).contains("> next stop"));
    let _dir = load_two(&mut app);
    app.message = None;
    assert!(render(&app).contains("> next stop"), "{}", render(&app));
}

#[test]
fn failed_guide_load_keeps_current_guide() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    let before_path = app.guide.path.clone();
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("bad.json");
    write(&bad, "{ not json");
    app.load_guide(bad);
    assert!(
        app.guide_loaded(),
        "the previous guide survives a failed load"
    );
    assert_eq!(app.guide.path, before_path, "and so does its watched path");
    assert!(
        message(&app).starts_with("assisted review: "),
        "{}",
        message(&app)
    );
    app.load_guide(dir.path().join("missing.json"));
    assert!(app.guide_loaded());
    assert!(
        app.guide_status_text().unwrap().contains("0/2 approved"),
        "{:?}",
        app.guide_status_text()
    );
}

// ---- T5: approve (`a`), D26 ----

fn reviewed_keys(app: &App, file_idx: usize) -> usize {
    let path = app.diff_files[file_idx].display_path();
    app.session.files.get(path).unwrap().reviewed_hunks.len()
}

fn file_reviewed(app: &App, file_idx: usize) -> bool {
    app.session
        .is_file_reviewed(app.diff_files[file_idx].display_path())
}

/// Three files; C1 spans a and b, C2 is c.
fn three_files() -> (App, tempfile::TempDir) {
    let (mut app, _) = app_with(vec![
        file("src/a.rs", "    let x = 1;"),
        file("src/b.rs", "    let y = 1;"),
        file("src/c.rs", "    let z = 1;"),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    let c1 = r#"{"id":"C1","title":"T","ranges":[
        {"file":"src/a.rs","side":"new","start":2,"end":2,"anchor_text":"let x = 1;"},
        {"file":"src/b.rs","side":"new","start":2,"end":2,"anchor_text":"let y = 1;"}]}"#;
    write(
        &path,
        &guide_json(&[c1.to_string(), chunk("C2", "src/c.rs", "let z = 1;")]),
    );
    app.load_guide(path);
    close_panel(&mut app);
    (app, dir)
}

#[test]
fn approve_marks_every_stop_across_files() {
    let (mut app, _dir) = three_files();
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    assert_eq!(reviewed_keys(&app, 0), 1);
    assert_eq!(reviewed_keys(&app, 1), 1);
    assert_eq!(reviewed_keys(&app, 2), 0);
    assert!(app.dirty);
    assert_eq!(app.session.reviewed_count(), 2);
}

#[test]
fn approve_again_unapproves() {
    let (mut app, _dir) = three_files();
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    // The cursor moved on to C2; `<` goes back to C1's reviewed (collapsed) hunk.
    app.guide_prev_stop();
    assert_eq!(app.guide_current_chunk(), Some(0));
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "unapproved C1");
    assert_eq!(reviewed_keys(&app, 0), 0);
    assert_eq!(reviewed_keys(&app, 1), 0);
    assert!(!file_reviewed(&app, 0));
}

#[test]
fn approve_partly_reviewed_chunk_approves_the_rest() {
    let (mut app, _dir) = three_files();
    let key = app.diff_files[0].hunk_review_key(0).unwrap();
    let path = app.diff_files[0].display_path().clone();
    app.session
        .get_file_mut(&path)
        .unwrap()
        .reviewed_hunks
        .insert(key);
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    assert_eq!(reviewed_keys(&app, 0), 1, "idempotent insert");
    assert_eq!(reviewed_keys(&app, 1), 1);
    assert!(
        message(&app).starts_with("approved C1"),
        "{}",
        message(&app)
    );
}

#[test]
fn approve_names_the_chunk_it_moves_to() {
    let (mut app, _dir) = three_files();
    app.guide_next_stop();
    assert!(cursor_hunk(&app).is_some());
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "approved C1 · now at C2");
    assert_eq!(app.guide.tour_pos, Some(2));
    assert_eq!(app.diff_state.current_file_idx, 2);
}

#[test]
fn approve_names_earlier_open_chunk_then_tour_complete() {
    let (mut app, _dir) = three_files();
    app.guide_next_stop();
    app.guide_next_stop();
    app.guide_next_stop(); // C2
    assert_eq!(app.guide_current_chunk(), Some(1));
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "approved C2 · C1 still open (<)");
    app.guide_prev_stop();
    app.guide_prev_stop();
    app.guide_approve_current_chunk();
    assert_eq!(app.guide_current_chunk(), Some(0));
    assert_eq!(message(&app), "approved C1 · tour complete");
}

/// Three files, one chunk each (C1 a, C2 b, C3 c).
fn three_chunks() -> (App, tempfile::TempDir) {
    let (mut app, _) = app_with(vec![
        file("src/a.rs", "    let x = 1;"),
        file("src/b.rs", "    let y = 1;"),
        file("src/c.rs", "    let z = 1;"),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(
        &path,
        &guide_json(&[
            chunk("C1", "src/a.rs", "let x = 1;"),
            chunk("C2", "src/b.rs", "let y = 1;"),
            chunk("C3", "src/c.rs", "let z = 1;"),
        ]),
    );
    app.load_guide(path);
    close_panel(&mut app);
    (app, dir)
}

/// T16: `a` lands on the next unapproved chunk like `Enter` on it in the Overview panel: its first unreviewed
/// stop, with the tour bookmark set.
#[test]
fn approve_moves_to_the_next_unapproved_chunk() {
    let (mut app, _dir) = three_files();
    app.guide_next_stop();
    assert_eq!(app.guide_current_chunk(), Some(0));
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "approved C1 \u{b7} now at C2");
    assert_eq!(app.guide_current_chunk(), Some(1));
    assert_eq!(app.diff_state.current_file_idx, 2);
    assert_eq!(cursor_hunk(&app), Some((2, 0)));
    assert_eq!(app.guide.tour_pos, Some(2), "C2's stop is the third stop");
}

#[test]
fn approve_skips_chunks_already_approved() {
    let (mut app, _dir) = three_chunks();
    app.guide_next_stop();
    app.guide_next_stop(); // C2
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "approved C2 \u{b7} now at C3");
    app.guide_prev_stop();
    app.guide_prev_stop();
    assert_eq!(app.guide_current_chunk(), Some(0));
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "approved C1 \u{b7} now at C3");
    assert_eq!(app.guide_current_chunk(), Some(2));
    assert_eq!(app.diff_state.current_file_idx, 2);
}

#[test]
fn approve_of_the_last_open_chunk_keeps_the_cursor() {
    let (mut app, _dir) = three_files();
    app.guide_next_stop();
    app.guide_next_stop();
    app.guide_next_stop(); // C2, the last chunk of the tour
    let (chunk, file, pos) = (
        app.guide_current_chunk(),
        app.diff_state.current_file_idx,
        app.guide.tour_pos,
    );
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "approved C2 \u{b7} C1 still open (<)");
    // Collapsing reviewed hunks shifts line numbers; the cursor stays on its chunk and file.
    assert_eq!(app.guide_current_chunk(), chunk);
    assert_eq!(app.diff_state.current_file_idx, file);
    assert_eq!(app.guide.tour_pos, pos);
    app.guide_prev_stop();
    app.guide_prev_stop();
    let (chunk, file, pos) = (
        app.guide_current_chunk(),
        app.diff_state.current_file_idx,
        app.guide.tour_pos,
    );
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "approved C1 \u{b7} tour complete");
    // Collapsing reviewed hunks shifts line numbers; the cursor stays on its chunk and file.
    assert_eq!(app.guide_current_chunk(), chunk);
    assert_eq!(app.diff_state.current_file_idx, file);
    assert_eq!(app.guide.tour_pos, pos);
}

#[test]
fn unapprove_keeps_the_cursor() {
    let (mut app, _dir) = three_files();
    app.guide_next_stop();
    app.guide_approve_current_chunk(); // lands on C2
    app.guide_prev_stop(); // back in C1, whose files are collapsed: the cursor is on b's file header
    assert_eq!(app.guide_current_chunk(), Some(0));
    let (file, pos) = (app.diff_state.current_file_idx, app.guide.tour_pos);
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "unapproved C1");
    // Line numbers shift as the hunk re-collapses; the cursor stays on its chunk and file.
    assert_eq!(app.guide_current_chunk(), Some(0));
    assert_eq!(app.diff_state.current_file_idx, file);
    assert_eq!(app.guide.tour_pos, pos);
}

/// One file with two hunks (lines 2 and 22), one chunk each.
fn two_hunk_app() -> (App, tempfile::TempDir) {
    let mut f = file("src/m.rs", "    let x = 1;");
    f.hunks.push(DiffHunk {
        header: "@@ -20,1 +21,2 @@".to_string(),
        lines: vec![
            line(LineOrigin::Context, "fn other() {", Some(20), Some(21)),
            line(LineOrigin::Addition, "    let w = 2;", None, Some(22)),
        ],
        old_start: 20,
        old_count: 1,
        new_start: 21,
        new_count: 2,
    });
    f.content_hash = DiffFile::compute_content_hash(&f.hunks);
    let (mut app, _) = app_with(vec![f]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    let c2 = r#"{"id":"C2","title":"U","ranges":[
        {"file":"src/m.rs","side":"new","start":22,"end":22,"anchor_text":"let w = 2;"}]}"#;
    write(
        &path,
        &guide_json(&[chunk("C1", "src/m.rs", "let x = 1;"), c2.to_string()]),
    );
    app.load_guide(path);
    (app, dir)
}

#[test]
fn approve_completing_a_file_marks_it_reviewed() {
    let (mut app, _dir) = two_hunk_app();
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    assert!(!file_reviewed(&app, 0), "hunk 1 is still open");
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    assert!(file_reviewed(&app, 0));
    assert_eq!(app.session.reviewed_count(), 1);
}

#[test]
fn unapprove_clears_file_reviewed() {
    let (mut app, _dir) = two_hunk_app();
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    assert!(file_reviewed(&app, 0));
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "unapproved C2");
    assert!(!file_reviewed(&app, 0));
    assert_eq!(reviewed_keys(&app, 0), 1, "C1's hunk stays reviewed");
}

#[test]
fn approve_file_stop_marks_file_reviewed() {
    // A file without hunks (binary, mode change) is a whole-file stop.
    let mut b = file("src/b.rs", "");
    b.hunks.clear();
    b.content_hash = DiffFile::compute_content_hash(&b.hunks);
    let (mut app, _) = app_with(vec![file("src/a.rs", "    let x = 1;"), b]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(
        &path,
        r#"{"assisted_version":1,"chunks":[{"id":"C1","title":"T","ranges":[{"file":"src/b.rs"}]}]}"#,
    );
    app.load_guide(path);
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    assert!(file_reviewed(&app, 1), "{}", message(&app));
    assert_eq!(reviewed_keys(&app, 1), 0, "no hunk keys for a file stop");
    assert!(
        app.guide_status_text().unwrap().contains("1/2 approved"),
        "{:?}",
        app.guide_status_text()
    );
}

#[test]
fn approve_outside_chunk_warns() {
    let (mut app, _dir) = three_files();
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "not in a chunk");
    assert_eq!(app.session.reviewed_count(), 0);
}

#[test]
fn shared_hunk_counts_for_both_chunks() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(
        &path,
        &guide_json(&[
            chunk("C1", "src/a.rs", "let x = 1;"),
            chunk("C2", "src/a.rs", "let x = 1;"),
        ]),
    );
    app.load_guide(path);
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    assert!(
        app.guide_status_text().unwrap().contains("2/3 approved"),
        "{:?}",
        app.guide_status_text()
    );
}

#[test]
fn status_counts_approved_chunks() {
    let (mut app, _dir) = three_files();
    app.guide_next_stop();
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted C1 1/2 · ? · 0/2 approved")
    );
    app.guide_approve_current_chunk(); // moves on to C2
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("assisted C2 1/1 · ? · 1/2 approved")
    );
}

#[test]
fn approve_key_maps_only_with_guide() {
    let (mut app, _) = app();
    assert_eq!(map_guide_normal_key(&app, key('a')), None);
    let _dir = load_two(&mut app);
    assert_eq!(
        map_guide_normal_key(&app, key('a')),
        Some(Action::Guide(GuideAction::Approve))
    );
}

fn status_line(app: &App) -> String {
    use ratatui::{Terminal, backend::TestBackend};
    let mut terminal = Terminal::new(TestBackend::new(200, 1)).unwrap();
    terminal
        .draw(|f| crate::ui::status_bar::render_status_bar(f, app, f.area()))
        .unwrap();
    terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|c| c.symbol())
        .collect()
}

#[test]
fn hint_line_adds_approve() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    app.message = None;
    assert!(
        status_line(&app).contains("> next stop \u{b7} a approve"),
        "{}",
        status_line(&app)
    );
}

#[test]
fn guide_keys_inactive_when_guide_off() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    app.run_guide_command("off");
    assert_eq!(map_guide_normal_key(&app, key('>')), None);
    assert_eq!(map_guide_normal_key(&app, key('a')), None);
    app.run_guide_command("on");
    assert!(map_guide_normal_key(&app, key('>')).is_some());
}

#[test]
fn hint_has_no_guide_prefix_when_guide_off() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    app.run_guide_command("off");
    app.message = None;
    assert!(
        !status_line(&app).contains("> next stop"),
        "{}",
        status_line(&app)
    );
}

// ---- T6: chunk header rows ----

fn rich_chunk(id: &str, title: &str, path: &str, anchor_text: &str, extra: &str) -> String {
    format!(
        r#"{{"id":"{id}","title":"{title}","ranges":[{{"file":"{path}","side":"new","start":2,"end":2,"anchor_text":"{anchor_text}"}}]{extra}}}"#
    )
}

const RISK_H: &str = r#","risk":{"level":"high","source":"judge","reasons":["r"]}"#;
const LONG_RATIONALE: &str = r#","rationale_source":"author","rationale":"This change moves the batch commit into one transaction so that a failure in the middle of the batch cannot leave the store half written, and it also renames the helper that used to do this job in two separate steps which callers will notice."#;

fn guide_app(files: Vec<DiffFile>, chunks: &[String]) -> (App, tempfile::TempDir) {
    let (mut app, _) = app_with(files);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &guide_json(chunks));
    app.load_guide(path);
    close_panel(&mut app);
    (app, dir)
}

fn texts(rows: &[GuideHeaderRow]) -> Vec<String> {
    rows.iter().map(|r| r.text.clone()).collect()
}

#[test]
fn first_stop_rows_include_rationale_up_to_three_lines() {
    let extra = format!("{RISK_H}{}\"", LONG_RATIONALE.trim_end_matches('"'));
    let (app, _d) = guide_app(
        vec![file("src/a.rs", "    let x = 1;")],
        &[rich_chunk("C1", "Batch", "src/a.rs", "let x = 1;", &extra)],
    );
    let rows = app.guide_header_rows(0, 0, 50);
    assert_eq!(rows[0].text, "┄ C1 · Batch · priority H (assistant) · 1/1");
    assert!(rows[0].is_title);
    assert_eq!(rows[0].risk, Some(crate::guide::model::Level::High));
    assert_eq!(rows.len(), 4, "{rows:?}");
    assert!(rows[1].text.contains("author: "), "{rows:?}");
    assert!(rows[3].text.ends_with('…'), "{rows:?}");
    assert!(rows[1..].iter().all(|r| !r.is_title));
}

#[test]
fn later_stop_has_title_row_only() {
    let (mut f,) = (file("src/m.rs", "    let x = 1;"),);
    f.hunks.push(DiffHunk {
        header: "@@ -20,1 +21,2 @@".to_string(),
        lines: vec![
            line(LineOrigin::Context, "fn other() {", Some(20), Some(21)),
            line(LineOrigin::Addition, "    let w = 2;", None, Some(22)),
        ],
        old_start: 20,
        old_count: 1,
        new_start: 21,
        new_count: 2,
    });
    f.content_hash = DiffFile::compute_content_hash(&f.hunks);
    let both = r#","rationale":"why","rationale_source":"judge","ranges":[]"#;
    let _ = both;
    let c1 = r#"{"id":"C1","title":"Two","rationale":"why","rationale_source":"judge","ranges":[
        {"file":"src/m.rs","side":"new","start":2,"end":2,"anchor_text":"let x = 1;"},
        {"file":"src/m.rs","side":"new","start":22,"end":22,"anchor_text":"let w = 2;"}]}"#;
    let (app, _d) = guide_app(vec![f], &[c1.to_string()]);
    let first = app.guide_header_rows(0, 0, 60);
    assert_eq!(first.len(), 2, "{first:?}");
    assert!(first[0].text.ends_with("· 1/2"), "{first:?}");
    assert_eq!(first[1].text, "  assistant: why");
    let later = app.guide_header_rows(0, 1, 60);
    assert_eq!(later.len(), 1, "{later:?}");
    assert!(later[0].text.ends_with("· 2/2"), "{later:?}");
}

#[test]
fn reviewed_hunk_shows_title_with_check_only() {
    let extra = format!("{RISK_H},\"rationale\":\"why\",\"rationale_source\":\"author\"");
    let (mut app, _d) = guide_app(
        vec![file("src/a.rs", "    let x = 1;")],
        &[rich_chunk("C1", "Batch", "src/a.rs", "let x = 1;", &extra)],
    );
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    let rows = app.guide_header_rows(0, 0, 60);
    assert_eq!(
        texts(&rows),
        vec!["┄ ✓ C1 · Batch · priority H (assistant) · 1/1"]
    );
}

#[test]
fn shared_hunk_title_names_other_chunks() {
    let (app, _d) = guide_app(
        vec![file("src/a.rs", "    let x = 1;")],
        &[
            rich_chunk("C1", "One", "src/a.rs", "let x = 1;", ""),
            rich_chunk("C3", "Three", "src/a.rs", "let x = 1;", ""),
        ],
    );
    let rows = app.guide_header_rows(0, 0, 80);
    assert_eq!(rows[0].text, "┄ C1 · One · priority ? · 1/1 · also C3");
}

#[test]
fn implicit_chunk_header_uses_dash_and_title() {
    let (app, _d) = guide_app(
        vec![
            file("src/a.rs", "    let x = 1;"),
            file("src/b.rs", "    let y = 1;"),
        ],
        &[rich_chunk("C1", "One", "src/a.rs", "let x = 1;", "")],
    );
    let rows = app.guide_header_rows(1, 0, 80);
    assert_eq!(rows[0].text, "┄ — · Not in any chunk · priority ? · 1/1");
}

#[test]
fn no_rows_when_decorations_off() {
    let (mut app, _d) = guide_app(
        vec![file("src/a.rs", "    let x = 1;")],
        &[rich_chunk("C1", "One", "src/a.rs", "let x = 1;", "")],
    );
    assert!(!app.guide_header_rows(0, 0, 60).is_empty());
    app.run_guide_command("off");
    assert!(app.guide_header_rows(0, 0, 60).is_empty());
    assert!(
        !app.line_annotations
            .iter()
            .any(|a| matches!(a, AnnotatedLine::GuideChunkHeader { .. }))
    );
    app.run_guide_command("on");
    assert!(
        app.line_annotations
            .iter()
            .any(|a| matches!(a, AnnotatedLine::GuideChunkHeader { .. }))
    );
}

#[test]
fn rows_never_start_with_sniffed_prefixes() {
    let extra = r#","rationale":"@@ ═══ ╭ looks like an overlay row"#;
    let extra = format!("{extra}\"");
    let (app, _d) = guide_app(
        vec![file("src/a.rs", "    let x = 1;")],
        &[rich_chunk(
            "C1",
            "@@ ═══ ╭",
            "src/a.rs",
            "let x = 1;",
            &extra,
        )],
    );
    for w in [20, 40, 80] {
        for r in app.guide_header_rows(0, 0, w) {
            let full = format!("  {}", r.text);
            for p in ["@@", "═══ ", "    ╭", "    ├", "    │", "    ╰"] {
                assert!(!full.starts_with(p) && !r.text.starts_with(p), "{full:?}");
            }
        }
    }
}

#[test]
fn header_rows_truncate_at_width_40_without_panic() {
    use unicode_width::UnicodeWidthStr;
    let title = "変更のタイトルがとても長い場合でも一行に収まる必要があります変更";
    let extra = format!(
        "{RISK_H},\"rationale\":\"{title}{title}{title}{title}\",\"rationale_source\":\"judge\""
    );
    let (app, _d) = guide_app(
        vec![file("src/a.rs", "    let x = 1;")],
        &[rich_chunk("C1", title, "src/a.rs", "let x = 1;", &extra)],
    );
    for w in [0, 1, 2, 3, 5, 10, 40] {
        let rows = app.guide_header_rows(0, 0, w);
        if w == 0 {
            continue;
        }
        assert!(rows.len() <= 4, "{rows:?}");
        for r in &rows {
            assert!(r.text.width() + 2 <= w.max(3), "w={w} {:?}", r.text);
        }
    }
    let rows = app.guide_header_rows(0, 0, 40);
    assert!(rows[0].text.contains('…'), "{rows:?}");
    assert!(rows[0].text.ends_with("· 1/1"), "{rows:?}");
}

/// Draw the whole UI in `mode` at 140x60 and return the text of every row.
fn draw_rows(app: &mut App, mode: DiffViewMode) -> Vec<String> {
    use ratatui::{Terminal, backend::TestBackend};
    app.diff_view_mode = mode;
    app.rebuild_annotations();
    let (w, h) = (140u16, 60u16);
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal
        .draw(|frame| crate::ui::render(frame, app))
        .unwrap();
    let buf = terminal.backend().buffer().clone();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol().to_string()).collect())
        .collect()
}

fn parity_app() -> (App, tempfile::TempDir) {
    let extra = format!("{RISK_H}{}\"", LONG_RATIONALE.trim_end_matches('"'));
    guide_app(
        vec![
            file("src/a.rs", "    let x = 1;"),
            file("src/b.rs", "    let y = 1;"),
        ],
        &[
            rich_chunk("C1", "Batch", "src/a.rs", "let x = 1;", &extra),
            rich_chunk("C2", "Other", "src/b.rs", "let y = 1;", ""),
        ],
    )
}

fn assert_annotation_rows_match_rendered(mode: DiffViewMode) {
    let (mut app, _d) = parity_app();
    let drawn = draw_rows(&mut app, mode);
    let expected: Vec<String> = app
        .line_annotations
        .iter()
        .filter_map(|a| match a {
            AnnotatedLine::GuideChunkHeader {
                file_idx,
                hunk_idx,
                row,
            } => Some(
                app.guide_header_rows(*file_idx, *hunk_idx, app.diff_state.viewport_width)[*row]
                    .text
                    .clone(),
            ),
            _ => None,
        })
        .collect();
    assert!(expected.len() >= 5, "{expected:?}");
    let mut pos = 0;
    for want in expected.iter().map(|t| t.trim()) {
        let found = drawn[pos..].iter().position(|r| r.contains(want));
        let Some(found) = found else {
            panic!("row {want:?} not drawn in order after {pos}: {drawn:#?}");
        };
        pos += found + 1;
    }
    let titles = expected.iter().filter(|t| t.starts_with('┄')).count();
    assert_eq!(drawn.iter().filter(|r| r.contains("┄ ")).count(), titles);
    for (i, a) in app.line_annotations.iter().enumerate() {
        if matches!(a, AnnotatedLine::GuideChunkHeader { .. }) {
            assert_eq!(crate::ui::row_height::annotation_row_height(&app, i), 1);
        }
    }
    let total: usize = app
        .diff_files
        .iter()
        .enumerate()
        .map(|(i, f)| app.effective_file_height(i, f))
        .sum();
    assert_eq!(total, app.line_annotations.len());
}

#[test]
fn annotation_rows_match_rendered_rows_unified() {
    assert_annotation_rows_match_rendered(DiffViewMode::Unified);
}

#[test]
fn annotation_rows_match_rendered_rows_side_by_side() {
    assert_annotation_rows_match_rendered(DiffViewMode::SideBySide);
}

// ---- T7: the Guide panel ----

fn press(app: &mut App, code: KeyCode) {
    crate::handler::handle_key(app, KeyEvent::new(code, KeyModifiers::NONE));
}

fn press_ctrl(app: &mut App, c: char) {
    crate::handler::handle_key(app, KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
}

fn range(path: &str, anchor_text: &str) -> serde_json::Value {
    serde_json::json!({"file": path, "side": "new", "start": 2, "end": 2, "anchor_text": anchor_text})
}

fn three_file_app() -> App {
    app_with(vec![
        file("src/a.rs", "    let x = 1;"),
        file("src/b.rs", "    let y = 1;"),
        file("src/c.rs", "    let z = 1;"),
    ])
    .0
}

/// Load `value` as the guide of `app` (the panel opens: first load).
fn load_value(app: &mut App, value: serde_json::Value) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &value.to_string());
    app.load_guide(path);
    dir
}

/// A guide with everything the panel can show. C1 (3 stops, high risk by the judge) and C2 (1 stop).
fn rich_guide() -> serde_json::Value {
    serde_json::json!({
        "assisted_version": 1,
        "producer": {"name": "judge", "model": "claude-sonnet-5-5",
                     "created_at": "2026-01-02T13:40:12Z", "duration_s": 74},
        "task": "Batch-insert records in one transaction",
        "summary": "Service wraps writes in one transaction.",
        "touches": ["dependency manifest"],
        "checks": [
            {"name": "cargo test -p store", "result": "pass", "detail": "212 passed"},
            {"name": "clippy", "result": "fail"},
            {"name": "e2e", "result": "not_run"}
        ],
        "judge_limits": ["did not run tests", "did not read generated code"],
        "claims": ["All writes are atomic"],
        "walkthrough": "First line\nSecond line",
        "walkthrough_source": "author",
        "chunks": [
            {"id": "C1", "title": "Transactional batch", "risk": {"level": "high", "source": "judge"},
             "ranges": [range("src/a.rs", "let x = 1;"), range("src/b.rs", "let y = 1;"),
                        range("src/c.rs", "let z = 1;")]},
            {"id": "C2", "title": "Processor delegates", "risk": {"level": "medium", "source": "judge"},
             "ranges": [range("src/a.rs", "let x = 1;")]}
        ],
        "findings": [
            {"id": "F1", "level": "attention", "title": "Possible panic", "file": "src/b.rs",
             "line": 2, "chunk": "C1", "failure_scenario": "Partial payload panics"},
            {"id": "F2", "level": "review", "title": "Worth a look", "file": "src/c.rs",
             "line": 2, "chunk": "C1", "body": "Body text"},
            {"id": "F3", "level": "checked", "title": "Fine", "file": "src/a.rs", "line": 2}
        ]
    })
}

fn rich_app() -> (App, tempfile::TempDir) {
    let mut app = three_file_app();
    let dir = load_value(&mut app, rich_guide());
    (app, dir)
}

fn row_texts(app: &App, width: usize) -> Vec<String> {
    app.guide_panel_rows(width)
        .into_iter()
        .map(|r| r.text)
        .collect()
}

fn pos_of(rows: &[String], needle: &str) -> usize {
    rows.iter()
        .position(|r| r.contains(needle))
        .unwrap_or_else(|| panic!("no row contains {needle:?}: {rows:#?}"))
}

#[test]
fn panel_rows_show_task_summary_and_tour_in_order() {
    let (app, _dir) = rich_app();
    let rows = row_texts(&app, 100);
    let task = pos_of(&rows, "Task");
    let summary = pos_of(&rows, "Summary");
    let touches = pos_of(&rows, "Touches");
    let checks = pos_of(&rows, "Checks");
    let limits = pos_of(
        &rows,
        "The assistant did not look at: did not run tests \u{b7} did not read generated code",
    );
    let tour = pos_of(&rows, "Tour");
    let c1 = pos_of(&rows, "C1");
    let c2 = pos_of(&rows, "C2");
    assert!(
        task < summary && summary < touches && touches < checks,
        "{rows:#?}"
    );
    assert!(
        checks < limits && limits < tour && tour < c1 && c1 < c2,
        "{rows:#?}"
    );
    assert_eq!(
        rows[limits + 1],
        "",
        "a blank row before the tour: {rows:#?}"
    );
    assert!(rows[task].contains("Batch-insert records in one transaction"));
    assert!(
        rows[checks].contains("\u{2713} cargo test -p store (212 passed)"),
        "{rows:#?}"
    );
    assert!(
        rows.iter().any(|r| r.contains("\u{2717} clippy")),
        "{rows:#?}"
    );
    assert!(rows.iter().any(|r| r.contains("\u{2013} e2e")), "{rows:#?}");
    assert!(
        rows[tour].contains("priority")
            && rows[tour].contains("hunks")
            && rows[tour].contains("findings")
    );
}

#[test]
fn rows_for_absent_data_are_omitted() {
    let mut app = three_file_app();
    let _dir = load_value(
        &mut app,
        serde_json::json!({"assisted_version": 1, "chunks": [
            {"id": "C1", "title": "T", "ranges": [range("src/a.rs", "let x = 1;")]}]}),
    );
    let rows = row_texts(&app, 100);
    for absent in [
        "Task",
        "Summary",
        "Touches",
        "Checks",
        "did not look at",
        "Findings",
        "Claims",
        "Walkthrough",
    ] {
        assert!(
            !rows.iter().any(|r| r.contains(absent)),
            "{absent}: {rows:#?}"
        );
    }
    assert!(
        rows[0].contains("How does this work?"),
        "help is first: {rows:#?}"
    );
    assert!(
        rows[1..]
            .iter()
            .find(|r| !r.is_empty())
            .unwrap()
            .contains("Tour"),
        "tour follows the help row: {rows:#?}"
    );
}

#[test]
fn tour_row_shows_risk_letter_source_and_hunk_counts() {
    let (app, _dir) = rich_app();
    let rows = row_texts(&app, 100);
    let c1 = &rows[pos_of(&rows, "C1")];
    assert!(c1.contains("Transactional batch"), "{c1}");
    assert!(c1.contains("H assistant"), "{c1}");
    assert!(c1.contains("0/3"), "{c1}");
    assert!(c1.contains("\u{25b2}1 \u{25b3}1"), "{c1}");
    let c2 = &rows[pos_of(&rows, "C2")];
    assert!(c2.contains("M assistant") && c2.contains("0/1"), "{c2}");
}

#[test]
fn approved_chunk_row_shows_check_after_hunk_count() {
    let (mut app, _dir) = rich_app();
    app.guide.panel_seen = true;
    press(&mut app, KeyCode::Esc);
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    let rows = row_texts(&app, 100);
    // C1 spans a, b and c; its approval reviews all three hunks, and C2 is the hunk on a.rs they share.
    assert!(
        rows[pos_of(&rows, "C1")].contains("3/3 \u{2713}"),
        "{rows:#?}"
    );
    assert!(
        rows[pos_of(&rows, "C2")].contains("1/1 \u{2713}"),
        "{rows:#?}"
    );
}

#[test]
fn implicit_chunk_row_shows_question_mark() {
    let mut app = three_file_app();
    let _dir = load_value(
        &mut app,
        serde_json::json!({"assisted_version": 1, "chunks": [
            {"id": "C1", "title": "T", "ranges": [range("src/a.rs", "let x = 1;")]}]}),
    );
    let rows = row_texts(&app, 100);
    let implicit = &rows[pos_of(&rows, "Not in any chunk")];
    assert!(implicit.contains('\u{2014}'), "{implicit}");
    assert!(implicit.contains('?'), "{implicit}");
    assert!(implicit.contains("0/2"), "{implicit}");
}

#[test]
fn header_says_pointers_not_verdicts() {
    let (app, _dir) = rich_app();
    let (left, right) = app.guide_panel_title(120);
    // The time is `created_at` in the system time zone (see `overview_title_time_is_local`).
    assert_eq!(
        left,
        format!(
            " Overview \u{b7} prepared by claude-sonnet-5-5 \u{b7} {} \u{b7} 74s \u{b7} pointers, not verdicts ",
            local_hhmm("2026-01-02T13:40:12Z")
        )
    );
    assert_eq!(right, " 0/2 approved ");
    let mut bare = three_file_app();
    let _dir = load_value(
        &mut bare,
        serde_json::json!({"assisted_version": 1, "chunks": [
            {"id": "C1", "title": "T", "ranges": [range("src/a.rs", "let x = 1;")]}]}),
    );
    let (left, _) = bare.guide_panel_title(120);
    assert!(left.contains("prepared by unknown model"), "{left}");
    assert!(left.contains("pointers, not verdicts"), "{left}");
}

fn select(app: &mut App, target: PanelTarget) {
    app.guide.panel_sel = Some(target);
}

#[test]
fn walkthrough_collapsed_then_expands() {
    let (mut app, _dir) = rich_app();
    let rows = row_texts(&app, 100);
    let at = pos_of(&rows, "Walkthrough (author, 2 lines)");
    assert!(
        !rows.iter().any(|r| r.contains("Second line")),
        "collapsed: {rows:#?}"
    );
    select(&mut app, PanelTarget::Toggle(PanelSection::Walkthrough));
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.input_mode,
        InputMode::Guide,
        "expanding keeps the panel open"
    );
    let rows = row_texts(&app, 100);
    assert!(rows[at].starts_with('\u{25be}'), "{rows:#?}");
    assert!(rows.iter().any(|r| r.contains("First line")), "{rows:#?}");
    assert!(rows.iter().any(|r| r.contains("Second line")), "{rows:#?}");
    press(&mut app, KeyCode::Enter);
    let rows = row_texts(&app, 100);
    assert!(
        !rows.iter().any(|r| r.contains("Second line")),
        "collapsed again: {rows:#?}"
    );
}

#[test]
fn collapsed_sections_hint_enter_to_expand() {
    let (app, _dir) = rich_app();
    let rows = row_texts(&app, 100);
    let findings = &rows[pos_of(&rows, "Findings (3)")];
    assert!(
        findings.contains("\u{25b2}1 \u{25b3}1 \u{2713}1"),
        "{findings}"
    );
    assert!(findings.contains("Enter to expand"), "{findings}");
    assert!(rows.iter().any(|r| r.contains("Claims (1)")), "{rows:#?}");
}

#[test]
fn enter_on_chunk_closes_panel_and_jumps_to_first_unreviewed_stop() {
    let (mut app, _dir) = rich_app();
    assert_eq!(app.input_mode, InputMode::Guide);
    // Review C1's first stop (a.rs), so its first unreviewed stop is b.rs.
    let key_a = app.diff_files[0].hunk_review_key(0).unwrap();
    app.session
        .get_file_mut(&PathBuf::from("src/a.rs"))
        .unwrap()
        .reviewed_hunks
        .insert(key_a);
    app.rebuild_annotations();
    select(&mut app, PanelTarget::Chunk(0));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(
        cursor_hunk(&app),
        Some((1, 0)),
        "lands on b.rs, the first unreviewed stop"
    );
    assert_eq!(app.guide.tour_pos, Some(1), "the bookmark follows");
}

#[test]
fn enter_on_chunk_with_everything_reviewed_goes_to_its_first_stop() {
    let (mut app, _dir) = rich_app();
    press(&mut app, KeyCode::Esc);
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    app.input_mode = InputMode::Normal;
    app.toggle_guide_panel();
    select(&mut app, PanelTarget::Chunk(1));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(
        app.guide.tour_pos,
        Some(3),
        "C2's only stop is tour index 3"
    );
}

#[test]
fn j_k_move_between_rows_with_targets() {
    let (mut app, _dir) = rich_app();
    assert_eq!(app.guide.panel_sel, Some(PanelTarget::Chunk(0)));
    press(&mut app, KeyCode::Char('j'));
    assert_eq!(app.guide.panel_sel, Some(PanelTarget::Chunk(1)));
    press(&mut app, KeyCode::Char('j'));
    assert_eq!(
        app.guide.panel_sel,
        Some(PanelTarget::Toggle(PanelSection::Findings))
    );
    press(&mut app, KeyCode::Char('k'));
    press(&mut app, KeyCode::Char('k'));
    assert_eq!(app.guide.panel_sel, Some(PanelTarget::Chunk(0)));
    press(&mut app, KeyCode::Char('k'));
    press(&mut app, KeyCode::Char('k'));
    assert_eq!(
        app.guide.panel_sel,
        Some(PanelTarget::Toggle(PanelSection::Help)),
        "stops at the first target, the help row"
    );
}

#[test]
fn opens_on_first_load_not_on_reload() {
    let mut app = three_file_app();
    assert_ne!(app.input_mode, InputMode::Guide);
    let dir = load_value(&mut app, rich_guide());
    assert_eq!(
        app.input_mode,
        InputMode::Guide,
        "first load opens the panel"
    );
    press(&mut app, KeyCode::Esc);
    app.reload_guide();
    assert_eq!(
        app.input_mode,
        InputMode::Normal,
        "a reload does not reopen it"
    );
    app.load_guide(dir.path().join("assisted.json"));
    assert_eq!(
        app.input_mode,
        InputMode::Normal,
        "nor does a later :assisted load"
    );
}

#[test]
fn failed_first_load_does_not_use_up_the_opening() {
    let mut app = three_file_app();
    app.load_guide(PathBuf::from("/nonexistent/assisted.json"));
    assert_eq!(app.input_mode, InputMode::Normal);
    let _dir = load_value(&mut app, rich_guide());
    assert_eq!(app.input_mode, InputMode::Guide);
}

#[test]
fn esc_and_leader_g_close_panel() {
    let (mut app, _dir) = rich_app();
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.input_mode, InputMode::Normal);
    press(&mut app, KeyCode::Char(';'));
    press(&mut app, KeyCode::Char('o'));
    assert_eq!(app.input_mode, InputMode::Guide, ";o opens");
    press(&mut app, KeyCode::Char(';'));
    press(&mut app, KeyCode::Char('o'));
    assert_eq!(app.input_mode, InputMode::Normal, ";o closes");
    app.toggle_guide_panel();
    press(&mut app, KeyCode::Char('q'));
    assert_eq!(app.input_mode, InputMode::Normal, "q closes");
    app.run_guide_command("");
    assert_eq!(app.input_mode, InputMode::Guide, "bare :assisted opens");
    app.run_guide_command("");
    assert_eq!(app.input_mode, InputMode::Normal, "bare :assisted closes");
}

#[test]
fn leader_g_does_nothing_without_a_guide_or_with_decorations_off() {
    let mut app = three_file_app();
    press(&mut app, KeyCode::Char(';'));
    press(&mut app, KeyCode::Char('o'));
    assert_eq!(app.input_mode, InputMode::Normal);
    let _dir = load_value(&mut app, rich_guide());
    press(&mut app, KeyCode::Esc);
    app.run_guide_command("off");
    press(&mut app, KeyCode::Char(';'));
    press(&mut app, KeyCode::Char('o'));
    assert_eq!(app.input_mode, InputMode::Normal);
}

#[test]
fn bare_guide_without_a_guide_warns() {
    let mut app = three_file_app();
    app.run_guide_command("");
    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(
        message(&app),
        "assisted review: none loaded (use :assisted load <path>)"
    );
}

#[test]
fn panel_rows_fit_width_40() {
    use unicode_width::UnicodeWidthStr;
    let mut app = three_file_app();
    let mut g = rich_guide();
    g["task"] = "\u{4e2d}\u{6587}\u{4efb}\u{52a1}\u{5f88}\u{957f}\u{5f88}\u{957f}\u{5f88}\u{957f}\u{5f88}\u{957f}\u{5f88}\u{957f}\u{5f88}\u{957f}".into();
    g["chunks"][0]["title"] = "\u{8fd9}\u{662f}\u{4e00}\u{4e2a}\u{975e}\u{5e38}\u{957f}\u{7684}\u{6807}\u{9898}\u{ff0c}\u{5305}\u{542b}\u{5bbd}\u{5b57}\u{7b26}\u{ff0c}\u{9700}\u{8981}\u{622a}\u{65ad}".into();
    g["findings"][0]["title"] =
        "Possible panic on a very long partial payload title that cannot fit".into();
    g["walkthrough"] = "\u{4e2d}\u{6587}\u{884c}\u{5f88}\u{957f}\u{5f88}\u{957f}\u{5f88}\u{957f}\u{5f88}\u{957f}\u{5f88}\u{957f}\u{5f88}\u{957f}\u{5f88}\u{957f}\n\nshort".into();
    let _dir = load_value(&mut app, g);
    app.guide.panel_expanded = vec![
        PanelSection::Findings,
        PanelSection::Claims,
        PanelSection::Unanchored,
        PanelSection::Walkthrough,
    ];
    for width in [1, 5, 12, 20, 40] {
        for row in app.guide_panel_rows(width) {
            assert!(row.text.width() <= width, "width {width}: {:?}", row.text);
        }
    }
    let rows = row_texts(&app, 40);
    assert!(rows[pos_of(&rows, "C1")].contains('\u{2026}'), "{rows:#?}");
    let (l, r) = app.guide_panel_title(38);
    assert!(l.width() + r.width() <= 38, "{l:?} {r:?}");
}

#[test]
fn findings_section_lists_level_location_and_title() {
    let (mut app, _dir) = rich_app();
    select(&mut app, PanelTarget::Toggle(PanelSection::Findings));
    press(&mut app, KeyCode::Enter);
    let rows = row_texts(&app, 100);
    let f1 = pos_of(&rows, "\u{25b2} F1 src/b.rs:2 Possible panic");
    assert_eq!(
        rows[f1 + 1].trim(),
        "Partial payload panics",
        "the failure scenario sits indented below"
    );
    assert!(rows[f1 + 1].starts_with("      "), "{rows:#?}");
    let f2 = pos_of(&rows, "\u{25b3} F2 src/c.rs:2 Worth a look");
    assert_eq!(
        rows[f2 + 1].trim(),
        "Body text",
        "the body when there is no failure scenario"
    );
    assert!(
        rows.iter()
            .any(|r| r.contains("\u{2713} F3 src/a.rs:2 Fine")),
        "{rows:#?}"
    );
    // Finding rows are selectable; the indented detail is not.
    let targets: Vec<_> = app
        .guide_panel_rows(100)
        .iter()
        .filter_map(|r| r.target)
        .collect();
    assert!(
        targets.contains(&PanelTarget::Finding(0)) && targets.contains(&PanelTarget::Finding(2))
    );
}

#[test]
fn enter_on_finding_jumps_to_its_line() {
    let (mut app, _dir) = rich_app();
    app.guide.panel_expanded = vec![PanelSection::Findings];
    select(&mut app, PanelTarget::Finding(1));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.input_mode, InputMode::Normal);
    match app.line_annotations.get(app.diff_state.cursor_line) {
        Some(AnnotatedLine::DiffLine {
            file_idx,
            new_lineno,
            ..
        })
        | Some(AnnotatedLine::SideBySideLine {
            file_idx,
            new_lineno,
            ..
        }) => {
            assert_eq!(*file_idx, 2, "F2 is in src/c.rs");
            assert_eq!(*new_lineno, Some(2));
        }
        other => panic!("cursor is not on the finding's line: {other:?}"),
    }
}

#[test]
fn enter_on_unanchored_finding_warns_and_stays() {
    let mut app = three_file_app();
    let mut g = rich_guide();
    g["findings"][0]["file"] = "src/gone.rs".into();
    let _dir = load_value(&mut app, g);
    app.guide.panel_expanded = vec![PanelSection::Findings];
    select(&mut app, PanelTarget::Finding(0));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.input_mode, InputMode::Guide);
    assert!(message(&app).contains("F1"), "{}", message(&app));
}

#[test]
fn tour_key_in_panel_closes_it_and_continues() {
    let (mut app, _dir) = rich_app();
    press(&mut app, KeyCode::Char('>'));
    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(
        cursor_hunk(&app),
        Some((0, 0)),
        "no bookmark: the first stop"
    );
    assert_eq!(app.guide.tour_pos, Some(0));
}

#[test]
fn panel_scrolls_with_ctrl_d_and_wheel() {
    let (mut app, _dir) = rich_app();
    app.guide.panel_viewport = 10;
    press_ctrl(&mut app, 'd');
    assert_eq!(app.guide.panel_scroll, 5);
    press_ctrl(&mut app, 'u');
    assert_eq!(app.guide.panel_scroll, 0);
    app.handle_guide_panel_action(Action::MouseScrollDown(3));
    assert_eq!(app.guide.panel_scroll, 3);
}

#[test]
fn panel_draws_in_place_of_the_diff() {
    use ratatui::{Terminal, backend::TestBackend};
    let (mut app, _dir) = rich_app();
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    terminal.draw(|f| crate::ui::render(f, &mut app)).unwrap();
    let buf = terminal.backend().buffer().clone();
    let screen: String = (0..30)
        .map(|y| {
            (0..120)
                .map(|x| buf[(x, y)].symbol().to_string())
                .collect::<String>()
                + "\n"
        })
        .collect();
    assert!(screen.contains("pointers, not verdicts"), "{screen}");
    assert!(screen.contains("0/2 approved"), "{screen}");
    assert!(
        screen.contains("\u{25b8} C1"),
        "the selected chunk row has the marker: {screen}"
    );
    assert!(
        screen.contains("j/k move \u{b7} Enter go/expand \u{b7} > continue tour \u{b7} Esc close"),
        "{screen}"
    );
    assert!(screen.contains(" OVERVIEW "), "mode chip: {screen}");
}

#[test]
fn hint_line_adds_leader_g() {
    let (mut app, _) = app();
    let _dir = load_two(&mut app);
    app.message = None;
    assert!(
        status_line(&app).contains("> next stop \u{b7} a approve \u{b7} ;o overview"),
        "{}",
        status_line(&app)
    );
}

#[test]
fn panel_hint_names_its_keys() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &two_chunks());
    app.load_guide(path);
    app.message = None;
    assert!(
        status_line(&app)
            .contains("j/k move \u{b7} \u{21b5} go/expand \u{b7} > tour \u{b7} esc close"),
        "{}",
        status_line(&app)
    );
}

/// D29: medium risk must be readable on the normal background. `message_warning_fg` is the text colour drawn ON the
/// warning background (black in the dark theme), so medium is derived from the high and low colours instead.
#[test]
fn medium_risk_colour_is_readable_on_the_normal_background() {
    let theme = crate::theme::Theme::dark();
    let medium =
        crate::ui::styles::guide_risk_style(&theme, Some(&crate::guide::model::Level::Medium)).fg;
    assert_ne!(medium, Some(theme.message_warning_fg));
    assert_eq!(
        medium,
        Some(crate::theme::blend(
            theme.comment_issue,
            theme.message_warning_bg,
            50
        ))
    );
}

fn all_judge_guide() -> serde_json::Value {
    let mut g = rich_guide();
    g["walkthrough_source"] = "judge".into();
    g["chunks"][0]["rationale"] = "why".into();
    g["chunks"][0]["rationale_source"] = "judge".into();
    g
}

#[test]
fn no_screen_text_says_judge() {
    let mut app = three_file_app();
    let _dir = load_value(&mut app, all_judge_guide());
    let mut all = row_texts(&app, 120);
    app.guide.panel_expanded.extend([
        PanelSection::Findings,
        PanelSection::Claims,
        PanelSection::Unanchored,
        PanelSection::Walkthrough,
    ]);
    all.extend(row_texts(&app, 120));
    for (fi, hi) in [(0, 0), (1, 0), (2, 0)] {
        all.extend(texts(&app.guide_header_rows(fi, hi, 120)));
    }
    let (l, r) = app.guide_panel_title(200);
    all.push(l);
    all.push(r);
    assert!(
        all.iter().all(|t| !t.to_lowercase().contains("judge")),
        "{all:#?}"
    );
    assert!(all.iter().any(|t| t.contains("assistant")), "{all:#?}");
    assert!(all.iter().any(|t| t.contains("assistant: why")), "{all:#?}");
    assert!(
        all.iter()
            .any(|t| t.contains("Walkthrough (assistant, 2 lines)")),
        "{all:#?}"
    );
}

#[test]
fn header_title_shows_finding_counts() {
    let mut app = three_file_app();
    let _dir = load_value(&mut app, rich_guide());
    let rows = app.guide_header_rows(0, 0, 120);
    // C1 owns F1 (attention) and F2 (review); F3 is checked and anchors to src/a.rs.
    assert!(
        rows[0]
            .text
            .contains("priority H (assistant) \u{b7} \u{25b2}1 \u{25b3}1 \u{b7} "),
        "{rows:?}"
    );
    assert!(!rows[0].text.contains('\u{2713}'), "{rows:?}");
    let narrow = app.guide_header_rows(0, 0, 30);
    assert!(
        narrow[0].text.contains("\u{25b2}1 \u{25b3}1") && narrow[0].text.contains("1/"),
        "{narrow:?}"
    );
}

#[test]
fn header_counts_omit_zero_and_checked() {
    let mut app = three_file_app();
    let mut g = rich_guide();
    g["findings"] = serde_json::json!([
        {"id": "F2", "level": "review", "title": "t", "file": "src/c.rs", "line": 2, "chunk": "C1"},
        {"id": "F3", "level": "checked", "title": "t", "file": "src/a.rs", "line": 2, "chunk": "C1"}
    ]);
    let _dir = load_value(&mut app, g);
    let t = app.guide_header_rows(0, 0, 120)[0].text.clone();
    assert!(
        t.contains(" \u{b7} \u{25b3}1 \u{b7} ")
            && !t.contains('\u{25b2}')
            && !t.contains('\u{2713}'),
        "{t}"
    );
    let mut g = rich_guide();
    g["findings"] = serde_json::json!([]);
    let _dir = load_value(&mut app, g);
    let t = app.guide_header_rows(0, 0, 120)[0].text.clone();
    assert!(!t.contains('\u{25b2}') && !t.contains('\u{25b3}'), "{t}");
    assert!(t.contains("priority H (assistant) \u{b7} 1/"), "{t}");
}

#[test]
fn risk_colours_are_a_heat_scale_without_green() {
    use crate::guide::model::Level;
    for theme in [crate::theme::Theme::dark(), crate::theme::Theme::light()] {
        let c = |l| crate::ui::styles::guide_risk_style(&theme, Some(&l)).fg;
        let (h, m, l) = (c(Level::High), c(Level::Medium), c(Level::Low));
        assert!(h != m && m != l && h != l);
        assert!([h, m, l].iter().all(|x| *x != Some(theme.reviewed)));
        assert_eq!(h, Some(theme.comment_issue));
        assert_eq!(
            l,
            Some(crate::theme::blend(
                theme.message_warning_bg,
                theme.fg_primary,
                40
            ))
        );
        assert_eq!(
            crate::ui::styles::guide_risk_style(&theme, None).fg,
            Some(theme.fg_dim)
        );
    }
}

// ---- T10: finding rows under their line, `f` / `F`, `:assisted findings` ----

fn finding_json(id: &str, level: &str, line: u32, title: &str, scenario: &str) -> String {
    format!(
        r#"{{"id":"{id}","level":"{level}","category":"bug","title":"{title}","failure_scenario":"{scenario}","file":"src/a.rs","side":"new","line":{line},"source":"judge"}}"#
    )
}

fn finding_app_with(files: Vec<DiffFile>, findings: &[String]) -> (App, tempfile::TempDir) {
    let (mut app, _) = app_with(files);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(
        &path,
        &format!(
            r#"{{"assisted_version":1,"chunks":[{}],"findings":[{}]}}"#,
            chunk("C1", "src/a.rs", "let x = 1;"),
            findings.join(",")
        ),
    );
    app.load_guide(path);
    close_panel(&mut app);
    (app, dir)
}

fn finding_app(findings: &[String]) -> (App, tempfile::TempDir) {
    finding_app_with(
        vec![
            file("src/a.rs", "    let x = 1;"),
            file("src/b.rs", "    let y = 1;"),
        ],
        findings,
    )
}

fn attention(line: u32) -> String {
    finding_json(
        "F1",
        "attention",
        line,
        "Drops the name",
        "A caller passing a name sees the fixed greeting.",
    )
}

fn finding_row_idxs(app: &App) -> Vec<usize> {
    app.line_annotations
        .iter()
        .enumerate()
        .filter(|(_, a)| matches!(a, AnnotatedLine::GuideFinding { .. }))
        .map(|(i, _)| i)
        .collect()
}

#[test]
fn finding_rows_appear_below_their_line() {
    for mode in [DiffViewMode::Unified, DiffViewMode::SideBySide] {
        let (mut app, _d) = finding_app(&[attention(2)]);
        app.diff_view_mode = mode;
        app.rebuild_annotations();
        let idxs = finding_row_idxs(&app);
        assert_eq!(idxs.len(), 2, "{mode:?}: title + one body row: {idxs:?}");
        assert!(idxs.windows(2).all(|w| w[1] == w[0] + 1));
        match &app.line_annotations[idxs[0] - 1] {
            AnnotatedLine::DiffLine { new_lineno, .. }
            | AnnotatedLine::SideBySideLine { new_lineno, .. } => {
                assert_eq!(*new_lineno, Some(2));
            }
            other => panic!("row above the finding is {other:?}"),
        }
    }
}

#[test]
fn finding_rows_text_uses_priority_wording_and_glyphs() {
    let (app, _d) = finding_app(&[
        attention(2),
        finding_json("F2", "review", 2, "Check the lock order", ""),
        finding_json("F3", "checked", 2, "Bounds are checked", ""),
    ]);
    let first = |pos| app.guide_finding_rows(pos, 100)[0].clone();
    assert_eq!(
        first(0).text,
        "\u{25b2} high priority \u{b7} bug \u{b7} Drops the name"
    );
    assert_eq!(
        first(1).text,
        "\u{25b3} worth a look \u{b7} bug \u{b7} Check the lock order"
    );
    assert_eq!(
        first(2).text,
        "\u{2713} looks handled \u{b7} Bounds are checked"
    );
    assert!(first(0).is_title);
    let rows = app.guide_finding_rows(0, 100);
    assert_eq!(
        rows[1].text,
        "  A caller passing a name sees the fixed greeting."
    );
    assert!(!rows[1].is_title);
    // No failure scenario and no body: the title row only.
    assert_eq!(app.guide_finding_rows(1, 100).len(), 1);
}

#[test]
fn finding_rows_wrap_to_three_lines_with_ellipsis() {
    let long = "word ".repeat(80);
    let (app, _d) = finding_app(&[finding_json("F1", "attention", 2, "T", &long)]);
    let rows = app.guide_finding_rows(0, 40);
    assert_eq!(rows.len(), 4, "{rows:?}");
    assert!(rows[3].text.ends_with('\u{2026}'), "{rows:?}");
    assert!(
        rows[1..3]
            .iter()
            .all(|r| r.text.starts_with("  ") && !r.text.ends_with('\u{2026}'))
    );
}

#[test]
fn finding_rows_hidden_by_guide_findings_toggle() {
    let (mut app, _d) = finding_app(&[attention(2)]);
    assert!(!finding_row_idxs(&app).is_empty());
    app.run_guide_command("findings");
    assert!(finding_row_idxs(&app).is_empty());
    assert!(app.guide_finding_rows(0, 80).is_empty());
    // The status segment and the guide keys are unchanged.
    assert!(app.guide_status_text().unwrap().starts_with("assisted"));
    assert!(crate::input::guide_keys::guide_keys_active(&app));
    app.run_guide_command("findings");
    assert!(!finding_row_idxs(&app).is_empty());
}

#[test]
fn finding_rows_hidden_when_guide_off() {
    let (mut app, _d) = finding_app(&[attention(2)]);
    app.run_guide_command("off");
    assert!(finding_row_idxs(&app).is_empty());
    app.run_guide_command("on");
    assert!(!finding_row_idxs(&app).is_empty());
}

#[test]
fn finding_rows_hidden_inside_reviewed_hunk() {
    let (mut app, _d) = finding_app(&[attention(2)]);
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    assert!(app.is_hunk_reviewed(0, 0));
    assert!(finding_row_idxs(&app).is_empty());
    let total: usize = app
        .diff_files
        .iter()
        .enumerate()
        .map(|(i, f)| app.effective_file_height(i, f))
        .sum();
    assert_eq!(total, app.line_annotations.len());
}

#[test]
fn unanchored_finding_has_no_rows() {
    let (mut app, _d) = finding_app(&[attention(99)]);
    assert!(finding_row_idxs(&app).is_empty());
    assert!(app.guide_finding_rows(0, 80).is_empty());
    app.run_guide_command("findings");
    app.run_guide_command("findings");
    assert!(finding_row_idxs(&app).is_empty());
}

#[test]
fn finding_rows_never_start_with_sniffed_prefixes() {
    let f = finding_json(
        "F1",
        "attention",
        2,
        "@@ \u{2550}\u{2550}\u{2550} \u{256d} x",
        "@@ \u{2550}\u{2550}\u{2550}  \u{256d} \u{2502} y",
    );
    let (app, _d) = finding_app(&[f]);
    for w in [10, 20, 40, 80] {
        for r in app.guide_finding_rows(0, w) {
            for p in [
                "@@",
                "\u{2550}\u{2550}\u{2550} ",
                "    \u{256d}",
                "    \u{251c}",
                "    \u{2502}",
                "    \u{2570}",
            ] {
                assert!(!r.text.starts_with(p), "{:?}", r.text);
            }
        }
    }
}

#[test]
fn finding_rows_fit_width_40_without_panic() {
    use unicode_width::UnicodeWidthStr;
    let jp = "\u{5909}\u{66f4}\u{306e}\u{30bf}\u{30a4}\u{30c8}\u{30eb}".repeat(6);
    let f = finding_json("F1", "attention", 2, &jp, &jp.repeat(4));
    let (app, _d) = finding_app(&[f]);
    for w in [1, 2, 3, 5, 10, 40] {
        let rows = app.guide_finding_rows(0, w);
        assert!(rows.len() <= 4, "{rows:?}");
        for r in &rows {
            assert!(r.text.width() + 2 <= w.max(3), "w={w} {:?}", r.text);
        }
    }
}

fn assert_finding_rows_match_rendered(mode: DiffViewMode) {
    let (mut app, _d) = finding_app(&[
        attention(2),
        finding_json("F2", "review", 1, "Context line check", "Older code path."),
    ]);
    let drawn = draw_rows(&mut app, mode);
    let expected: Vec<String> = app
        .line_annotations
        .iter()
        .filter_map(|a| match a {
            AnnotatedLine::GuideFinding {
                finding_pos, row, ..
            } => Some(
                app.guide_finding_rows(*finding_pos, app.diff_state.viewport_width)[*row]
                    .text
                    .clone(),
            ),
            _ => None,
        })
        .collect();
    assert_eq!(expected.len(), 4, "{expected:?}");
    let mut pos = 0;
    for want in expected.iter().map(|t| t.trim()) {
        let Some(found) = drawn[pos..].iter().position(|r| r.contains(want)) else {
            panic!("row {want:?} not drawn in order after {pos}: {drawn:#?}");
        };
        pos += found + 1;
    }
    for (i, a) in app.line_annotations.iter().enumerate() {
        if matches!(a, AnnotatedLine::GuideFinding { .. }) {
            assert_eq!(crate::ui::row_height::annotation_row_height(&app, i), 1);
        }
    }
    let total: usize = app
        .diff_files
        .iter()
        .enumerate()
        .map(|(i, f)| app.effective_file_height(i, f))
        .sum();
    assert_eq!(total, app.line_annotations.len());
}

#[test]
fn annotation_rows_match_rendered_rows_with_findings_unified() {
    assert_finding_rows_match_rendered(DiffViewMode::Unified);
}

#[test]
fn annotation_rows_match_rendered_rows_with_findings_side_by_side() {
    assert_finding_rows_match_rendered(DiffViewMode::SideBySide);
}

#[test]
fn finding_outside_hunks_renders_under_file_header() {
    for mode in [DiffViewMode::Unified, DiffViewMode::SideBySide] {
        let (mut app, _d) = finding_app(&[attention(2)]);
        // The diff moved on without a re-anchor: line 2 has no row any more.
        app.diff_files[0].hunks[0].lines.pop();
        app.diff_view_mode = mode;
        app.rebuild_annotations();
        let idxs = finding_row_idxs(&app);
        assert_eq!(idxs.len(), 2, "{mode:?}");
        assert!(matches!(
            app.line_annotations[idxs[0] - 1],
            AnnotatedLine::FileHeader { .. }
        ));
        let total: usize = app
            .diff_files
            .iter()
            .enumerate()
            .map(|(i, f)| app.effective_file_height(i, f))
            .sum();
        assert_eq!(total, app.line_annotations.len());
    }
}

fn cursor_new_lineno(app: &App) -> Option<(usize, Option<u32>)> {
    match app.line_annotations.get(app.diff_state.cursor_line)? {
        AnnotatedLine::DiffLine {
            file_idx,
            new_lineno,
            ..
        }
        | AnnotatedLine::SideBySideLine {
            file_idx,
            new_lineno,
            ..
        } => Some((*file_idx, *new_lineno)),
        _ => None,
    }
}

#[test]
fn f_moves_to_next_finding_and_reports_ends() {
    let mut f2 = finding_json("F2", "review", 2, "Second", "");
    f2 = f2.replace("src/a.rs", "src/b.rs");
    let (mut app, _d) = finding_app(&[attention(2), f2]);
    press(&mut app, KeyCode::Char('F'));
    assert_eq!(message(&app), "first finding");
    press(&mut app, KeyCode::Char('f'));
    assert_eq!(cursor_new_lineno(&app), Some((0, Some(2))));
    press(&mut app, KeyCode::Char('f'));
    assert_eq!(cursor_new_lineno(&app), Some((1, Some(2))));
    press(&mut app, KeyCode::Char('f'));
    assert_eq!(message(&app), "last finding");
    assert_eq!(cursor_new_lineno(&app), Some((1, Some(2))));
    press(&mut app, KeyCode::Char('F'));
    assert_eq!(cursor_new_lineno(&app), Some((0, Some(2))));
    press(&mut app, KeyCode::Char('F'));
    assert_eq!(message(&app), "first finding");
}

#[test]
fn f_with_no_anchored_finding_reports_it() {
    let (mut app, _d) = finding_app(&[attention(99)]);
    press(&mut app, KeyCode::Char('f'));
    assert_eq!(message(&app), "no findings in the diff");
}

#[test]
fn f_keys_unbound_without_guide() {
    let (app, _) = app();
    assert_eq!(map_guide_normal_key(&app, key('f')), None);
    assert_eq!(map_guide_normal_key(&app, key('F')), None);
    let (mut with, _d) = finding_app(&[attention(2)]);
    assert_eq!(
        map_guide_normal_key(&with, key('f')),
        Some(Action::Guide(GuideAction::NextFinding))
    );
    with.run_guide_command("off");
    assert_eq!(map_guide_normal_key(&with, key('f')), None);
}

// ---- T11: `p` promotes a finding into the reviewer's own comment ----

const PROMOTED: &str = "Drops the name \u{2014} A caller passing a name sees the fixed greeting.";

fn user_comments(app: &App) -> Vec<(String, u32, String)> {
    let mut out = Vec::new();
    for review in app.session.files.values() {
        for (line, cs) in &review.line_comments {
            for c in cs {
                out.push((c.content.clone(), *line, c.author.clone()));
            }
        }
    }
    out
}

#[test]
fn p_on_finding_line_opens_prefilled_comment() {
    let (mut app, _d) = finding_app(&[attention(2)]);
    press(&mut app, KeyCode::Char('f'));
    press(&mut app, KeyCode::Char('p'));
    assert_eq!(app.input_mode, InputMode::Comment, "{}", message(&app));
    assert_eq!(app.comment_buffer, PROMOTED);
    assert_eq!(app.comment_cursor, app.comment_buffer.len());
    assert_eq!(app.comment_line, Some((2, LineSide::New)));
    assert_eq!(app.comment_line_range, None);
    assert!(!app.comment_is_file_level && !app.comment_is_review_level);
    assert_eq!(app.editing_comment_id, None);
}

#[test]
fn p_on_finding_row_opens_prefilled_comment() {
    let (mut app, _d) = finding_app(&[attention(2)]);
    let rows = finding_row_idxs(&app);
    app.diff_state.cursor_line = rows[1];
    press(&mut app, KeyCode::Char('p'));
    assert_eq!(app.input_mode, InputMode::Comment, "{}", message(&app));
    assert_eq!(app.comment_buffer, PROMOTED);
    assert_eq!(app.comment_line, Some((2, LineSide::New)));
    assert_eq!(app.diff_state.current_file_idx, 0);
}

#[test]
fn p_uses_body_when_no_failure_scenario() {
    let f = r#"{"id":"F1","level":"review","category":"bug","title":"Odd","body":"Only a body.","file":"src/a.rs","side":"new","line":2,"source":"judge"}"#;
    let (mut app, _d) = finding_app(&[f.to_string()]);
    press(&mut app, KeyCode::Char('f'));
    press(&mut app, KeyCode::Char('p'));
    assert_eq!(app.input_mode, InputMode::Comment, "{}", message(&app));
    assert_eq!(app.comment_buffer, "Odd \u{2014} Only a body.");
}

#[test]
fn p_elsewhere_warns_no_finding_here() {
    let (mut app, _d) = finding_app(&[attention(2)]);
    app.diff_state.cursor_line = 0;
    press(&mut app, KeyCode::Char('p'));
    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(message(&app), "no finding here");
    assert!(matches!(
        app.message.as_ref().map(|m| &m.message_type),
        Some(MessageType::Warning)
    ));
}

#[test]
fn p_unbound_without_guide() {
    let (app, _) = app();
    assert_eq!(map_guide_normal_key(&app, key('p')), None);
    let (mut with, _d) = finding_app(&[attention(2)]);
    assert_eq!(
        map_guide_normal_key(&with, key('p')),
        Some(Action::Guide(GuideAction::Promote))
    );
    with.run_guide_command("off");
    assert_eq!(map_guide_normal_key(&with, key('p')), None);
}

#[test]
fn promoted_comment_is_saved_as_the_users_and_cancel_saves_nothing() {
    let (mut app, _d) = finding_app(&[attention(2)]);
    press(&mut app, KeyCode::Char('f'));
    press(&mut app, KeyCode::Char('p'));
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.input_mode, InputMode::Normal);
    assert!(user_comments(&app).is_empty(), "cancel saves nothing");
    assert!(!finding_row_idxs(&app).is_empty(), "the finding row stays");

    press(&mut app, KeyCode::Char('p'));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.input_mode, InputMode::Normal, "{}", message(&app));
    assert_eq!(
        user_comments(&app),
        vec![(PROMOTED.to_string(), 2, app.username.clone())]
    );
    assert_ne!(app.username, "AI review");
    assert!(!finding_row_idxs(&app).is_empty(), "the finding row stays");
}

// ---- T11: the "How does this work?" panel section ----

fn help_row(app: &App, width: usize) -> Option<usize> {
    app.guide_panel_rows(width)
        .iter()
        .position(|r| r.target == Some(PanelTarget::Toggle(PanelSection::Help)))
}

#[test]
fn help_section_is_first_and_collapsed_by_default() {
    let (app, _dir) = rich_app();
    let rows = app.guide_panel_rows(100);
    assert_eq!(rows[0].text, "\u{25b8} How does this work?  ?");
    assert_eq!(
        rows[0].target,
        Some(PanelTarget::Toggle(PanelSection::Help))
    );
    assert!(
        !rows.iter().any(|r| r.text.contains("Trust calibration")),
        "collapsed"
    );
}

#[test]
fn question_mark_in_panel_expands_help_and_selects_it() {
    let (mut app, _dir) = rich_app();
    app.guide.panel_scroll = 7;
    select(&mut app, PanelTarget::Chunk(0));
    press(&mut app, KeyCode::Char('?'));
    assert_eq!(app.input_mode, InputMode::Guide);
    assert_eq!(
        app.guide.panel_sel,
        Some(PanelTarget::Toggle(PanelSection::Help))
    );
    let rows = row_texts(&app, 100);
    assert_eq!(rows[0], "\u{25be} How does this work?  ?");
    assert_eq!(rows[1], "Trust calibration");
    assert_eq!(app.guide.panel_scroll, 0);
    // Enter toggles it like the other sections.
    press(&mut app, KeyCode::Enter);
    assert_eq!(row_texts(&app, 100)[0], "\u{25b8} How does this work?  ?");
}

#[test]
fn question_mark_again_collapses_help() {
    let (mut app, _dir) = rich_app();
    press(&mut app, KeyCode::Char('?'));
    press(&mut app, KeyCode::Char('?'));
    assert_eq!(app.input_mode, InputMode::Guide);
    let rows = row_texts(&app, 100);
    assert_eq!(rows[0], "\u{25b8} How does this work?  ?");
    assert!(!rows.iter().any(|r| r.contains("Trust calibration")));
}

#[test]
fn guide_help_command_opens_panel_with_help_expanded() {
    let (mut app, _d) = finding_app(&[attention(2)]);
    assert_eq!(app.input_mode, InputMode::Normal);
    app.run_guide_command("help");
    assert_eq!(app.input_mode, InputMode::Guide);
    assert_eq!(
        app.guide.panel_sel,
        Some(PanelTarget::Toggle(PanelSection::Help))
    );
    let rows = row_texts(&app, 100);
    assert_eq!(rows[0], "\u{25be} How does this work?  ?");
    assert!(
        rows.iter()
            .any(|r| r.contains("Trust-Calibrated Code Review"))
    );
}

#[test]
fn guide_help_without_guide_answers_like_bare_guide() {
    let (mut app, _) = app();
    app.run_guide_command("");
    let bare = message(&app);
    app.message = None;
    app.run_guide_command("help");
    assert_eq!(message(&app), bare);
    assert_eq!(
        bare,
        "assisted review: none loaded (use :assisted load <path>)"
    );
    assert_eq!(app.input_mode, InputMode::Normal);
}

#[test]
fn help_rows_fit_width_40_without_panic() {
    use unicode_width::UnicodeWidthStr;
    let (mut app, _dir) = rich_app();
    app.guide.panel_expanded.push(PanelSection::Help);
    for width in [1, 2, 5, 12, 20, 40, 100] {
        for row in app.guide_panel_rows(width) {
            assert!(row.text.width() <= width, "width {width}: {:?}", row.text);
        }
    }
    let rows = row_texts(&app, 40);
    assert!(rows.len() > 30, "{rows:#?}");
    assert_eq!(help_row(&app, 40), Some(0));
}

#[test]
fn help_shows_configured_leader() {
    let (mut app, _dir) = rich_app();
    app.guide.panel_expanded.push(PanelSection::Help);
    let rows = row_texts(&app, 100);
    assert!(
        rows.iter()
            .any(|r| r.starts_with("  ;o ") && r.contains("open / close this panel")),
        "{rows:#?}"
    );
    app.leader_key = ',';
    let rows = row_texts(&app, 100);
    assert!(
        rows.iter()
            .any(|r| r.starts_with("  ,o ") && r.contains("open / close this panel")),
        "{rows:#?}"
    );
    assert!(!rows.iter().any(|r| r.contains("<leader>")));
}

#[test]
fn help_has_the_two_opening_sections_and_a_terms_section() {
    let (mut app, _dir) = rich_app();
    app.guide.panel_expanded.push(PanelSection::Help);
    let rows = row_texts(&app, 300);
    let at = |h: &str| {
        rows.iter()
            .position(|r| r == h)
            .unwrap_or_else(|| panic!("no {h:?}"))
    };
    assert_eq!(at("Trust calibration"), 1);
    assert!(at("Trust calibration") < at("The approach"));
    assert!(at("The approach") < at("Where it comes from"));
    assert!(at("Where it comes from") < at("Terms"));
    assert!(at("Terms") < at("Reading it"));
    let terms = &rows[at("Terms") + 1..at("Reading it")];
    for (label, text) in [
        ("Hunk", "a block of changed lines in one file"),
        ("Chunk", "one logical part of the change"),
        ("Stop", "one hunk of a chunk"),
        ("Tour", "the chunks in reading order"),
        ("Assistant", "a second model run that maps the change"),
        ("Author", "the agent that made the change"),
        ("Approve", "marks all its hunks reviewed at once"),
    ] {
        assert!(
            terms
                .iter()
                .any(|r| r.starts_with(&format!("  {label} ")) && r.contains(text)),
            "missing term {label:?}: {terms:#?}"
        );
    }
}

#[test]
fn help_copy_credits_the_paper_and_names_no_single_agent() {
    let (mut app, _dir) = rich_app();
    app.guide.panel_expanded.push(PanelSection::Help);
    // Wide enough that no phrase wraps.
    let all = row_texts(&app, 300).join("\n");
    for needle in [
        "Lund University",
        "JetBrains Research",
        "never runs a model",
        "Trust-Calibrated Code Review",
    ] {
        assert!(all.contains(needle), "missing {needle:?}:\n{all}");
    }
    assert!(!all.contains("Claude"), "{all}");
}

#[test]
fn help_copy_uses_assistant_and_priority_wording() {
    let (mut app, _dir) = rich_app();
    app.guide.panel_expanded.push(PanelSection::Help);
    let rows = row_texts(&app, 300);
    let all = rows.join("\n");
    for needle in [
        "A separate assistant, a second model run",
        "Priorities and findings are the assistant's pointers, not verdicts",
        "Priorities and findings are pointers, not verdicts. Only your own comments are exported.",
        "it points, you judge.",
    ] {
        assert!(all.contains(needle), "missing {needle:?}:\n{all}");
    }
    for (label, text) in [
        ("Priority", "H read closely"),
        ("", "the assistant's estimate of risk"),
        ("Findings", "\u{25b2} high priority"),
        ("Claims", "the assistant tests each one."),
        ("Not looked at", "files the assistant did not examine"),
    ] {
        assert!(
            rows.iter()
                .any(|r| r.starts_with(&format!("  {label}")) && r.contains(text)),
            "missing {label:?} {text:?}:\n{all}"
        );
    }
    assert!(
        all.contains("? does not mean low, and L does not mean safe."),
        "{all}"
    );
    assert!(
        !all.contains("AI review") && !all.contains("model's opinion"),
        "{all}"
    );
}

#[test]
fn panel_hint_and_help_popup_advertise_the_help() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, &two_chunks());
    app.load_guide(path);
    app.message = None;
    assert!(
        status_line(&app).contains("? how does this work"),
        "{}",
        status_line(&app)
    );
    let help: String = crate::input::guide_keys::guide_help_lines()
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        help.contains("? in the Overview panel, :assisted help   how assisted review works"),
        "{help}"
    );
}

/// T13 in a guided review: `Enter` on the `┄ ✓ C1 …` chunk header row of an approved hunk opens it. T17 widened the
/// rule to the whole chunk (here a chunk of one hunk, so the same result, but the message names the chunk). The chunk
/// row is the first row of the stop, so it is where readers press it.
#[test]
fn enter_on_chunk_header_row_opens_the_approved_hunk_below_it() {
    let (mut app, _) = app_with(vec![two_far_hunks()]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(
        &path,
        &guide_json(&[
            r#"{"id":"C1","title":"T C1","ranges":[{"file":"src/long.rs","side":"new","start":31,"end":31}]}"#.to_string(),
            r#"{"id":"C2","title":"T C2","ranges":[{"file":"src/long.rs","side":"new","start":100,"end":101}]}"#.to_string(),
        ]),
    );
    app.load_guide(path);
    app.guide_next_stop();
    app.guide_approve_current_chunk();
    assert!(
        app.should_collapse_hunk(0, 0),
        "approving collapses the hunk"
    );
    let header_row = app
        .line_annotations
        .iter()
        .position(|a| {
            matches!(
                a,
                AnnotatedLine::GuideChunkHeader {
                    file_idx: 0,
                    hunk_idx: 0,
                    ..
                }
            )
        })
        .expect("chunk header row above the approved hunk");
    app.diff_state.cursor_line = header_row;
    assert!(
        app.guide_toggle_chunk_collapse(),
        "Enter on the chunk row is handled"
    );
    assert!(!app.should_collapse_hunk(0, 0), "the hunk is open");
    assert!(app.is_hunk_reviewed(0, 0), "and still reviewed");
    assert_eq!(message(&app), "C1 expanded");
    let row = app
        .line_annotations
        .iter()
        .position(|a| {
            matches!(
                a,
                AnnotatedLine::GuideChunkHeader {
                    file_idx: 0,
                    hunk_idx: 0,
                    ..
                }
            )
        })
        .unwrap();
    app.diff_state.cursor_line = row;
    assert!(app.guide_toggle_chunk_collapse());
    assert!(app.should_collapse_hunk(0, 0), "Enter again closes it");
}

/// Off a chunk header row, the guide hook declines and leaves the cursor alone.
#[test]
fn guide_toggle_chunk_declines_off_chunk_header_rows() {
    let (mut app, _) = app_with(vec![two_far_hunks()]);
    let _dir = load_two(&mut app);
    app.diff_state.cursor_line = 0;
    assert!(!app.guide_toggle_chunk_collapse());
    assert_eq!(app.diff_state.cursor_line, 0);
}

// ---- T17: `Enter` on a chunk row opens or closes the whole chunk ----

const C1_TWO_FILES: &str = r#"{"id":"C1","title":"T C1","ranges":[{"file":"src/a.rs","side":"new","start":2,"end":2,"anchor_text":"let x = 1;"},{"file":"src/b.rs","side":"new","start":2,"end":2,"anchor_text":"let y = 1;"}]}"#;

fn load_json(app: &mut App, json: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assisted.json");
    write(&path, json);
    app.load_guide(path);
    close_panel(app);
    dir
}

/// A and B each with one hunk, both in chunk C1, the cursor on the chunk row above A's hunk.
fn app_with_chunk_across_two_files() -> (App, tempfile::TempDir) {
    let (mut app, _) = app();
    let dir = load_json(&mut app, &guide_json(&[C1_TWO_FILES.to_string()]));
    put_cursor_on_chunk_row(&mut app, 0);
    (app, dir)
}

fn chunk_row_of(app: &App, file_idx: usize) -> usize {
    app.line_annotations
        .iter()
        .position(|a| {
            matches!(
                a,
                AnnotatedLine::GuideChunkHeader { file_idx: f, hunk_idx: 0, .. } if *f == file_idx
            )
        })
        .expect("chunk header row")
}

fn put_cursor_on_chunk_row(app: &mut App, file_idx: usize) {
    app.diff_state.cursor_line = chunk_row_of(app, file_idx);
}

fn press_enter(app: &mut App) {
    crate::handler::handle_diff_action(app, crate::input::Action::SelectFile);
}

#[test]
fn enter_on_chunk_row_collapses_every_hunk_of_the_chunk() {
    let (mut app, _dir) = app_with_chunk_across_two_files();
    assert!(!app.should_collapse_hunk(0, 0) && !app.should_collapse_hunk(1, 0));

    press_enter(&mut app);

    assert!(app.should_collapse_hunk(0, 0), "A's hunk is closed");
    assert!(app.should_collapse_hunk(1, 0), "B's hunk is closed");
    assert_eq!(message(&app), "C1 collapsed");
    // The cursor stays on the same chunk row of A, wherever the rows went.
    assert_eq!(app.diff_state.cursor_line, chunk_row_of(&app, 0));
}

#[test]
fn enter_again_opens_them_all() {
    let (mut app, _dir) = app_with_chunk_across_two_files();
    press_enter(&mut app);
    assert!(app.should_collapse_hunk(0, 0) && app.should_collapse_hunk(1, 0));

    press_enter(&mut app);

    assert!(!app.should_collapse_hunk(0, 0) && !app.should_collapse_hunk(1, 0));
    assert_eq!(message(&app), "C1 expanded");
    assert_eq!(app.diff_state.cursor_line, chunk_row_of(&app, 0));
}

#[test]
fn chunk_with_one_open_hunk_collapses_on_enter() {
    let (mut app, _dir) = app_with_chunk_across_two_files();
    // Fold A's hunk with `Enter` on its own `@@` row: B's stays open.
    app.diff_state.cursor_line = app.hunk_header_line(0, 0).unwrap();
    press_enter(&mut app);
    assert!(app.should_collapse_hunk(0, 0) && !app.should_collapse_hunk(1, 0));

    put_cursor_on_chunk_row(&mut app, 0);
    press_enter(&mut app);

    assert!(
        app.should_collapse_hunk(0, 0) && app.should_collapse_hunk(1, 0),
        "any open hunk means the chunk closes"
    );
    assert_eq!(message(&app), "C1 collapsed");
}

/// `long.rs` (two hunks) and `b.rs`: C1 = long.rs hunk 0 and b.rs, C2 = long.rs hunk 1. Approving C1 leaves
/// `long.rs` itself unreviewed, so its chunk row stays drawn. The cursor is on C1's chunk row above long.rs hunk 0.
fn app_with_approved_chunk_across_two_files() -> (App, tempfile::TempDir) {
    let (mut app, _) = app_with(vec![two_far_hunks(), file("src/b.rs", "    let y = 1;")]);
    let c1 = r#"{"id":"C1","title":"T C1","ranges":[{"file":"src/long.rs","side":"new","start":31,"end":31},{"file":"src/b.rs","side":"new","start":2,"end":2,"anchor_text":"let y = 1;"}]}"#;
    let c2 = r#"{"id":"C2","title":"T C2","ranges":[{"file":"src/long.rs","side":"new","start":100,"end":101}]}"#;
    let dir = load_json(&mut app, &guide_json(&[c1.to_string(), c2.to_string()]));
    app.diff_state.cursor_line = app.hunk_header_line(0, 0).unwrap();
    app.guide_approve_current_chunk();
    assert!(app.is_hunk_reviewed(0, 0) && app.is_hunk_reviewed(1, 0));
    app.diff_state.cursor_line = chunk_row_of(&app, 0);
    (app, dir)
}

#[test]
fn approved_chunk_opens_whole_on_enter_and_stays_approved() {
    let (mut app, _dir) = app_with_approved_chunk_across_two_files();
    assert!(app.should_collapse_hunk(0, 0) && app.should_collapse_hunk(1, 0));

    press_enter(&mut app);

    assert!(!app.should_collapse_hunk(0, 0) && !app.should_collapse_hunk(1, 0));
    assert!(app.is_hunk_reviewed(0, 0) && app.is_hunk_reviewed(1, 0));
    assert_eq!(message(&app), "C1 expanded");
    // And closing it again returns to the approved look.
    press_enter(&mut app);
    assert!(app.should_collapse_hunk(0, 0) && app.should_collapse_hunk(1, 0));
    assert!(app.is_hunk_reviewed(0, 0) && app.is_hunk_reviewed(1, 0));
}

/// Every file's reviewed flag and sorted hunk marks, to compare before and after.
fn review_marks(app: &App) -> Vec<(PathBuf, bool, Vec<String>)> {
    let mut marks: Vec<_> = app
        .session
        .files
        .iter()
        .map(|(path, review)| {
            let mut hunks: Vec<String> = review.reviewed_hunks.iter().cloned().collect();
            hunks.sort();
            (path.clone(), review.reviewed, hunks)
        })
        .collect();
    marks.sort();
    marks
}

#[test]
fn chunk_toggle_never_changes_review_marks() {
    let (mut app, _dir) = app_with_chunk_across_two_files();
    let before = review_marks(&app);
    press_enter(&mut app);
    press_enter(&mut app);
    press_enter(&mut app);
    assert_eq!(review_marks(&app), before, "unreviewed stays unreviewed");
    assert!(!app.is_hunk_reviewed(0, 0) && !app.is_hunk_reviewed(1, 0));

    let (mut app, _dir) = app_with_approved_chunk_across_two_files();
    let approved = review_marks(&app);
    press_enter(&mut app);
    press_enter(&mut app);
    assert_eq!(review_marks(&app), approved, "approved stays approved");
    assert!(app.is_hunk_reviewed(0, 0) && app.is_hunk_reviewed(1, 0));
}

/// A whole-file stop (a file without hunks) follows the chunk like a hunk stop, through the file-level override.
#[test]
fn chunk_toggle_includes_whole_file_stops() {
    let hunks: Vec<DiffHunk> = Vec::new();
    let image = DiffFile {
        old_path: None,
        new_path: Some(PathBuf::from("img.png")),
        status: FileStatus::Modified,
        content_hash: DiffFile::compute_content_hash(&hunks),
        hunks,
        is_binary: true,
        is_too_large: false,
        is_commit_message: false,
    };
    let (mut app, _) = app_with(vec![file("src/a.rs", "    let x = 1;"), image]);
    let json = r#"{"id":"C1","title":"T C1","ranges":[{"file":"src/a.rs","side":"new","start":2,"end":2,"anchor_text":"let x = 1;"},{"file":"img.png"}]}"#;
    let _dir = load_json(&mut app, &guide_json(&[json.to_string()]));
    let idx = |name: &str| {
        app.diff_files
            .iter()
            .position(|f| f.display_path() == &PathBuf::from(name))
            .unwrap()
    };
    let (code, bin) = (idx("src/a.rs"), idx("img.png"));
    put_cursor_on_chunk_row(&mut app, code);
    assert!(!app.should_collapse_hunk(code, 0) && !app.should_collapse_file(bin));

    press_enter(&mut app);
    assert!(app.should_collapse_hunk(code, 0) && app.should_collapse_file(bin));
    assert!(!app.session.is_file_reviewed(&PathBuf::from("img.png")));

    press_enter(&mut app);
    assert!(!app.should_collapse_hunk(code, 0) && !app.should_collapse_file(bin));
}

/// The cursor on a rationale row (row 1 of the header block) stays on that row: the block keeps its rows when the
/// chunk collapses, and the cursor is re-found by (file, hunk, row) rather than left on a stale index. (Were the block
/// ever shorter afterwards, the cursor would fall back to its title row.)
#[test]
fn chunk_toggle_keeps_the_cursor_on_its_rationale_row() {
    let (mut app, _) = app();
    let c1 = r#"{"id":"C1","title":"T C1","rationale":"Both files change together.","ranges":[{"file":"src/a.rs","side":"new","start":2,"end":2,"anchor_text":"let x = 1;"},{"file":"src/b.rs","side":"new","start":2,"end":2,"anchor_text":"let y = 1;"}]}"#;
    let _dir = load_json(&mut app, &guide_json(&[c1.to_string()]));
    let title = chunk_row_of(&app, 0);
    assert!(matches!(
        app.line_annotations[title + 1],
        AnnotatedLine::GuideChunkHeader {
            file_idx: 0,
            hunk_idx: 0,
            row: 1
        }
    ));
    app.diff_state.cursor_line = title + 1;

    press_enter(&mut app);

    assert!(app.should_collapse_hunk(0, 0) && app.should_collapse_hunk(1, 0));
    let title = chunk_row_of(&app, 0);
    assert_eq!(
        app.diff_state.cursor_line,
        title + 1,
        "still on the rationale row"
    );
    assert!(matches!(
        app.line_annotations[app.diff_state.cursor_line],
        AnnotatedLine::GuideChunkHeader { row: 1, .. }
    ));
}

// ---- T18b: re-review rounds ----

/// C1 (src/a.rs) unchanged, C2 (src/b.rs) changed, C3 (src/c.rs) new, in round `round`.
fn round_guide(round: u32) -> serde_json::Value {
    serde_json::json!({
        "assisted_version": 1,
        "round": round,
        "chunks": [
            {"id": "C1", "title": "Alpha", "delta": "unchanged",
             "ranges": [range("src/a.rs", "let x = 1;")]},
            {"id": "C2", "title": "Bravo", "delta": "changed",
             "ranges": [range("src/b.rs", "let y = 1;")]},
            {"id": "C3", "title": "Charlie", "delta": "new",
             "ranges": [range("src/c.rs", "let z = 1;")]}
        ]
    })
}

fn round_app(guide: serde_json::Value) -> (App, tempfile::TempDir) {
    let mut app = three_file_app();
    let dir = load_value(&mut app, guide);
    (app, dir)
}

fn resolved(id: &str, file: &str, line: Option<u32>, title: &str) -> serde_json::Value {
    let mut f = serde_json::json!({
        "id": id, "level": "review", "title": title, "file": file, "status": "resolved",
        "body": "Detail text"
    });
    if let Some(l) = line {
        f["line"] = l.into();
    }
    f
}

#[test]
fn round_two_header_line_counts_deltas() {
    let (app, _d) = round_app(round_guide(2));
    let rows = row_texts(&app, 100);
    assert_eq!(
        rows[0], "round 2 \u{b7} 1 changed \u{b7} 1 new \u{b7} 1 unchanged",
        "{rows:#?}"
    );
}

#[test]
fn round_header_line_omits_zero_parts() {
    let mut g = round_guide(3);
    g["chunks"].as_array_mut().unwrap().pop();
    let (app, _d) = round_app(g);
    assert_eq!(
        row_texts(&app, 100)[0],
        "round 3 \u{b7} 1 changed \u{b7} 1 unchanged"
    );
}

#[test]
fn round_one_shows_no_round_text() {
    let mut texts_seen: Vec<String> = Vec::new();
    for g in [round_guide(1), {
        let mut g = round_guide(1);
        g.as_object_mut().unwrap().remove("round");
        g
    }] {
        let (mut app, _d) = round_app(g);
        app.guide.panel_expanded = vec![PanelSection::Findings];
        texts_seen.extend(row_texts(&app, 100));
        for (fi, hi) in [(0, 0), (1, 0), (2, 0)] {
            texts_seen.extend(texts(&app.guide_header_rows(fi, hi, 120)));
        }
    }
    for t in &texts_seen {
        assert!(
            !t.contains("round") && !t.contains("changed") && !t.contains("resolved"),
            "{t:?}"
        );
    }
    // Tour rows are laid out as before: id, two spaces, title.
    assert!(
        texts_seen
            .iter()
            .any(|t| t == "  C2  Bravo" || t.starts_with("  C2  Bravo ")),
        "{texts_seen:#?}"
    );
}

#[test]
fn tour_rows_carry_a_marker_after_the_id() {
    let (app, _d) = round_app(round_guide(2));
    let rows = row_texts(&app, 100);
    let at = |t: &str| rows[pos_of(&rows, t)].clone();
    let c2 = at("Bravo");
    assert!(
        c2.find("C2").unwrap() < c2.find("changed").unwrap()
            && c2.find("changed").unwrap() < c2.find("Bravo").unwrap(),
        "{c2:?}"
    );
    let c3 = at("Charlie");
    assert!(
        c3.find("C3").unwrap() < c3.find("new").unwrap()
            && c3.find("new").unwrap() < c3.find("Charlie").unwrap(),
        "{c3:?}"
    );
    let c1 = at("Alpha");
    assert!(!c1.contains("changed") && !c1.contains("new"), "{c1:?}");
}

#[test]
fn chunk_header_row_ends_in_the_round_suffix() {
    let (app, _d) = round_app(round_guide(2));
    let head = |fi| app.guide_header_rows(fi, 0, 140)[0].text.clone();
    assert!(
        head(1).ends_with(" \u{b7} changed since round 1"),
        "{}",
        head(1)
    );
    assert!(head(2).ends_with(" \u{b7} new in round 2"), "{}", head(2));
    assert!(!head(0).contains("round"), "{}", head(0));
    let (app, _d) = round_app(round_guide(3));
    let head = |fi| app.guide_header_rows(fi, 0, 140)[0].text.clone();
    assert!(
        head(1).ends_with(" \u{b7} changed since round 2"),
        "{}",
        head(1)
    );
    assert!(head(2).ends_with(" \u{b7} new in round 3"), "{}", head(2));
}

#[test]
fn chunk_header_row_fits_when_narrow_with_a_suffix() {
    use unicode_width::UnicodeWidthStr;
    let (app, _d) = round_app(round_guide(2));
    for w in [10, 20, 30, 40, 60, 80] {
        for fi in 0..3 {
            for r in app.guide_header_rows(fi, 0, w) {
                assert!(r.text.width() + 2 <= w.max(3), "w={w} {:?}", r.text);
            }
        }
    }
}

fn resolved_app() -> (App, tempfile::TempDir) {
    let mut g = round_guide(2);
    g["findings"] = serde_json::json!([
        resolved("F1", "src/b.rs", Some(2), "Fixed it"),
        {"id": "F2", "level": "attention", "title": "Still wrong", "file": "src/b.rs",
         "line": 2, "chunk": "C2"}
    ]);
    let (mut app, d) = round_app(g);
    close_panel(&mut app);
    (app, d)
}

#[test]
fn resolved_finding_row_reads_like_checked() {
    let (app, _d) = resolved_app();
    let rows = app.guide_finding_rows(0, 100);
    assert_eq!(
        rows[0].text,
        "\u{2713} resolved since round 1 \u{b7} Fixed it"
    );
    assert_eq!(rows[0].level, crate::guide::model::FindingLevel::Checked);
    assert!(rows[0].is_title);
    assert_eq!(rows[1].text, "  Detail text", "the body row as today");
    assert_eq!(
        app.guide_finding_rows(1, 100)[0].level,
        crate::guide::model::FindingLevel::Attention
    );
}

#[test]
fn resolved_findings_do_not_count() {
    let (app, _d) = resolved_app();
    let head = app.guide_header_rows(1, 0, 140)[0].text.clone();
    assert!(
        head.contains("\u{25b2}1") && !head.contains("\u{2713}1"),
        "{head}"
    );
    assert!(!head.contains("\u{25b3}"), "{head}");
    let mut only = round_guide(2);
    only["findings"] = serde_json::json!([resolved("F1", "src/b.rs", Some(2), "Fixed it")]);
    let (mut app, _d) = round_app(only);
    close_panel(&mut app);
    let head = app.guide_header_rows(1, 0, 140)[0].text.clone();
    assert!(
        !head.contains('\u{25b2}') && !head.contains('\u{25b3}') && !head.contains('\u{2713}'),
        "{head}"
    );
    let rows = row_texts(&app, 120);
    let c2 = &rows[pos_of(&rows, "Bravo")];
    assert!(
        !c2.contains('\u{25b3}') && !c2.contains('\u{2713}'),
        "{c2:?}"
    );
    let list = &rows[pos_of(&rows, "Findings (1)")];
    assert!(
        !list.contains('\u{25b3}') && !list.contains('\u{2713}'),
        "{list:?}"
    );
}

#[test]
fn f_skips_resolved_findings() {
    let mut only = round_guide(2);
    only["findings"] = serde_json::json!([resolved("F1", "src/b.rs", Some(2), "Fixed it")]);
    let (mut app, _d) = round_app(only);
    close_panel(&mut app);
    app.handle_guide_action(GuideAction::NextFinding);
    assert_eq!(message(&app), "no findings in the diff");
    let (mut app, _d) = resolved_app();
    app.handle_guide_action(GuideAction::NextFinding);
    assert_eq!(app.guide_current_chunk(), Some(1));
    app.handle_guide_action(GuideAction::NextFinding);
    assert_eq!(message(&app), "last finding", "only F2 is a stop for `f`");
}

#[test]
fn overview_findings_list_shows_resolved_ones() {
    let (mut app, _d) = resolved_app();
    app.guide.panel_expanded = vec![PanelSection::Findings];
    let rows = row_texts(&app, 120);
    let r = &rows[pos_of(&rows, "resolved since round 1 \u{b7} Fixed it")];
    assert!(r.contains('\u{2713}') && r.contains("src/b.rs:2"), "{r:?}");
}

#[test]
fn resolved_finding_without_an_anchor_is_history() {
    let mut g = round_guide(2);
    g["findings"] = serde_json::json!([
        resolved("F1", "src/b.rs", Some(99), "Gone from the diff"),
        resolved("F2", "src/gone.rs", None, "Code removed")
    ]);
    let (mut app, _d) = round_app(g);
    assert!(app.guide_loaded(), "{:?}", app.guide.error);
    let loaded = app.guide.loaded.as_ref().unwrap();
    assert!(
        loaded.anchored.unanchored.is_empty(),
        "{:?}",
        loaded.anchored.unanchored
    );
    assert!(loaded.anchored.findings.is_empty());
    assert!(!app.guide_status_text().unwrap().contains("unanchored"));
    app.guide.panel_expanded = vec![PanelSection::Findings];
    let rows = row_texts(&app, 120);
    assert!(!rows.iter().any(|r| r.contains("Unanchored")), "{rows:#?}");
    let a = &rows[pos_of(&rows, "Gone from the diff")];
    assert!(a.contains("resolved since round 1"), "{a:?}");
    let b = &rows[pos_of(&rows, "Code removed")];
    assert!(
        b.contains("resolved since round 1") && !b.contains("src/gone.rs"),
        "{b:?}"
    );
}

#[test]
fn open_finding_without_a_line_is_unanchored_not_a_load_error() {
    let mut g = round_guide(2);
    g["findings"] = serde_json::json!([
        {"id": "F9", "level": "review", "title": "No line", "file": "src/b.rs"}
    ]);
    let (app, _d) = round_app(g);
    assert!(app.guide_loaded(), "{:?}", app.guide.error);
    let loaded = app.guide.loaded.as_ref().unwrap();
    assert_eq!(loaded.anchored.unanchored.len(), 1);
    assert!(loaded.anchored.unanchored[0].what.starts_with("F9"));
    assert_eq!(loaded.anchored.unanchored[0].reason.to_string(), "no line");
    assert!(app.guide_status_text().unwrap().ends_with("1 unanchored"));
}

#[test]
fn resolved_row_heights_agree_with_what_is_drawn() {
    for mode in [DiffViewMode::Unified, DiffViewMode::SideBySide] {
        let (mut app, _d) = finding_app(&[
            r#"{"id":"F1","level":"review","title":"Fixed it","file":"src/a.rs","line":2,"status":"resolved","body":"Detail text"}"#.to_string(),
        ]);
        let drawn = draw_rows(&mut app, mode);
        assert!(
            drawn
                .iter()
                .any(|r| r.contains("\u{2713} resolved since round 1 \u{b7} Fixed it")),
            "{mode:?}: {drawn:#?}"
        );
        let idxs = finding_row_idxs(&app);
        assert_eq!(idxs.len(), 2, "{mode:?}");
        for i in idxs {
            assert_eq!(crate::ui::row_height::annotation_row_height(&app, i), 1);
        }
        let total: usize = app
            .diff_files
            .iter()
            .enumerate()
            .map(|(i, f)| app.effective_file_height(i, f))
            .sum();
        assert_eq!(total, app.line_annotations.len(), "{mode:?}");
    }
}

#[test]
fn next_stop_without_a_bookmark_goes_to_the_first_unreviewed_stop() {
    let (mut app, _d) = round_app(round_guide(2));
    close_panel(&mut app);
    app.guide_next_stop();
    app.guide_approve_current_chunk(); // C1 approved (its file collapses), on to C2
    app.guide_approve_current_chunk(); // C2 approved, on to C3
    assert!(
        app.is_hunk_reviewed(0, 0) && app.is_hunk_reviewed(1, 0) && !app.is_hunk_reviewed(2, 0)
    );
    app.guide.tour_pos = None; // what a (re)load leaves
    app.move_cursor_to_annotation(0); // a's collapsed file header
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((2, 0)));
    assert_eq!(app.guide.tour_pos, Some(2));
}

#[test]
fn next_stop_without_a_bookmark_goes_to_the_first_stop_when_all_or_none_reviewed() {
    let (mut app, _d) = round_app(round_guide(2));
    close_panel(&mut app);
    app.move_cursor_to_annotation(0);
    app.guide_next_stop();
    assert_eq!(cursor_hunk(&app), Some((0, 0)), "nothing reviewed");
    for _ in 0..3 {
        app.guide_approve_current_chunk(); // each approval moves on to the next open chunk
    }
    assert!((0..3).all(|i| app.is_hunk_reviewed(i, 0)));
    app.guide.tour_pos = None;
    app.rebuild_annotations();
    app.move_cursor_to_annotation(0);
    app.guide_next_stop();
    // Every file is collapsed now, so the tour lands on the first stop's file header, not on a hunk row.
    assert!(
        matches!(
            app.line_annotations.get(app.diff_state.cursor_line),
            Some(AnnotatedLine::FileHeader { file_idx: 0 })
        ),
        "everything reviewed"
    );
    assert_eq!(app.guide.tour_pos, Some(0));
}

#[test]
fn pending_overview_title_says_preparing() {
    let (app, _d) = round_app(serde_json::json!({
        "assisted_version": 1, "status": "pending", "chunks": []}));
    assert!(app.guide_pending());
    let (left, _) = app.guide_panel_title(200);
    assert_eq!(
        left,
        " Overview \u{b7} preparing \u{b7} pointers, not verdicts "
    );
}

fn local_hhmm(t: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(t)
        .unwrap()
        .with_timezone(&chrono::Local)
        .format("%H:%M")
        .to_string()
}

#[test]
fn overview_title_time_is_local() {
    let (app, _d) = rich_app();
    let (left, _) = app.guide_panel_title(200);
    let want = format!(" \u{b7} {} \u{b7} 74s", local_hhmm("2026-01-02T13:40:12Z"));
    assert!(left.contains(&want), "{left:?} should contain {want:?}");
}
