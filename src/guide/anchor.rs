//! Anchoring a guide to the current diff (docs/ASSISTED-REVIEW.md). Pure function, keyed by
//! display path and line numbers, never by file index.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use crate::guide::model::{FindingStatus, Guide, Side};
use crate::model::diff_types::{DiffFile, DiffHunk, DiffLine, LineOrigin};

/// One place a chunk takes the reviewer. `hunk_idx: None` is a whole-file stop
/// (the file has no hunks, e.g. binary or pure rename).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    pub path: PathBuf,
    pub hunk_idx: Option<usize>,
}

/// `chunk_idx: None` is the implicit "Not in any chunk", always last and
/// present only when non-empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchoredChunk {
    pub chunk_idx: Option<usize>,
    pub stops: Vec<Stop>,
    pub partly_stale: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchoredFinding {
    pub finding_idx: usize,
    pub path: PathBuf,
    pub hunk_idx: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnanchoredReason {
    FileNotInDiff,
    LinesNotInDiff,
    TextChanged,
    /// An open finding with no `line`.
    NoLine,
}

impl fmt::Display for UnanchoredReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::FileNotInDiff => "file not in diff",
            Self::LinesNotInDiff => "lines not in diff",
            Self::TextChanged => "text changed (stale)",
            Self::NoLine => "no line",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unanchored {
    pub what: String,
    pub reason: UnanchoredReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Anchored {
    pub chunks: Vec<AnchoredChunk>,
    pub findings: Vec<AnchoredFinding>,
    pub unanchored: Vec<Unanchored>,
}

impl Anchored {
    /// Positions in `chunks` (ascending) that have a stop on this hunk.
    pub fn chunk_positions_for_hunk(&self, path: &Path, hunk_idx: usize) -> Vec<usize> {
        self.chunks
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.stops
                    .iter()
                    .any(|s| s.path == path && s.hunk_idx == Some(hunk_idx))
            })
            .map(|(i, _)| i)
            .collect()
    }
}

/// Why a range or finding did not anchor.
type Fail = UnanchoredReason;

fn shown_lineno(line: &DiffLine, side: Side) -> Option<u32> {
    match (side, line.origin) {
        (Side::New, LineOrigin::Context | LineOrigin::Addition) => line.new_lineno,
        (Side::Old, LineOrigin::Context | LineOrigin::Deletion) => line.old_lineno,
        _ => None,
    }
}

fn source_text(line: &DiffLine) -> &str {
    line.raw_content.as_deref().unwrap_or(&line.content)
}

fn hunk_intersects(hunk: &DiffHunk, side: Side, start: u32, end: u32) -> bool {
    hunk.lines
        .iter()
        .filter_map(|l| shown_lineno(l, side))
        .any(|n| (start..=end).contains(&n))
}

fn shown_line(file: &DiffFile, side: Side, lineno: u32) -> Option<&DiffLine> {
    file.hunks
        .iter()
        .flat_map(|h| h.lines.iter())
        .find(|l| shown_lineno(l, side) == Some(lineno))
}

/// `Err(TextChanged)` only when the line is shown and its text differs.
fn check_anchor_text(
    file: &DiffFile,
    side: Side,
    lineno: u32,
    anchor_text: Option<&str>,
) -> Result<(), Fail> {
    let Some(want) = anchor_text else {
        return Ok(());
    };
    match shown_line(file, side, lineno) {
        Some(line) if source_text(line).trim() != want.trim() => Err(Fail::TextChanged),
        _ => Ok(()),
    }
}

