//! Guide format v1 types and `parse_guide` (docs/ASSISTED-REVIEW.md). Pure data, no UI.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};

pub const GUIDE_VERSION: u32 = 1;

const MAX_CHUNKS: usize = 200;
const MAX_FINDINGS: usize = 500;
const MAX_TEXT_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FindingLevel {
    Attention,
    Review,
    Checked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Judge,
    Author,
    Heuristic,
    Human,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    #[default]
    New,
    Old,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Bug,
    Security,
    Claim,
    Missing,
    Test,
    Perf,
    Intent,
    #[default]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckResult {
    Pass,
    Fail,
    NotRun,
}

/// Top-level `status`: the producer is still working (docs/ASSISTED-REVIEW.md). Absent means final.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GuideStatus {
    Pending,
}

/// `chunks[].delta`: how a chunk changed since the previous round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Delta {
    Unchanged,
    Changed,
    New,
}

/// `findings[].status`: `open` unless the producer marks it resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FindingStatus {
    #[default]
    Open,
    Resolved,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Risk {
    pub level: Level,
    pub source: Source,
    #[serde(default)]
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Confidence {
    pub level: Level,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Producer {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub duration_s: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Target {
    #[serde(default)]
    pub vcs: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub result: CheckResult,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub file: String,
    #[serde(default)]
    pub side: Side,
    #[serde(default)]
    pub start: Option<u32>,
    #[serde(default)]
    pub end: Option<u32>,
    #[serde(default)]
    pub anchor_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chunk {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub rationale: Option<String>,
    #[serde(default)]
    pub rationale_source: Option<Source>,
    #[serde(default)]
    pub prompt_ref: Option<String>,
    #[serde(default)]
    pub confidence: Option<Confidence>,
    #[serde(default)]
    pub risk: Option<Risk>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub ranges: Vec<Range>,
    #[serde(default)]
    pub delta: Option<Delta>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileSignal {
    pub path: String,
    #[serde(default = "default_true")]
    pub examined: bool,
    #[serde(default)]
    pub facts: Vec<String>,
    #[serde(default)]
    pub risk: Option<Risk>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub id: String,
    pub level: FindingLevel,
    #[serde(default)]
    pub category: Category,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub failure_scenario: String,
    pub file: String,
    #[serde(default)]
    pub side: Side,
    /// Absent on a resolved finding whose code is gone (history) and on an open one that points at no line.
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub end_line: Option<u32>,
    #[serde(default)]
    pub anchor_text: Option<String>,
    #[serde(default)]
    pub chunk: Option<String>,
    #[serde(default)]
    pub source: Option<Source>,
    #[serde(default)]
    pub status: FindingStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    pub assisted_version: u32,
    #[serde(default)]
    pub status: Option<GuideStatus>,
    #[serde(default)]
    pub round: Option<u32>,
    #[serde(default)]
    pub producer: Option<Producer>,
    #[serde(default)]
    pub target: Option<Target>,
    #[serde(default)]
    pub task: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub walkthrough: Option<String>,
    #[serde(default)]
    pub walkthrough_source: Option<Source>,
    #[serde(default)]
    pub claims: Vec<String>,
    #[serde(default)]
    pub touches: Vec<String>,
    #[serde(default)]
    pub checks: Vec<Check>,
    #[serde(default)]
    pub judge_limits: Vec<String>,
    pub chunks: Vec<Chunk>,
    #[serde(default)]
    pub files: Vec<FileSignal>,
    #[serde(default)]
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedGuide {
    pub guide: Guide,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideError(pub String);

impl fmt::Display for GuideError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GuideError {}

fn err<T>(msg: String) -> Result<T, GuideError> {
    Err(GuideError(msg))
}

/// Truncate to at most `MAX_TEXT_BYTES` on a char boundary; warn when cut.
fn clamp_text(s: &mut String, path: &str, warnings: &mut Vec<String>) {
    if s.len() <= MAX_TEXT_BYTES {
        return;
    }
    let mut cut = MAX_TEXT_BYTES;
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s.truncate(cut);
    warnings.push(format!("{path} exceeds 64 KiB; truncated"));
}

fn clamp_opt(s: &mut Option<String>, path: &str, warnings: &mut Vec<String>) {
    if let Some(s) = s {
        clamp_text(s, path, warnings);
    }
}

pub fn parse_guide(json: &str) -> Result<ParsedGuide, GuideError> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| GuideError(format!("invalid JSON: {e}")))?;
    // Check the version first so a future format gets the version message,
    // not a confusing missing-field error.
    match value.get("assisted_version").and_then(|v| v.as_u64()) {
        Some(v) if v == u64::from(GUIDE_VERSION) => {}
        Some(v) => {
            return err(format!(
                "assisted_version {v} is not supported (expected {GUIDE_VERSION})"
            ));
        }
        None => return err("assisted_version is required and must be a number".to_string()),
    }
    match value.get("round") {
        None | Some(serde_json::Value::Null) => {}
        Some(v)
            if v.as_u64()
                .is_some_and(|n| (1..=u64::from(u32::MAX)).contains(&n)) => {}
        Some(v) => return err(format!("round must be a whole number, 1 or more (got {v})")),
    }
    let mut guide: Guide = serde_json::from_value(value).map_err(|e| GuideError(e.to_string()))?;
    let mut warnings = Vec::new();

    if guide.chunks.len() > MAX_CHUNKS {
        warnings.push(format!(
            "the file has {} chunks; showing the first {MAX_CHUNKS}",
            guide.chunks.len()
        ));
        guide.chunks.truncate(MAX_CHUNKS);
    }
    if guide.findings.len() > MAX_FINDINGS {
        warnings.push(format!(
            "the file has {} findings; showing the first {MAX_FINDINGS}",
            guide.findings.len()
        ));
        guide.findings.truncate(MAX_FINDINGS);
    }

    clamp_opt(&mut guide.task, "task", &mut warnings);
    clamp_opt(&mut guide.summary, "summary", &mut warnings);
    clamp_opt(&mut guide.walkthrough, "walkthrough", &mut warnings);

    let mut seen: HashSet<String> = HashSet::new();
    for (i, chunk) in guide.chunks.iter_mut().enumerate() {
        if chunk.id.is_empty() {
            return err(format!("chunks[{i}]: empty id"));
        }
        if !seen.insert(chunk.id.clone()) {
            return err(format!("duplicate chunk id \"{}\"", chunk.id));
        }
        if chunk.ranges.is_empty() {
            return err(format!("chunks[{i}] ({}) has no ranges", chunk.id));
        }
        clamp_text(
            &mut chunk.title,
            &format!("chunks[{i}].title"),
            &mut warnings,
        );
        clamp_opt(
            &mut chunk.rationale,
            &format!("chunks[{i}].rationale"),
            &mut warnings,
        );
        for (j, r) in chunk.ranges.iter_mut().enumerate() {
            match (r.start, r.end) {
                (None, Some(_)) => {
                    return err(format!("chunks[{i}].ranges[{j}]: end given without start"));
                }
                (Some(s), Some(e)) if s > e => {
                    return err(format!("chunks[{i}].ranges[{j}]: start {s} > end {e}"));
                }
                (Some(s), None) => r.end = Some(s),
                _ => {}
            }
        }
        for dep in &chunk.depends_on {
            if !seen.contains(dep) || *dep == chunk.id {
                warnings.push(format!(
                    "chunks[{i}] ({}): depends_on \"{dep}\" is not an earlier chunk",
                    chunk.id
                ));
            }
        }
    }

    for (i, f) in guide.findings.iter_mut().enumerate() {
        if let Some(line) = f.line {
            let end = *f.end_line.get_or_insert(line);
            if line > end {
                return err(format!("findings[{i}]: line {line} > end_line {end}"));
            }
        } else {
            f.end_line = None;
        }
        clamp_text(&mut f.title, &format!("findings[{i}].title"), &mut warnings);
        clamp_text(&mut f.body, &format!("findings[{i}].body"), &mut warnings);
        clamp_text(
            &mut f.failure_scenario,
            &format!("findings[{i}].failure_scenario"),
            &mut warnings,
        );
    }

    Ok(ParsedGuide { guide, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(json: &str) -> ParsedGuide {
        parse_guide(json).unwrap_or_else(|e| panic!("expected ok, got: {e}"))
    }

    fn bad(json: &str) -> String {
        parse_guide(json).expect_err("expected error").to_string()
    }

    fn one_chunk(range: &str) -> String {
        format!(
            r#"{{"assisted_version":1,"chunks":[{{"id":"C1","title":"t","ranges":[{range}]}}]}}"#
        )
    }

    #[test]
    fn parses_minimal_guide() {
        let p = ok(r#"{"assisted_version":1,"chunks":[]}"#);
        assert_eq!(p.guide.assisted_version, 1);
        assert!(p.guide.chunks.is_empty());
        assert!(p.guide.findings.is_empty());
        assert!(p.warnings.is_empty());
    }

    #[test]
    fn rejects_wrong_version() {
        let m = bad(r#"{"assisted_version":2,"chunks":[]}"#);
        assert!(
            m.contains("assisted_version 2 is not supported (expected 1)"),
            "{m}"
        );
    }

    #[test]
    fn rejects_missing_chunks() {
        let m = bad(r#"{"assisted_version":1}"#);
        assert!(m.contains("chunks"), "{m}");
    }

    #[test]
    fn rejects_duplicate_chunk_ids() {
        let m = bad(r#"{"assisted_version":1,"chunks":[
            {"id":"C1","title":"a","ranges":[{"file":"a"}]},
            {"id":"C1","title":"b","ranges":[{"file":"b"}]}]}"#);
        assert!(m.contains(r#"duplicate chunk id "C1""#), "{m}");
    }

    #[test]
    fn rejects_empty_ranges() {
        let m = bad(r#"{"assisted_version":1,"chunks":[{"id":"C1","title":"a","ranges":[]}]}"#);
        assert!(m.contains("chunks[0] (C1) has no ranges"), "{m}");
    }

    #[test]
    fn rejects_start_after_end() {
        let m = bad(&one_chunk(r#"{"file":"a","start":9,"end":3}"#));
        assert!(m.contains("chunks[0].ranges[0]: start 9 > end 3"), "{m}");
    }

    #[test]
    fn rejects_end_without_start() {
        let m = bad(&one_chunk(r#"{"file":"a","end":3}"#));
        assert!(
            m.contains("chunks[0].ranges[0]: end given without start"),
            "{m}"
        );
    }

    #[test]
    fn end_defaults_to_start() {
        let p = ok(&one_chunk(r#"{"file":"a","start":5}"#));
        let r = &p.guide.chunks[0].ranges[0];
        assert_eq!((r.start, r.end), (Some(5), Some(5)));
    }

    #[test]
    fn side_defaults_to_new() {
        let p = ok(&one_chunk(r#"{"file":"a","start":1}"#));
        assert_eq!(p.guide.chunks[0].ranges[0].side, Side::New);
        let p = ok(&one_chunk(r#"{"file":"a","side":"old","start":1}"#));
        assert_eq!(p.guide.chunks[0].ranges[0].side, Side::Old);
    }

    #[test]
    fn whole_file_range_has_no_lines() {
        let p = ok(&one_chunk(r#"{"file":"Cargo.lock"}"#));
        let r = &p.guide.chunks[0].ranges[0];
        assert_eq!((r.start, r.end), (None, None));
    }

    #[test]
    fn finding_end_line_defaults_to_line() {
        let p = ok(r#"{"assisted_version":1,"chunks":[],"findings":[
            {"id":"F1","level":"attention","title":"t","file":"a","line":17}]}"#);
        let f = &p.guide.findings[0];
        assert_eq!(f.end_line, Some(17));
        assert_eq!(f.category, Category::Other);
        assert_eq!(f.side, Side::New);
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let p = ok(r#"{"assisted_version":1,"chunks":[],"future":{"x":1}}"#);
        assert!(p.guide.chunks.is_empty());
    }

    #[test]
    fn bad_enum_is_an_error_naming_the_value() {
        let m = bad(
            r#"{"assisted_version":1,"chunks":[{"id":"C1","title":"a","ranges":[{"file":"a"}],
            "risk":{"level":"critical","source":"judge"}}]}"#,
        );
        assert!(m.contains("critical"), "{m}");
    }

    #[test]
    fn depends_on_unknown_or_later_chunk_warns() {
        let p = ok(r#"{"assisted_version":1,"chunks":[
            {"id":"C1","title":"a","ranges":[{"file":"a"}],"depends_on":["C2","C9"]},
            {"id":"C2","title":"b","ranges":[{"file":"b"}],"depends_on":["C1"]}]}"#);
        assert_eq!(p.warnings.len(), 2, "{:?}", p.warnings);
        assert!(p.warnings[0].contains("C2"));
        assert!(p.warnings[1].contains("C9"));
    }

    #[test]
    fn over_limit_chunks_truncate_with_warning() {
        let chunks: Vec<String> = (0..201)
            .map(|i| format!(r#"{{"id":"C{i}","title":"t","ranges":[{{"file":"a"}}]}}"#))
            .collect();
        let json = format!(
            r#"{{"assisted_version":1,"chunks":[{}]}}"#,
            chunks.join(",")
        );
        let p = ok(&json);
        assert_eq!(p.guide.chunks.len(), 200);
        assert!(
            p.warnings
                .contains(&"the file has 201 chunks; showing the first 200".to_string()),
            "{:?}",
            p.warnings
        );
    }

    #[test]
    fn status_defaults_to_final_and_accepts_pending() {
        let p = ok(r#"{"assisted_version":1,"chunks":[]}"#);
        assert_eq!(p.guide.status, None);
        assert_eq!(p.guide.round, None);
        let p = ok(r#"{"assisted_version":1,"status":"pending","chunks":[]}"#);
        assert_eq!(p.guide.status, Some(GuideStatus::Pending));
    }

    #[test]
    fn rejects_unknown_status() {
        let m = bad(r#"{"assisted_version":1,"status":"done","chunks":[]}"#);
        assert!(m.contains("done"), "{m}");
    }

    #[test]
    fn round_is_one_or_more() {
        let p = ok(r#"{"assisted_version":1,"round":3,"chunks":[]}"#);
        assert_eq!(p.guide.round, Some(3));
        let m = bad(r#"{"assisted_version":1,"round":0,"chunks":[]}"#);
        assert!(m.contains("round"), "{m}");
        let m = bad(r#"{"assisted_version":1,"round":-1,"chunks":[]}"#);
        assert!(m.contains("-1") || m.contains("round"), "{m}");
        let m = bad(r#"{"assisted_version":1,"round":"2","chunks":[]}"#);
        assert!(m.contains("round") || m.contains("integer"), "{m}");
    }

    #[test]
    fn chunk_delta_accepts_the_three_values() {
        for (word, want) in [
            ("unchanged", Delta::Unchanged),
            ("changed", Delta::Changed),
            ("new", Delta::New),
        ] {
            let p = ok(&format!(
                r#"{{"assisted_version":1,"chunks":[{{"id":"C1","title":"t","delta":"{word}","ranges":[{{"file":"a"}}]}}]}}"#
            ));
            assert_eq!(p.guide.chunks[0].delta, Some(want));
        }
        let p = ok(&one_chunk(r#"{"file":"a"}"#));
        assert_eq!(p.guide.chunks[0].delta, None);
        let m = bad(
            r#"{"assisted_version":1,"chunks":[{"id":"C1","title":"t","delta":"moved","ranges":[{"file":"a"}]}]}"#,
        );
        assert!(m.contains("moved"), "{m}");
    }

    #[test]
    fn finding_status_defaults_to_open() {
        let p = ok(r#"{"assisted_version":1,"chunks":[],"findings":[
            {"id":"F1","level":"attention","title":"t","file":"a","line":1},
            {"id":"F2","level":"review","title":"t","file":"a","line":2,"status":"resolved"}]}"#);
        assert_eq!(p.guide.findings[0].status, FindingStatus::Open);
        assert_eq!(p.guide.findings[1].status, FindingStatus::Resolved);
        let m = bad(r#"{"assisted_version":1,"chunks":[],"findings":[
            {"id":"F1","level":"attention","title":"t","file":"a","line":1,"status":"fixed"}]}"#);
        assert!(m.contains("fixed"), "{m}");
    }

    const FORMAT_EXAMPLE: &str = r#"{
  "assisted_version": 1,
  "producer": { "name": "tuicr-assisted-trust-calibration", "model": "claude-sonnet-5-5",
                "created_at": "2026-11-30T13:40:00Z", "duration_s": 74 },
  "target": { "vcs": "git", "scope": "worktree" },
  "task": "Batch-insert records in one transaction",
  "summary": "Service wraps writes in one transaction; processor delegates to the repo.",
  "walkthrough": "Paragraphs.\n\n```\nController ─▶ Service ─▶ Repo\n```",
  "walkthrough_source": "author",
  "claims": ["All callers of save() now use saveAll()"],
  "touches": ["dependency manifest"],
  "checks": [ { "name": "cargo test -p store", "result": "pass", "detail": "212 passed" } ],
  "judge_limits": ["did not run tests", "did not read generated code"],
  "chunks": [
    {
      "id": "C1",
      "title": "Transactional batch in AaaaService",
      "rationale": "Wraps persistence in one transaction; saveAll replaces per-row save (N+1).",
      "rationale_source": "author",
      "prompt_ref": "Implements 'batch insert' from the task",
      "confidence": { "level": "medium", "source": "author" },
      "risk": { "level": "high", "source": "judge",
                "reasons": ["changes transaction boundaries", "core service, 12 dependents"] },
      "depends_on": [],
      "ranges": [
        { "file": "src/service/aaaa.rs", "side": "new", "start": 14, "end": 31,
          "anchor_text": "pub fn batch_process(&self, reqs: &[Req]) -> Result<Batch> {" },
        { "file": "Cargo.lock" }
      ]
    }
  ],
  "files": [
    { "path": "src/service/aaaa.rs", "examined": true,
      "facts": ["3 commits in 90 days", "12 dependents"],
      "risk": { "level": "high", "source": "judge", "reasons": ["core service"] } }
  ],
  "findings": [
    { "id": "F1", "level": "attention",
      "category": "bug",
      "title": "Possible panic on partial payload",
      "body": "request.aaaa reaches the validator unguarded.",
      "failure_scenario": "Controller passes a payload without `aaaa` → unwrap panics → the batch 500s.",
      "file": "src/service/aaaa.rs", "side": "new", "line": 17, "end_line": 17,
      "anchor_text": "let v = self.validator.validate(req.aaaa.unwrap())?;",
      "chunk": "C1", "source": "judge" }
  ]
}"#;

    #[test]
    fn parses_complete_spec_example() {
        let p = ok(FORMAT_EXAMPLE);
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        let g = &p.guide;
        assert_eq!(g.producer.as_ref().unwrap().duration_s, Some(74.0));
        assert_eq!(g.checks[0].result, CheckResult::Pass);
        assert_eq!(g.walkthrough_source, Some(Source::Author));
        let c = &g.chunks[0];
        assert_eq!(c.risk.as_ref().unwrap().level, Level::High);
        assert_eq!(c.risk.as_ref().unwrap().reasons.len(), 2);
        assert_eq!(c.ranges.len(), 2);
        assert_eq!(c.ranges[0].end, Some(31));
        assert_eq!(c.ranges[1].start, None);
        assert!(g.files[0].examined);
        let f = &g.findings[0];
        assert_eq!(f.level, FindingLevel::Attention);
        assert_eq!(f.category, Category::Bug);
        assert_eq!(f.chunk.as_deref(), Some("C1"));
    }

    #[test]
    fn finding_without_line_parses() {
        let p = ok(r#"{"assisted_version":1,"chunks":[],"findings":[
            {"id":"F1","level":"review","title":"t","file":"a.rs","status":"resolved"},
            {"id":"F2","level":"review","title":"t","file":"a.rs"}]}"#);
        assert_eq!(p.guide.findings[0].end_line, None);
        assert_eq!(p.guide.findings[0].status, FindingStatus::Resolved);
        assert_eq!(p.guide.findings[1].status, FindingStatus::Open);
        assert_eq!(p.guide.findings[0].line, None);
        assert_eq!(p.guide.findings[1].line, None);
    }

    #[test]
    fn finding_line_still_defaults_end_line() {
        let p = ok(r#"{"assisted_version":1,"chunks":[],"findings":[
            {"id":"F1","level":"review","title":"t","file":"a.rs","line":4}]}"#);
        assert_eq!(p.guide.findings[0].line, Some(4));
        assert_eq!(p.guide.findings[0].end_line, Some(4));
    }
}
