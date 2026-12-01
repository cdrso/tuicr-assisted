//! Review guide state on `App`: load, reload on file change, re-anchor, `:assisted` commands, status text.
//!
//! The guide file is owned by an external producer; tuicr only reads it (docs/ASSISTED-REVIEW.md). Parsing is
//! `crate::guide::parse_guide`, anchoring is `crate::guide::anchor::anchor`. Nothing here calls a model or
//! infers risk (docs/ASSISTED-REVIEW.md).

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

/// One pre-wrapped row of a chunk header block (docs/ASSISTED-REVIEW.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideHeaderRow {
    pub text: String,
    pub is_title: bool,
    pub risk: Option<crate::guide::model::Level>,
}

/// One pre-wrapped row of a finding block under its diff line (docs/ASSISTED-REVIEW.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideFindingRow {
    pub text: String,
    pub level: crate::guide::model::FindingLevel,
    /// First row of the block: its leading glyph is drawn in the finding colour.
    pub is_title: bool,
}

/// What Enter does on a selectable panel row (docs/ASSISTED-REVIEW.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelTarget {
    /// Position in `anchored.chunks`.
    Chunk(usize),
    /// Index in `guide.findings`.
    Finding(usize),
    Toggle(PanelSection),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelSection {
    Findings,
    Walkthrough,
    Claims,
    Unanchored,
    /// The fixed "How does this work?" help; first section of the panel.
    Help,
}

/// One row of the Guide panel, already fitted to the panel width.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelRow {
    pub text: String,
    pub target: Option<PanelTarget>,
}

/// What `App` keeps about the guide. `path` is `None` when no guide was ever requested.
#[derive(Debug)]
pub struct GuideState {
    pub path: Option<PathBuf>,
    pub loaded: Option<LoadedGuide>,
    /// Last load or reload error. A failed reload keeps `loaded` (the previous guide).
    pub error: Option<String>,
    /// Tour bookmark: index into the flattened stop list of the last stop reached (docs/ASSISTED-REVIEW.md).
    pub tour_pos: Option<usize>,
    /// `:assisted off` turns this false; the plain diff returns (P1).
    pub decorations: bool,
    /// The panel auto-opens on the first successful load of the session only (docs/ASSISTED-REVIEW.md).
    pub panel_seen: bool,
    /// Selected panel row, by target so it survives width changes and reloads.
    pub panel_sel: Option<PanelTarget>,
    pub panel_scroll: usize,
    /// Scroll the selection into view on the next render (set by moves, cleared by wheel scrolling).
    pub panel_follow: bool,
    pub panel_viewport: usize,
    /// Width the panel was last rendered at; key handling lays rows out at this width.
    pub panel_width: usize,
    pub panel_expanded: Vec<PanelSection>,
    /// `:assisted findings` toggles the finding rows under their diff lines (default shown).
    pub findings_visible: bool,
    /// (mtime, len) of the guide file at the last read attempt; `None` when it could not be read.
    pub(in crate::app) stamp: Option<(SystemTime, u64)>,
    last_poll: Option<Instant>,
    /// `--assisted PATH` or `:assisted load PATH` was used: the location is not consulted for the rest of the
    /// session. // guide:
    pub(in crate::app) explicit: bool,
    /// The location computed for the current review target (`guide_location.rs`); `None` before the first look.
    pub(in crate::app) location: Option<super::guide_location::GuideLocation>,
    /// Fingerprint of `diff_files` that `loaded.anchored` was computed against.
    pub(in crate::app) anchored_for: Option<u64>,
}