fn anchor_range(
    file: &DiffFile,
    r: &crate::guide::model::Range,
) -> Result<Vec<Option<usize>>, Fail> {
    let (Some(start), Some(end)) = (r.start, r.end) else {
        // Whole file: every hunk, or the file header when there are none.
        return Ok(if file.hunks.is_empty() {
            vec![None]
        } else {
            (0..file.hunks.len()).map(Some).collect()
        });
    };
    let hits: Vec<Option<usize>> = file
        .hunks
        .iter()
        .enumerate()
        .filter(|(_, h)| hunk_intersects(h, r.side, start, end))
        .map(|(i, _)| Some(i))
        .collect();
    if hits.is_empty() {
        return Err(Fail::LinesNotInDiff);
    }
    check_anchor_text(file, r.side, start, r.anchor_text.as_deref())?;
    Ok(hits)
}

fn span(path: &str, start: Option<u32>, end: Option<u32>) -> String {
    match (start, end) {
        (Some(s), Some(e)) if s != e => format!("{path}:{s}-{e}"),
        (Some(s), _) => format!("{path}:{s}"),
        _ => path.to_string(),
    }
}

/// Anchor `guide` to `files` (docs/ASSISTED-REVIEW.md). Linear in hunks plus ranges.
pub fn anchor(guide: &Guide, files: &[DiffFile]) -> Anchored {
    let mut by_path: HashMap<&Path, &DiffFile> = HashMap::new();
    for f in files {
        by_path.entry(f.display_path().as_path()).or_insert(f);
    }
    let mut out = Anchored::default();
    let mut covered: HashSet<(&Path, Option<usize>)> = HashSet::new();

    for (ci, chunk) in guide.chunks.iter().enumerate() {
        let mut stops: Vec<Stop> = Vec::new();
        let mut seen: HashSet<(&Path, Option<usize>)> = HashSet::new();
        let mut failed = false;
        for (ri, r) in chunk.ranges.iter().enumerate() {
            let result = match by_path.get_key_value(Path::new(&r.file)) {
                None => Err(Fail::FileNotInDiff),
                Some((path, file)) => anchor_range(file, r).map(|hs| (*path, hs)),
            };
            match result {
                Ok((path, hunks)) => {
                    for h in hunks {
                        if seen.insert((path, h)) {
                            stops.push(Stop {
                                path: path.to_path_buf(),
                                hunk_idx: h,
                            });
                        }
                        covered.insert((path, h));
                    }
                }
                Err(reason) => {
                    failed = true;
                    out.unanchored.push(Unanchored {
                        what: format!(
                            "{} range {} {}",
                            chunk.id,
                            ri + 1,
                            span(&r.file, r.start, r.end)
                        ),
                        reason,
                    });
                }
            }
        }
        if !stops.is_empty() {
            out.chunks.push(AnchoredChunk {
                chunk_idx: Some(ci),
                stops,
                partly_stale: failed,
            });
        }
    }

    for (fi, f) in guide.findings.iter().enumerate() {
        let result = match (f.line, by_path.get(Path::new(&f.file))) {
            (_, None) => Err(Fail::FileNotInDiff),
            (None, Some(_)) => Err(Fail::NoLine),
            (Some(line), Some(file)) => file
                .hunks
                .iter()
                .position(|h| hunk_intersects(h, f.side, line, line))
                .ok_or(Fail::LinesNotInDiff)
                .and_then(|hunk_idx| {
                    check_anchor_text(file, f.side, line, f.anchor_text.as_deref())?;
                    Ok((file.display_path().clone(), hunk_idx))
                }),
        };
        match result {
            Ok((path, hunk_idx)) => out.findings.push(AnchoredFinding {
                finding_idx: fi,
                path,
                hunk_idx,
            }),
            // A resolved finding that no longer anchors is history (its code was removed by the fix), not a problem.
            Err(_) if f.status == FindingStatus::Resolved => {}
            Err(reason) => out.unanchored.push(Unanchored {
                what: format!("{} {}", f.id, span(&f.file, f.line, f.end_line)),
                reason,
            }),
        }
    }

    let mut rest: Vec<Stop> = Vec::new();
    // Commit-message pseudo-files are context for `-r` reviews, not part of the change.
    for f in files.iter().filter(|f| !f.is_commit_message) {
        let path = f.display_path();
        if f.hunks.is_empty() {
            if !covered.contains(&(path.as_path(), None)) {
                rest.push(Stop {
                    path: path.clone(),
                    hunk_idx: None,
                });
            }
        } else {
            for i in 0..f.hunks.len() {
                if !covered.contains(&(path.as_path(), Some(i))) {
                    rest.push(Stop {
                        path: path.clone(),
                        hunk_idx: Some(i),
                    });
                }
            }
        }
    }
    if !rest.is_empty() {
        out.chunks.push(AnchoredChunk {
            chunk_idx: None,
            stops: rest,
            partly_stale: false,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guide::parse_guide;
    use crate::model::diff_types::FileStatus;

    fn dl(origin: LineOrigin, old: Option<u32>, new: Option<u32>, text: &str) -> DiffLine {
        DiffLine {
            origin,
            content: text.to_string(),
            raw_content: None,
            old_lineno: old,
            new_lineno: new,
            highlighted_spans: None,
            stage: None,
        }
    }

    fn hunk(lines: Vec<DiffLine>) -> DiffHunk {
        DiffHunk {
            header: "@@".to_string(),
            lines,
            old_start: 0,
            old_count: 0,
            new_start: 0,
            new_count: 0,
        }
    }

    fn df(
        old: Option<&str>,
        new: Option<&str>,
        status: FileStatus,
        hunks: Vec<DiffHunk>,
    ) -> DiffFile {
        DiffFile {
            old_path: old.map(PathBuf::from),
            new_path: new.map(PathBuf::from),
            status,
            hunks,
            is_binary: false,
            is_too_large: false,
            is_commit_message: false,
            content_hash: 0,
        }
    }

    /// Two hunks. h0 shows new 10..=12 and old 10..=11; h1 shows new 31..=32
    /// and old 30..=31 (old 31 is a deletion).
    fn two_hunk_file(path: &str) -> DiffFile {
        use LineOrigin::*;
        df(
            Some(path),
            Some(path),
            FileStatus::Modified,
            vec![
                hunk(vec![
                    dl(Context, Some(10), Some(10), "ten"),
                    dl(Addition, None, Some(11), "eleven"),
                    dl(Context, Some(11), Some(12), "twelve"),
                ]),
                hunk(vec![
                    dl(Context, Some(30), Some(31), "thirty"),
                    dl(Deletion, Some(31), None, "gone"),
                    dl(Addition, None, Some(32), "added"),
                ]),
            ],
        )
    }

    fn a() -> DiffFile {
        two_hunk_file("src/a.rs")
    }

    #[test]
    fn commit_message_files_are_not_tour_stops() {
        let mut msg = df(
            None,
            Some("Commit message"),
            FileStatus::Modified,
            vec![hunk(vec![dl(
                LineOrigin::Addition,
                None,
                Some(1),
                "feat: x",
            )])],
        );
        msg.is_commit_message = true;
        let g = parse_guide(r#"{"assisted_version":1,"chunks":[]}"#)
            .unwrap()
            .guide;
        let out = anchor(&g, &[msg, a()]);
        let rest = &out.chunks.last().unwrap().stops;
        assert_eq!(rest.len(), 2, "{rest:?}");
        assert!(rest.iter().all(|s| s.path == Path::new("src/a.rs")));
    }

    fn guide(chunks: &[&str], findings: &str) -> Guide {
        let json = format!(
            r#"{{"assisted_version":1,"chunks":[{}],"findings":[{findings}]}}"#,
            chunks.join(",")
        );
        parse_guide(&json)
            .unwrap_or_else(|e| panic!("bad fixture: {e}"))
            .guide
    }

    fn chunk(id: &str, ranges: &[&str]) -> String {
        format!(
            r#"{{"id":"{id}","title":"t","ranges":[{}]}}"#,
            ranges.join(",")
        )
    }

    fn rng(file: &str, side: &str, start: u32, end: u32) -> String {
        format!(r#"{{"file":"{file}","side":"{side}","start":{start},"end":{end}}}"#)
    }

    fn stop(path: &str, hunk_idx: usize) -> Stop {
        Stop {
            path: PathBuf::from(path),
            hunk_idx: Some(hunk_idx),
        }
    }

    fn one(ranges: &[&str]) -> Guide {
        guide(&[&chunk("C1", ranges)], "")
    }

    #[test]
    fn range_intersecting_hunk_becomes_stop() {
        let r = anchor(&one(&[&rng("src/a.rs", "new", 11, 11)]), &[a()]);
        // h1 is uncovered, so the implicit chunk follows.
        assert_eq!(r.chunks.len(), 2);
        assert_eq!(r.chunks[1].chunk_idx, None);
        assert_eq!(r.chunks[0].chunk_idx, Some(0));
        assert_eq!(r.chunks[0].stops[0], stop("src/a.rs", 0));
        assert!(!r.chunks[0].partly_stale);
        assert!(r.unanchored.is_empty());
    }

    #[test]
    fn range_spanning_two_hunks_yields_two_stops_in_line_order() {
        let r = anchor(&one(&[&rng("src/a.rs", "new", 11, 32)]), &[a()]);
        assert_eq!(
            r.chunks[0].stops,
            vec![stop("src/a.rs", 0), stop("src/a.rs", 1)]
        );
    }

    #[test]
    fn stops_follow_range_order_across_files() {
        let g = one(&[
            &rng("src/b.rs", "new", 11, 11),
            &rng("src/a.rs", "new", 11, 11),
        ]);
        let r = anchor(&g, &[a(), two_hunk_file("src/b.rs")]);
        assert_eq!(
            r.chunks[0].stops,
            vec![stop("src/b.rs", 0), stop("src/a.rs", 0)]
        );
    }

    #[test]
    fn old_side_range_anchors_on_deleted_lines() {
        let r = anchor(&one(&[&rng("src/a.rs", "old", 31, 31)]), &[a()]);
        assert_eq!(r.chunks[0].stops, vec![stop("src/a.rs", 1)]);
        // Old line 12 is not shown on the old side (new line 12 is).
        let r = anchor(&one(&[&rng("src/a.rs", "old", 12, 12)]), &[a()]);
        assert!(r.chunks.iter().all(|c| c.chunk_idx.is_none()));
        assert_eq!(r.unanchored[0].reason, UnanchoredReason::LinesNotInDiff);
    }

    #[test]
    fn range_outside_hunks_is_lines_not_in_diff() {
        let r = anchor(&one(&[&rng("src/a.rs", "new", 20, 25)]), &[a()]);
        assert!(r.chunks.iter().all(|c| c.chunk_idx.is_none()));
        assert_eq!(r.unanchored.len(), 1);
        assert_eq!(r.unanchored[0].reason, UnanchoredReason::LinesNotInDiff);
        assert_eq!(r.unanchored[0].what, "C1 range 1 src/a.rs:20-25");
    }

    #[test]
    fn unknown_file_is_file_not_in_diff() {
        let r = anchor(&one(&[&rng("src/zzz.rs", "new", 1, 2)]), &[a()]);
        assert_eq!(r.unanchored.len(), 1);
        assert_eq!(r.unanchored[0].reason, UnanchoredReason::FileNotInDiff);
        assert_eq!(r.unanchored[0].reason.to_string(), "file not in diff");
    }

    #[test]
    fn anchor_text_mismatch_is_stale() {
        let g = one(&[r#"{"file":"src/a.rs","start":11,"end":11,"anchor_text":"something else"}"#]);
        let r = anchor(&g, &[a()]);
        assert!(r.chunks.iter().all(|c| c.chunk_idx.is_none()));
        assert_eq!(r.unanchored[0].reason, UnanchoredReason::TextChanged);
        assert_eq!(r.unanchored[0].reason.to_string(), "text changed (stale)");
    }

    #[test]
    fn anchor_text_matches_after_trim() {
        let g = one(&[r#"{"file":"src/a.rs","start":11,"end":11,"anchor_text":"  eleven\t"}"#]);
        let mut f = a();
        f.hunks[0].lines[1].content = "eleven   ".to_string();
        let r = anchor(&g, &[f]);
        assert_eq!(r.chunks[0].stops, vec![stop("src/a.rs", 0)]);
        assert!(r.unanchored.is_empty());
    }

    #[test]
    fn anchor_text_compares_raw_content_with_tabs() {
        let g = one(&[r#"{"file":"src/a.rs","start":11,"end":11,"anchor_text":"\tlet x = 1;"}"#]);
        let mut f = a();
        f.hunks[0].lines[1].content = "    let x = 1;".to_string();
        f.hunks[0].lines[1].raw_content = Some("\tlet x = 1;".to_string());
        let r = anchor(&g, &[f]);
        assert_eq!(r.chunks[0].stops, vec![stop("src/a.rs", 0)]);
        assert!(r.unanchored.is_empty(), "{:?}", r.unanchored);
    }

    #[test]
    fn partly_stale_when_one_of_two_ranges_fails() {
        let g = one(&[
            &rng("src/a.rs", "new", 11, 11),
            &rng("src/a.rs", "new", 20, 25),
        ]);
        let r = anchor(&g, &[a()]);
        assert_eq!(r.chunks[0].stops, vec![stop("src/a.rs", 0)]);
        assert!(r.chunks[0].partly_stale);
        assert_eq!(r.unanchored.len(), 1);
        assert_eq!(r.unanchored[0].what, "C1 range 2 src/a.rs:20-25");
    }

    #[test]
    fn uncovered_hunks_form_implicit_last_chunk() {
        let g = one(&[&rng("src/a.rs", "new", 11, 11)]);
        let r = anchor(&g, &[a(), two_hunk_file("src/b.rs")]);
        assert_eq!(r.chunks.len(), 2);
        let last = r.chunks.last().unwrap();
        assert_eq!(last.chunk_idx, None);
        assert_eq!(
            last.stops,
            vec![
                stop("src/a.rs", 1),
                stop("src/b.rs", 0),
                stop("src/b.rs", 1)
            ]
        );
    }

    #[test]
    fn fully_covered_diff_has_no_implicit_chunk() {
        let r = anchor(&one(&[&rng("src/a.rs", "new", 10, 40)]), &[a()]);
        assert_eq!(r.chunks.len(), 1);
        assert!(r.chunks.iter().all(|c| c.chunk_idx.is_some()));
    }

    #[test]
    fn whole_file_range_covers_all_hunks() {
        let r = anchor(&one(&[r#"{"file":"src/a.rs"}"#]), &[a()]);
        assert_eq!(
            r.chunks[0].stops,
            vec![stop("src/a.rs", 0), stop("src/a.rs", 1)]
        );
    }

    #[test]
    fn file_without_hunks_gives_file_stop() {
        let mut bin = df(
            Some("img.png"),
            Some("img.png"),
            FileStatus::Modified,
            vec![],
        );
        bin.is_binary = true;
        let r = anchor(&one(&[r#"{"file":"img.png"}"#]), &[bin]);
        assert_eq!(
            r.chunks[0].stops,
            vec![Stop {
                path: PathBuf::from("img.png"),
                hunk_idx: None
            }]
        );
        assert!(r.unanchored.is_empty());
    }

    #[test]
    fn shared_hunk_is_a_stop_in_both_chunks() {
        let g = guide(
            &[
                &chunk("C1", &[&rng("src/a.rs", "new", 11, 11)]),
                &chunk("C2", &[&rng("src/a.rs", "new", 12, 12)]),
            ],
            "",
        );
        let r = anchor(&g, &[a()]);
        assert_eq!(
            r.chunk_positions_for_hunk(Path::new("src/a.rs"), 0),
            vec![0, 1]
        );
        // h1 is in no guide chunk, only the implicit one (position 2).
        assert_eq!(
            r.chunk_positions_for_hunk(Path::new("src/a.rs"), 1),
            vec![2]
        );
    }

    fn finding(file: &str, side: &str, line: u32, extra: &str) -> String {
        format!(
            r#"{{"id":"F1","level":"attention","title":"t","file":"{file}","side":"{side}","line":{line}{extra}}}"#
        )
    }

    #[test]
    fn finding_on_shown_line_anchors() {
        let g = guide(&[], &finding("src/a.rs", "new", 32, ""));
        let r = anchor(&g, &[a()]);
        assert_eq!(
            r.findings,
            vec![AnchoredFinding {
                finding_idx: 0,
                path: PathBuf::from("src/a.rs"),
                hunk_idx: 1
            }]
        );
        assert!(r.unanchored.is_empty());
    }

    #[test]
    fn finding_off_diff_is_unanchored() {
        let g = guide(&[], &finding("src/a.rs", "new", 99, ""));
        let r = anchor(&g, &[a()]);
        assert!(r.findings.is_empty());
        assert_eq!(r.unanchored.len(), 1);
        assert_eq!(r.unanchored[0].reason, UnanchoredReason::LinesNotInDiff);
        assert_eq!(r.unanchored[0].what, "F1 src/a.rs:99");

        let g = guide(&[], &finding("nope.rs", "new", 1, ""));
        let r = anchor(&g, &[a()]);
        assert_eq!(r.unanchored[0].reason, UnanchoredReason::FileNotInDiff);

        let g = guide(
            &[],
            &finding("src/a.rs", "new", 32, r#","anchor_text":"changed""#),
        );
        let r = anchor(&g, &[a()]);
        assert!(r.findings.is_empty());
        assert_eq!(r.unanchored[0].reason, UnanchoredReason::TextChanged);
    }

    #[test]
    fn renamed_file_matches_new_path() {
        use LineOrigin::*;
        let f = df(
            Some("src/old_name.rs"),
            Some("src/new_name.rs"),
            FileStatus::Renamed,
            vec![hunk(vec![dl(Addition, None, Some(5), "x")])],
        );
        let r = anchor(&one(&[&rng("src/new_name.rs", "new", 5, 5)]), &[f.clone()]);
        assert_eq!(r.chunks[0].stops, vec![stop("src/new_name.rs", 0)]);
        let r = anchor(&one(&[&rng("src/old_name.rs", "new", 5, 5)]), &[f]);
        assert_eq!(r.unanchored[0].reason, UnanchoredReason::FileNotInDiff);
    }

    #[test]
    fn deleted_file_matches_old_path() {
        use LineOrigin::*;
        let f = df(
            Some("src/gone.rs"),
            None,
            FileStatus::Deleted,
            vec![hunk(vec![
                dl(Deletion, Some(1), None, "a"),
                dl(Deletion, Some(2), None, "b"),
            ])],
        );
        let r = anchor(&one(&[&rng("src/gone.rs", "old", 2, 2)]), &[f.clone()]);
        assert_eq!(r.chunks[0].stops, vec![stop("src/gone.rs", 0)]);
        let r = anchor(&one(&[&rng("src/gone.rs", "new", 2, 2)]), &[f]);
        assert_eq!(r.unanchored[0].reason, UnanchoredReason::LinesNotInDiff);
    }

    #[test]
    fn non_ascii_path_anchors() {
        let r = anchor(
            &one(&[&rng("notes_cjk.txt", "new", 11, 11)]),
            &[two_hunk_file("notes_cjk.txt")],
        );
        assert_eq!(r.chunks[0].stops, vec![stop("notes_cjk.txt", 0)]);
    }
}
