//! The Guide panel (docs/ASSISTED-REVIEW.md): replaces the diff pane while `InputMode::Guide` is active. Modelled on
//! `summary_popup.rs`. Row text and layout come from `App::guide_panel_rows`; this file only draws them.

use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::Modifier,
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

use crate::app::{App, PanelTarget};
use crate::ui::styles;

const FOOTER: &str = "j/k move \u{b7} Enter go/expand \u{b7} > continue tour \u{b7} Esc close \u{b7} ? how does this work";

pub fn render_guide_panel(frame: &mut Frame, app: &mut App, area: Rect) {
    let (left, right) = app.guide_panel_title(area.width.saturating_sub(2) as usize);
    let mut block = Block::default()
        .title(left)
        .title_alignment(Alignment::Left)
        .borders(Borders::ALL)
        .style(styles::panel_style(&app.theme))
        .border_style(styles::border_style(&app.theme, true));
    if !right.is_empty() {
        block = block.title(Line::from(right).alignment(Alignment::Right));
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Keep the shared view geometry current for the diff once the panel closes (as the Summary does).
    app.diff_state.viewport_height = inner.height as usize;
    app.diff_inner_area = Some(inner);
    app.sync_viewport_width(inner.width as usize);

    if inner.height == 0 || inner.width == 0 {
        return;
    }
    app.guide.panel_width = inner.width as usize;
    app.guide_panel_fix_selection();
    let rows = app.guide_panel_rows(inner.width as usize);
    // The footer takes the last inner row when there is room for a body above it.
    let body_h = if inner.height > 1 {
        inner.height as usize - 1
    } else {
        inner.height as usize
    };
    app.guide.panel_viewport = body_h;

    let selected = app
        .guide
        .panel_sel
        .and_then(|s| rows.iter().position(|r| r.target == Some(s)));
    let max_scroll = rows.len().saturating_sub(body_h);
    let mut scroll = app.guide.panel_scroll.min(max_scroll);
    if app.guide.panel_follow
        && let Some(sel) = selected
    {
        if sel < scroll {
            scroll = sel;
        } else if sel >= scroll + body_h {
            scroll = sel + 1 - body_h;
        }
        // Show the heading rows above the first target when the selection is near the top.
        if sel < body_h {
            scroll = 0;
        }
    }
    app.guide.panel_scroll = scroll;

    let theme = &app.theme;
    let selected_style = styles::selected_style(theme);
    let dim = styles::guide_note_style(theme);
    let lines: Vec<Line> = rows
        .iter()
        .enumerate()
        .skip(scroll)
        .take(body_h)
        .map(|(i, row)| {
            let mut text = row.text.clone();
            if Some(i) == selected {
                if matches!(
                    row.target,
                    Some(PanelTarget::Chunk(_) | PanelTarget::Finding(_))
                ) && text.starts_with("  ")
                {
                    text.replace_range(..2, "\u{25b8} ");
                }
                return Line::from(Span::styled(text, selected_style));
            }
            if let Some(PanelTarget::Finding(fi)) = row.target
                && let Some(f) = app
                    .guide
                    .loaded
                    .as_ref()
                    .and_then(|l| l.guide.findings.get(fi))
                && let Some(rest) = text.strip_prefix("  ")
                && let Some(glyph) = rest.chars().next()
            {
                // A resolved finding is history, drawn like `checked`.
                let level = if f.status == crate::guide::model::FindingStatus::Resolved {
                    crate::guide::model::FindingLevel::Checked
                } else {
                    f.level
                };
                return Line::from(vec![
                    Span::raw("  "),
                    Span::styled(glyph.to_string(), styles::guide_finding_style(theme, level)),
                    Span::raw(rest[glyph.len_utf8()..].to_string()),
                ]);
            }
            // `changed` / `new` after the id of a tour row: a dim word, so the marker is not colour alone.
            if let Some(PanelTarget::Chunk(pos)) = row.target
                && let Some(word) = app.guide_chunk_marker(pos)
                && let Some(at) = text.find(&format!("  {word}"))
            {
                let start = at + 2;
                let end = start + word.len();
                return Line::from(vec![
                    Span::raw(text[..start].to_string()),
                    Span::styled(word.to_string(), dim),
                    Span::raw(text[end..].to_string()),
                ]);
            }
            let is_heading = row.target.is_none()
                && (text.starts_with("  Tour")
                    || text.starts_with("The assistant did not look at")
                    || crate::app::HELP_HEADINGS.contains(&text.as_str()));
            if is_heading {
                Line::from(Span::styled(text, dim.add_modifier(Modifier::BOLD)))
            } else if row.target.is_none() && text.starts_with(' ') {
                Line::from(Span::styled(text, dim))
            } else {
                Line::from(text)
            }
        })
        .collect();
    frame.render_widget(
        Paragraph::new(lines).style(styles::panel_style(theme)),
        Rect {
            height: body_h as u16,
            ..inner
        },
    );
    if inner.height > 1 {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(FOOTER, dim))).style(styles::panel_style(theme)),
            Rect {
                y: inner.y + inner.height - 1,
                height: 1,
                ..inner
            },
        );
    }
    let indicator = styles::help_indicator_style(theme);
    if scroll > 0 {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled("\u{25b2} more", indicator))),
            Rect {
                x: inner.x + inner.width.saturating_sub(8),
                y: inner.y,
                width: 7.min(inner.width),
                height: 1,
            },
        );
    }
    if scroll + body_h < rows.len() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled("\u{25bc} more", indicator))),
            Rect {
                x: inner.x + inner.width.saturating_sub(8),
                y: inner.y + body_h as u16 - 1,
                width: 7.min(inner.width),
                height: 1,
            },
        );
    }
}
