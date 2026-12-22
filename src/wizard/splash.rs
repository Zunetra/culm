// === The intro

/* A culm is the stalk of a grain plant, so the intro grows one: the stalk
 * climbs node by node, the mark stacks up layer by layer, the word is
 * uncovered, and the grain opens. It then sways until a key is pressed.
 * Every frame is a pure function of the elapsed time, so a test can ask for
 * any moment without waiting for it. */

use std::f64::consts::TAU;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{self, Event, KeyEventKind};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use super::Screen;
use crate::banner::{self, MARK, MARK_RAMP, Rgb, TAGLINE, TAGLINE_COLOUR, WORD_RAMP, WORDMARK};

// == Timeline

const FRAME: Duration = Duration::from_millis(33);
const GROW: Duration = Duration::from_millis(1_600);
const MARK_DELAY: Duration = Duration::from_millis(1_600);
const LAYER_STAGGER: Duration = Duration::from_millis(100);
const LAYER_FALL: Duration = Duration::from_millis(300);
const WORD_DELAY: Duration = Duration::from_millis(2_600);
const WORD_REVEAL: Duration = Duration::from_millis(700);
const GRAIN_DELAY: Duration = Duration::from_millis(3_300);
const GRAIN_OPEN: Duration = Duration::from_millis(700);
const SETTLED: Duration = Duration::from_millis(4_000);
const WIND_RISE: Duration = Duration::from_millis(2_000);
const WIND_PERIOD: Duration = Duration::from_millis(5_000);
const BLINK: Duration = Duration::from_millis(900);

// == Layout

const STEM_ROWS: i32 = 12;
const GRAIN_ROWS: i32 = 4;
/// Stem, grain, and the tip above it.
const STALK_ROWS: i32 = STEM_ROWS + GRAIN_ROWS + 1;
const STALK_WIDTH: i32 = 9;
const NODE_EVERY: i32 = 4;
const SWAY_COLUMNS: f64 = 2.0;
const FALL_ROWS: f64 = 3.0;

const MARK_LEFT: i32 = STALK_WIDTH + 3;
const MARK_TOP: i32 = 5;
const WORD_LEFT: i32 = MARK_LEFT + 9 + 2;
const WORD_COLUMNS: usize = 20;
const SCENE_WIDTH: i32 = WORD_LEFT + 20;
/// The stalk, the ground, then the tagline and the prompt with a blank row above each.
const SCENE_HEIGHT: i32 = STALK_ROWS + 1 + 4;

const GRAIN: Rgb = (222, 184, 86);
const SHADOW: Rgb = (1, 40, 20);
const PROMPT: &str = "Press any key to continue";

/// Plays the intro until a key is pressed, at any point in it.
/// Skipped where the banner is unwelcome, and where the terminal is too small to hold it.
pub(crate) fn play(screen: &mut Screen) -> Result<()> {
    let size = screen.size()?;
    let fits = i32::from(size.width) >= SCENE_WIDTH && i32::from(size.height) >= SCENE_HEIGHT;
    if banner::suppressed() || !fits {
        return Ok(());
    }

    let started = Instant::now();
    loop {
        let elapsed = started.elapsed();
        screen.draw(|frame, area| draw_scene(frame.buffer_mut(), area, elapsed))?;
        if event::poll(FRAME)?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            return Ok(());
        }
    }
}

// == Drawing

fn draw_scene(buffer: &mut Buffer, area: Rect, elapsed: Duration) {
    let left = i32::from(area.x) + (i32::from(area.width) - SCENE_WIDTH) / 2;
    let top = i32::from(area.y) + (i32::from(area.height) - SCENE_HEIGHT) / 2;
    let ground = top + STALK_ROWS;
    let mut canvas = Canvas { buffer, area };

    draw_stalk(&mut canvas, left + STALK_WIDTH / 2, ground, elapsed);
    draw_mark(&mut canvas, left + MARK_LEFT, top + MARK_TOP, elapsed);
    draw_word(&mut canvas, left + WORD_LEFT, top + MARK_TOP + 1, elapsed);

    let typed = share_of(
        TAGLINE.chars().count(),
        progress(elapsed, GRAIN_DELAY, GRAIN_OPEN),
    );
    let tagline: String = TAGLINE.chars().take(typed).collect();
    canvas.centred(TAGLINE, &tagline, ground + 2, colour(TAGLINE_COLOUR));

    if prompt_is_lit(elapsed) {
        let style = Style::new().add_modifier(Modifier::DIM);
        canvas.centred(PROMPT, PROMPT, ground + 4, style);
    }
}