impl Default for GuideState {
    fn default() -> Self {
        Self {
            path: None,
            loaded: None,
            error: None,
            tour_pos: None,
            decorations: true,
            panel_seen: false,
            panel_sel: None,
            panel_scroll: 0,
            panel_follow: true,
            panel_viewport: 0,
            panel_width: 80,
            panel_expanded: Vec::new(),
            findings_visible: true,
            stamp: None,
            last_poll: None,
            explicit: false,
            location: None,
            anchored_for: None,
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
    /// The header rows above a stop's hunk header (docs/ASSISTED-REVIEW.md): the single source of row text and row count
    /// for `rebuild_annotations`, both renderers, `file_render_body_height` and `annotation_row_height`.
    /// `width` is the full row width; the 2-column cursor indicator is reserved here. Empty when decorations
    /// are off or the hunk is not a stop.
    pub(crate) fn guide_header_rows(
        &self,
        file_idx: usize,
        hunk_idx: usize,
        width: usize,
    ) -> Vec<GuideHeaderRow> {
        use crate::guide::model::{Delta, FindingLevel, Level};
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
        let source = risk.map_or(String::new(), |r| format!(" ({})", source_label(&r.source)));
        let counts = finding_counts(
            chunk_findings(loaded, chunk, guide_chunk).filter(|f| f.level != FindingLevel::Checked),
        );
        let counts = if counts.is_empty() {
            counts
        } else {
            format!(" \u{b7} {counts}")
        };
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
        let stop = format!(" \u{b7} {}/{}{also}", stop_pos + 1, chunk.stops.len());
        // Round 2 and later: what the fix did to this chunk. The producer wrote it; tuicr only shows it.
        let round = self.guide_round();
        let sfx = match guide_chunk.and_then(|c| c.delta) {
            Some(Delta::Changed) if round >= 2 => {
                format!(" \u{b7} changed since round {}", round - 1)
            }
            Some(Delta::New) if round >= 2 => format!(" \u{b7} new in round {round}"),
            _ => String::new(),
        };
        // Truncate the title first; when even that is not enough, shed the round suffix, then the priority wording
        // (never counts or stop index).
        let mut tails = Vec::new();
        if !sfx.is_empty() {
            tails.push(format!(
                " \u{b7} priority {letter}{source}{counts}{stop}{sfx}"
            ));
        }
        tails.extend([
            format!(" \u{b7} priority {letter}{source}{counts}{stop}"),
            format!(" \u{b7} priority {letter}{counts}{stop}"),
            format!("{counts}{stop}"),
            format!("{counts} \u{b7} {}/{}", stop_pos + 1, chunk.stops.len()),
            format!(" \u{b7} {}/{}", stop_pos + 1, chunk.stops.len()),
        ]);
        let title = guide_chunk.map_or("Not in any chunk", |c| c.title.as_str());
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let tail = tails
            .iter()
            .find(|t| head.width() + t.width() + 2 <= avail)
            .unwrap_or(&tails[tails.len() - 1]);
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
            let label = c
                .rationale_source
                .as_ref()
                .map_or("rationale", source_label);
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

    /// Finding rows are drawn only while the guide is loaded, decorations are on and findings are shown.
    pub(crate) fn guide_findings_shown(&self) -> bool {
        self.guide.decorations
            && self.guide.findings_visible
            && self
                .guide
                .loaded
                .as_ref()
                .is_some_and(|l| !l.anchored.findings.is_empty())
    }

    /// `(finding_pos, line, side)` of the anchored findings on `file` (`finding_pos` indexes
    /// `anchored.findings`). Empty when finding rows are not shown.
    fn guide_file_findings(&self, file: &DiffFile) -> Vec<(usize, u32, LineSide)> {
        use crate::guide::model::Side;
        if !self.guide_findings_shown() {
            return Vec::new();
        }
        let Some(loaded) = &self.guide.loaded else {
            return Vec::new();
        };
        loaded
            .anchored
            .findings
            .iter()
            .enumerate()
            .filter(|(_, af)| af.path == *file.display_path())
            .filter_map(|(pos, af)| {
                let f = loaded.guide.findings.get(af.finding_idx)?;
                let side = match f.side {
                    Side::New => LineSide::New,
                    Side::Old => LineSide::Old,
                };
                Some((pos, f.line?, side))
            })
            .collect()
    }

    /// `(finding_pos, line, side, rows)` for the findings anchored on `file`; what the annotation builders push.
    pub(crate) fn guide_file_finding_rows(
        &self,
        file: &DiffFile,
    ) -> Vec<(usize, u32, LineSide, usize)> {
        let width = self.diff_state.viewport_width;
        self.guide_file_findings(file)
            .into_iter()
            .map(|(pos, line, side)| (pos, line, side, self.guide_finding_rows(pos, width).len()))
            .collect()
    }

    /// Positions of the findings anchored at `(line, side)` of `file`, in guide order.
    pub(crate) fn guide_findings_at(
        &self,
        file: &DiffFile,
        line: u32,
        side: LineSide,
    ) -> Vec<usize> {
        self.guide_file_findings(file)
            .into_iter()
            .filter(|&(_, l, s)| l == line && s == side)
            .map(|(pos, _, _)| pos)
            .collect()
    }

    /// Positions of the findings whose line has no row in any hunk of `file`; they render under the file
    /// header (the remote-thread rule, `remote_threads_outside_hunks`).
    pub(crate) fn guide_findings_outside_hunks(&self, file: &DiffFile) -> Vec<usize> {
        let has_row = |line: u32, side: LineSide| {
            file.hunks
                .iter()
                .flat_map(|h| h.lines.iter())
                .any(|l| match side {
                    LineSide::New => l.new_lineno == Some(line),
                    LineSide::Old => l.old_lineno == Some(line),
                })
        };
        self.guide_file_findings(file)
            .into_iter()
            .filter(|&(_, line, side)| !has_row(line, side))
            .map(|(pos, _, _)| pos)
            .collect()
    }

    /// Total finding rows under the lines of one hunk (mirrors for the height math).
    pub(crate) fn guide_finding_row_count_in_hunk(
        &self,
        findings: &[(usize, u32, LineSide, usize)],
        hunk: &crate::model::DiffHunk,
    ) -> usize {
        let mut total = 0;
        for l in &hunk.lines {
            for (line, side) in [(l.old_lineno, LineSide::Old), (l.new_lineno, LineSide::New)] {
                let Some(line) = line else { continue };
                total += findings
                    .iter()
                    .filter(|&&(_, fl, fs, _)| fl == line && fs == side)
                    .map(|&(_, _, _, rows)| rows)
                    .sum::<usize>();
            }
        }
        total
    }

    /// Total finding rows of `file` that sit under the file header (mirrors for the height math).
    pub(crate) fn guide_finding_row_count_outside_hunks(&self, file: &DiffFile) -> usize {
        let width = self.diff_state.viewport_width;
        self.guide_findings_outside_hunks(file)
            .into_iter()
            .map(|pos| self.guide_finding_rows(pos, width).len())
            .sum()
    }

    /// The rows of the finding block under its diff line (docs/ASSISTED-REVIEW.md): the single source of row text and count
    /// for `rebuild_annotations`, both renderers, `file_render_body_height` and `annotation_row_height`.
    /// `finding_pos` indexes `anchored.findings`; `width` is the full row width (2 columns are reserved for the
    /// cursor indicator). Empty when the rows are not shown or `finding_pos` is out of range.
    pub(crate) fn guide_finding_rows(
        &self,
        finding_pos: usize,
        width: usize,
    ) -> Vec<GuideFindingRow> {
        use crate::guide::model::{FindingLevel, FindingStatus};
        if !self.guide_findings_shown() {
            return Vec::new();
        }
        let Some(loaded) = &self.guide.loaded else {
            return Vec::new();
        };
        let Some(finding) = loaded
            .anchored
            .findings
            .get(finding_pos)
            .and_then(|af| loaded.guide.findings.get(af.finding_idx))
        else {
            return Vec::new();
        };
        let avail = if width == 0 { 80 } else { width }.saturating_sub(2).max(1);
        let squash = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
        let title = squash(&finding.title);
        let category = format!("{:?}", finding.category).to_lowercase();
        let glyph = finding_symbol(finding.level);
        // A resolved finding is history: drawn like `checked`, whatever level it had (docs/ASSISTED-REVIEW.md).
        let resolved = finding.status == FindingStatus::Resolved;
        let level = if resolved {
            FindingLevel::Checked
        } else {
            finding.level
        };
        let head = if resolved {
            format!(
                "\u{2713} resolved since round {} \u{b7} {title}",
                self.guide_resolved_since()
            )
        } else {
            match finding.level {
                FindingLevel::Attention => {
                    format!("{glyph} high priority \u{b7} {category} \u{b7} {title}")
                }
                FindingLevel::Review => {
                    format!("{glyph} worth a look \u{b7} {category} \u{b7} {title}")
                }
                FindingLevel::Checked => format!("{glyph} looks handled \u{b7} {title}"),
            }
        };
        let mut rows = vec![GuideFindingRow {
            text: fit_cells(&head, avail, true),
            level,
            is_title: true,
        }];
        let detail = if finding.failure_scenario.trim().is_empty() {
            finding.body.as_str()
        } else {
            finding.failure_scenario.as_str()
        };
        let detail = squash(detail);
        if !detail.is_empty() {
            rows.extend(
                wrap_block("  ", 2, &detail, avail, 3)
                    .into_iter()
                    .map(|text| GuideFindingRow {
                        text,
                        level,
                        is_title: false,
                    }),
            );
        }
        rows
    }

    /// Number of header rows above a hunk (mirrors for the height math).
    pub(crate) fn guide_header_row_count(&self, file_idx: usize, hunk_idx: usize) -> usize {
        self.guide_header_rows(file_idx, hunk_idx, self.diff_state.viewport_width)
            .len()
    }

    /// The `round` of the loaded file (absent means 1). tuicr only reads it; the producer decides the rounds.
    pub(crate) fn guide_round(&self) -> u32 {
        self.guide
            .loaded
            .as_ref()
            .and_then(|l| l.guide.round)
            .unwrap_or(1)
    }

    /// `changed` / `new` for the chunk at `chunk_pos` in `anchored.chunks`, in round 2 and later.
    pub(crate) fn guide_chunk_marker(&self, chunk_pos: usize) -> Option<&'static str> {
        use crate::guide::model::Delta;
        let loaded = self.guide.loaded.as_ref()?;
        if self.guide_round() < 2 {
            return None;
        }
        let gc = loaded
            .anchored
            .chunks
            .get(chunk_pos)?
            .chunk_idx
            .and_then(|i| loaded.guide.chunks.get(i))?;
        match gc.delta? {
            Delta::Changed => Some("changed"),
            Delta::New => Some("new"),
            Delta::Unchanged => None,
        }
    }

    /// The round a resolved finding was open in: the one before the file's own (never below 1).
    fn guide_resolved_since(&self) -> u32 {
        self.guide_round().saturating_sub(1).max(1)
    }

    pub fn guide_loaded(&self) -> bool {
        self.guide.loaded.is_some()
    }

    /// Set the guide path and read it. Any problem leaves tuicr running without a guide and shows
    /// `guide: <error>`; never a non-zero exit.
    pub fn load_guide(&mut self, path: PathBuf) {
        self.load_guide_from(path, true);
    }

    /// `explicit`: the path came from `--assisted` or `:assisted load`, so it replaces the location for the rest
    /// of the session. The location's own file loads with `explicit` false.
    pub(in crate::app) fn load_guide_from(&mut self, path: PathBuf, explicit: bool) {
        let stamp = file_stamp(&path);
        match read_guide(&path) {
            Ok(parsed) => {
                self.guide.stamp = stamp;
                self.guide.path = Some(path);
                self.guide.explicit |= explicit;
                self.guide.error = None;
                self.install_guide(parsed);
                self.warn_about_guide_warnings();
                // P8: orientation first. Only the first successful load of the session opens the panel.
                if !self.guide.panel_seen {
                    self.guide.panel_seen = true;
                    if self.input_mode == InputMode::Normal {
                        self.open_guide_panel();
                    }
                }
            }
            Err(e) => {
                // D23: a failed load keeps the current guide (and the path it watches); only with no guide
                // yet does the failed path become the guide path, so the header can say `guide error`.
                if self.guide.loaded.is_none() {
                    self.guide.stamp = stamp;
                    self.guide.path = Some(path);
                    self.guide.explicit |= explicit;
                }
                self.set_warning(format!("assisted review: {e}"));
                self.guide.error = Some(e);
            }
        }
    }

    /// Re-read the guide file. A failure keeps the previous guide.
    pub fn reload_guide(&mut self) {
        let Some(path) = self.guide.path.clone() else {
            self.guide_none_notice();
            return;
        };
        // Nothing loaded from the location yet: a file that has appeared loads like the first one.
        if self.guide_none() {
            if file_stamp(&path).is_some() {
                self.load_guide_from(path, false);
            } else {
                self.guide_none_notice();
            }
            return;
        }
        self.guide.stamp = file_stamp(&path);
        match read_guide(&path) {
            Ok(parsed) => {
                let was_pending = self.guide_pending();
                let first_load = self.guide.loaded.is_none();
                self.guide.error = None;
                self.install_guide(parsed);
                if first_load && !self.guide.panel_seen {
                    self.guide.panel_seen = true;
                    if self.input_mode == InputMode::Normal {
                        self.open_guide_panel();
                    }
                }
                if !self.warn_about_guide_warnings() {
                    if was_pending && !self.guide_pending() {
                        let n = self
                            .guide
                            .loaded
                            .as_ref()
                            .map_or(0, |l| l.guide.chunks.len());
                        self.set_message(format!(
                            "assisted review: ready \u{b7} {n} chunk{}",
                            if n == 1 { "" } else { "s" }
                        ));
                    } else {
                        self.set_message("assisted review: reloaded");
                    }
                }
            }
            Err(e) => {
                self.set_warning(format!("assisted review: reload failed: {e}"));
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
            "assisted review: {} warning(s), first: {first}",
            loaded.warnings.len()
        );
        self.set_warning(msg);
        true
    }

    fn install_guide(&mut self, parsed: crate::guide::ParsedGuide) {
        let anchored = anchor(&parsed.guide, &self.diff_files);
        self.guide.anchored_for = Some(super::guide_location::diff_fingerprint(&self.diff_files));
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
        if let Some(path) = self.guide.path.clone()
            && self.guide_none()
        {
            // The location's file appeared (or came back after the target changed).
            self.load_guide_from(path, false);
            return true;
        }
        self.reload_guide();
        true
    }

    /// Timer-driven check on the `review_watch_interval_ms` cadence (disabled with it).
    pub fn poll_guide_changes(&mut self) -> bool {
        let Some(interval) = self.review_watch_interval else {
            return false;
        };
        if self.guide.last_poll.is_some_and(|t| t.elapsed() < interval) {
            return false;
        }
        self.guide.last_poll = Some(Instant::now());
        let mut changed = false;
        if self.refresh_guide_location() {
            self.rebuild_annotations();
            changed = true;
        }
        if self.guide.path.is_none() {
            return changed;
        }
        self.reload_guide_if_changed() || changed
    }

    /// Nothing is loaded and no file was ever read or failed: the state of an unwritten location.
    pub(crate) fn guide_none(&self) -> bool {
        self.guide.loaded.is_none() && self.guide.error.is_none()
    }

    /// The producer is still working: the file says `"status": "pending"`.
    pub fn guide_pending(&self) -> bool {
        self.guide
            .loaded
            .as_ref()
            .is_some_and(|l| l.guide.status == Some(crate::guide::model::GuideStatus::Pending))
    }

    /// `:assisted` and friends with nothing loaded. With a location to watch, the next step is the agent's.
    fn guide_none_notice(&mut self) {
        let waiting = self.guide.error.is_none()
            && !self.guide.explicit
            && self
                .guide
                .location
                .as_ref()
                .is_some_and(|l| l.path.is_some());
        if waiting {
            self.set_message(
                "no assisted review for this diff yet \u{b7} ask your coding agent for one",
            );
        } else {
            self.set_warning("assisted review: none loaded (use :assisted load <path>)");
        }
    }

    /// When the producer started, as a time: `producer.created_at`, else the file's modification time.
    fn guide_started_at(&self) -> Option<chrono::DateTime<chrono::Utc>> {
        let created = self
            .guide
            .loaded
            .as_ref()
            .and_then(|l| l.guide.producer.as_ref())
            .and_then(|p| p.created_at.as_deref())
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
            .map(|t| t.with_timezone(&chrono::Utc));
        created.or_else(|| {
            self.guide
                .stamp
                .map(|(mtime, _)| chrono::DateTime::<chrono::Utc>::from(mtime))
        })
    }

    /// Header segment while the producer is working: `assisted · preparing (3 min)`.
    pub(crate) fn guide_pending_status(&self, now: chrono::DateTime<chrono::Utc>) -> String {
        match self.guide_started_at() {
            Some(start) => {
                let minutes = (now - start).num_minutes();
                let age = if minutes < 1 {
                    "<1 min".to_string()
                } else {
                    format!("{minutes} min")
                };
                format!("assisted \u{b7} preparing ({age})")
            }
            None => "assisted \u{b7} preparing".to_string(),
        }
    }

    /// `preparing · started HH:MM` for the Overview, in the system time zone like the title's time.
    fn guide_pending_row(&self) -> String {
        match self.guide_started_at() {
            Some(start) => format!(
                "preparing \u{b7} started {}",
                start.with_timezone(&chrono::Local).format("%H:%M")
            ),
            None => "preparing".to_string(),
        }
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

    // ---- tour (docs/ASSISTED-REVIEW.md) ----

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
            crate::input::GuideAction::NextFinding => self.guide_step_finding(true),
            crate::input::GuideAction::PrevFinding => self.guide_step_finding(false),
            crate::input::GuideAction::TogglePanel => self.toggle_guide_panel(),
            crate::input::GuideAction::PanelDown => self.guide_panel_move(true),
            crate::input::GuideAction::PanelUp => self.guide_panel_move(false),
            crate::input::GuideAction::PanelEnter => self.guide_panel_enter(),
            crate::input::GuideAction::PanelScrollDown => self.guide_panel_scroll(true, None),
            crate::input::GuideAction::PanelScrollUp => self.guide_panel_scroll(false, None),
            crate::input::GuideAction::Promote => self.guide_promote_finding(),
            crate::input::GuideAction::PanelHelp => self.guide_panel_help(false),
        }
    }

    /// Position in `anchored.findings` of the finding the cursor is on: one of its rows, or its anchored diff
    /// line (several on one line: the first).
    fn guide_finding_at_cursor(&self) -> Option<usize> {
        use crate::guide::model::Side;
        let loaded = self.guide.loaded.as_ref()?;
        match self.line_annotations.get(self.diff_state.cursor_line)? {
            AnnotatedLine::GuideFinding { finding_pos, .. } => Some(*finding_pos),
            AnnotatedLine::DiffLine { file_idx, .. }
            | AnnotatedLine::SideBySideLine { file_idx, .. } => {
                let (line, side) = self.get_line_at_cursor()?;
                let file = self.diff_files.get(*file_idx)?;
                loaded.anchored.findings.iter().position(|af| {
                    af.path == *file.display_path()
                        && loaded.guide.findings.get(af.finding_idx).is_some_and(|f| {
                            f.line == Some(line)
                                && match f.side {
                                    Side::New => side == LineSide::New,
                                    Side::Old => side == LineSide::Old,
                                }
                        })
                })
            }
            _ => None,
        }
    }

    /// `p`: open the normal comment editor where `c` on the finding's line would, pre-filled with the finding.
    /// The reviewer edits it and saves an ordinary comment of their own (P6); nothing is saved here.
    fn guide_promote_finding(&mut self) {
        use crate::guide::model::Side;
        let Some((text, line, side, path)) = self.guide_finding_at_cursor().and_then(|pos| {
            let loaded = self.guide.loaded.as_ref()?;
            let af = loaded.anchored.findings.get(pos)?;
            let f = loaded.guide.findings.get(af.finding_idx)?;
            let detail = if f.failure_scenario.trim().is_empty() {
                f.body.trim()
            } else {
                f.failure_scenario.trim()
            };
            let title = f.title.trim();
            let text = match (title.is_empty(), detail.is_empty()) {
                (_, true) => title.to_string(),
                (true, false) => detail.to_string(),
                (false, false) => format!("{title} \u{2014} {detail}"),
            };
            let side = match f.side {
                Side::New => LineSide::New,
                Side::Old => LineSide::Old,
            };
            Some((text, f.line?, side, af.path.clone()))
        }) else {
            self.set_warning("no finding here");
            return;
        };
        let Some(file_idx) = self
            .diff_files
            .iter()
            .position(|d| d.display_path() == &path)
        else {
            self.set_warning("no finding here");
            return;
        };
        self.enter_comment_mode(false, Some((line, side)));
        // The saved comment goes to the finding's file, as with `visual.rs::enter_comment_from_visual`.
        self.diff_state.current_file_idx = file_idx;
        self.comment_buffer = text;
        self.comment_cursor = self.comment_buffer.len();
    }

    /// `f` / `F`: the next / previous anchored finding in diff order, landed on like a tour stop.
    fn guide_step_finding(&mut self, forward: bool) {
        use crate::guide::model::{FindingStatus, Side};
        let Some(loaded) = &self.guide.loaded else {
            return;
        };
        // (key, finding idx, anchored) with key = (file, hunk, line within the hunk), diff order.
        let mut list: Vec<((i64, i64, i64), crate::guide::model::Finding, _)> = Vec::new();
        for af in &loaded.anchored.findings {
            let Some(f) = loaded.guide.findings.get(af.finding_idx) else {
                continue;
            };
            if f.status == FindingStatus::Resolved {
                continue;
            }
            let Some(file_idx) = self
                .diff_files
                .iter()
                .position(|d| d.display_path() == &af.path)
            else {
                continue;
            };
            if !self.file_idx_passes_filter(file_idx) {
                continue;
            }
            let Some(line_idx) = self.diff_files[file_idx]
                .hunks
                .get(af.hunk_idx)
                .and_then(|h| {
                    h.lines.iter().position(|l| match f.side {
                        Side::New => l.new_lineno == f.line,
                        Side::Old => l.old_lineno == f.line,
                    })
                })
            else {
                continue;
            };
            list.push((
                (file_idx as i64, af.hunk_idx as i64, line_idx as i64),
                f.clone(),
                af.clone(),
            ));
        }
        if list.is_empty() {
            self.set_message("no findings in the diff");
            return;
        }
        list.sort_by_key(|e| e.0);
        let (lo, hi) = self.guide_cursor_key();
        let target = if forward {
            list.iter().find(|e| e.0 > hi)
        } else {
            list.iter().rev().find(|e| e.0 < lo)
        };
        match target.cloned() {
            Some((_, f, af)) => self.guide_go_to_finding(&f, &af),
            None => self.set_message(if forward {
                "last finding"
            } else {
                "first finding"
            }),
        }
    }

    /// The cursor's place in diff order as `(file, hunk, line within the hunk)` bounds; `-1` stands for "before
    /// the first line" (headers). Used by `f` / `F`.
    fn guide_cursor_key(&self) -> ((i64, i64, i64), (i64, i64, i64)) {
        let key = |f: usize, h: usize, l: usize| (f as i64, h as i64, l as i64);
        let mut i = self
            .diff_state
            .cursor_line
            .min(self.line_annotations.len().saturating_sub(1));
        loop {
            let found = match self.line_annotations.get(i) {
                Some(AnnotatedLine::DiffLine {
                    file_idx,
                    hunk_idx,
                    line_idx,
                    ..
                }) => Some((
                    key(*file_idx, *hunk_idx, *line_idx),
                    key(*file_idx, *hunk_idx, *line_idx),
                )),
                Some(AnnotatedLine::SideBySideLine {
                    file_idx,
                    hunk_idx,
                    del_line_idx,
                    add_line_idx,
                    ..
                }) => {
                    let idxs = [del_line_idx, add_line_idx];
                    let lo = idxs.iter().filter_map(|x| **x).min().unwrap_or(0);
                    let hi = idxs.iter().filter_map(|x| **x).max().unwrap_or(0);
                    Some((key(*file_idx, *hunk_idx, lo), key(*file_idx, *hunk_idx, hi)))
                }
                Some(AnnotatedLine::GuideFinding { finding_pos, .. }) => {
                    self.guide_finding_key(*finding_pos).map(|k| (k, k))
                }
                Some(
                    AnnotatedLine::HunkHeader { file_idx, hunk_idx }
                    | AnnotatedLine::GuideChunkHeader {
                        file_idx, hunk_idx, ..
                    },
                ) => {
                    let k = (*file_idx as i64, *hunk_idx as i64, -1);
                    Some((k, k))
                }
                Some(
                    AnnotatedLine::FileHeader { file_idx }
                    | AnnotatedLine::ReviewedBanner { file_idx }
                    | AnnotatedLine::FileComment { file_idx, .. },
                ) => {
                    let k = (*file_idx as i64, -1, -1);
                    Some((k, k))
                }
                _ => None,
            };
            if let Some(found) = found {
                return found;
            }
            if i == 0 {
                return ((-1, -1, -1), (-1, -1, -1));
            }
            i -= 1;
        }
    }

    /// Diff-order key of an anchored finding (`finding_pos` indexes `anchored.findings`).
    fn guide_finding_key(&self, finding_pos: usize) -> Option<(i64, i64, i64)> {
        use crate::guide::model::Side;
        let loaded = self.guide.loaded.as_ref()?;
        let af = loaded.anchored.findings.get(finding_pos)?;
        let f = loaded.guide.findings.get(af.finding_idx)?;
        let file_idx = self
            .diff_files
            .iter()
            .position(|d| d.display_path() == &af.path)?;
        let line_idx = self.diff_files[file_idx]
            .hunks
            .get(af.hunk_idx)?
            .lines
            .iter()
            .position(|l| match f.side {
                Side::New => l.new_lineno == f.line,
                Side::Old => l.old_lineno == f.line,
            })?;
        Some((file_idx as i64, af.hunk_idx as i64, line_idx as i64))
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
                self.set_message("assisted review: no stops to tour");
            }
            return;
        }
        let bookmark = self.guide_bookmark(tour.len());
        // A cursor on a file header only matches stops through a collapsed file; with no bookmark that says
        // nothing about where the reviewer is, so it counts as no stop.
        let on_file_header = matches!(
            self.line_annotations.get(self.diff_state.cursor_line),
            Some(AnnotatedLine::FileHeader { .. })
        );
        let from = if bookmark.is_none() && on_file_header {
            None
        } else {
            self.guide_current_stop(&tour, forward).or(bookmark)
        };
        let mut idx: isize = match (from, forward) {
            (Some(i), true) => i as isize + 1,
            (Some(i), false) => i as isize - 1,
            // No bookmark and no stop under the cursor (a fresh start, or after a load): the first stop the
            // reviewer has not reviewed, else the first stop.
            (None, true) => tour
                .iter()
                .position(|&(ci, si)| {
                    let stop = &self.guide.loaded.as_ref().unwrap().anchored.chunks[ci].stops[si];
                    !self.guide_stop_reviewed(stop)
                })
                .unwrap_or(0) as isize,
            (None, false) => -1,
        };
        let step: isize = if forward { 1 } else { -1 };
        // Every press must visibly move: a stop that lands on the row the cursor is already on (several stops
        // behind one collapsed file header) is passed over, and the bookmark goes past it. With no current stop
        // (`from` is `None`: a fresh start) the first landing counts, wherever the cursor was.
        let before = (
            self.diff_state.cursor_line,
            self.diff_state.scroll_offset,
            self.diff_state.current_file_idx,
        );
        let mut passed: Option<usize> = None;
        loop {
            if (idx < 0 || idx as usize >= tour.len()) && passed.is_some() {
                self.guide.tour_pos = passed;
            }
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
            match self.guide_land_on(&stop, false) {
                Ok(())
                    if from.is_some()
                        && (
                            self.diff_state.cursor_line,
                            self.diff_state.current_file_idx,
                        ) == (before.0, before.2) =>
                {
                    (
                        self.diff_state.cursor_line,
                        self.diff_state.scroll_offset,
                        self.diff_state.current_file_idx,
                    ) = before;
                    passed = Some(idx as usize);
                }
                Ok(()) => {
                    self.guide.tour_pos = Some(idx as usize);
                    return;
                }
                Err(msg) => self.set_message(msg),
            }
            idx += step;
        }
    }

