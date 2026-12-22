// === culm tui

/* The same scaffold as `culm new`, full screen from the intro to the review.
 * A demo unless the user asks to create, by `--yes` or on the start screen,
 * so opening it out of curiosity can never leave a directory behind. */

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Args;

use super::CliError;
use super::new::{
    NewArgs, NewReport, check_destination, is_interactive, project_name, resolve_selection,
    write_workspace,
};
use super::workspace::PlannedWorkspace;
use crate::install;
use crate::layer::Catalog;
use crate::merge::LayerId;
use crate::telemetry::{ErrorKind, SelectedVia};
use crate::wizard::draft::Draft;
use crate::wizard::modal::{self, Button};
use crate::wizard::review::{self, Section, Verdict};
use crate::wizard::start::{self, Start};
use crate::wizard::{self, Outcome, Screen, splash};

const SUGGESTED_NAME: &str = "my-app";

#[derive(Debug, Args)]
pub struct TuiArgs {
    /// Name of the project, used as the directory name.
    /// Asked for on the start screen when left out.
    pub project: Option<String>,

    /// Write and install for real, once the review screen is confirmed.
    #[arg(long)]
    pub yes: bool,

    /// Write nothing, and do not offer to.
    #[arg(long, conflicts_with = "yes")]
    pub dry_run: bool,

    /// Write the workspace but print the install commands instead of running them.
    #[arg(long)]
    pub no_install: bool,

    /// Never install a release younger than this many days. 0 turns it off.
    #[arg(long, value_name = "DAYS", default_value_t = install::release_age::DEFAULT_DAYS)]
    pub min_release_age: u64,
}

impl Default for TuiArgs {
    /// What `culm tui` with nothing after it parses to, for a bare `culm`.
    fn default() -> Self {
        return TuiArgs {
            project: None,
            yes: false,
            dry_run: false,
            no_install: false,
            min_release_age: install::release_age::DEFAULT_DAYS,
        };
    }
}

impl TuiArgs {
    /// What `culm new` would have been given for the same answers.
    fn as_new_args(&self, project: &str, layers: Vec<String>, without: Vec<String>) -> NewArgs {
        return NewArgs {
            project: project.to_owned(),
            layers,
            preset: None,
            without,
            yes: true,
            dry_run: false,
            layers_dir: None,
            no_install: self.no_install,
            min_release_age: self.min_release_age,
            save_preset: None,
        };
    }
}

/// What to do with files the folder already has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Existing {
    /// There are none, and finding some later is a refusal.
    None,
    Keep,
    Replace,
}

