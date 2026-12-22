// === The start screen

use std::path::Path;

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Paragraph};

use super::Screen;
use super::modal::confirm_quit;
use super::screen::{is_escape, is_quit, next_key};

const HELP: &str = "type a name, up/down to move, enter to continue, esc to quit";

/// What the start screen settles before any question about layers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Start {
    pub project: String,
    /// Write the workspace, rather than only show it.
    pub create: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Name,
    Mode,
}

struct Form {
    start: Start,
    focus: Focus,
    /// The name is still the suggestion, so typing replaces it instead of adding to it.
    untouched: bool,
    can_create: bool,
}

impl Form {
    fn move_down(&mut self) {
        match self.focus {
            Focus::Name => {
                self.focus = Focus::Mode;
                self.start.create = false;
            }
            Focus::Mode => self.start.create = self.can_create,
        }
    }

    fn move_up(&mut self) {
        if self.focus == Focus::Mode && self.start.create {
            self.start.create = false;
        } else {
            self.focus = Focus::Name;
        }
    }

    fn edit_name(&mut self, key: &KeyEvent) {
        match key.code {
            KeyCode::Char(typed) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                if self.untouched {
                    self.start.project.clear();
                }
                self.start.project.push(typed);
                self.untouched = false;
            }
            KeyCode::Backspace => {
                self.start.project.pop();
                self.untouched = false;
            }
            _ => {}
        }
    }
}

/// Asks for the project name and whether to write. `None` means the user quit.
///
/// `check` explains what is wrong with a name, and an unusable one cannot be submitted.
/// `can_create` is off under `--dry-run`, which promised that nothing is written.
pub(crate) fn ask(
    screen: &mut Screen,
    start: Start,
    can_create: bool,
    has_answers: bool,
    parent: &Path,
    check: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Start>> {
    let mut form = Form {
        start,
        focus: Focus::Name,
        untouched: true,
        can_create,
    };

    loop {
        let problem = check(&form.start.project);
        screen.set_demo(!form.start.create);
        screen.draw(|frame, area| draw(frame, area, &form, parent, problem.as_deref()))?;

        let Some(key) = next_key()? else {
            continue;
        };
        let quits = match form.focus {
            Focus::Name => is_escape(&key),
            Focus::Mode => is_quit(&key),
        };
        if quits {
            let leaves = confirm_quit(screen, has_answers, &mut |frame, area| {
                draw(frame, area, &form, parent, problem.as_deref());
            })?;
            if leaves {
                return Ok(None);
            }
            continue;
        }

        match (key.code, form.focus) {
            (KeyCode::Down | KeyCode::Tab, _) => form.move_down(),
            (KeyCode::Up | KeyCode::BackTab, _) => form.move_up(),
            (KeyCode::Enter, _) if problem.is_some() => form.focus = Focus::Name,
            (KeyCode::Enter, Focus::Name) => form.focus = Focus::Mode,
            (KeyCode::Enter, Focus::Mode) => return Ok(Some(form.start)),
            (_, Focus::Name) => form.edit_name(&key),
            (KeyCode::Char('j'), Focus::Mode) => form.move_down(),
            (KeyCode::Char('k') | KeyCode::Backspace, Focus::Mode) => form.move_up(),
            _ => {}
        }
    }
}

fn draw(frame: &mut Frame, area: Rect, form: &Form, parent: &Path, problem: Option<&str>) {
    let [body, footer] = Layout::vertical([Constraint::Min(3), Constraint::Length(1)]).areas(area);
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let dim = Style::new().add_modifier(Modifier::DIM);
    let reversed = Style::new().add_modifier(Modifier::REVERSED);

    let name_style = if form.focus == Focus::Name {
        reversed
    } else {
        Style::new()
    };
    let note = match problem {
        Some(problem) => Line::styled(format!("   {}", problem), Style::new().fg(Color::Red)),
        None => Line::styled(
            format!("   {}", parent.join(form.start.project.trim()).display()),
            dim,
        ),
    };
    let mode = |label: &str, chosen: bool| {
        let mark = if chosen { "(x)" } else { "( )" };
        let style = if chosen && form.focus == Focus::Mode {
            reversed
        } else {
            Style::new()
        };
        Line::styled(format!("   {} {} ", mark, label), style)
    };

    let mut lines = vec![
        Line::default(),
        Line::styled(" Project name", bold),
        Line::styled(format!("   {}_ ", form.start.project), name_style),
        note,
        Line::default(),
        Line::styled(" What should culm do?", bold),
        mode("Demo, write nothing", !form.start.create),
    ];
    if form.can_create {
        lines.push(mode("Create it for real", form.start.create));
    }
    frame.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(" New workspace ")),
        body,
    );
    frame.render_widget(Paragraph::new(HELP), footer);
}

// === Tests

#[cfg(test)]
mod tests {
    use super::*;

    fn form(can_create: bool) -> Form {
        return Form {
            start: Start {
                project: "my-app".to_owned(),
                create: false,
            },
            focus: Focus::Name,
            untouched: true,
            can_create,
        };
    }

    fn type_into(form: &mut Form, text: &str) {
        for typed in text.chars() {
            form.edit_name(&KeyEvent::new(KeyCode::Char(typed), KeyModifiers::NONE));
        }
    }

    #[test]
    fn typing_replaces_the_suggested_name() {
        let mut form = form(true);
        type_into(&mut form, "quiz");
        assert_eq!(form.start.project, "quiz");
    }

    #[test]
    fn backspace_edits_the_suggested_name() {
        let mut form = form(true);
        form.edit_name(&KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        type_into(&mut form, "i");
        assert_eq!(form.start.project, "my-api");
    }

    #[test]
    fn creating_takes_a_deliberate_step_past_the_demo() {
        let mut form = form(true);
        form.move_down();
        assert!(!form.start.create);
        form.move_down();
        assert!(form.start.create);
        form.move_up();
        assert!(!form.start.create);
    }

    #[test]
    fn a_dry_run_cannot_be_turned_into_a_real_one() {
        let mut form = form(false);
        form.move_down();
        form.move_down();
        assert!(!form.start.create);
    }
}
