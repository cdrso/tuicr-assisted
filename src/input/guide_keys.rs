//! Review-guide keys. They exist only while a guide is loaded, so the default key map (and the exhaustive pin in
//! `default_keys_tests.rs`) is untouched.

use std::borrow::Cow;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use crate::app::{App, FocusedPanel, InputMode};
use crate::input::Action;

/// Review-guide tour actions (`>` / `<`); bound only while a guide is loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideAction {
    NextStop,
    PrevStop,
    Approve,
    NextFinding,
    PrevFinding,
    TogglePanel,
    PanelDown,
    PanelUp,
    PanelEnter,
    PanelScrollDown,
    PanelScrollUp,
    /// `p`: copy the finding at the cursor into the reviewer's own comment.
    Promote,
    /// `?` in the Guide panel: show or hide the "How does this work?" section.
    PanelHelp,
}

/// D26: the guide keys and the hint prefix exist only while a guide is loaded and its decorations are on
/// (`:assisted off` gives plain tuicr back).
pub fn guide_keys_active(app: &App) -> bool {
    app.guide_loaded() && app.guide.decorations
}

/// `None` unless the guide keys are active and normal mode owns the key (no text prompt open).
pub fn map_guide_normal_key(app: &App, key: KeyEvent) -> Option<Action> {
    if !guide_keys_active(app)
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
        KeyCode::Char('a') => Some(Action::Guide(GuideAction::Approve)),
        KeyCode::Char('f') => Some(Action::Guide(GuideAction::NextFinding)),
        KeyCode::Char('F') => Some(Action::Guide(GuideAction::PrevFinding)),
        KeyCode::Char('p') => Some(Action::Guide(GuideAction::Promote)),
        _ => None,
    }
}

/// Keys of the Guide panel (`InputMode::Guide`). `leader` stays a prefix so `;o` closes the panel.
pub fn map_guide_panel_key(key: KeyEvent, leader: char) -> Option<Action> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    if key.modifiers.contains(KeyModifiers::ALT) {
        return None;
    }
    Some(match key.code {
        KeyCode::Esc | KeyCode::Char('q') if !ctrl => Action::ExitMode,
        KeyCode::Char('j') | KeyCode::Down if !ctrl => Action::Guide(GuideAction::PanelDown),
        KeyCode::Char('k') | KeyCode::Up if !ctrl => Action::Guide(GuideAction::PanelUp),
        KeyCode::Enter => Action::Guide(GuideAction::PanelEnter),
        KeyCode::Char('d') if ctrl => Action::Guide(GuideAction::PanelScrollDown),
        KeyCode::Char('u') if ctrl => Action::Guide(GuideAction::PanelScrollUp),
        KeyCode::PageDown => Action::Guide(GuideAction::PanelScrollDown),
        KeyCode::PageUp => Action::Guide(GuideAction::PanelScrollUp),
        KeyCode::Char('>') if !ctrl => Action::Guide(GuideAction::NextStop),
        KeyCode::Char('?') if !ctrl => Action::Guide(GuideAction::PanelHelp),
        KeyCode::Char(c) if !ctrl && c == leader => Action::PendingLeaderCommand,
        _ => return None,
    })
}

/// While a guide is loaded, the guide keys lead the diff pane's normal-mode hint. Prefixes upstream's hint
/// instead of copying it, so the rest of the hint stays in sync with upstream.
pub fn with_guide_hint(app: &App, hints: Cow<'static, str>) -> Cow<'static, str> {
    let diff_pane_normal_hint = app.input_mode == InputMode::Normal
        && app.focused_panel != FocusedPanel::FileList
        && app.message.is_none()
        && !app.file_tree_prompt_editing()
        && !hints.is_empty();
    if guide_keys_active(app) && diff_pane_normal_hint {
        Cow::Owned(format!(
            "   > next stop \u{00b7} a approve \u{00b7} {}o overview \u{00b7} {}",
            app.leader_key,
            hints.trim_start()
        ))
    } else {
        hints
    }
}

/// The guide section of the help popup; the popup splices it in before the Commands header.
pub fn guide_help_lines() -> Vec<Line<'static>> {
    vec![
        Line::from(Span::styled(
            "Assisted review (only while a file is loaded)",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from("  >          Next tour stop (crosses files; no wrap-around)"),
        Line::from("  <          Previous tour stop"),
        Line::from("  f / F      Next / previous finding in the diff"),
        Line::from("  a          Approve the current chunk (again to unapprove)"),
        Line::from("  ;o         Open / close the Overview panel (j/k, Enter, > tour, Esc)"),
        Line::from("  p          Copy the finding at the cursor into a comment"),
        Line::from("  :assisted findings  Hide / show the finding rows under their lines"),
        Line::from("  :assisted path      Show the file tuicr watches for this review"),
        Line::from("  ? in the Overview panel, :assisted help   how assisted review works"),
        Line::from(""),
    ]
}