    /// Move the cursor to a stop (docs/ASSISTED-REVIEW.md). `Err(message)` when the stop cannot be shown.
    /// `open` says whether the landing may open what is collapsed: tour moves pass `false` and land on the stop's
    /// hunk header, or on its file header when the whole file is collapsed; a jump to a line inside the hunk
    /// passes `true`, because that line must be on screen.
    fn guide_land_on(
        &mut self,
        stop: &crate::guide::anchor::Stop,
        open: bool,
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
        if open {
            let mut changed = self.reveal_file_if_collapsed(file_idx);
            if let Some(h) = stop.hunk_idx
                && self.should_collapse_hunk(file_idx, h)
            {
                self.reveal_reviewed_hunk(file_idx, h);
                changed = true;
            }
            if changed {
                self.rebuild_annotations();
            }
        }
        self.jump_to_file(file_idx);
        // A collapsed file is only its header row; `jump_to_file` steps past that row as a decoration, so the
        // cursor goes back onto it.
        if self.should_collapse_file(file_idx)
            && let Some(line) = self.line_annotations.iter().position(
                |a| matches!(a, AnnotatedLine::FileHeader { file_idx: f } if *f == file_idx),
            )
        {
            self.diff_state.cursor_line = line;
            self.diff_state.scroll_offset = line.min(self.max_scroll_offset());
        }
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
            // Keep the chunk header block above the hunk header on screen (docs/ASSISTED-REVIEW.md).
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

    /// `Enter` on a `┄ C1 …` chunk header row (any of its rows) opens or closes the whole chunk: when any of its
    /// anchored stops is shown open, every stop closes; otherwise every stop opens. Hunk stops use
    /// `hunk_collapse_override`, whole-file stops the file-level `collapse_override` (as `Space`). Reviewed marks
    /// never change. The cursor stays on the same chunk row. Returns false off a chunk header row.
    pub fn guide_toggle_chunk_collapse(&mut self) -> bool {
        let Some(&AnnotatedLine::GuideChunkHeader {
            file_idx: row_file,
            hunk_idx: row_hunk,
            row,
        }) = self.line_annotations.get(self.diff_state.cursor_line)
        else {
            return false;
        };
        let Some(row_path) = self
            .diff_files
            .get(row_file)
            .map(|f| f.display_path().clone())
        else {
            return false;
        };
        let Some(ci) = self.guide.loaded.as_ref().and_then(|loaded| {
            loaded
                .anchored
                .chunk_positions_for_hunk(&row_path, row_hunk)
                .first()
                .copied()
        }) else {
            return false;
        };
        // (file_idx, hunk_idx) of every stop that is in the diff; `None` is a whole-file stop.
        let stops: Vec<(usize, Option<usize>)> =
            self.guide.loaded.as_ref().unwrap().anchored.chunks[ci]
                .stops
                .iter()
                .filter_map(|stop| {
                    let file_idx = self
                        .diff_files
                        .iter()
                        .position(|f| f.display_path() == &stop.path)?;
                    Some((file_idx, stop.hunk_idx))
                })
                .collect();
        let any_open = stops.iter().any(|&(file_idx, hunk_idx)| match hunk_idx {
            Some(h) => !self.should_collapse_hunk(file_idx, h),
            None => !self.should_collapse_file(file_idx),
        });
        let collapse = any_open;
        for &(file_idx, hunk_idx) in &stops {
            match hunk_idx {
                Some(h) => {
                    let file = &self.diff_files[file_idx];
                    if let Some(key) = file.hunk_review_key(h) {
                        let target = (file.display_path().clone(), key);
                        if self.revealed_reviewed_hunk.as_ref() == Some(&target) {
                            self.revealed_reviewed_hunk = None;
                        }
                        self.hunk_collapse_override.insert(target, collapse);
                    }
                }
                None => {
                    let file = &self.diff_files[file_idx];
                    let (path, content_hash) = (file.display_path().clone(), file.content_hash);
                    if self.revealed_reviewed_file.as_ref() == Some(&path) {
                        self.revealed_reviewed_file = None;
                    }
                    self.collapse_override.insert(
                        path,
                        CollapseOverride {
                            collapsed: collapse,
                            content_hash,
                        },
                    );
                }
            }
        }
        let id = self.guide_chunk_id(ci);
        self.rebuild_annotations();
        // The same row, or the block's title row when the block no longer has that many rows.
        let find = |app: &Self, wanted: usize| {
            app.line_annotations.iter().position(|a| {
                matches!(
                    a,
                    AnnotatedLine::GuideChunkHeader { file_idx, hunk_idx, row: r }
                        if (*file_idx, *hunk_idx, *r) == (row_file, row_hunk, wanted)
                )
            })
        };
        if let Some(line) = find(self, row).or_else(|| find(self, 0)) {
            self.diff_state.cursor_line = line;
        }
        self.ensure_cursor_visible();
        self.set_message(format!(
            "{id} {}",
            if collapse { "collapsed" } else { "expanded" }
        ));
        true
    }

    /// `a`: approve the current chunk, or unapprove it when it is already fully approved (docs/ASSISTED-REVIEW.md).
    /// Marks hunks by idempotent insert of their review key, never through the `R` toggle. Approving moves the
    /// cursor to the next unapproved chunk of the tour; unapproving, or no chunk after it, leaves the cursor.
    pub fn guide_approve_current_chunk(&mut self) {
        let Some(ci) = self.guide_current_chunk() else {
            self.set_warning("not in a chunk");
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
                    self.hunk_collapse_override
                        .remove(&(stop.path.clone(), key.clone()));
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
        // The tour can leave the cursor on the header of a collapsed file. When unapproving opens that file, move
        // to the chunk's hunk in it, so the cursor is on a stop again.
        if let Some(&AnnotatedLine::FileHeader { file_idx }) =
            self.line_annotations.get(self.diff_state.cursor_line)
            && !self.should_collapse_file(file_idx)
            && let Some(line) = stops
                .iter()
                .filter(|s| {
                    self.diff_files
                        .get(file_idx)
                        .is_some_and(|f| *f.display_path() == s.path)
                })
                .find_map(|s| s.hunk_idx)
                .and_then(|h| self.hunk_header_line(file_idx, h))
        {
            self.move_cursor_to_annotation(line);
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
            (Some(n), _) => {
                let next = self.guide_chunk_id(n);
                // Move on like `Enter` on that chunk in the Overview panel; if it cannot be shown, the cursor
                // stays and the message points at `>`.
                match self.guide_land_on_chunk(n) {
                    Ok(()) => format!("approved {id} \u{b7} now at {next}"),
                    Err(_) => format!("approved {id} \u{b7} > for {next}"),
                }
            }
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

    /// `:assisted` and its subcommands (docs/ASSISTED-REVIEW.md). Bare `:assisted` toggles the Guide panel.
    pub fn run_guide_command(&mut self, args: &str) {
        let args = args.trim();
        let (word, rest) = match args.split_once(char::is_whitespace) {
            Some((w, r)) => (w, r.trim()),
            None => (args, ""),
        };
        match (word, rest) {
            ("", _) => self.toggle_guide_panel(),
            ("load", path) if !path.is_empty() => self.load_guide(PathBuf::from(path)),
            ("load", _) => self.set_warning("usage: :assisted load <path>"),
            ("reload", "") => self.reload_guide(),
            ("path", "") => match self.guide.path.clone() {
                Some(path) => self.set_message(format!("assisted review: {}", path.display())),
                None => self.set_message("no assisted-review location (not a git repository)"),
            },
            ("off", "") => self.set_guide_decorations(false),
            ("on", "") => self.set_guide_decorations(true),
            ("findings", "") => self.toggle_guide_findings(),
            ("help", "") => {
                // Like bare `:assisted`: open the panel (the same warning without a guide), then show the help.
                if self.input_mode != InputMode::Guide {
                    self.toggle_guide_panel();
                }
                if self.input_mode == InputMode::Guide {
                    self.guide_panel_help(true);
                }
            }
            _ => self.set_warning(format!("unknown :assisted command: {args}")),
        }
    }

    /// `:assisted findings`: hide or show the finding rows under their diff lines.
    fn toggle_guide_findings(&mut self) {
        if self.guide_none() {
            self.guide_none_notice();
            return;
        }
        self.guide.findings_visible = !self.guide.findings_visible;
        self.after_guide_anchor_change();
        self.set_message(if self.guide.findings_visible {
            "assisted review: findings shown"
        } else {
            "assisted review: findings hidden"
        });
    }

    fn set_guide_decorations(&mut self, on: bool) {
        if self.guide_none() {
            self.guide_none_notice();
            return;
        }
        self.guide.decorations = on;
        self.after_guide_anchor_change();
    }

    /// Header segment: `guide C1 2/3 · H · 0/3 approved`, `guide · not in a chunk · 0/3 approved`,
    /// `guide off`, `guide error`; `None` without a guide path. `· N unanchored` is appended when needed.
    pub fn guide_status_text(&self) -> Option<String> {
        self.guide.path.as_ref()?;
        if self.guide_none() {
            return None; // the location has no file yet: nothing to show
        }
        if !self.guide.decorations {
            return Some("assisted off".to_string());
        }
        let Some(loaded) = &self.guide.loaded else {
            return Some("assisted error".to_string());
        };
        if self.guide_pending() {
            return Some(self.guide_pending_status(chrono::Utc::now()));
        }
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
                    "assisted {id} {}/{} \u{b7} {risk} \u{b7} {approved}/{total} approved",
                    si + 1,
                    chunk.stops.len()
                )
            }
            None => format!("assisted \u{b7} not in a chunk \u{b7} {approved}/{total} approved"),
        };
        let unanchored = loaded.anchored.unanchored.len();
        if unanchored > 0 {
            text.push_str(&format!(" \u{b7} {unanchored} unanchored"));
        }
        Some(text)
    }
}

// ---- Guide panel (docs/ASSISTED-REVIEW.md) ----

const PANEL_LABEL_W: usize = 10;
const PANEL_RISK_W: usize = 12;
const PANEL_HUNKS_W: usize = 8;

/// One line of the fixed "How does this work?" copy (SPEC A4). Not read from the guide file.
pub(in crate::app) enum HelpLine {
    /// Section label (`HELP_HEADINGS`).
    Heading(&'static str),
    /// Flowed paragraph, indented two columns.
    Para(&'static str),
    /// `label` in a fixed column, then wrapped text; `<leader>` in a label is the configured leader key.
    Row(&'static str, &'static str, usize),
}

/// The help section labels; the panel renderer styles a row with exactly one of these as a section label.
pub const HELP_HEADINGS: [&str; 7] = [
    "Trust calibration",
    "The approach",
    "Where it comes from",
    "Terms",
    "Reading it",
    "Workflow",
    "Keys",
];

pub(in crate::app) const HELP_COPY: &[HelpLine] = &[
    HelpLine::Heading("Trust calibration"),
    HelpLine::Para(
        "A change written by an AI agent shows every line with the same confidence, and the agent cannot reliably say afterwards which parts it was unsure about. Reviewers then read every line with the same care, which is slow, or skim, which misses the risky parts. Trust calibration means spending review effort in proportion to the risk of each part of the change: read the risky parts closely, check the routine parts quickly, and know which is which before you start. The idea comes from the paper Trust-Calibrated Code Review (Lund University and JetBrains Research, 2026).",
    ),
    HelpLine::Heading("The approach"),
    HelpLine::Para(
        "Assisted review goes from the whole change down to single lines. First an overview: what the change is for, what it touches, and what the assistant did not look at. Then the change split into chunks, each with a priority and the reasons for it, so you can decide where to spend time before you read any code. Then the code itself, chunk by chunk, with the assistant's findings under the lines they refer to. Priorities and findings are the assistant's pointers, not verdicts: they tell you where to look first, never what to conclude. Every hunk stays on the tour, including the ones no chunk covers.",
    ),
    HelpLine::Heading("Where it comes from"),
    HelpLine::Para(
        "tuicr only displays the assisted-review file; it never runs a model. A coding agent writes the file with the tuicr-assisted-trust-calibration skill, and any other tool can write the format (docs/ASSISTED-REVIEW.md). The agent that made the change may add the task, a summary, a walkthrough and claims about its work. A separate assistant, a second model run that never saw that conversation, splits the diff into chunks, gives each chunk a review priority with reasons, points at lines worth a look and checks the claims.",
    ),
    HelpLine::Heading("Terms"),
    HelpLine::Row(
        "Hunk",
        "a block of changed lines in one file, with the unchanged lines around it; its header row starts with @@. R marks it reviewed.",
        13,
    ),
    HelpLine::Row(
        "Chunk",
        "one logical part of the change: the hunks, possibly in several files, that belong together (C1, C2, \u{2026}).",
        13,
    ),
    HelpLine::Row(
        "Stop",
        "one hunk of a chunk; the tour moves stop by stop.",
        13,
    ),
    HelpLine::Row(
        "Tour",
        "the chunks in reading order, then \"Not in any chunk\" (\u{2014}) for the hunks no chunk covers.",
        13,
    ),
    HelpLine::Row(
        "Assistant",
        "a second model run that maps the change without seeing how it was made; it points, you judge.",
        13,
    ),
    HelpLine::Row("Author", "the agent that made the change.", 13),
    HelpLine::Row(
        "Approve",
        "a on any hunk of a chunk marks all its hunks reviewed at once; a again undoes it.",
        13,
    ),
    HelpLine::Heading("Reading it"),
    HelpLine::Row(
        "Priority",
        "H read closely \u{b7} M careful read \u{b7} L quick check \u{b7} ? not assessed",
        15,
    ),
    HelpLine::Row(
        "",
        "the assistant's estimate of risk: how likely a part is to be wrong and how much that matters.",
        15,
    ),
    HelpLine::Row("", "? does not mean low, and L does not mean safe.", 15),
    HelpLine::Row(
        "Findings",
        "\u{25b2} high priority \u{b7} \u{25b3} worth a look \u{b7} \u{2713} looks handled",
        15,
    ),
    HelpLine::Row(
        "Claims",
        "the author's account of the change; the assistant tests each one.",
        15,
    ),
    HelpLine::Row(
        "Not looked at",
        "files the assistant did not examine; read them yourself.",
        15,
    ),
    HelpLine::Para(
        "Priorities and findings are pointers, not verdicts. Only your own comments are exported.",
    ),
    HelpLine::Heading("Workflow"),
    HelpLine::Para(
        "Read the summary, then walk the chunks in order with > and <. Hunks outside every chunk form the last stop, so nothing in the diff is skipped. Comment with c, copy a finding into your own comment with p, and approve a chunk with a when you are done with it. :wq saves the review.",
    ),
    HelpLine::Heading("Keys"),
    HelpLine::Row("> / <", "next / previous stop", 20),
    HelpLine::Row("a", "approve the chunk; again to undo", 20),
    HelpLine::Row("Enter (chunk row)", "open / close the whole chunk", 20),
    HelpLine::Row("f / F", "next / previous finding", 20),
    HelpLine::Row("p", "copy the finding into a comment", 20),
    HelpLine::Row("<leader>o", "open / close this panel", 20),
    HelpLine::Row(":assisted findings", "show / hide finding rows", 20),
    HelpLine::Row(
        ":assisted off / on",
        "plain diff / assisted review back",
        20,
    ),
    HelpLine::Row(":assisted reload", "re-read the file", 20),
];

/// `text` word-wrapped after `prefix` (first row) and `indent` spaces (later rows), at most `max_rows` rows,
/// the last one ending in `…` when cut. Every row fits `width` cells.
fn wrap_block(
    prefix: &str,
    indent: usize,
    text: &str,
    width: usize,
    max_rows: usize,
) -> Vec<String> {
    use unicode_width::UnicodeWidthStr;
    let width = width.max(1);
    let first_w = width.saturating_sub(prefix.width()).max(1);
    let rest_w = width.saturating_sub(indent).max(1);
    let mut rows: Vec<String> = Vec::new();
    // Wrap at the narrower budget so one pass serves both the first and the following rows.
    for (i, r) in wrap_cells(text, first_w.min(rest_w))
        .into_iter()
        .enumerate()
    {
        let lead = if i == 0 {
            prefix.to_string()
        } else {
            " ".repeat(indent)
        };
        rows.push(fit_cells(&format!("{lead}{r}"), width, false));
    }
    if rows.is_empty() {
        rows.push(fit_cells(prefix.trim_end(), width, false));
    }
    if rows.len() > max_rows {
        rows.truncate(max_rows);
        if let Some(last) = rows.last_mut() {
            *last = fit_cells(&format!("{last}\u{2026}"), last.width().max(1), true);
        }
    }
    rows
}

/// The one on-screen name for a source (docs/ASSISTED-REVIEW.md); the guide format keeps `"judge"`.
pub(crate) fn source_label(source: &crate::guide::model::Source) -> &'static str {
    use crate::guide::model::Source;
    match source {
        Source::Judge => "assistant",
        Source::Author => "author",
        Source::Heuristic => "heuristic",
        Source::Human => "you",
    }
}

/// The findings that belong to a chunk: `finding.chunk == id`, else the chunk has a stop on the anchored hunk.
fn chunk_findings<'a>(
    loaded: &'a LoadedGuide,
    ac: &'a crate::guide::anchor::AnchoredChunk,
    gc: Option<&'a crate::guide::model::Chunk>,
) -> impl Iterator<Item = &'a crate::guide::model::Finding> {
    loaded
        .guide
        .findings
        .iter()
        .enumerate()
        .filter(move |(fi, f)| match (&f.chunk, gc) {
            (Some(id), Some(c)) => *id == c.id,
            (Some(_), None) => false,
            (None, _) => loaded.anchored.findings.iter().any(|af| {
                af.finding_idx == *fi
                    && ac
                        .stops
                        .iter()
                        .any(|s| s.path == af.path && s.hunk_idx == Some(af.hunk_idx))
            }),
        })
        .map(|(_, f)| f)
}

