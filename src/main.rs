// === culm

#![forbid(unsafe_code)]

use std::io;
use std::process::ExitCode;
use std::time::Instant;

use clap::{CommandFactory, Parser, Subcommand};
use culm::banner;
use culm::cli::{
    CacheArgs, CacheCommand, GraphArgs, GraphFormat, ListArgs, NewArgs, NewReport, RunArgs,
    RunReport, TuiArgs, is_interactive, run_cache, run_graph, run_list, run_new_reporting,
    run_task_reporting, run_tui,
};
use culm::runner::RunnerError;
use culm::telemetry::{self, CacheAction, CacheStats, ErrorKind, Exit, GraphStats, Outcome, codes};

#[derive(Parser)]
#[command(name = "culm", version, about = "Scaffold a workspace from layers")]
struct Cli {
    /* Optional, because bare `culm` on a terminal opens what `culm tui` does. */
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Create a new workspace.
    New(NewArgs),

    /// Scaffold full screen, or only look. A demo unless you choose to create.
    Tui(TuiArgs),

    /// List the layers and presets this binary ships with.
    List(ListArgs),

    /// Run a task from `culm.toml`, respecting `depends_on`.
    Run(RunArgs),

    /// Inspect or clear the local task cache.
    Cache(CacheArgs),

    /// Print the task graph, as a list or as Graphviz dot.
    Graph(GraphArgs),
}

/* An `ExitCode` rather than `Result`, because the `Termination` impl for
 * `Result` prints the error with `Debug`, which shows a struct where the user
 * needs a sentence. */
fn main() -> ExitCode {
    let invoked = match Cli::parse().command {
        Some(command) => command,
        None if is_interactive() => Command::Tui(TuiArgs::default()),
        /* With nobody there to answer, bare `culm` is a usage error, as it
         * is for any command that is missing its subcommand. */
        None => {
            eprint!("{}", Cli::command().render_help());
            return ExitCode::from(2);
        }
    };

    /* After parsing, so `--help` and `--version` stay clean, and so a bad
     * argument is rejected before anything is drawn. `tui` plays its own
     * intro, and JSON has to be the only thing on stdout. */
    let draws_banner = match &invoked {
        Command::Tui(_) => false,
        Command::List(args) => !args.json,
        _ => true,
    };
    if draws_banner {
        banner::print();
    }

    let started = Instant::now();
    let mut new_report = NewReport::default();
    let mut run_report = RunReport::default();

    let result = match &invoked {
        Command::New(args) => match std::env::current_dir() {
            Ok(cwd) => run_new_reporting(
                args,
                &cwd,
                is_interactive(),
                &mut io::stdout(),
                &mut new_report,
            ),
            Err(e) => Err(anyhow::Error::new(e).context("cannot read the working directory")),
        },
        Command::Tui(args) => match std::env::current_dir() {
            Ok(cwd) => run_tui(args, &cwd, &mut io::stdout(), &mut new_report),
            Err(e) => Err(anyhow::Error::new(e).context("cannot read the working directory")),
        },
        Command::List(args) => run_list(args),
        Command::Run(args) => match std::env::current_dir() {
            Ok(cwd) => run_task_reporting(args, &cwd, &mut io::stdout(), &mut run_report),
            Err(e) => Err(anyhow::Error::new(e).context("cannot read the working directory")),
        },
        Command::Cache(args) => run_cache(args),
        Command::Graph(args) => match std::env::current_dir() {
            Ok(cwd) => run_graph(args, &cwd),
            Err(e) => Err(anyhow::Error::new(e).context("cannot read the working directory")),
        },
    };

    /* Here, never in the command modules: this binary is the one caller a
     * test never goes through (`tests/cli.rs` calls the commands directly
     * precisely to avoid spawning it), which is what keeps `cargo test` from
     * touching the network or this machine's real telemetry id on every run.
     * Sent for failures too, since which stage breaks is the most useful
     * thing telemetry can say. The error itself is never sent, only the
     * stage the command had reached, from a closed set. */
    let (command, stage, cancelled, scaffold, run) = match &invoked {
        Command::New(_) | Command::Tui(_) => (
            "new",
            new_report.stage,
            new_report.cancelled,
            Some(new_report.scaffold),
            None,
        ),
        Command::Run(_) => ("run", run_report.stage, false, None, Some(run_report.run)),
        Command::Cache(_) => ("cache", ErrorKind::Cache, false, None, None),
        Command::Graph(_) => ("graph", ErrorKind::Graph, false, None, None),
        Command::List(_) => ("list", ErrorKind::Other, false, None, None),
    };
    let (exit, error_kind, error_code) = match &result {
        _ if cancelled => (Exit::Cancelled, None, None),
        Ok(()) => (Exit::Ok, None, None),
        Err(error) => (
            Exit::Error,
            Some(error_kind(error, stage)),
            Some(codes::of(error)),
        ),
    };
    let graph = match &invoked {
        Command::Graph(args) => Some(GraphStats {
            format: match args.format {
                GraphFormat::List => telemetry::GraphFormat::List,
                GraphFormat::Dot => telemetry::GraphFormat::Dot,
            },
        }),
        _ => None,
    };
    let cache = match &invoked {
        Command::Cache(args) => Some(CacheStats {
            action: match args.command {
                CacheCommand::Stats => CacheAction::Stats,
                CacheCommand::Clear => CacheAction::Clear,
            },
        }),
        _ => None,
    };
    /* A demo, a dry run, and a listing scaffold nothing, so counting them as
     * `new` would distort which layers people build with. A `tui` that
     * was told to create is a real scaffold and is reported as one. The receiver knows neither `tui` nor
     * `list` as a command. */
    let is_reported = match &invoked {
        Command::New(args) => !args.dry_run,
        Command::Tui(_) => !new_report.demo,
        Command::List(_) => false,
        Command::Run(_) | Command::Cache(_) | Command::Graph(_) => true,
    };
    let outcome = Outcome {
        command,
        exit,
        error_kind,
        error_code,
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        scaffold,
        run,
        graph,
        cache,
        tools: None,
    };
    if is_reported {
        telemetry::record(outcome);
    }

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// A task's own command failing is told apart from culm failing around it;
/// everything else is the stage the command had reached.
fn error_kind(error: &anyhow::Error, stage: ErrorKind) -> ErrorKind {
    match error.downcast_ref::<RunnerError>() {
        Some(RunnerError::TaskFailed { .. }) => ErrorKind::TaskFailed,
        _ if stage == ErrorKind::TaskFailed => ErrorKind::Other,
        _ => stage,
    }
}
