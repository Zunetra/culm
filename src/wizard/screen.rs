// === The terminal the wizard draws on

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect, Size};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::{DefaultTerminal, Frame};

const DEMO_BADGE: &str = " DEMO: nothing will be written ";

/// The alternate screen, given back when this is dropped, on an error path as much as an ordinary one.
pub struct Screen {
    terminal: DefaultTerminal,
    demo: bool,
}

impl Screen {
    /// Takes over the terminal.
    /// `demo` keeps a badge on the top row of every frame.
    pub fn open(demo: bool) -> Self {
        return Screen {
            terminal: ratatui::init(),
            demo,
        };
    }

    pub fn is_demo(&self) -> bool {
        return self.demo;
    }

    pub fn set_demo(&mut self, demo: bool) {
        self.demo = demo;
    }

    /// The space left for a frame once the badge has its row.
    pub fn size(&self) -> Result<Size> {
        let size = self.terminal.size()?;
        return Ok(Size::new(
            size.width,
            size.height.saturating_sub(u16::from(self.demo)),
        ));
    }

    /// Draws one frame into the area below the badge.
    pub fn draw(&mut self, render: impl FnOnce(&mut Frame, Rect)) -> Result<()> {
        let badge_rows = u16::from(self.demo);
        self.terminal.draw(|frame| {
            let [badge, body] =
                Layout::vertical([Constraint::Length(badge_rows), Constraint::Min(0)])
                    .areas(frame.area());
            if badge_rows > 0 {
                let style = Style::new()
                    .fg(Color::Black)
                    .bg(Color::Yellow)
                    .add_modifier(Modifier::BOLD);
                frame.render_widget(Line::styled(DEMO_BADGE, style), badge);
            }
            render(frame, body);
        })?;
        return Ok(());
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

/// Waits for one event, and returns it when it is a key going down.
/// `None` means something else happened, such as a resize, and the caller should redraw.
pub(super) fn next_key() -> Result<Option<KeyEvent>> {
    let Event::Key(key) = event::read()? else {
        return Ok(None);
    };
    return Ok((key.kind == KeyEventKind::Press).then_some(key));
}

/// Esc or Ctrl+C: the keys that ask to quit even while text is being typed.
pub(super) fn is_escape(key: &KeyEvent) -> bool {
    let interrupt = key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
    return key.code == KeyCode::Esc || interrupt;
}

/// Everything that asks to quit where letters are commands rather than text.
pub(super) fn is_quit(key: &KeyEvent) -> bool {
    return is_escape(key) || key.code == KeyCode::Char('q');
}

pub(super) fn is_back(key: &KeyEvent) -> bool {
    return matches!(key.code, KeyCode::Backspace | KeyCode::Left);
}