/// Runs the full-screen scaffold, writing into `parent/<project>` only when told to create.
pub fn run_tui(
    args: &TuiArgs,
    parent: &Path,
    out: &mut impl Write,
    report: &mut NewReport,
) -> Result<()> {
    report.stage = ErrorKind::Select;
    report.scaffold.selected_via = Some(SelectedVia::Wizard);
    report.demo = !args.yes;

    if let Some(project) = &args.project {
        project_name(project)?;
    }
    if !is_interactive() {
        bail!(
            "`culm tui` needs a real terminal. In a script, use `culm new {} --preset NAME --dry-run`",
            args.project.as_deref().unwrap_or(SUGGESTED_NAME)
        );
    }
    let catalog = Catalog::embedded().context("the compiled-in layer catalog is unreadable")?;

    let mut start = Start {
        project: args.project.as_deref().unwrap_or(SUGGESTED_NAME).to_owned(),
        create: args.yes,
    };
    /* Both answers were given on the command line. */
    let mut skip_start = args.project.is_some() && (args.yes || args.dry_run);
    let mut draft = Draft::default();
    let mut drafted_for: Option<PathBuf> = None;

    let mut screen = Screen::open(!start.create);
    splash::play(&mut screen)?;

    /* Each pass begins at the start screen, which is where every "back" and
     * "choose another name" leads. */
    'start: loop {
        if !std::mem::take(&mut skip_start) {
            let check = |name: &str| project_name(name).err().map(|error| error.to_string());
            let answer = start::ask(
                &mut screen,
                start,
                !args.dry_run,
                !draft.is_empty(),
                parent,
                &check,
            )?;
            let Some(answer) = answer else {
                drop(screen);
                return quit(out, report, None, &draft, drafted_for.as_deref());
            };
            start = answer;
        }
        report.demo = !start.create;
        screen.set_demo(!start.create);
        let project = project_name(&start.project)?.to_owned();
        let root = parent.join(&project);

        let existing = if start.create {
            match ask_about_existing(&mut screen, &root)? {
                Some(existing) => existing,
                None => continue 'start,
            }
        } else {
            Existing::None
        };

        if drafted_for.as_ref() != Some(&root) {
            draft = wizard::resume(&mut screen, &root, draft)?;
            drafted_for = Some(root.clone());
        }

        loop {
            report.stage = ErrorKind::Select;
            let (layers, without) = match wizard::choose(&mut screen, &catalog, &mut draft)? {
                Outcome::Chosen {
                    layers,
                    without,
                    changed,
                } => {
                    report.scaffold.wizard_changed = Some(changed);
                    (layers, without)
                }
                Outcome::Back => continue 'start,
                Outcome::Cancelled(step) => {
                    drop(screen);
                    return quit(out, report, Some(step.to_string()), &draft, Some(&root));
                }
            };

            let planned =
                plan(&catalog, &project, &layers, &without, report).and_then(|workspace| {
                    let occupied = match existing {
                        Existing::None => BTreeSet::new(),
                        Existing::Keep | Existing::Replace => workspace.occupied(&root),
                    };
                    if existing != Existing::None {
                        workspace.check_writable(&root, &kept(existing, &occupied))?;
                    }
                    return Ok((workspace, occupied));
                });
            let (workspace, occupied) = match planned {
                Ok(planned) => planned,
                Err(error) => {
                    modal::tell(&mut screen, "That cannot be built", &format!("{:#}", error))?;
                    continue;
                }
            };

            let title = format!("Review: {}", root.display());
            let sections = sections_of(&workspace, &root, existing, &occupied, args.no_install);
            match review::show(&mut screen, &title, &sections)? {
                Verdict::Back => continue,
                Verdict::Quit => {
                    drop(screen);
                    let step = Some("confirm".to_owned());
                    return quit(out, report, step, &draft, Some(&root));
                }
                Verdict::Confirmed => {}
            }
            drop(screen);

            /* Kept past a demo so creating it for real starts from these
             * answers, and past a failed write so a retry does. */
            let saved = draft.save(&root).is_ok();
            let new_args = args.as_new_args(&project, layers, without);
            if !start.create {
                return finish_demo(out, &new_args, &root, saved);
            }

            if existing == Existing::None {
                check_destination(&root)?;
            } else if workspace.occupied(&root) != occupied {
                bail!(
                    "{} changed while you were reviewing it, so nothing was written",
                    root.display()
                );
            }
            let kept = kept(existing, &occupied);
            return write_workspace(&workspace, &new_args, parent, &kept, out, report);
        }
    }
}

fn plan<'c>(
    catalog: &'c Catalog,
    project: &str,
    layers: &[String],
    without: &[String],
    report: &mut NewReport,
) -> Result<PlannedWorkspace<'c>> {
    let ids = |raw: &[String]| raw.iter().map(LayerId::new).collect::<Vec<_>>();
    let entries = resolve_selection(catalog, &ids(layers), &ids(without), report)?;
    report.stage = ErrorKind::Merge;
    return PlannedWorkspace::assemble(entries, project);
}

/// The occupied paths a write must leave alone.
fn kept(existing: Existing, occupied: &BTreeSet<PathBuf>) -> BTreeSet<PathBuf> {
    return match existing {
        Existing::Keep => occupied.clone(),
        Existing::None | Existing::Replace => BTreeSet::new(),
    };
}

/// Settles what happens to a folder that already has files in it. `None` means another name.
fn ask_about_existing(screen: &mut Screen, root: &Path) -> Result<Option<Existing>> {
    let Err(error) = check_destination(root) else {
        return Ok(Some(Existing::None));
    };
    let has_files = matches!(
        error.downcast_ref::<CliError>(),
        Some(CliError::DestinationNotEmpty { .. })
    );
    if !has_files {
        modal::tell(screen, "Choose another name", &format!("{:#}", error))?;
        return Ok(None);
    }

    let buttons = [
        Button {
            label: "Choose another name",
            key: 'n',
        },
        Button {
            label: "Add missing files only",
            key: 'a',
        },
        Button {
            label: "Replace culm's files",
            key: 'r',
        },
    ];
    let text = [
        format!("{} already has files in it.", root.display()),
        "Nothing is written until you confirm the review.".to_owned(),
    ];
    let title = "This folder is not empty";
    return Ok(
        match modal::ask(screen, title, &text, &buttons, &mut |_, _| {})? {
            1 => Some(Existing::Keep),
            2 => Some(Existing::Replace),
            _ => None,
        },
    );
}

