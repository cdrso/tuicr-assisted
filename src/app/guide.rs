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
    /// Tour bookmark: index into the flattened stop list of the last stop reached (SPEC §8.4).
    pub tour_pos: Option<usize>,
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
            tour_pos: None,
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
        let stamp = file_stamp(&path);
        match read_guide(&path) {
            Ok(parsed) => {
                self.guide.stamp = stamp;
                self.guide.path = Some(path);
                self.guide.error = None;
                self.install_guide(parsed);
                self.warn_about_guide_warnings();
            }
            Err(e) => {
                // D23: a failed load keeps the current guide (and the path it watches); only with no guide
                // yet does the failed path become the guide path, so the header can say `guide error`.
                if self.guide.loaded.is_none() {
                    self.guide.stamp = stamp;
                    self.guide.path = Some(path);
                }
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
        self.guide.tour_pos = None;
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

    // ---- tour (SPEC §8.4) ----

    /// The flattened stop list in `anchored.chunks` order (implicit chunk last): `(chunk position in
    /// anchored.chunks, stop index in that chunk)`.
    fn guide_tour(&self) -> Vec<(usize, usize)> {
        let Some(loaded) = &self.guide.loaded else {
            return Vec::new();
        };
        loaded
            .anchored
            .chunks
            .iter()
            .enumerate()
            .flat_map(|(ci, c)| (0..c.stops.len()).map(move |si| (ci, si)))
            .collect()
    }

    /// Tour indices whose stop is the hunk (or whole file) under the cursor, ascending.
    fn guide_cursor_candidates(&self, tour: &[(usize, usize)]) -> Vec<usize> {
        let Some(loaded) = &self.guide.loaded else {
            return Vec::new();
        };
        let Some(annotation) = self.line_annotations.get(self.diff_state.cursor_line) else {
            return Vec::new();
        };
        let (file_idx, hunk_idx) = match annotation {
            AnnotatedLine::HunkHeader { file_idx, hunk_idx }
            | AnnotatedLine::DiffLine {
                file_idx, hunk_idx, ..
            }
            | AnnotatedLine::SideBySideLine {
                file_idx, hunk_idx, ..
            } => (*file_idx, Some(*hunk_idx)),
            other => match annotation_file_idx(other) {
                Some(f) => (f, None),
                None => return Vec::new(),
            },
        };
        let Some(file) = self.diff_files.get(file_idx) else {
            return Vec::new();
        };
        // A collapsed file (e.g. just approved) shows only its header row: every stop in it is under the cursor.
        let collapsed = matches!(annotation, AnnotatedLine::FileHeader { .. })
            && self.should_collapse_file(file_idx);
        tour.iter()
            .enumerate()
            .filter(|(_, (ci, si))| {
                let stop = &loaded.anchored.chunks[*ci].stops[*si];
                stop.path == *file.display_path() && (collapsed || stop.hunk_idx == hunk_idx)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// The bookmark, if it still points into the tour (a re-anchor can shrink it).
    fn guide_bookmark(&self, tour_len: usize) -> Option<usize> {
        self.guide.tour_pos.filter(|&i| i < tour_len)
    }

    /// The tour index of the stop under the cursor. A hunk that is a stop in several chunks counts as its
    /// occurrence at or after the bookmark (`forward`), or at or before it (`!forward`).
    fn guide_current_stop(&self, tour: &[(usize, usize)], forward: bool) -> Option<usize> {
        let cands = self.guide_cursor_candidates(tour);
        let bookmark = self.guide_bookmark(tour.len());
        match (bookmark, forward) {
            (Some(b), true) => cands
                .iter()
                .copied()
                .find(|&i| i >= b)
                .or(cands.last().copied()),
            (Some(b), false) => cands
                .iter()
                .rev()
                .copied()
                .find(|&i| i <= b)
                .or(cands.first().copied()),
            (None, true) => cands.first().copied(),
            (None, false) => cands.last().copied(),
        }
    }

    /// Position in `anchored.chunks` of the chunk of the stop under the cursor.
    pub fn guide_current_chunk(&self) -> Option<usize> {
        let tour = self.guide_tour();
        let i = self.guide_current_stop(&tour, true)?;
        Some(tour[i].0)
    }

    pub fn handle_guide_action(&mut self, a: crate::input::GuideAction) {
        match a {
            crate::input::GuideAction::NextStop => self.guide_next_stop(),
            crate::input::GuideAction::PrevStop => self.guide_prev_stop(),
            crate::input::GuideAction::Approve => self.guide_approve_current_chunk(),
        }
    }

    pub fn guide_next_stop(&mut self) {
        self.guide_step(true);
    }

    pub fn guide_prev_stop(&mut self) {
        self.guide_step(false);
    }

    fn guide_step(&mut self, forward: bool) {
        let tour = self.guide_tour();
        if tour.is_empty() {
            if self.guide_loaded() {
                self.set_message("guide: no stops to tour");
            }
            return;
        }
        let from = self
            .guide_current_stop(&tour, forward)
            .or_else(|| self.guide_bookmark(tour.len()));
        let mut idx: isize = match (from, forward) {
            (Some(i), true) => i as isize + 1,
            (Some(i), false) => i as isize - 1,
            (None, true) => 0,
            (None, false) => -1,
        };
        let step: isize = if forward { 1 } else { -1 };
        loop {
            if idx < 0 {
                self.set_message("start of tour");
                return;
            }
            if idx as usize >= tour.len() {
                let (approved, total) = self.guide_approved_counts();
                self.set_message(format!(
                    "end of tour \u{b7} {approved}/{total} chunks approved"
                ));
                return;
            }
            let (ci, si) = tour[idx as usize];
            let stop = self.guide.loaded.as_ref().unwrap().anchored.chunks[ci].stops[si].clone();
            match self.guide_land_on(&stop) {
                Ok(()) => {
                    self.guide.tour_pos = Some(idx as usize);
                    return;
                }
                Err(msg) => self.set_message(msg),
            }
            idx += step;
        }
    }

    /// Move the cursor to a stop (SPEC §8.4). `Err(message)` when the stop cannot be shown.
    fn guide_land_on(
        &mut self,
        stop: &crate::guide::anchor::Stop,
    ) -> std::result::Result<(), String> {
        let Some(file_idx) = self
            .diff_files
            .iter()
            .position(|f| f.display_path() == &stop.path)
        else {
            return Err(format!("skipped {} (not in the diff)", stop.path.display()));
        };
        if !self.file_idx_passes_filter(file_idx) {
            return Err(format!(
                "skipped {} (hidden by a filter)",
                stop.path.display()
            ));
        }
        let mut changed = self.reveal_file_if_collapsed(file_idx);
        if let Some(h) = stop.hunk_idx
            && self.is_hunk_reviewed(file_idx, h)
        {
            self.reveal_reviewed_hunk(file_idx, h);
            changed = true;
        }
        if changed {
            self.rebuild_annotations();
        }
        self.jump_to_file(file_idx);
        if let Some(h) = stop.hunk_idx
            && let Some(line) = self.hunk_header_line(file_idx, h)
        {
            self.move_cursor_to_annotation(line);
            self.align_after_jump();
        }
        Ok(())
    }

    /// A stop is reviewed when its hunk key is in the session (hunk stop) or its file is reviewed (file stop).
    fn guide_stop_reviewed(&self, stop: &crate::guide::anchor::Stop) -> bool {
        match stop.hunk_idx {
            Some(h) => self
                .diff_files
                .iter()
                .position(|f| f.display_path() == &stop.path)
                .is_some_and(|f| self.is_hunk_reviewed(f, h)),
            None => self.session.is_file_reviewed(&stop.path),
        }
    }

    /// A chunk counts as approved when every one of its anchored stops is reviewed in the session.
    fn guide_chunk_approved(&self, chunk_pos: usize) -> bool {
        let Some(loaded) = &self.guide.loaded else {
            return false;
        };
        let c = &loaded.anchored.chunks[chunk_pos];
        !c.stops.is_empty() && c.stops.iter().all(|s| self.guide_stop_reviewed(s))
    }

    fn guide_approved_counts(&self) -> (usize, usize) {
        let Some(loaded) = &self.guide.loaded else {
            return (0, 0);
        };
        let total = loaded.anchored.chunks.len();
        let approved = (0..total).filter(|&i| self.guide_chunk_approved(i)).count();
        (approved, total)
    }

    fn guide_chunk_id(&self, chunk_pos: usize) -> String {
        let Some(loaded) = &self.guide.loaded else {
            return String::new();
        };
        loaded.anchored.chunks[chunk_pos]
            .chunk_idx
            .and_then(|g| loaded.guide.chunks.get(g))
            .map_or("\u{2014}".to_string(), |c| c.id.clone())
    }

    /// `a`: approve the current chunk, or unapprove it when it is already fully approved (SPEC §8.5).
    /// Marks hunks by idempotent insert of their review key, never through the `R` toggle. The cursor stays.
    pub fn guide_approve_current_chunk(&mut self) {
        let Some(ci) = self.guide_current_chunk() else {
            self.set_warning("not in a guide chunk");
            return;
        };
        let stops = self.guide.loaded.as_ref().unwrap().anchored.chunks[ci]
            .stops
            .clone();
        let approve = !self.guide_chunk_approved(ci);
        let cursor_anchor = self.capture_guide_cursor_anchor();
        self.revealed_reviewed_hunk = None;
        for stop in &stops {
            let Some(file_idx) = self
                .diff_files
                .iter()
                .position(|f| f.display_path() == &stop.path)
            else {
                continue;
            };
            let all_hunk_keys: Vec<String> = (0..self.diff_files[file_idx].hunks.len())
                .filter_map(|h| self.diff_files[file_idx].hunk_review_key(h))
                .collect();
            let key = stop
                .hunk_idx
                .and_then(|h| self.diff_files[file_idx].hunk_review_key(h));
            let Some(review) = self.session.get_file_mut(&stop.path) else {
                continue;
            };
            let was_reviewed = review.reviewed;
            match (stop.hunk_idx, key) {
                (Some(_), Some(key)) => {
                    if approve {
                        review.reviewed_hunks.insert(key);
                        review.reviewed = all_hunk_keys
                            .iter()
                            .all(|k| review.reviewed_hunks.contains(k));
                    } else {
                        review.reviewed_hunks.remove(&key);
                        review.reviewed = false;
                    }
                }
                (None, _) => review.reviewed = approve,
                _ => {}
            }
            if review.reviewed != was_reviewed {
                self.revealed_reviewed_file = None;
                self.collapse_override.remove(&stop.path);
            }
        }
        self.dirty = true;
        self.rebuild_annotations();
        if let Some(anchor) = &cursor_anchor {
            self.restore_guide_cursor_anchor(anchor);
        }
        // Approving can hide the cursor's file (hide-reviewed): follow upstream's advance behaviour.
        let cursor_file = self.diff_state.current_file_idx;
        if !self.file_idx_passes_filter(cursor_file) {
            self.advance_past_hidden_file(cursor_file);
        }
        let id = self.guide_chunk_id(ci);
        let total = self.guide.loaded.as_ref().unwrap().anchored.chunks.len();
        if !approve {
            self.set_message(format!("unapproved {id}"));
            return;
        }
        let open = |i: &usize| !self.guide_chunk_approved(*i) && self.guide_chunk_has_stops(*i);
        let after = (ci + 1..total).find(open);
        let before = (0..ci).find(open);
        let msg = match (after, before) {
            (Some(n), _) => format!("approved {id} \u{b7} > for {}", self.guide_chunk_id(n)),
            (None, Some(b)) => format!(
                "approved {id} \u{b7} {} still open (<)",
                self.guide_chunk_id(b)
            ),
            (None, None) => format!("approved {id} \u{b7} tour complete"),
        };
        self.set_message(msg);
    }

    fn guide_chunk_has_stops(&self, chunk_pos: usize) -> bool {
        self.guide
            .loaded
            .as_ref()
            .is_some_and(|l| !l.anchored.chunks[chunk_pos].stops.is_empty())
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

    /// Header segment: `guide C1 2/3 · H · 0/3 approved`, `guide · not in a chunk · 0/3 approved`,
    /// `guide off`, `guide error`; `None` without a guide path. `· N unanchored` is appended when needed.
    pub fn guide_status_text(&self) -> Option<String> {
        self.guide.path.as_ref()?;
        if !self.guide.decorations {
            return Some("guide off".to_string());
        }
        let Some(loaded) = &self.guide.loaded else {
            return Some("guide error".to_string());
        };
        let (approved, total) = self.guide_approved_counts();
        let tour = self.guide_tour();
        let mut text = match self.guide_current_stop(&tour, true) {
            Some(i) => {
                let (ci, si) = tour[i];
                let chunk = &loaded.anchored.chunks[ci];
                let guide_chunk = chunk.chunk_idx.and_then(|g| loaded.guide.chunks.get(g));
                let id = guide_chunk.map_or("\u{2014}", |c| c.id.as_str());
                let risk = match guide_chunk.and_then(|c| c.risk.as_ref()).map(|r| &r.level) {
                    Some(crate::guide::model::Level::High) => "H",
                    Some(crate::guide::model::Level::Medium) => "M",
                    Some(crate::guide::model::Level::Low) => "L",
                    None => "?",
                };
                format!(
                    "guide {id} {}/{} \u{b7} {risk} \u{b7} {approved}/{total} approved",
                    si + 1,
                    chunk.stops.len()
                )
            }
            None => format!("guide \u{b7} not in a chunk \u{b7} {approved}/{total} approved"),
        };
        let unanchored = loaded.anchored.unanchored.len();
        if unanchored > 0 {
            text.push_str(&format!(" \u{b7} {unanchored} unanchored"));
        }
        Some(text)
    }
}