fn finding_symbol(level: crate::guide::model::FindingLevel) -> char {
    use crate::guide::model::FindingLevel;
    match level {
        FindingLevel::Attention => '\u{25b2}',
        FindingLevel::Review => '\u{25b3}',
        FindingLevel::Checked => '\u{2713}',
    }
}

/// `▲1 △1 ✓1`, zero counts left out.
fn finding_counts<'a>(levels: impl Iterator<Item = &'a crate::guide::model::Finding>) -> String {
    use crate::guide::model::FindingLevel;
    let (mut a, mut r, mut c) = (0, 0, 0);
    // Resolved findings are history: they count in no level.
    for f in levels.filter(|f| f.status != crate::guide::model::FindingStatus::Resolved) {
        match f.level {
            FindingLevel::Attention => a += 1,
            FindingLevel::Review => r += 1,
            FindingLevel::Checked => c += 1,
        }
    }
    [('\u{25b2}', a), ('\u{25b3}', r), ('\u{2713}', c)]
        .iter()
        .filter(|(_, n)| *n > 0)
        .map(|(s, n)| format!("{s}{n}"))
        .collect::<Vec<_>>()
        .join(" ")
}

impl App {
    /// Open the panel when closed, close it when open (`;o`, bare `:assisted`).
    pub fn toggle_guide_panel(&mut self) {
        if self.input_mode == InputMode::Guide {
            self.close_guide_panel();
        } else if !self.guide_loaded() {
            self.guide_none_notice();
        } else if self.input_mode == InputMode::Normal {
            self.open_guide_panel();
        }
    }