/// Leaves without writing, saving whatever was answered for `root`.
fn quit(
    out: &mut impl Write,
    report: &mut NewReport,
    step: Option<String>,
    draft: &Draft,
    root: Option<&Path>,
) -> Result<()> {
    report.cancelled = true;
    report.scaffold.cancelled_at = step;
    writeln!(out, "Nothing was written.")?;
    if let Some(root) = root.filter(|_| !draft.is_empty()) {
        draft.save(root)?;
        writeln!(
            out,
            "Your answers are saved. Start {} again to continue.",
            root.display()
        )?;
    }
    return Ok(());
}

fn finish_demo(out: &mut impl Write, args: &NewArgs, root: &Path, saved: bool) -> Result<()> {
    writeln!(out, "Demo finished: nothing was written.")?;
    writeln!(out, "\nTo create this workspace for real, run:\n")?;
    writeln!(out, "  {}", equivalent_command(args))?;
    if let Err(error) = check_destination(root) {
        writeln!(out, "\nPick another name first: {}.", error)?;
    }
    if saved {
        writeln!(
            out,
            "\nYour answers are saved too, so `culm tui {} --yes` continues from them.",
            shell_quoted(&args.project)
        )?;
    }
    return Ok(());
}

fn sections_of(
    workspace: &PlannedWorkspace<'_>,
    root: &Path,
    existing: Existing,
    occupied: &BTreeSet<PathBuf>,
    no_install: bool,
) -> Vec<Section> {
    let installs = workspace.install_lines();
    let mut sections = Vec::new();

    if existing != Existing::None {
        let mut items = warnings(root, existing, occupied.len());
        if !installs.is_empty() && !no_install {
            items.push(
                "Installs still edit manifests such as package.json and Cargo.toml.".to_owned(),
            );
        }
        sections.push(Section {
            heading: "Before you confirm".to_owned(),
            items,
        });
    }

    let layers = workspace.layer_ids();
    sections.push(Section {
        heading: format!("{} layers", layers.len()),
        items: layers,
    });

    let paths = workspace.paths();
    let items = paths
        .iter()
        .map(|path| match (occupied.contains(path), existing) {
            (true, Existing::Replace) => format!("REPLACE {}", path.display()),
            (true, _) => format!("keep {}", path.display()),
            (false, _) => path.display().to_string(),
        })
        .collect();
    sections.push(Section {
        heading: format!("{} files", paths.len()),
        items,
    });

    if !installs.is_empty() {
        sections.push(Section {
            heading: "Installs".to_owned(),
            items: installs,
        });
    }
    return sections;
}

fn warnings(root: &Path, existing: Existing, occupied: usize) -> Vec<String> {
    if existing == Existing::Keep {
        return vec![
            format!("{} existing files are kept as they are.", occupied),
            "They may not match the new ones, such as a Cargo.toml that does not list a new crate."
                .to_owned(),
        ];
    }
    let undo = if root.ancestors().any(|dir| dir.join(".git").exists()) {
        "Commit first: git can only bring back what was committed."
    } else {
        "This folder is not in git, so there is no undo."
    };
    return vec![
        format!(
            "{} files marked REPLACE are overwritten, with any edits you made to them.",
            occupied
        ),
        undo.to_owned(),
        "Every other file in the folder is left alone.".to_owned(),
    ];
}

/// The `culm new` command that writes what the demo showed.
fn equivalent_command(args: &NewArgs) -> String {
    let mut command = format!("culm new {}", shell_quoted(&args.project));
    for layer in &args.layers {
        command.push_str(" --layer ");
        command.push_str(layer);
    }
    for layer in &args.without {
        command.push_str(" --without ");
        command.push_str(layer);
    }
    if args.no_install {
        command.push_str(" --no-install");
    }
    if args.min_release_age != install::release_age::DEFAULT_DAYS {
        command.push_str(&format!(" --min-release-age {}", args.min_release_age));
    }
    return command;
}

/// Quotes a project name a shell would otherwise split or expand.
fn shell_quoted(word: &str) -> String {
    let plain = word
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if plain {
        return word.to_owned();
    }
    return format!("'{}'", word.replace('\'', r"'\''"));
}

