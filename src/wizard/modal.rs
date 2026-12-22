// === The box asked over a screen

use anyhow::Result;
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEventKind,
};
use crossterm::execute;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Wrap};

use super::Screen;
use super::screen::is_escape;

const WIDTH: u16 = 60;
const HELP: &str = "enter, a letter, or a click to choose";

/// One answer, reachable by moving to it, by its letter, or by clicking it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Button {
    pub label: &'static str,
    pub key: char,
}

impl Button {
    fn text(&self) -> String {
        return format!(" {} ({}) ", self.label, self.key);
    }
}

/// Asks before quitting. The first button is the primary one and Esc presses it, so mashing Esc never quits.
pub(crate) fn confirm_quit(
    screen: &mut Screen,
    has_answers: bool,
    behind: &mut dyn FnMut(&mut Frame, Rect),
) -> Result<bool> {
    let cancel = Button {
        label: "Cancel",
        key: 'c',
    };
    let (text, quit) = if has_answers {
        (
            "Your answers will be saved, so you can continue later.",
            Button {
                label: "Save and quit",
                key: 's',
            },
        )
    } else {
        (
            "You have not answered anything yet, so there is nothing to save.",
            Button {
                label: "Quit",
                key: 'q',
            },
        )
    };
    let answer = ask(
        screen,
        "Quit culm?",
        &[text.to_owned()],
        &[cancel, quit],
        behind,
    )?;
    return Ok(answer == 1);
}

/// Says one thing and waits for it to be acknowledged.
pub(crate) fn tell(screen: &mut Screen, title: &str, text: &str) -> Result<()> {
    let ok = Button {
        label: "OK",
        key: 'o',
    };
    ask(screen, title, &[text.to_owned()], &[ok], &mut |_, _| {})?;
    return Ok(());
}

/// Shows a box over `behind` and returns the index of the button chosen.
/// The first button starts selected, and is what Esc answers.
pub(crate) fn ask(
    screen: &mut Screen,
    title: &str,
    text: &[String],
    buttons: &[Button],
    behind: &mut dyn FnMut(&mut Frame, Rect),
) -> Result<usize> {
    let _mouse = MouseCapture::start()?;
    let mut selected = 0;
    let mut places: Vec<Rect> = Vec::new();

    loop {
        screen.draw(|frame, area| {
            behind(frame, area);
            places = draw(frame, area, title, text, buttons, selected);
        })?;

        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                match press(&key, buttons, selected) {
                    Press::Choose(index) => return Ok(index),
                    Press::Select(index) => selected = index,
                    Press::Nothing => {}
                }
            }
            Event::Mouse(mouse) if mouse.kind == MouseEventKind::Down(MouseButton::Left) => {
                let clicked = places
                    .iter()
                    .position(|place| place.contains((mouse.column, mouse.row).into()));
                if let Some(index) = clicked {
                    return Ok(index);
                }
            }
            _ => {}
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Press {
    Choose(usize),
    Select(usize),
    Nothing,
}

fn press(key: &KeyEvent, buttons: &[Button], selected: usize) -> Press {
    /* Before the letters, or Ctrl+C would read as a plain `c`. */
    if is_escape(key) {
        return Press::Choose(0);
    }
    let count = buttons.len();
    return match key.code {
        KeyCode::Enter => Press::Choose(selected),
        KeyCode::Right | KeyCode::Down | KeyCode::Tab => Press::Select((selected + 1) % count),
        KeyCode::Left | KeyCode::Up | KeyCode::BackTab => {
            Press::Select((selected + count - 1) % count)
        }
        KeyCode::Char(typed) if !key.modifiers.contains(KeyModifiers::CONTROL) => buttons
            .iter()
            .position(|button| button.key == typed.to_ascii_lowercase())
            .map_or(Press::Nothing, Press::Choose),
        _ => Press::Nothing,
    };
}

/// Draws the box and returns where each button landed, which is what a click is tested against.
fn draw(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    text: &[String],
    buttons: &[Button],
    selected: usize,
) -> Vec<Rect> {
    let width = WIDTH.min(area.width);
    let inner_width = width.saturating_sub(4);
    let text_rows: u16 = text.iter().map(|line| rows_for(line, inner_width)).sum();
    let side_by_side: usize = buttons
        .iter()
        .map(|button| button.text().chars().count() + 2)
        .sum();
    let stacked = side_by_side > usize::from(inner_width);
    let button_rows = if stacked { buttons.len() as u16 } else { 1 };

    /* Two borders, the text, a blank row, the buttons, a blank row, the help. */
    let height = (text_rows + button_rows + 5).min(area.height);
    let place = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .title(format!(" {} ", title));
    frame.render_widget(Clear, place);
    frame.render_widget(block, place);

    let row = |offset: u16, rows: u16| {
        Rect::new(place.x + 2, place.y + 1 + offset, inner_width, rows).intersection(place)
    };
    let lines: Vec<Line> = text.iter().map(|line| Line::from(line.as_str())).collect();
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }),
        row(0, text_rows),
    );

    let mut places = Vec::new();
    let mut across = 0;
    for (index, button) in buttons.iter().enumerate() {
        let label = button.text();
        let label_width = label.chars().count() as u16;
        let down = if stacked { index as u16 } else { 0 };
        let line = row(text_rows + 1 + down, 1);
        let spot = Rect::new(line.x + across, line.y, label_width, line.height).intersection(line);
        let style = if index == selected {
            Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        } else {
            Style::new()
        };
        frame.render_widget(Line::styled(label, style), spot);
        places.push(spot);
        if !stacked {
            across += label_width + 2;
        }
    }

    let dim = Style::new().add_modifier(Modifier::DIM);
    frame.render_widget(Line::styled(HELP, dim), row(text_rows + button_rows + 2, 1));
    return places;
}