    fn open_guide_panel(&mut self) {
        self.input_mode = InputMode::Guide;
        self.guide.panel_scroll = 0;
        self.guide.panel_follow = true;
        self.guide_panel_fix_selection();
    }

    fn close_guide_panel(&mut self) {
        if self.input_mode == InputMode::Guide {
            self.input_mode = InputMode::Normal;
        }
    }

    /// Keep the selection on a row that exists (after a reload or a collapse); default to the first target.
    pub(crate) fn guide_panel_fix_selection(&mut self) {
        let rows = self.guide_panel_rows(self.guide.panel_width);
        let valid = self
            .guide
            .panel_sel
            .is_some_and(|s| rows.iter().any(|r| r.target == Some(s)));
        if !valid {
            // The help row is first, but the panel opens on the tour, not on the help.
            let help = Some(PanelTarget::Toggle(PanelSection::Help));
            self.guide.panel_sel = rows
                .iter()
                .find_map(|r| r.target.filter(|t| Some(*t) != help))
                .or(help);
        }
    }

    pub fn handle_guide_panel_action(&mut self, action: crate::input::Action) {
        use crate::input::Action;
        match action {
            // `>` closes the panel and continues the tour (docs/ASSISTED-REVIEW.md).
            Action::Guide(crate::input::GuideAction::NextStop) => {
                self.close_guide_panel();
                self.guide_next_stop();
            }
            Action::Guide(a) => self.handle_guide_action(a),
            Action::ExitMode => self.close_guide_panel(),
            Action::MouseScrollDown(n) => self.guide_panel_scroll(true, Some(n)),
            Action::MouseScrollUp(n) => self.guide_panel_scroll(false, Some(n)),
            _ => {}
        }
    }

