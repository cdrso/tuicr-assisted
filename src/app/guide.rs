//! Review guide state on `App`: load, reload on file change, re-anchor, `:guide` commands, status text.
//!
//! The guide file is owned by an external producer; tuicr only reads it (SPEC §8.1). Parsing is
//! `crate::guide::parse_guide`, anchoring is `crate::guide::anchor::anchor`. Nothing here calls a model or
//! infers risk (SPEC P10).

use std::path::PathBuf;
use std::time::{Instant, SystemTime};

use super::*;
use crate::guide::anchor::{Anchored, anchor};
use crate::guide::{Guide, parse_guide};

/// A parsed guide with its current anchoring against the diff on screen.
#[derive(Debug, Clone)]
pub struct LoadedGuide {
    pub guide: Guide,
    pub anchored: Anchored,
    pub warnings: Vec<String>,
}

/// What `App` keeps about the guide. `path` is `None` when no guide was ever requested.
#[derive(Debug)]
pub struct GuideState {
    pub path: Option<PathBuf>,
    pub loaded: Option<LoadedGuide>,
    /// Last load or reload error. A failed reload keeps `loaded` (the previous guide).
    pub error: Option<String>,
    /// `:guide off` turns this false; the plain diff returns (P1).
    pub decorations: bool,
    /// (mtime, len) of the guide file at the last read attempt; `None` when it could not be read.
    stamp: Option<(SystemTime, u64)>,
    last_poll: Option<Instant>,
}

impl Default for GuideState {
    fn default() -> Self {
        Self {
            path: None,
            loaded: None,
            error: None,
            decorations: true,
            stamp: None,
            last_poll: None,
        }
    }
}

fn file_stamp(path: &std::path::Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn read_guide(path: &std::path::Path) -> std::result::Result<crate::guide::ParsedGuide, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_guide(&text).map_err(|e| e.to_string())
}

impl App {
    pub fn guide_loaded(&self) -> bool {
        self.guide.loaded.is_some()
    }

    /// Set the guide path and read it. Any problem leaves tuicr running without a guide and shows
    /// `guide: <error>`; never a non-zero exit.
    pub fn load_guide(&mut self, path: PathBuf) {
        self.guide.stamp = file_stamp(&path);
        let result = read_guide(&path);
        self.guide.path = Some(path);
        self.guide.loaded = None;
        match result {
            Ok(parsed) => {
                self.guide.error = None;
                self.install_guide(parsed);
                self.warn_about_guide_warnings();
            }
            Err(e) => {
                self.set_warning(format!("guide: {e}"));
                self.guide.error = Some(e);
            }
        }
    }

    /// Re-read the guide file. A failure keeps the previous guide.
    pub fn reload_guide(&mut self) {
        let Some(path) = self.guide.path.clone() else {
            self.set_warning("guide: no guide loaded (use :guide load <path>)");
            return;
        };
        self.guide.stamp = file_stamp(&path);
        match read_guide(&path) {
            Ok(parsed) => {
                self.guide.error = None;
                self.install_guide(parsed);
                if !self.warn_about_guide_warnings() {
                    self.set_message("guide: reloaded");
                }
            }
            Err(e) => {
                self.set_warning(format!("guide: reload failed: {e}"));
                self.guide.error = Some(e);
            }
        }
    }

    fn warn_about_guide_warnings(&mut self) -> bool {
        let Some(loaded) = &self.guide.loaded else {
            return false;
        };
        let Some(first) = loaded.warnings.first() else {
            return false;
        };
        let msg = format!(
            "guide: {} warning(s), first: {first}",
            loaded.warnings.len()
        );
        self.set_warning(msg);
        true
    }

    fn install_guide(&mut self, parsed: crate::guide::ParsedGuide) {
        let anchored = anchor(&parsed.guide, &self.diff_files);
        self.guide.loaded = Some(LoadedGuide {
            guide: parsed.guide,
            anchored,
            warnings: parsed.warnings,
        });
        self.after_guide_anchor_change();
    }

    /// True when the guide file's (mtime, len) differs from the last read, i.e. a reload is due.
    /// Callable without the poll timer so tests need not sleep.
    pub fn guide_file_changed(&self) -> bool {
        match &self.guide.path {
            Some(path) => file_stamp(path) != self.guide.stamp,
            None => false,
        }
    }

    /// Reload the guide if its file changed. Returns true when it reloaded (redraw needed).
    pub fn reload_guide_if_changed(&mut self) -> bool {
        if !self.guide_file_changed() {
            return false;
        }
        self.reload_guide();
        true
    }

    /// Timer-driven check on the `review_watch_interval_ms` cadence (disabled with it).
    pub fn poll_guide_changes(&mut self) -> bool {
        if self.guide.path.is_none() {
            return false;
        }
        let Some(interval) = self.review_watch_interval else {
            return false;
        };
        if self.guide.last_poll.is_some_and(|t| t.elapsed() < interval) {
            return false;
        }
        self.guide.last_poll = Some(Instant::now());
        self.reload_guide_if_changed()
    }