fn draw_stalk(canvas: &mut Canvas<'_>, stem: i32, ground: i32, elapsed: Duration) {
    for column in 0..STALK_WIDTH {
        let x = stem - STALK_WIDTH / 2 + column;
        canvas.put(x, ground, '▔', colour(MARK_RAMP[7]));
    }

    let grown = (ease_out(progress(elapsed, Duration::ZERO, GROW)) * f64::from(STEM_ROWS)) as i32;
    for row in 0..grown {
        let style = colour(stem_colour(row));
        let x = stem + sway(row, elapsed);
        let y = ground - 1 - row;
        let node = row % NODE_EVERY == NODE_EVERY - 1;
        canvas.put(x, y, if node { '╋' } else { '┃' }, style);

        /* A leaf leaves its node on alternating sides, and only once the stem
         * has climbed past it. */
        let distance = row % NODE_EVERY + 1;
        if row >= NODE_EVERY && distance <= 2 {
            let (side, leaf) = if (row / NODE_EVERY) % 2 == 1 {
                (1, '╱')
            } else {
                (-1, '╲')
            };
            canvas.put(x + side * distance, y, leaf, style);
        }
    }

    let grain = colour(GRAIN);
    let opened = share_of(
        (GRAIN_ROWS + 1) as usize,
        progress(elapsed, GRAIN_DELAY, GRAIN_OPEN),
    ) as i32;
    for step in 0..opened {
        let row = STEM_ROWS + step;
        let x = stem + sway(row, elapsed);
        let y = ground - 1 - row;
        if step == GRAIN_ROWS {
            canvas.put(x, y, '╻', grain);
        } else {
            canvas.put(x - 1, y, '▚', grain);
            canvas.put(x, y, '┃', grain);
            canvas.put(x + 1, y, '▞', grain);
        }
    }
}

/// Lands the mark's rows from the bottom up, each falling into place as it brightens.
fn draw_mark(canvas: &mut Canvas<'_>, left: i32, top: i32, elapsed: Duration) {
    for (row, text) in MARK.iter().enumerate() {
        let order = (MARK.len() - 1 - row) as u32;
        let delay = MARK_DELAY + LAYER_STAGGER * order;
        if elapsed < delay {
            continue;
        }
        let landed = ease_out(progress(elapsed, delay, LAYER_FALL));
        let lift = (FALL_ROWS * (1.0 - landed)).round() as i32;
        let style = colour(blend(SHADOW, MARK_RAMP[row], landed));
        canvas.text(left, top + row as i32 - lift, text, style);
    }
}

fn draw_word(canvas: &mut Canvas<'_>, left: i32, top: i32, elapsed: Duration) {
    let shown = share_of(
        WORD_COLUMNS,
        ease_out(progress(elapsed, WORD_DELAY, WORD_REVEAL)),
    );
    for (row, text) in WORDMARK.iter().enumerate() {
        let uncovered: String = text.chars().take(shown).collect();
        canvas.text(left, top + row as i32, &uncovered, colour(WORD_RAMP[row]));
    }
}

/// A buffer that ignores whatever falls outside its area, since a resize can shrink the terminal mid-play.
struct Canvas<'b> {
    buffer: &'b mut Buffer,
    area: Rect,
}

