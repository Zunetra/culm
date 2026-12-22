// === The two screens every wizard question is built from

/* Every question in the wizard is one of exactly two shapes: choose one, or
 * choose any number. Two functions rather than one configurable widget,
 * because a single-select and a multi-select differ in what a key press
 * means (Enter commits one item versus commits the whole set), and a shared
 * function would need a mode flag threading that distinction through anyway. */

use anyhow::Result;
use crossterm::event::KeyCode;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph};

use super::Screen;
use super::modal::confirm_quit;
use super::screen::{is_back, is_quit, next_key};

const HELP_SINGLE: &str = "up/down to move, enter to choose, backspace to go back, esc to quit";
const HELP_MULTI: &str =
    "up/down to move, space to toggle, enter to confirm, backspace to go back, esc to quit";

/// How a question was left. Each way carries what was selected at the time, so nothing is lost by leaving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked<T> {
    Chosen(T),
    Back(T),
    Quit(T),
}

impl<T> Picked<T> {
    pub fn map<U>(self, convert: impl FnOnce(T) -> U) -> Picked<U> {
        return match self {
            Self::Chosen(value) => Picked::Chosen(convert(value)),
            Self::Back(value) => Picked::Back(convert(value)),
            Self::Quit(value) => Picked::Quit(convert(value)),
        };
    }
}

/// Choose exactly one option, starting on `default`.
pub fn pick_single(
    screen: &mut Screen,
    title: &str,
    options: &[String],
    default: usize,
) -> Result<Picked<usize>> {
    let mut state = ListState::default();
    state.select(Some(default.min(options.len().saturating_sub(1))));

    loop {
        screen.draw(|frame, area| {
            draw(frame, area, title, options, &mut state, &[], HELP_SINGLE);
        })?;

        let Some(key) = next_key()? else {
            continue;
        };
        let current = state.selected().unwrap_or(0);
        if is_quit(&key) {
            let quits = confirm_quit(screen, true, &mut |frame, area| {
                draw(frame, area, title, options, &mut state, &[], HELP_SINGLE);
            })?;
            if quits {
                return Ok(Picked::Quit(current));
            }
            continue;
        }
        if is_back(&key) {
            return Ok(Picked::Back(current));
        }

        match key.code {
            KeyCode::Up | KeyCode::Char('k') => move_selection(&mut state, options.len(), -1),
            KeyCode::Down | KeyCode::Char('j') => move_selection(&mut state, options.len(), 1),
            KeyCode::Enter => return Ok(Picked::Chosen(current)),
            _ => {}
        }
    }
}

/// Choose any number of options, none, or all.
/// `checked` starts each option ticked or not.
pub fn pick_multi(
    screen: &mut Screen,
    title: &str,
    options: &[String],
    checked: &[bool],
) -> Result<Picked<Vec<usize>>> {
    let mut state = ListState::default();
    state.select(Some(0));
    let mut checked = checked.to_vec();

    loop {
        screen.draw(|frame, area| {
            draw(
                frame, area, title, options, &mut state, &checked, HELP_MULTI,
            );
        })?;

        let Some(key) = next_key()? else {
            continue;
        };
        if is_quit(&key) {
            let quits = confirm_quit(screen, true, &mut |frame, area| {
                draw(
                    frame, area, title, options, &mut state, &checked, HELP_MULTI,
                );
            })?;
            if quits {
                return Ok(Picked::Quit(ticked(&checked)));
            }
            continue;
        }
        if is_back(&key) {
            return Ok(Picked::Back(ticked(&checked)));
        }

        match key.code {
            KeyCode::Up | KeyCode::Char('k') => move_selection(&mut state, options.len(), -1),
            KeyCode::Down | KeyCode::Char('j') => move_selection(&mut state, options.len(), 1),
            KeyCode::Char(' ') => {
                if let Some(i) = state.selected() {
                    checked[i] = !checked[i];
                }
            }
            KeyCode::Enter => return Ok(Picked::Chosen(ticked(&checked))),
            _ => {}
        }
    }
}

fn ticked(checked: &[bool]) -> Vec<usize> {
    return checked
        .iter()
        .enumerate()
        .filter_map(|(i, &on)| on.then_some(i))
        .collect();
}

fn move_selection(state: &mut ListState, len: usize, delta: i32) {
    if len == 0 {
        return;
    }
    let current = state.selected().unwrap_or(0) as i32;
    let next = (current + delta).rem_euclid(len as i32);
    state.select(Some(next as usize));
}

fn draw(
    frame: &mut ratatui::Frame,
    area: Rect,
    title: &str,
    options: &[String],
    state: &mut ListState,
    checked: &[bool],
    help: &str,
) {
    let [list_area, help_area] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(1)]).areas(area);

    let items: Vec<ListItem> = options
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let mark = match checked.get(i) {
                Some(true) => "[x] ",
                Some(false) => "[ ] ",
                None => "",
            };
            ListItem::new(Line::from(format!("{mark}{label}")))
        })
        .collect();

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" {title} ")),
        )
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED));

    frame.render_stateful_widget(list, list_area, state);
    frame.render_widget(Paragraph::new(help), help_area);
}