    fn guide_panel_move(&mut self, down: bool) {
        let rows = self.guide_panel_rows(self.guide.panel_width);
        let targets: Vec<PanelTarget> = rows.iter().filter_map(|r| r.target).collect();
        if targets.is_empty() {
            return;
        }
        let cur = self
            .guide
            .panel_sel
            .and_then(|s| targets.iter().position(|t| *t == s));
        let next = match (cur, down) {
            (Some(i), true) => (i + 1).min(targets.len() - 1),
            (Some(i), false) => i.saturating_sub(1),
            (None, _) => 0,
        };
        self.guide.panel_sel = Some(targets[next]);
        self.guide.panel_follow = true;
    }

    /// `?` in the panel (and `:assisted help`): expand "How does this work?", select its row and put it at the top; with
    /// `keep_open` false and the section already open, collapse it instead.
    fn guide_panel_help(&mut self, keep_open: bool) {
        let help = PanelSection::Help;
        let at = self.guide.panel_expanded.iter().position(|s| *s == help);
        match at {
            Some(i) if !keep_open => {
                self.guide.panel_expanded.remove(i);
            }
            Some(_) => {}
            None => self.guide.panel_expanded.push(help),
        }
        self.guide.panel_sel = Some(PanelTarget::Toggle(help));
        // The help row is the first row of the panel.
        self.guide.panel_scroll = 0;
        self.guide.panel_follow = true;
    }

