// === culm's own backend

/* The `runner/culm` layer: a root `culm.toml` declaring `[workspace]`, plus
 * one `culm.toml` per application. Decision 3 keeps this one runner among
 * several and never the default; nothing any other layer emits depends on
 * it.
 *
 * Every choice here errs toward running, because a wrong hit is the one
 * failure the runner exists to avoid (docs/DESIGN.md section 3.1):
 *
 * - Inputs are every file in the app that `.gitignore` does not exclude,
 *   plus the root lockfile and, for Node, the root `package.json`, which
 *   holds the scripts in a single app. Too broad only costs a miss.
 * - `build` is cached only when the layer's own `[build]` table says where
 *   the output goes and what else the build reads. A hit that restores
 *   nothing is a wrong hit.
 * - `test` is cached: its result is pass or fail plus the logs, which a hit
 *   replays exactly.
 * - `dev` is a long running server, never cached. */

use std::fmt::Write as _;

use crate::layer::BuildSpec;

/// How an app's tasks are run, from the toolchain its layer requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toolchain {
    Node,
    Rust,
    Go,
}

/// What an app's `build` task looks like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppBuild {
    /// The app has no build step, so naming one would only fail.
    Missing,
    /// Runs every time.
    Uncached,
    Cached(BuildSpec),
}

/// One application, as its `culm.toml` needs to see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CulmApp {
    pub app_dir: String,
    /// The path from `app_dir` back to the workspace root, ending in `/`
    /// or empty.
    pub to_root: String,
    /// The path from `app_dir` to the directory holding its `package.json`, `.` when it is the same one.
    /// Named outright because pnpm stops looking for a `package.json` at the first `node_modules`, and Astro's build puts one in `app_dir`.
    pub package_dir: String,
    pub toolchain: Toolchain,
    pub build: AppBuild,
}

/// The root `culm.toml`. `root_tasks` are the root-owned scripts a quality
/// layer contributed (`lint`, `format`).
pub fn generate_root(root_tasks: &[String]) -> String {
    let mut doc = String::from(
        "# culm's task runner. See docs/DESIGN.md in culm for the format.\n[workspace]\n",
    );
    for task in root_tasks {
        /* `format` rewrites files in place, so it has no output a cache
         * could restore; `lint` only reports. */
        let cacheable = task != "format";
        write!(doc, "\n[tasks.{task}]\ncommand = \"pnpm run {task}\"\n")
            .expect("writing to a String cannot fail");
        if cacheable {
            doc.push_str("inputs = [\"**/*\"]\ncache = true\n");
        }
    }
    doc
}

/// The command behind each of an app's tasks. `build` is `None` when the app has no build step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppCommands {
    pub dev: String,
    pub build: Option<String>,
    pub test: String,
}

pub fn app_commands(app: &CulmApp) -> AppCommands {
    let pnpm = if app.package_dir == "." {
        "pnpm run".to_owned()
    } else {
        format!("pnpm -C {} run", app.package_dir)
    };
    let (dev, build, test) = match app.toolchain {
        Toolchain::Node => (
            format!("{} dev", pnpm),
            format!("{} build", pnpm),
            format!("{} test", pnpm),
        ),
        Toolchain::Rust => (
            "cargo run".to_owned(),
            "cargo build".to_owned(),
            "cargo test".to_owned(),
        ),
        Toolchain::Go => (
            "go run .".to_owned(),
            "go build ./...".to_owned(),
            "go test ./...".to_owned(),
        ),
    };
    return AppCommands {
        dev,
        build: (app.build != AppBuild::Missing).then_some(build),
        test,
    };
}

/// One application's `culm.toml`.
pub fn generate_project(app: &CulmApp) -> String {
    let commands = app_commands(app);
    let build = commands.build.unwrap_or_default();
    let lockfile = match app.toolchain {
        Toolchain::Node => "pnpm-lock.yaml",
        Toolchain::Rust => "Cargo.lock",
        Toolchain::Go => "go.sum",
    };
    /* Go's lockfile sits beside `go.mod` in the app itself, which `**` already covers. */
    let mut inputs = vec!["**/*".to_owned()];
    if app.toolchain != Toolchain::Go {
        inputs.push(format!("{}{}", app.to_root, lockfile));
    }
    if app.toolchain == Toolchain::Node && !app.to_root.is_empty() {
        inputs.push(format!("{}package.json", app.to_root));
    }

    let mut doc = format!(
        "[tasks.dev]\ncommand = \"{}\"\npersistent = true\n",
        commands.dev
    );
    match &app.build {
        AppBuild::Missing => {}
        AppBuild::Uncached => doc.push_str(&format!(
            "\n[tasks.build]\ncommand = \"{}\"\ninputs = {}\n",
            build,
            string_list(&inputs)
        )),
        AppBuild::Cached(spec) => {
            let mut build_inputs = inputs.clone();
            build_inputs.extend(spec.inputs.iter().cloned());
            doc.push_str(&format!(
                "\n[tasks.build]\ncommand = \"{}\"\ninputs = {}\noutputs = {}\ncache = true\n",
                build,
                string_list(&build_inputs),
                string_list(&spec.outputs)
            ));
            if !spec.env.is_empty() {
                doc.push_str(&format!("declared_env = {}\n", string_list(&spec.env)));
            }
        }
    }

    doc.push_str(&format!(
        "\n[tasks.test]\ncommand = \"{}\"\ninputs = {}\n",
        commands.test,
        string_list(&inputs)
    ));
    if app.build != AppBuild::Missing {
        doc.push_str("depends_on = [\"build\"]\n");
    }
    doc.push_str("cache = true\n");
    return doc;
}

