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
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide · not in a chunk · 0/2 approved")
    );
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
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide · not in a chunk · 0/2 approved")
    );
    assert!(
        message(&app).starts_with("guide: reload failed: "),
        "{}",
        message(&app)
    );
    // The next good write loads.
    write(&path, &guide_json(&[chunk("C1", "src/a.rs", "let x = 1;")]));
    app.reload_guide();
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide · not in a chunk · 0/2 approved")
    );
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
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide · not in a chunk · 0/2 approved")
    );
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
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide · not in a chunk · 0/2 approved")
    );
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
        Some("guide · not in a chunk · 0/2 approved · 1 unanchored")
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
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide · not in a chunk · 0/2 approved")
    );
}

#[test]
fn guide_load_and_reload_commands() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &two_chunks());
    app.run_guide_command(&format!("load {}", path.display()));
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide · not in a chunk · 0/2 approved")
    );
    write(&path, &guide_json(&[chunk("C1", "src/a.rs", "let x = 1;")]));
    app.run_guide_command("reload");
    // b's hunk is now outside every chunk: the implicit chunk makes it 2.
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide · not in a chunk · 0/2 approved")
    );
}

#[test]
fn bare_guide_command_shows_status_text() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &two_chunks());
    app.load_guide(path);
    app.run_guide_command("");
    assert_eq!(message(&app), "guide · not in a chunk · 0/2 approved");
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
        render(&app).contains("guide · not in a chunk · 0/2 approved"),
        "{}",
        render(&app)
    );
}

// ---- T4: tour navigation (`>` / `<`), bookmark, status segment, hint line ----

use crate::input::{Action, GuideAction, guide_keys::map_guide_normal_key};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn load_two(app: &mut App) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &two_chunks());
    app.load_guide(path);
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
    let path = dir.path().join("guide.json");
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

/// Approving a chunk whose file stays open (another chunk still has hunks there) keeps the cursor on the
/// approved stop's hunk header, so a second `a` unapproves (SPEC §8.5: the cursor stays put).
#[test]
fn approve_keeps_the_cursor_on_its_stop_when_the_file_stays_open() {
    let (mut app, _) = app_with(vec![two_far_hunks()]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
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
        Some((0, 0)),
        "cursor stays on the approved stop"
    );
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
    let path = dir.path().join("guide.json");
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
    let path = dir.path().join("guide.json");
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

#[test]
fn next_stop_reveals_reviewed_hunk() {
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
    assert_eq!(cursor_hunk(&app), Some((1, 0)));
    assert!(!app.should_collapse_hunk(1, 0), "target hunk is revealed");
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
    let path = dir.path().join("guide.json");
    write(
        &path,
        r#"{"guide_version":1,"chunks":[
          {"id":"C1","title":"T","risk":{"level":"high","source":"judge"},
           "ranges":[{"file":"src/a.rs","side":"new","start":2,"end":2,"anchor_text":"let x = 1;"}]},
          {"id":"C2","title":"U",
           "ranges":[{"file":"src/b.rs","side":"new","start":2,"end":2,"anchor_text":"let y = 1;"}]}]}"#,
    );
    app.load_guide(path);
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide · not in a chunk · 0/2 approved")
    );
    app.guide_next_stop();
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide C1 1/1 · H · 0/2 approved")
    );
    app.guide_next_stop();
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide C2 1/1 · ? · 0/2 approved")
    );
    assert_eq!(app.guide_current_chunk(), Some(1));
}

#[test]
fn status_names_implicit_chunk_with_dash() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
    write(&path, &guide_json(&[chunk("C1", "src/a.rs", "let x = 1;")]));
    app.load_guide(path);
    app.guide_next_stop();
    app.guide_next_stop();
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide — 1/1 · ? · 0/2 approved")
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
    assert!(message(&app).starts_with("guide: "), "{}", message(&app));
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
    let path = dir.path().join("guide.json");
    let c1 = r#"{"id":"C1","title":"T","ranges":[
        {"file":"src/a.rs","side":"new","start":2,"end":2,"anchor_text":"let x = 1;"},
        {"file":"src/b.rs","side":"new","start":2,"end":2,"anchor_text":"let y = 1;"}]}"#;
    write(
        &path,
        &guide_json(&[c1.to_string(), chunk("C2", "src/c.rs", "let z = 1;")]),
    );
    app.load_guide(path);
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
    // Reviewed hunks collapse; the cursor is still on the stop's file.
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
fn approve_keeps_cursor_and_names_next_chunk() {
    let (mut app, _dir) = three_files();
    app.guide_next_stop();
    let before = cursor_hunk(&app);
    app.guide_approve_current_chunk();
    assert_eq!(message(&app), "approved C1 · > for C2");
    assert_eq!(app.guide.tour_pos, Some(0));
    assert_eq!(app.diff_state.current_file_idx, 0);
    assert!(before.is_some());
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
    let path = dir.path().join("guide.json");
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
    let path = dir.path().join("guide.json");
    write(
        &path,
        r#"{"guide_version":1,"chunks":[{"id":"C1","title":"T","ranges":[{"file":"src/b.rs"}]}]}"#,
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
    assert_eq!(message(&app), "not in a guide chunk");
    assert_eq!(app.session.reviewed_count(), 0);
}

#[test]
fn shared_hunk_counts_for_both_chunks() {
    let (mut app, _) = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guide.json");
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
        Some("guide C1 1/2 · ? · 0/2 approved")
    );
    app.guide_approve_current_chunk();
    assert_eq!(
        app.guide_status_text().as_deref(),
        Some("guide C1 1/2 · ? · 1/2 approved")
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
    let path = dir.path().join("guide.json");
    write(&path, &guide_json(chunks));
    app.load_guide(path);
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
    let rows = app.guide_header_rows(0, 0, 40);
    assert_eq!(rows[0].text, "┄ C1 · Batch · risk H (judge) · 1/1");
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
    assert_eq!(first[1].text, "  judge: why");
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
    assert_eq!(texts(&rows), vec!["┄ ✓ C1 · Batch · risk H (judge) · 1/1"]);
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
    assert_eq!(rows[0].text, "┄ C1 · One · risk ? · 1/1 · also C3");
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
    assert_eq!(rows[0].text, "┄ — · Not in any chunk · risk ? · 1/1");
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