    /// `lines: None` scrolls half a page (Ctrl-d / Ctrl-u). The renderer clamps the offset.
    fn guide_panel_scroll(&mut self, down: bool, lines: Option<usize>) {
        let n = lines.unwrap_or((self.guide.panel_viewport / 2).max(1));
        self.guide.panel_scroll = if down {
            self.guide.panel_scroll.saturating_add(n)
        } else {
            self.guide.panel_scroll.saturating_sub(n)
        };
        self.guide.panel_follow = false;
    }

    fn guide_panel_enter(&mut self) {
        match self.guide.panel_sel {
            Some(PanelTarget::Chunk(ci)) => self.guide_panel_go_chunk(ci),
            Some(PanelTarget::Finding(fi)) => self.guide_panel_go_finding(fi),
            Some(PanelTarget::Toggle(section)) => {
                if let Some(at) = self.guide.panel_expanded.iter().position(|s| *s == section) {
                    self.guide.panel_expanded.remove(at);
                } else {
                    self.guide.panel_expanded.push(section);
                }
                self.guide.panel_follow = true;
            }
            None => {}
        }
    }

    /// Enter on a chunk: its first unreviewed stop, else its first stop, through `guide_land_on` (D27); it opens nothing.
    fn guide_panel_go_chunk(&mut self, chunk_pos: usize) {
        if !self.guide_chunk_has_stops(chunk_pos) {
            self.set_message("assisted review: no stops in this chunk");
            return;
        }
        self.close_guide_panel();
        if let Err(msg) = self.guide_land_on_chunk(chunk_pos) {
            self.set_message(msg);
        }
    }

    /// Land on a chunk's first unreviewed stop (else its first) and set the tour bookmark. The one landing path
    /// for `Enter` on a chunk in the Overview panel and for `a` moving on after an approval.
    fn guide_land_on_chunk(&mut self, chunk_pos: usize) -> std::result::Result<(), String> {
        let tour = self.guide_tour();
        let Some(stops) = self
            .guide
            .loaded
            .as_ref()
            .and_then(|l| l.anchored.chunks.get(chunk_pos))
            .map(|c| c.stops.clone())
        else {
            return Err("assisted review: no such chunk".to_string());
        };
        if stops.is_empty() {
            return Err("assisted review: no stops in this chunk".to_string());
        }
        let si = stops
            .iter()
            .position(|s| !self.guide_stop_reviewed(s))
            .unwrap_or(0);
        let tour_idx = tour.iter().position(|&(c, s)| c == chunk_pos && s == si);
        self.guide_land_on(&stops[si], false)?;
        self.guide.tour_pos = tour_idx;
        Ok(())
    }

    /// Enter on a finding: reach its hunk, then the row whose line number matches on the finding's side.
    fn guide_panel_go_finding(&mut self, finding_idx: usize) {
        let Some(loaded) = &self.guide.loaded else {
            return;
        };
        let Some(finding) = loaded.guide.findings.get(finding_idx).cloned() else {
            return;
        };
        let Some(anchored) = loaded
            .anchored
            .findings
            .iter()
            .find(|f| f.finding_idx == finding_idx)
            .cloned()
        else {
            self.set_warning(format!("{} is not anchored to the diff", finding.id));
            return;
        };
        self.close_guide_panel();
        self.guide_go_to_finding(&finding, &anchored);
    }

    /// Reach the finding's hunk like a tour stop (opening it, as the line must be on screen), then the row whose line
    /// number matches on its side.
    fn guide_go_to_finding(
        &mut self,
        finding: &crate::guide::model::Finding,
        anchored: &crate::guide::anchor::AnchoredFinding,
    ) {
        use crate::guide::model::Side;
        let stop = crate::guide::anchor::Stop {
            path: anchored.path.clone(),
            hunk_idx: Some(anchored.hunk_idx),
        };
        if let Err(msg) = self.guide_land_on(&stop, true) {
            self.set_message(msg);
            return;
        }
        let Some(file_idx) = self
            .diff_files
            .iter()
            .position(|f| f.display_path() == &anchored.path)
        else {
            return;
        };
        let row = self.line_annotations.iter().position(|a| {
            let (fi, old, new) = match a {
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
                _ => return false,
            };
            fi == file_idx
                && match finding.side {
                    Side::New => new == finding.line,
                    Side::Old => old == finding.line,
                }
        });
        if let Some(row) = row {
            self.move_cursor_to_annotation(row);
        }
    }

    /// Left and right parts of the panel's border title; both fit `width` cells together.
    pub fn guide_panel_title(&self, width: usize) -> (String, String) {
        use unicode_width::UnicodeWidthStr;
        let Some(loaded) = &self.guide.loaded else {
            return (String::new(), String::new());
        };
        let producer = loaded.guide.producer.as_ref();
        let mut left = if self.guide_pending() {
            // The pending file names no model yet.
            " Overview \u{b7} preparing".to_string()
        } else {
            let model = producer
                .and_then(|p| p.model.as_deref())
                .filter(|m| !m.trim().is_empty())
                .unwrap_or("unknown model");
            let mut left = format!(" Overview \u{b7} prepared by {model}");
            if let Some(created) = producer.and_then(|p| p.created_at.as_deref()) {
                // HH:MM of `created_at` in the system time zone; text that is not a timestamp with an offset
                // falls back to the clock time written in it (the text after the `T`).
                let hhmm = chrono::DateTime::parse_from_rfc3339(created)
                    .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
                    .ok()
                    .or_else(|| {
                        created
                            .split_once('T')
                            .map(|(_, time)| time.chars().take(5).collect::<String>())
                            .filter(|t| t.len() == 5 && t.as_bytes()[2] == b':')
                    });
                if let Some(hhmm) = hhmm {
                    left.push_str(&format!(" \u{b7} {hhmm}"));
                }
            }
            if let Some(d) = producer.and_then(|p| p.duration_s) {
                left.push_str(&format!(" \u{b7} {}s", d.round() as i64));
            }
            left
        };
        left.push_str(" \u{b7} pointers, not verdicts ");
        let (approved, total) = self.guide_approved_counts();
        let right = format!(" {approved}/{total} approved ");
        if left.width() + right.width() <= width {
            (left, right)
        } else if width > right.width() + 8 {
            (fit_cells(&left, width - right.width(), true), right)
        } else {
            (fit_cells(&left, width, true), String::new())
        }
    }