/// A TOML array of strings, on one line.
fn string_list(items: &[String]) -> String {
    let quoted: Vec<String> = items
        .iter()
        .map(|item| toml::Value::String(item.clone()).to_string())
        .collect();
    return format!("[{}]", quoted.join(", "));
}

// === Tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::RunnerConfig;

    fn parse(doc: &str) -> RunnerConfig {
        toml::from_str(doc).unwrap()
    }

    #[test]
    fn the_root_declares_a_workspace_and_caches_lint_but_not_format() {
        let config = parse(&generate_root(&["lint".to_owned(), "format".to_owned()]));
        assert!(config.workspace.is_some());
        assert!(config.tasks["lint"].cache);
        assert!(!config.tasks["format"].cache);
    }

    #[test]
    fn a_node_app_without_a_build_table_caches_test_but_not_build_or_dev() {
        let config = parse(&generate_project(&CulmApp {
            app_dir: "src/nuxt".to_owned(),
            to_root: "../../".to_owned(),
            package_dir: ".".to_owned(),
            toolchain: Toolchain::Node,
            build: AppBuild::Uncached,
        }));
        assert!(!config.tasks["build"].cache);
        assert!(!config.tasks["dev"].cache);
        assert!(config.tasks["dev"].persistent);
        assert!(!config.tasks["build"].persistent);
        assert!(config.tasks["test"].cache);
        assert_eq!(
            config.tasks["test"].inputs,
            vec![
                "**/*".to_owned(),
                "../../pnpm-lock.yaml".to_owned(),
                "../../package.json".to_owned()
            ]
        );
        assert_eq!(config.tasks["test"].depends_on, vec!["build".to_owned()]);
    }

    #[test]
    fn a_declared_build_is_cached_with_everything_it_names() {
        let config = parse(&generate_project(&CulmApp {
            app_dir: "src".to_owned(),
            to_root: "../".to_owned(),
            package_dir: ".".to_owned(),
            toolchain: Toolchain::Node,
            build: AppBuild::Cached(BuildSpec {
                outputs: vec!["dist".to_owned()],
                inputs: vec![".env".to_owned()],
                env: vec!["VITE_*".to_owned()],
            }),
        }));
        let build = &config.tasks["build"];
        assert!(build.cache);
        assert_eq!(build.outputs, vec!["dist".to_owned()]);
        assert!(build.inputs.contains(&".env".to_owned()));
        assert_eq!(build.declared_env, vec!["VITE_*".to_owned()]);
    }

    #[test]
    fn a_single_app_runs_its_scripts_where_its_package_json_is() {
        let config = parse(&generate_project(&CulmApp {
            app_dir: "src".to_owned(),
            to_root: "../".to_owned(),
            package_dir: "..".to_owned(),
            toolchain: Toolchain::Node,
            build: AppBuild::Uncached,
        }));
        for task in ["dev", "build", "test"] {
            assert_eq!(
                config.tasks[task].command,
                format!("pnpm -C .. run {}", task)
            );
        }
    }

    #[test]
    fn an_app_with_no_build_script_gets_no_build_task() {
        let config = parse(&generate_project(&CulmApp {
            app_dir: "src".to_owned(),
            to_root: "../".to_owned(),
            package_dir: ".".to_owned(),
            toolchain: Toolchain::Node,
            build: AppBuild::Missing,
        }));
        assert!(!config.tasks.contains_key("build"));
        assert!(config.tasks["test"].depends_on.is_empty());
    }

    #[test]
    fn a_rust_app_hashes_the_root_cargo_lock() {
        let config = parse(&generate_project(&CulmApp {
            app_dir: "crates/axum".to_owned(),
            to_root: "../../".to_owned(),
            package_dir: ".".to_owned(),
            toolchain: Toolchain::Rust,
            build: AppBuild::Uncached,
        }));
        assert_eq!(config.tasks["test"].command, "cargo test");
        assert!(
            config.tasks["test"]
                .inputs
                .contains(&"../../Cargo.lock".to_owned())
        );
    }
}
