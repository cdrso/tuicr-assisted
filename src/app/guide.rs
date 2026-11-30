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

/// Where the cursor was before a guide-driven rebuild: a diff line (by line numbers) or a hunk header (by hunk).
enum GuideCursorAnchor {
    Line(PrCursorAnchor),
    Hunk { path: PathBuf, hunk_idx: usize },
}

/// A parsed guide with its current anchoring against the diff on screen.
#[derive(Debug, Clone)]
pub struct LoadedGuide {
    pub guide: Guide,
    pub anchored: Anchored,
    pub warnings: Vec<String>,
}

/// One pre-wrapped row of a chunk header block (SPEC §8.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideHeaderRow {
    pub text: String,
    pub is_title: bool,
    pub risk: Option<crate::guide::model::Level>,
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
    /// The header rows above a stop's hunk header (SPEC §8.6): the single source of row text and row count
    /// for `rebuild_annotations`, both renderers, `file_render_body_height` and `annotation_row_height`.
    /// `width` is the full row width; the 2-column cursor indicator is reserved here. Empty when decorations
    /// are off or the hunk is not a stop.
    pub(crate) fn guide_header_rows(
        &self,
        file_idx: usize,
        hunk_idx: usize,
        width: usize,
    ) -> Vec<GuideHeaderRow> {
        use crate::guide::model::{Level, Source};
        use unicode_width::UnicodeWidthStr;
        if !self.guide.decorations {
            return Vec::new();
        }
        let Some(loaded) = &self.guide.loaded else {
            return Vec::new();
        };
        let Some(file) = self.diff_files.get(file_idx) else {
            return Vec::new();
        };
        let positions = loaded
            .anchored
            .chunk_positions_for_hunk(file.display_path(), hunk_idx);
        let Some(&primary) = positions.first() else {
            return Vec::new();
        };
        let avail = if width == 0 { 80 } else { width }.saturating_sub(2).max(1);
        let chunk = &loaded.anchored.chunks[primary];
        let guide_chunk = chunk.chunk_idx.and_then(|g| loaded.guide.chunks.get(g));
        let id_of = |pos: usize| {
            loaded.anchored.chunks[pos]
                .chunk_idx
                .and_then(|g| loaded.guide.chunks.get(g))
                .map_or("\u{2014}", |c| c.id.as_str())
        };
        let stop_pos = chunk
            .stops
            .iter()
            .position(|s| s.path == *file.display_path() && s.hunk_idx == Some(hunk_idx))
            .unwrap_or(0);
        let reviewed = self.is_hunk_reviewed(file_idx, hunk_idx);
        let risk = guide_chunk.and_then(|c| c.risk.as_ref());
        let letter = match risk.map(|r| &r.level) {
            Some(Level::High) => "H",
            Some(Level::Medium) => "M",
            Some(Level::Low) => "L",
            None => "?",
        };
        let source = risk.map_or(String::new(), |r| {
            format!(
                " ({})",
                match r.source {
                    Source::Judge => "judge",
                    Source::Author => "author",
                    Source::Heuristic => "heuristic",
                    Source::Human => "human",
                }
            )
        });
        let also = if positions.len() > 1 {
            let ids: Vec<&str> = positions[1..].iter().map(|&p| id_of(p)).collect();
            format!(" \u{b7} also {}", ids.join(", "))
        } else {
            String::new()
        };
        let head = format!(
            "\u{2504} {}{} \u{b7} ",
            if reviewed { "\u{2713} " } else { "" },
            id_of(primary)
        );
        let tail = format!(
            " \u{b7} risk {letter}{source} \u{b7} {}/{}{also}",
            stop_pos + 1,
            chunk.stops.len()
        );
        let title = guide_chunk.map_or("Not in any chunk", |c| c.title.as_str());
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let fixed = head.width() + tail.width();
        let line = if fixed + title.width() <= avail {
            format!("{head}{title}{tail}")
        } else if avail >= fixed + 2 {
            format!("{head}{}{tail}", fit_cells(&title, avail - fixed, true))
        } else {
            fit_cells(&format!("{head}{title}{tail}"), avail, true)
        };
        let mut rows = vec![GuideHeaderRow {
            text: line,
            is_title: true,
            risk: risk.map(|r| r.level.clone()),
        }];
        if stop_pos == 0
            && !reviewed
            && let Some(c) = guide_chunk
            && let Some(rationale) = c.rationale.as_deref()
            && !rationale.trim().is_empty()
        {
            let label = match c.rationale_source {
                Some(Source::Judge) => "judge",
                Some(Source::Author) => "author",
                Some(Source::Heuristic) => "heuristic",
                Some(Source::Human) => "human",
                None => "rationale",
            };
            let text = format!("{label}: {rationale}");
            let mut wrapped = wrap_cells(&text, avail.saturating_sub(2).max(1));
            let truncated = wrapped.len() > 3;
            wrapped.truncate(3);
            if truncated && let Some(last) = wrapped.last_mut() {
                *last = fit_cells(&format!("{last}\u{2026}"), last.width().max(1), true);
            }
            rows.extend(wrapped.into_iter().map(|row| GuideHeaderRow {
                text: fit_cells(&format!("  {row}"), avail, false),
                is_title: false,
                risk: None,
            }));
        }
        rows
    }

    /// Number of header rows above a hunk (mirrors for the height math).
    pub(crate) fn guide_header_row_count(&self, file_idx: usize, hunk_idx: usize) -> usize {
        self.guide_header_rows(file_idx, hunk_idx, self.diff_state.viewport_width)
            .len()
    }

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

    fn capture_guide_cursor_anchor(&self) -> Option<GuideCursorAnchor> {
        let annotation = self.line_annotations.get(self.diff_state.cursor_line)?;
        // A hunk header (or a chunk header row above it) is restored by hunk, not by line number: after an
        // approve the hunk collapses to its header and line matching would fall back to the file's first row.
        if let AnnotatedLine::HunkHeader { file_idx, hunk_idx }
        | AnnotatedLine::GuideChunkHeader {
            file_idx, hunk_idx, ..
        } = annotation
        {
            let path = self.diff_files.get(*file_idx)?.display_path().clone();
            return Some(GuideCursorAnchor::Hunk {
                path,
                hunk_idx: *hunk_idx,
            });
        }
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
        Some(GuideCursorAnchor::Line(PrCursorAnchor {
            path,
            new_lineno,
            old_lineno,
        }))
    }

    fn restore_guide_cursor_anchor(&mut self, anchor: &GuideCursorAnchor) {
        match anchor {
            GuideCursorAnchor::Hunk { path, hunk_idx } => {
                let file_idx = self
                    .diff_files
                    .iter()
                    .position(|f| f.display_path() == path);
                if let Some(line) = file_idx.and_then(|f| self.hunk_header_line(f, *hunk_idx)) {
                    self.move_cursor_to_annotation(line);
                } else {
                    // The hunk is gone (diff changed): fall back to the file, as for a line anchor.
                    self.restore_guide_line_anchor(&PrCursorAnchor {
                        path: path.clone(),
                        new_lineno: None,
                        old_lineno: None,
                    });
                }
            }
            GuideCursorAnchor::Line(line_anchor) => self.restore_guide_line_anchor(line_anchor),
        }
    }

    fn restore_guide_line_anchor(&mut self, anchor: &PrCursorAnchor) {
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
            | AnnotatedLine::GuideChunkHeader {
                file_idx, hunk_idx, ..
            }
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
            // D27: under `visible` (the default) a tour stop lands like a file jump, at the top of the view, so
            // its code is on screen rather than pinned to the bottom edge. `top` / `center` are honoured as set.
            if self.hunk_jump_align == HunkJumpAlign::Visible {
                self.cursor_to_top();
            } else {
                self.align_after_jump();
            }
            // Keep the chunk header block above the hunk header on screen (SPEC §8.6).
            let mut top = line;
            while top > 0
                && matches!(
                    self.line_annotations.get(top - 1),
                    Some(AnnotatedLine::GuideChunkHeader { .. })
                )
            {
                top -= 1;
            }
            if self.diff_state.scroll_offset > top
                && line - top < self.diff_state.viewport_height.max(1)
            {
                self.diff_state.scroll_offset = top;
            }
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

/// `s` clipped to at most `budget` display cells on a grapheme boundary. With `ellipsis`, a clipped string ends in
/// `…` (counted in the budget).
fn fit_cells(s: &str, budget: usize, ellipsis: bool) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;
    if s.width() <= budget {
        return s.to_string();
    }
    let room = if ellipsis {
        budget.saturating_sub(1)
    } else {
        budget
    };
    let mut out = String::new();
    let mut used = 0;
    for g in s.graphemes(true) {
        let w = g.width();
        if used + w > room {
            break;
        }
        used += w;
        out.push_str(g);
    }
    if ellipsis && budget >= 1 {
        out.push('\u{2026}');
    }
    out
}

