// === The startup banner

/// A colour as red, green, and blue, so the banner and the animated intro share one palette.
pub(crate) type Rgb = (u8, u8, u8);

/* The mark is the Layered C: a letterform "c" built from a segmented stroke,
 * with node gaps at 90 degrees and 210 degrees. The gap in the top arc is the
 * first node; the blank row in the left stroke is the second. Drawn at eight
 * rows so the segmentation survives, since a smaller c loses the gaps and
 * reads as an o. */
pub(crate) const MARK: [&str; 8] = [
    "  ▄▄▄▄ ▄▄",
    "▄█▀▀     ",
    "██       ",
    "██       ",
    "         ",
    "██       ",
    "▀█▄▄     ",
    "  ▀▀▀▀▀▀▀",
];

/* Seven rows against the mark's eight, so it hangs from the second row. Every
 * row is padded to the same width, because the wordmark column has to start at
 * one column on every line and the mark's own rows are ragged. */
pub(crate) const WORDMARK: [&str; 7] = [
    "          ▗▄▖       ",
    "          ▝▜▌       ",
    " ▟██▖▐▌ ▐▌ ▐▌  ▐█▙█▖",
    "▐▛  ▘▐▌ ▐▌ ▐▌  ▐▌█▐▌",
    "▐▌   ▐▌ ▐▌ ▐▌  ▐▌█▐▌",
    "▝█▄▄▌▐▙▄█▌ ▐▙▄ ▐▌█▐▌",
    " ▝▀▀  ▀▀▝▘  ▀▀ ▝▘▀▝▘",
];

/* #016630 is the locked light-variant green and is close to unreadable on a
 * dark terminal, so the ramp is built above it rather than around it. One
 * shade per row, brightest at the top: the mark is called Layered C, and a
 * flat fill draws a letter where a ramp draws a stack. */
pub(crate) const MARK_RAMP: [Rgb; 8] = [
    (64, 222, 134),
    (52, 205, 122),
    (42, 188, 110),
    (33, 171, 98),
    (27, 154, 86),
    (20, 136, 74),
    (12, 119, 62),
    (1, 102, 48),
];

/* The wordmark takes the logo's dark variant, white, and cools by a few
 * points per row so it sits in the same light as the mark beside it. */
pub(crate) const WORD_RAMP: [Rgb; 7] = [
    (255, 255, 255),
    (246, 251, 248),
    (237, 247, 241),
    (228, 243, 234),
    (219, 239, 227),
    (210, 235, 220),
    (201, 231, 213),
];

pub(crate) const TAGLINE: &str = "a workspace, composed from layers";
pub(crate) const TAGLINE_COLOUR: Rgb = (27, 154, 86);
const DIM: &str = "\x1b[2m";
const RESET: &str = "\x1b[0m";

/// Prints the banner, or nothing at all when colour is unwelcome.
/// Called before any command runs, so it is the first thing a user sees.
pub fn print() {
    if suppressed() {
        return;
    }

    println!();
    println!("  {}{}{}", foreground(MARK_RAMP[0]), MARK[0], RESET);
    for row in 1..MARK.len() {
        println!(
            "  {}{}{}  {}{}{}",
            foreground(MARK_RAMP[row]),
            MARK[row],
            RESET,
            foreground(WORD_RAMP[row - 1]),
            WORDMARK[row - 1],
            RESET
        );
    }
    println!();
    println!(
        "   {}{}{}   {}v{}{}",
        foreground(TAGLINE_COLOUR),
        TAGLINE,
        RESET,
        DIM,
        env!("CARGO_PKG_VERSION"),
        RESET
    );
    println!();
}

fn foreground((red, green, blue): Rgb) -> String {
    return format!("\x1b[38;2;{};{};{}m", red, green, blue);
}

/* Three ways to say no, and any one of them is enough. `NO_COLOR` is the
 * cross-tool convention and is honoured whatever its value, per no-color.org.
 * A non-terminal stdout means the output is being piped or captured, where
 * eight rows of block drawing are noise. `CULM_NO_BANNER` is the escape hatch
 * for somebody who wants colour everywhere else and not this. */
pub(crate) fn suppressed() -> bool {
    std::env::var_os("NO_COLOR").is_some()
        || std::env::var_os("CULM_NO_BANNER").is_some()
        || !std::io::IsTerminal::is_terminal(&std::io::stdout())
}