    /// Re-anchor the loaded guide against `diff_files` (after a diff reload).
    pub(in crate::app) fn reanchor_guide(&mut self) {
        let Some(loaded) = &self.guide.loaded else {
            return;
        };
        let anchored = anchor(&loaded.guide, &self.diff_files);
        if let Some(loaded) = &mut self.guide.loaded {
            loaded.anchored = anchored;
        }
        self.after_guide_anchor_change();
    }

    /// Rebuild annotations after the anchoring changed and put the cursor back where it was
    /// (AGENTS.md invariant 2: restore must go through `move_cursor_to_annotation`).
    fn after_guide_anchor_change(&mut self) {
        let anchor = self.capture_guide_cursor_anchor();
        self.rebuild_annotations();
        if let Some(anchor) = anchor {
            self.restore_guide_cursor_anchor(&anchor);
        }
    }

    fn capture_guide_cursor_anchor(&self) -> Option<PrCursorAnchor> {
        let annotation = self.line_annotations.get(self.diff_state.cursor_line)?;
        let (file_idx, old_lineno, new_lineno) = match annotation {
            AnnotatedLine::DiffLine {
                file_idx,
                old_lineno,
                new_lineno,
                ..
            }
            | AnnotatedLine::SideBySideLine {
                file_idx,
                old_lineno,
                new_lineno,
                ..
            } => (*file_idx, *old_lineno, *new_lineno),
            other => (annotation_file_idx(other)?, None, None),
        };
        let path = self.diff_files.get(file_idx)?.display_path().clone();
        Some(PrCursorAnchor {
            path,
            new_lineno,
            old_lineno,
        })
    }

    fn restore_guide_cursor_anchor(&mut self, anchor: &PrCursorAnchor) {
        let mut exact: Option<usize> = None;
        let mut old_side: Option<usize> = None;
        let mut file_first: Option<usize> = None;
        for (idx, ann) in self.line_annotations.iter().enumerate() {
            let (file_idx, new_lineno, old_lineno) = match ann {
                AnnotatedLine::DiffLine {
                    file_idx,
                    new_lineno,
                    old_lineno,
                    ..
                }
                | AnnotatedLine::SideBySideLine {
                    file_idx,
                    new_lineno,
                    old_lineno,
                    ..
                } => (*file_idx, *new_lineno, *old_lineno),
                AnnotatedLine::HunkHeader { file_idx, .. }
                | AnnotatedLine::FileHeader { file_idx, .. } => (*file_idx, None, None),
                _ => continue,
            };
            let Some(file) = self.diff_files.get(file_idx) else {
                continue;
            };
            if file.display_path() != &anchor.path {
                continue;
            }
            file_first.get_or_insert(idx);
            if anchor.new_lineno.is_some() && new_lineno == anchor.new_lineno {
                exact = Some(idx);
                break;
            }
            if anchor.old_lineno.is_some() && old_lineno == anchor.old_lineno {
                old_side = Some(idx);
            }
        }
        let target = exact.or(old_side).or(file_first).unwrap_or(0);
        self.move_cursor_to_annotation(target);
    }

    /// `:guide` and its subcommands (SPEC §8.2). Bare `:guide` shows the status until the panel exists.
    pub fn run_guide_command(&mut self, args: &str) {
        let args = args.trim();
        let (word, rest) = match args.split_once(char::is_whitespace) {
            Some((w, r)) => (w, r.trim()),
            None => (args, ""),
        };
        match (word, rest) {
            ("", _) => {
                let text = self
                    .guide_status_text()
                    .unwrap_or_else(|| "guide: none loaded (use :guide load <path>)".to_string());
                self.set_message(text);
            }
            ("load", path) if !path.is_empty() => self.load_guide(PathBuf::from(path)),
            ("load", _) => self.set_warning("usage: :guide load <path>"),
            ("reload", "") => self.reload_guide(),
            ("off", "") => self.set_guide_decorations(false),
            ("on", "") => self.set_guide_decorations(true),
            _ => self.set_warning(format!("unknown :guide command: {args}")),
        }
    }

    fn set_guide_decorations(&mut self, on: bool) {
        if self.guide.path.is_none() {
            self.set_warning("guide: none loaded (use :guide load <path>)");
            return;
        }
        self.guide.decorations = on;
        self.after_guide_anchor_change();
    }

    /// Header segment: `guide · 3 chunks[ · 1 unanchored]`, `guide off`, `guide error`; `None` without a
    /// guide path.
    pub fn guide_status_text(&self) -> Option<String> {
        self.guide.path.as_ref()?;
        if !self.guide.decorations {
            return Some("guide off".to_string());
        }
        let Some(loaded) = &self.guide.loaded else {
            return Some("guide error".to_string());
        };
        let n = loaded.guide.chunks.len();
        let mut text = format!("guide · {n} chunk{}", if n == 1 { "" } else { "s" });
        let unanchored = loaded.anchored.unanchored.len();
        if unanchored > 0 {
            text.push_str(&format!(" · {unanchored} unanchored"));
        }
        Some(text)
    }
}