impl Canvas<'_> {
    fn put(&mut self, x: i32, y: i32, symbol: char, style: Style) {
        let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
            return;
        };
        if !self.area.contains((x, y).into()) {
            return;
        }
        if let Some(cell) = self.buffer.cell_mut((x, y)) {
            cell.set_char(symbol).set_style(style);
        }
    }

    /// Writes `text`, leaving what is under its spaces alone.
    fn text(&mut self, left: i32, y: i32, text: &str, style: Style) {
        for (column, symbol) in text.chars().enumerate() {
            if symbol != ' ' {
                self.put(left + column as i32, y, symbol, style);
            }
        }
    }

    /// Writes `shown` where `whole` would be centred, so text being typed does not drift.
    fn centred(&mut self, whole: &str, shown: &str, y: i32, style: Style) {
        let width = whole.chars().count() as i32;
        let left = i32::from(self.area.x) + (i32::from(self.area.width) - width) / 2;
        self.text(left, y, shown, style);
    }
}

// == Motion

/// How far through a step the intro is, from 0 before it starts to 1 once it is over.
fn progress(elapsed: Duration, delay: Duration, length: Duration) -> f64 {
    let into = elapsed.saturating_sub(delay).as_secs_f64();
    return (into / length.as_secs_f64()).clamp(0.0, 1.0);
}

/// A fast start and a gentle landing.
fn ease_out(t: f64) -> f64 {
    return 1.0 - (1.0 - t).powi(3);
}

fn share_of(count: usize, share: f64) -> usize {
    return (count as f64 * share).round() as usize;
}

/// How many columns the wind pushes one row of the stalk.
/// The bend grows with height, so the root never moves.
fn sway(row: i32, elapsed: Duration) -> i32 {
    let wind = progress(elapsed, SETTLED, WIND_RISE);
    let height = f64::from(row) / f64::from(STALK_ROWS - 1);
    let turn = elapsed.saturating_sub(SETTLED).as_secs_f64() / WIND_PERIOD.as_secs_f64();
    return (SWAY_COLUMNS * wind * height * height * (turn * TAU).sin()).round() as i32;
}

fn prompt_is_lit(elapsed: Duration) -> bool {
    if elapsed < SETTLED {
        return false;
    }
    let blinks = (elapsed - SETTLED).as_millis() / BLINK.as_millis();
    return blinks.is_multiple_of(2);
}

fn stem_colour(row: i32) -> Rgb {
    let height = f64::from(row) / f64::from(STEM_ROWS - 1);
    return blend(MARK_RAMP[7], MARK_RAMP[0], height);
}

fn blend(from: Rgb, to: Rgb, share: f64) -> Rgb {
    let mix = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * share).round() as u8;
    return (mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2));
}

fn colour((red, green, blue): Rgb) -> Style {
    return Style::new().fg(Color::Rgb(red, green, blue));
}

// === Tests

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(width: u16, height: u16, elapsed: Duration) -> String {
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        draw_scene(&mut buffer, area, elapsed);
        let mut text = String::new();
        for y in 0..height {
            for x in 0..width {
                text.push_str(buffer[(x, y)].symbol());
            }
            text.push('\n');
        }
        return text;
    }

    #[test]
    fn it_opens_on_bare_ground() {
        let text = scene(80, 24, Duration::ZERO);
        assert!(text.contains('▔'));
        assert!(!text.contains('┃'));
        assert!(!text.contains('█'));
    }

    #[test]
    fn it_settles_on_the_whole_scene() {
        let text = scene(80, 24, SETTLED);
        for row in MARK.iter().chain(WORDMARK.iter()) {
            assert!(text.contains(row.trim()), "missing {:?}", row);
        }
        assert!(text.contains(TAGLINE));
        assert!(text.contains(PROMPT));
        assert!(text.contains('▚'));
    }

    #[test]
    fn the_prompt_waits_for_the_scene() {
        let text = scene(80, 24, SETTLED - Duration::from_millis(1));
        assert!(!text.contains(PROMPT));
    }

    #[test]
    fn the_root_stays_put_and_the_tip_stays_in_its_box() {
        for tenth in 0..200 {
            let elapsed = Duration::from_millis(tenth * 100);
            assert_eq!(sway(0, elapsed), 0);
            assert!(sway(STALK_ROWS - 1, elapsed).abs() < STALK_WIDTH / 2);
        }
    }

    /* A resize can land between the size check and the next frame. */
    #[test]
    fn a_terminal_too_small_for_it_is_clipped() {
        scene(10, 3, SETTLED);
        scene(1, 1, SETTLED);
    }
}
