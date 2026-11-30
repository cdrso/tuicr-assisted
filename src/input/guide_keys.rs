//! Review-guide keys. They exist only while a guide is loaded, so the default key map (and the exhaustive pin in
//! `default_keys_tests.rs`) is untouched.

use std::borrow::Cow;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use crate::app::{App, FocusedPanel, InputMode};
use crate::input::{Action, GuideAction};

/// `None` unless a guide is loaded and normal mode owns the key (no text prompt open).
pub fn map_guide_normal_key(app: &App, key: KeyEvent) -> Option<Action> {
    if !app.guide_loaded()
        || app.input_mode != InputMode::Normal
        || app.file_tree_prompt_editing()
        || key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    match key.code {
        KeyCode::Char('>') => Some(Action::Guide(GuideAction::NextStop)),
        KeyCode::Char('<') => Some(Action::Guide(GuideAction::PrevStop)),
        _ => None,
    }
}

/// While a guide is loaded, the guide keys lead the diff pane's normal-mode hint. Prefixes upstream's hint
/// instead of copying it, so the rest of the hint stays in sync with upstream.
pub fn with_guide_hint(app: &App, hints: Cow<'static, str>) -> Cow<'static, str> {
    let diff_pane_normal_hint = app.input_mode == InputMode::Normal
        && app.focused_panel != FocusedPanel::FileList
        && app.message.is_none()
        && !app.file_tree_prompt_editing()
        && !hints.is_empty();
    if app.guide_loaded() && diff_pane_normal_hint {
        Cow::Owned(format!("   > next stop \u{00b7} {}", hints.trim_start()))
    } else {
        hints
    }
}

/// The guide section of the help popup; the popup splices it in before the Commands header.
pub fn guide_help_lines() -> Vec<Line<'static>> {
    vec![
        Line::from(Span::styled(
            "Review guide (only while a guide is loaded)",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from("  >          Next tour stop (crosses files; no wrap-around)"),
        Line::from("  <          Previous tour stop"),
        Line::from(""),
    ]
}