/// An upper bound on the rows a wrapped line takes, since breaking at words wastes some of each row.
fn rows_for(line: &str, width: u16) -> u16 {
    let length = line.chars().count() as u16;
    let full = length / width.max(1);
    return if length <= width { 1 } else { full * 5 / 4 + 2 };
}

/// Mouse reporting for as long as a box is open.
/// Only then, because it takes away the terminal's own text selection.
struct MouseCapture;

impl MouseCapture {
    fn start() -> Result<Self> {
        execute!(std::io::stdout(), EnableMouseCapture)?;
        return Ok(MouseCapture);
    }
}

impl Drop for MouseCapture {
    fn drop(&mut self) {
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
    }
}

// === Tests

#[cfg(test)]
mod tests {
    use super::*;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    const QUIT: [Button; 2] = [
        Button {
            label: "Cancel",
            key: 'c',
        },
        Button {
            label: "Save and quit",
            key: 's',
        },
    ];

    fn key(code: KeyCode) -> KeyEvent {
        return KeyEvent::new(code, KeyModifiers::NONE);
    }

    #[test]
    fn letters_press_their_own_button() {
        assert_eq!(press(&key(KeyCode::Char('c')), &QUIT, 1), Press::Choose(0));
        assert_eq!(press(&key(KeyCode::Char('s')), &QUIT, 0), Press::Choose(1));
        assert_eq!(press(&key(KeyCode::Char('S')), &QUIT, 0), Press::Choose(1));
        assert_eq!(press(&key(KeyCode::Char('x')), &QUIT, 0), Press::Nothing);
    }

    #[test]
    fn escape_never_quits_whatever_is_selected() {
        assert_eq!(press(&key(KeyCode::Esc), &QUIT, 1), Press::Choose(0));
        let interrupt = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(press(&interrupt, &QUIT, 1), Press::Choose(0));
    }

    #[test]
    fn enter_presses_the_selected_button() {
        assert_eq!(press(&key(KeyCode::Enter), &QUIT, 0), Press::Choose(0));
        assert_eq!(press(&key(KeyCode::Right), &QUIT, 0), Press::Select(1));
        assert_eq!(press(&key(KeyCode::Right), &QUIT, 1), Press::Select(0));
        assert_eq!(press(&key(KeyCode::Enter), &QUIT, 1), Press::Choose(1));
    }

    #[test]
    fn each_button_is_drawn_where_a_click_is_looked_for() {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut places = Vec::new();
        terminal
            .draw(|frame| {
                let area = frame.area();
                places = draw(frame, area, "Quit culm?", &["Saved.".to_owned()], &QUIT, 0);
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        for (place, button) in places.iter().zip(QUIT) {
            let drawn: String = (place.left()..place.right())
                .map(|x| buffer[(x, place.y)].symbol())
                .collect();
            assert_eq!(drawn, button.text());
        }
    }

    #[test]
    fn a_tiny_terminal_does_not_panic() {
        let mut terminal = Terminal::new(TestBackend::new(6, 3)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                draw(frame, area, "Quit culm?", &["Saved.".to_owned()], &QUIT, 0);
            })
            .unwrap();
    }
}