// === Tests

#[cfg(test)]
mod tests {
    use super::*;

    use clap::Parser;

    #[derive(Parser)]
    struct Harness {
        #[command(flatten)]
        args: TuiArgs,
    }

    fn parsed(words: &[&str]) -> TuiArgs {
        let words = std::iter::once("tui").chain(words.iter().copied());
        return Harness::try_parse_from(words).unwrap().args;
    }

    #[test]
    fn a_bare_culm_is_the_same_as_a_bare_tui() {
        let (bare, parsed) = (TuiArgs::default(), parsed(&[]));
        assert!(!bare.yes && !parsed.yes);
        assert_eq!(bare.project, parsed.project);
        assert_eq!(bare.min_release_age, parsed.min_release_age);
    }

    fn planned(catalog: &Catalog) -> PlannedWorkspace<'_> {
        let layers = ["shape/single-app", "backend/axum", "runner/culm"].map(str::to_owned);
        return plan(catalog, "demo", &layers, &[], &mut NewReport::default()).unwrap();
    }

    fn write_into(parent: &Path, existing: Existing) {
        let catalog = Catalog::embedded().unwrap();
        let workspace = planned(&catalog);
        let root = parent.join("demo");
        let kept = kept(existing, &workspace.occupied(&root));
        workspace.check_writable(&root, &kept).unwrap();
        let args = parsed(&["--no-install"]).as_new_args("demo", Vec::new(), Vec::new());
        let report = &mut NewReport::default();
        write_workspace(&workspace, &args, parent, &kept, &mut Vec::new(), report).unwrap();
    }

    fn folder_with_edits() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("demo");
        std::fs::create_dir(&root).unwrap();
        for name in ["Cargo.toml", "culm.toml", "notes.md"] {
            std::fs::write(root.join(name), "mine").unwrap();
        }
        return dir;
    }

    #[test]
    fn adding_missing_files_leaves_every_existing_one_alone() {
        let dir = folder_with_edits();
        write_into(dir.path(), Existing::Keep);
        let root = dir.path().join("demo");
        for name in ["Cargo.toml", "culm.toml", "notes.md"] {
            assert_eq!(std::fs::read_to_string(root.join(name)).unwrap(), "mine");
        }
        assert!(root.join("crates/axum/Cargo.toml").exists());
    }

    #[test]
    fn replacing_touches_only_the_files_culm_generates() {
        let dir = folder_with_edits();
        write_into(dir.path(), Existing::Replace);
        let read =
            |name: &str| std::fs::read_to_string(dir.path().join("demo").join(name)).unwrap();
        assert_ne!(read("Cargo.toml"), "mine");
        assert_ne!(read("culm.toml"), "mine");
        assert_eq!(read("notes.md"), "mine");
    }

    #[test]
    fn a_file_where_a_folder_belongs_is_refused_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("crates"), "a file").unwrap();
        let catalog = Catalog::embedded().unwrap();
        let checked = planned(&catalog).check_writable(dir.path(), &BTreeSet::new());
        assert!(checked.unwrap_err().to_string().contains("needs a folder"));
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_is_never_written_through() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), dir.path().join("crates")).unwrap();
        let catalog = Catalog::embedded().unwrap();
        let checked = planned(&catalog).check_writable(dir.path(), &BTreeSet::new());
        assert!(checked.unwrap_err().to_string().contains("symbolic link"));
    }

    #[test]
    fn yes_and_dry_run_contradict_each_other() {
        assert!(Harness::try_parse_from(["tui", "--yes", "--dry-run"]).is_err());
    }

    #[test]
    fn the_printed_command_carries_every_answer() {
        let args = parsed(&["shop", "--no-install", "--min-release-age", "9"]);
        let layers = vec!["shape/monorepo".to_owned(), "backend/axum".to_owned()];
        assert_eq!(
            equivalent_command(&args.as_new_args(
                "shop",
                layers,
                vec!["quality/clippy".to_owned()]
            )),
            "culm new shop --layer shape/monorepo --layer backend/axum --without quality/clippy --no-install --min-release-age 9"
        );
    }

    #[test]
    fn a_name_the_shell_would_split_is_quoted() {
        assert_eq!(shell_quoted("my-app"), "my-app");
        assert_eq!(shell_quoted("my app"), "'my app'");
        assert_eq!(shell_quoted("it's"), r"'it'\''s'");
    }
}
