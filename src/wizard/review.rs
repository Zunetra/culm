// === The review screen

use anyhow::Result;
use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Paragraph};

use super::Screen;
use super::modal::confirm_quit;
use super::screen::{is_back, is_quit, next_key};

const HELP_DEMO: &str =
    "up/down to scroll, enter to finish the demo, backspace to go back, esc to quit";
const HELP_WRITE: &str =
    "up/down to scroll, enter to WRITE this workspace, backspace to go back, esc to quit";
const PAGE: usize = 10;

/// One headed list in the review.
pub(crate) struct Section {
    pub heading: String,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Confirmed,
    Back,
    Quit,
}

/// Shows the whole plan and waits for an answer.
pub(crate) fn show(screen: &mut Screen, title: &str, sections: &[Section]) -> Result<Verdict> {
    let help = if screen.is_demo() {
        HELP_DEMO
    } else {
        HELP_WRITE
    };
    let mut offset: usize = 0;

    loop {
        screen.draw(|frame, area| draw(frame, area, title, sections, help, &mut offset))?;

        let Some(key) = next_key()? else {
            continue;
        };
        if is_quit(&key) {
            let quits = confirm_quit(screen, true, &mut |frame, area| {
                draw(frame, area, title, sections, help, &mut offset);
            })?;
            if quits {
                return Ok(Verdict::Quit);
            }
            continue;
        }
        if is_back(&key) {
            return Ok(Verdict::Back);
        }
        match key.code {
            KeyCode::Enter => return Ok(Verdict::Confirmed),
            KeyCode::Up | KeyCode::Char('k') => offset = offset.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => offset = offset.saturating_add(1),
            KeyCode::PageUp => offset = offset.saturating_sub(PAGE),
            KeyCode::PageDown => offset = offset.saturating_add(PAGE),
            _ => {}
        }
    }
}

/// Draws from `offset`, pulling it back when it has run past the end.
fn draw(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    sections: &[Section],
    help: &str,
    offset: &mut usize,
) {
    let [body, footer] = Layout::vertical([Constraint::Min(3), Constraint::Length(1)]).areas(area);
    let width = usize::from(body.width.saturating_sub(2));
    let visible = usize::from(body.height.saturating_sub(2));
    let lines = lines_of(sections, width);

    *offset = (*offset).min(lines.len().saturating_sub(visible));
    let shown: Vec<Line> = lines.into_iter().skip(*offset).take(visible).collect();
    let block = Block::default()
        .borders(Borders::ALL)
        .title(format!(" {} ", title));
    frame.render_widget(Paragraph::new(shown).block(block), body);
    frame.render_widget(Paragraph::new(help), footer);
}

fn lines_of(sections: &[Section], width: usize) -> Vec<Line<'static>> {
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let mut lines = Vec::new();
    for section in sections {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.push(Line::styled(section.heading.clone(), bold));
        for item in &section.items {
            lines.extend(wrapped(item, width).into_iter().map(Line::from));
        }
    }
    return lines;
}

/// Breaks one item at spaces, indenting what continues it.
/// Done here rather than by `Paragraph`, because scrolling has to know how many rows there really are.
fn wrapped(item: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    let mut row = String::from(" ");
    let mut has_word = false;
    for word in item.split(' ') {
        if has_word && row.chars().count() + 1 + word.chars().count() > width {
            rows.push(std::mem::replace(&mut row, String::from("     ")));
        }
        row.push(' ');
        row.push_str(word);
        has_word = true;
    }
    rows.push(row);
    return rows;
}

// === Tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_item_stays_on_one_row() {
        assert_eq!(wrapped("cargo add axum", 40), vec!["  cargo add axum"]);
    }

    #[test]
    fn a_long_item_loses_no_word() {
        let rows = wrapped("cargo add --dev tower http-body-util", 20);
        assert!(rows.len() > 1);
        let words: Vec<&str> = rows.iter().flat_map(|row| row.split_whitespace()).collect();
        assert_eq!(words.join(" "), "cargo add --dev tower http-body-util");
    }

    #[test]
    fn a_word_wider_than_the_screen_does_not_loop() {
        assert_eq!(wrapped("abcdefghij", 3).len(), 1);
    }
}