/// Greedy word wrap to `width` cells; words wider than a row are split on grapheme boundaries.
fn wrap_cells(text: &str, width: usize) -> Vec<String> {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;
    let mut rows: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0;
    for word in text.split_whitespace() {
        let mut pieces: Vec<(String, usize)> = Vec::new();
        if word.width() <= width {
            pieces.push((word.to_string(), word.width()));
        } else {
            let mut piece = String::new();
            let mut piece_w = 0;
            for g in word.graphemes(true) {
                let w = g.width();
                if piece_w + w > width && !piece.is_empty() {
                    pieces.push((std::mem::take(&mut piece), piece_w));
                    piece_w = 0;
                }
                piece.push_str(g);
                piece_w += w;
            }
            if !piece.is_empty() {
                pieces.push((piece, piece_w));
            }
        }
        for (piece, w) in pieces {
            let sep = usize::from(!cur.is_empty());
            if cur_w + sep + w > width && !cur.is_empty() {
                rows.push(std::mem::take(&mut cur));
                cur_w = 0;
            }
            if !cur.is_empty() {
                cur.push(' ');
                cur_w += 1;
            }
            cur.push_str(&piece);
            cur_w += w;
        }
    }
    if !cur.is_empty() {
        rows.push(cur);
    }
    rows
}