    /// The panel body, top to bottom (docs/ASSISTED-REVIEW.md). Pure; every row fits `width` cells.
    pub fn guide_panel_rows(&self, width: usize) -> Vec<PanelRow> {
        use crate::guide::model::{CheckResult, FindingStatus, Level};
        use unicode_width::UnicodeWidthStr;
        let Some(loaded) = &self.guide.loaded else {
            return Vec::new();
        };
        let g = &loaded.guide;
        let w = width.max(1);
        let mut rows: Vec<PanelRow> = Vec::new();
        let plain = |rows: &mut Vec<PanelRow>, text: String| {
            rows.push(PanelRow {
                text: fit_cells(&text, w, true),
                target: None,
            });
        };
        let block = |rows: &mut Vec<PanelRow>, label: &str, text: &str| {
            let prefix = format!("{label:<PANEL_LABEL_W$}");
            for text in wrap_block(&prefix, PANEL_LABEL_W, text, w, 3) {
                rows.push(PanelRow { text, target: None });
            }
        };
        // Round 2 and later: what the fix did, counted from the chunks' `delta` (docs/ASSISTED-REVIEW.md).
        let round = self.guide_round();
        if round >= 2 {
            use crate::guide::model::Delta;
            let count = |d: Delta| g.chunks.iter().filter(|c| c.delta == Some(d)).count();
            let mut parts = vec![format!("round {round}")];
            for (n, word) in [
                (count(Delta::Changed), "changed"),
                (count(Delta::New), "new"),
                (count(Delta::Unchanged), "unchanged"),
            ] {
                if n > 0 {
                    parts.push(format!("{n} {word}"));
                }
            }
            plain(&mut rows, parts.join(" \u{b7} "));
        }
        // "How does this work?": the first section, collapsed to one row by default.
        let help_open = self.guide.panel_expanded.contains(&PanelSection::Help);
        rows.push(PanelRow {
            text: fit_cells(
                &format!(
                    "{} How does this work?  ?",
                    if help_open { '\u{25be}' } else { '\u{25b8}' }
                ),
                w,
                true,
            ),
            target: Some(PanelTarget::Toggle(PanelSection::Help)),
        });
        if help_open {
            for line in HELP_COPY {
                match line {
                    HelpLine::Heading(h) => {
                        if *h != HELP_HEADINGS[0] {
                            plain(&mut rows, String::new());
                        }
                        plain(&mut rows, (*h).to_string());
                    }
                    HelpLine::Para(t) => {
                        for text in wrap_block("  ", 2, t, w, usize::MAX) {
                            rows.push(PanelRow { text, target: None });
                        }
                    }
                    HelpLine::Row(label, t, col) => {
                        let label = label.replace("<leader>", &self.leader_key.to_string());
                        // A label as wide as its column still gets a two-column gap, and the wrapped lines
                        // line up with where its text starts.
                        let pad = match col.saturating_sub(label.width()) {
                            0 => 2,
                            gap => gap,
                        };
                        let prefix = format!("  {label}{}", " ".repeat(pad));
                        let indent = prefix.width();
                        for text in wrap_block(&prefix, indent, t, w, usize::MAX) {
                            rows.push(PanelRow { text, target: None });
                        }
                    }
                }
            }
        }
        if help_open {
            plain(&mut rows, String::new());
        }
        if self.guide_pending() {
            plain(&mut rows, self.guide_pending_row());
        }
        if let Some(task) = g.task.as_deref().filter(|t| !t.trim().is_empty()) {
            block(&mut rows, "Task", task);
        }
        if let Some(summary) = g.summary.as_deref().filter(|t| !t.trim().is_empty()) {
            block(&mut rows, "Summary", summary);
        }
        if !g.touches.is_empty() {
            block(&mut rows, "Touches", &g.touches.join(" \u{b7} "));
        }
        for (i, c) in g.checks.iter().enumerate() {
            let mark = match c.result {
                CheckResult::Pass => '\u{2713}',
                CheckResult::Fail => '\u{2717}',
                CheckResult::NotRun => '\u{2013}',
            };
            let detail = c
                .detail
                .as_deref()
                .filter(|d| !d.trim().is_empty())
                .map_or(String::new(), |d| format!(" ({})", d.trim()));
            let label = if i == 0 { "Checks" } else { "" };
            plain(
                &mut rows,
                format!("{label:<PANEL_LABEL_W$}{mark} {}{detail}", c.name),
            );
        }
        if !g.judge_limits.is_empty() {
            for text in wrap_block(
                "The assistant did not look at: ",
                2,
                &g.judge_limits.join(" \u{b7} "),
                w,
                3,
            ) {
                rows.push(PanelRow { text, target: None });
            }
        }

        // Tour.
        let chunk_count = loaded.anchored.chunks.len();
        if chunk_count > 0 {
            if !rows.is_empty() {
                plain(&mut rows, String::new());
            }
            struct TourRow {
                id: String,
                /// `changed` / `new` in round 2 and later, else empty.
                marker: &'static str,
                title: String,
                risk: String,
                hunks: String,
                findings: String,
            }
            let mut tour: Vec<TourRow> = Vec::new();
            for (pos, ac) in loaded.anchored.chunks.iter().enumerate() {
                let gc = ac.chunk_idx.and_then(|i| g.chunks.get(i));
                let risk = gc
                    .and_then(|c| c.risk.as_ref())
                    .map_or("?".to_string(), |r| {
                        let letter = match r.level {
                            Level::High => "H",
                            Level::Medium => "M",
                            Level::Low => "L",
                        };
                        format!("{letter} {}", source_label(&r.source))
                    });
                let reviewed = ac
                    .stops
                    .iter()
                    .filter(|s| self.guide_stop_reviewed(s))
                    .count();
                let check = if self.guide_chunk_approved(pos) {
                    " \u{2713}"
                } else {
                    ""
                };
                let marker = self.guide_chunk_marker(pos).unwrap_or("");
                tour.push(TourRow {
                    id: self.guide_chunk_id(pos),
                    marker,
                    title: gc
                        .map_or("Not in any chunk", |c| c.title.as_str())
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" "),
                    risk,
                    hunks: format!("{reviewed}/{}{check}", ac.stops.len()),
                    findings: finding_counts(chunk_findings(loaded, ac, gc)),
                });
            }
            let id_w = tour.iter().map(|t| t.id.width()).max().unwrap_or(1).max(2);
            let mark_w = tour.iter().map(|t| t.marker.len()).max().unwrap_or(0);
            let find_w = tour
                .iter()
                .map(|t| t.findings.width())
                .max()
                .unwrap_or(0)
                .max("findings".len());
            let right_w = PANEL_RISK_W + PANEL_HUNKS_W + find_w;
            let left_w = w.saturating_sub(right_w + 1);
            let compose = |left: String, risk: &str, hunks: &str, findings: &str| {
                let left = fit_cells(&left, left_w, true);
                let pad = " ".repeat(left_w.saturating_sub(left.width()) + 1);
                let right = format!("{risk:<PANEL_RISK_W$}{hunks:<PANEL_HUNKS_W$}{findings}");
                fit_cells(
                    format!("{left}{pad}{}", right.trim_end()).trim_end(),
                    w,
                    true,
                )
            };
            rows.push(PanelRow {
                text: compose("  Tour".to_string(), "priority", "hunks", "findings"),
                target: None,
            });
            for (pos, t) in tour.iter().enumerate() {
                rows.push(PanelRow {
                    text: compose(
                        if mark_w == 0 {
                            format!("  {:<id_w$}  {}", t.id, t.title)
                        } else {
                            format!("  {:<id_w$}  {:<mark_w$}  {}", t.id, t.marker, t.title)
                        },
                        &t.risk,
                        &t.hunks,
                        &t.findings,
                    ),
                    target: Some(PanelTarget::Chunk(pos)),
                });
            }
        }

        // Collapsible sections.
        let open = |s: PanelSection| self.guide.panel_expanded.contains(&s);
        let section =
            |rows: &mut Vec<PanelRow>, s: PanelSection, name: &str, summary: &str, hint: &str| {
                let (mark, tail) = if open(s) {
                    ('\u{25be}', String::new())
                } else {
                    ('\u{25b8}', hint.to_string())
                };
                let sep = if summary.is_empty() { "" } else { "  " };
                rows.push(PanelRow {
                    text: fit_cells(&format!("{mark} {name}{sep}{summary}{tail}"), w, true),
                    target: Some(PanelTarget::Toggle(s)),
                });
            };
        if !g.findings.is_empty() {
            section(
                &mut rows,
                PanelSection::Findings,
                &format!("Findings ({})", g.findings.len()),
                &finding_counts(g.findings.iter()),
                " \u{2014} Enter to expand",
            );
            if open(PanelSection::Findings) {
                for (fi, f) in g.findings.iter().enumerate() {
                    let anchored = loaded.anchored.findings.iter().any(|a| a.finding_idx == fi);
                    let line = if f.status == FindingStatus::Resolved {
                        // History: the location only while the finding still anchors.
                        let loc = match f.line {
                            Some(l) if anchored => format!(" {}:{l}", f.file),
                            _ => String::new(),
                        };
                        format!(
                            "  \u{2713} resolved since round {} \u{b7} {} ({}{loc})",
                            self.guide_resolved_since(),
                            f.title,
                            f.id
                        )
                    } else {
                        let loc = match f.line {
                            Some(l) => format!("{}:{l}", f.file),
                            None => f.file.clone(),
                        };
                        format!("  {} {} {loc} {}", finding_symbol(f.level), f.id, f.title)
                    };
                    rows.push(PanelRow {
                        text: fit_cells(&line, w, true),
                        target: Some(PanelTarget::Finding(fi)),
                    });
                    let detail = if f.failure_scenario.trim().is_empty() {
                        f.body.as_str()
                    } else {
                        f.failure_scenario.as_str()
                    };
                    if !detail.trim().is_empty() {
                        for text in wrap_block("      ", 6, detail, w, 3) {
                            rows.push(PanelRow { text, target: None });
                        }
                    }
                }
            }
        }
        if !g.claims.is_empty() {
            section(
                &mut rows,
                PanelSection::Claims,
                &format!("Claims ({})", g.claims.len()),
                "",
                " \u{2014} Enter to expand",
            );
            if open(PanelSection::Claims) {
                for c in &g.claims {
                    for text in wrap_block("    \u{b7} ", 6, c, w, 3) {
                        rows.push(PanelRow { text, target: None });
                    }
                }
            }
        }
        let unanchored = &loaded.anchored.unanchored;
        if !unanchored.is_empty() {
            section(
                &mut rows,
                PanelSection::Unanchored,
                &format!("Unanchored ({})", unanchored.len()),
                "",
                " \u{2014} Enter to expand",
            );
            if open(PanelSection::Unanchored) {
                for u in unanchored {
                    for text in wrap_block(
                        "    ",
                        6,
                        &format!("{} \u{2014} {}", u.what, u.reason),
                        w,
                        3,
                    ) {
                        rows.push(PanelRow { text, target: None });
                    }
                }
            }
        }
        if let Some(walk) = g.walkthrough.as_deref().filter(|t| !t.trim().is_empty()) {
            let source = g
                .walkthrough_source
                .as_ref()
                .map_or(String::new(), |s| format!("{}, ", source_label(s)));
            section(
                &mut rows,
                PanelSection::Walkthrough,
                &format!("Walkthrough ({source}{} lines)", walk.lines().count()),
                "",
                " \u{2014} Enter to expand",
            );
            if open(PanelSection::Walkthrough) {
                for line in walk.lines() {
                    if line.trim().is_empty() {
                        plain(&mut rows, String::new());
                    } else {
                        for text in wrap_block("    ", 4, line.trim_end(), w, usize::MAX) {
                            rows.push(PanelRow { text, target: None });
                        }
                    }
                }
            }
        }
        rows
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
