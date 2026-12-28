// === Root registration

/* The bridge between the scaffolder and the three real runner backends. Each
 * backend module (`turborepo`, `moon`, `nx`) only knows how to turn a list of
 * apps and tasks into that tool's own config text; this module is what
 * decides, for one real `culm new` run, which apps and tasks that list
 * actually is, and writes the result to disk. Split out from `cli::new`
 * because "what apps did this selection produce" is a scaffold question and
 * "what does Turbo/Moon/Nx need to be told" is a runner-backend question, and
 * conflating them would mean neither module could be read on its own. */

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::layer::{CatalogEntry, Category};
use crate::scaffold::Variables;

use super::culm_toml::{self, AppBuild, CulmApp, Toolchain, app_commands};
use super::moon::{MoonApp, MoonTask, generate_project, generate_workspace};
use super::nx::{NxApp, generate as generate_nx};
use super::turborepo::{TurboApp, generate as generate_turbo};

/* Every app layer's own `package.json` carries this same set regardless of
 * framework, per docs/CONTEXT.md decision 19's comprehensiveness bar: `dev`,
 * `build`, `test`. Backends that need to know a task's own dependency
 * (Moon's `test` depending on this project's own `build`) hardcode that
 * relationship here rather than reading it back out of a merged
 * `package.json`, which this module never parses. */
const APP_TASKS: [&str; 3] = ["dev", "build", "test"];

/// The quality scripts that live at the workspace root rather than in any
/// one app's `package.json`, matching `quality/eslint`'s `lint` and
/// `quality/prettier`'s `format`. Only offered to a backend when the layer
/// that owns it was actually selected, so an unselected quality layer never
/// produces a task pointing at a script that does not exist.
fn root_tasks(entries: &[&CatalogEntry]) -> Vec<String> {
    let mut tasks = Vec::new();
    if entries
        .iter()
        .any(|entry| entry.manifest.category == Category::Quality && entry.manifest.id == "eslint")
    {
        tasks.push("lint".to_owned());
    }
    if entries.iter().any(|entry| {
        entry.manifest.category == Category::Quality && entry.manifest.id == "prettier"
    }) {
        tasks.push("format".to_owned());
    }
    tasks
}

/// Every frontend or backend layer in the selection, paired with the
/// variables that resolved its own `app_dir`/`pkg_name`. Data and toolchain
/// layers are not applications, the same distinction `scaffold::layout`
/// already draws.
fn apps<'a, 'b>(
    entries: &'b [&'a CatalogEntry],
    variables: &'b [Variables],
) -> Vec<(&'a CatalogEntry, &'b Variables)> {
    entries
        .iter()
        .zip(variables.iter())
        .filter(|(entry, _)| {
            matches!(
                entry.manifest.category,
                Category::Frontend | Category::Backend
            )
        })
        .map(|(entry, vars)| (*entry, vars))
        .collect()
}

/// One generated config file: its path inside the workspace, and its text.
pub type ConfigFile = (PathBuf, String);

/// Whichever config files the selected runner layer needs, or none for
/// `runner/none` and any runner this binary does not carry a real backend for.
/// Built without touching disk, so a plan can name them before anything is written.
pub fn root_config(entries: &[&CatalogEntry], variables: &[Variables]) -> Vec<ConfigFile> {
    let Some(runner) = entries
        .iter()
        .find(|entry| entry.manifest.category == Category::Runner)
    else {
        return Vec::new();
    };

    return match runner.manifest.id.as_str() {
        "turborepo" => turborepo_config(entries, variables),
        "moon" => moon_config(entries, variables),
        "nx" => nx_config(entries, variables),
        "culm" => culm_config(entries, variables),
        _ => Vec::new(),
    };
}

/// Writes config files into the workspace at `root`.
pub fn write_config<'a>(
    files: impl IntoIterator<Item = &'a ConfigFile>,
    root: &Path,
) -> Result<()> {
    for (relative, contents) in files {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }
        fs::write(&path, contents).with_context(|| format!("cannot write {}", path.display()))?;
    }
    return Ok(());
}

fn turborepo_config(entries: &[&CatalogEntry], variables: &[Variables]) -> Vec<ConfigFile> {
    let apps: Vec<TurboApp> = apps(entries, variables)
        .into_iter()
        .map(|(entry, vars)| TurboApp {
            pkg_name: vars
                .get("pkg_name")
                .unwrap_or(&entry.manifest.id)
                .to_owned(),
            tasks: APP_TASKS.iter().map(|t| (*t).to_owned()).collect(),
        })
        .collect();

    let doc = generate_turbo(&apps, &root_tasks(entries));
    return vec![(PathBuf::from("turbo.json"), doc)];
}

fn moon_config(entries: &[&CatalogEntry], variables: &[Variables]) -> Vec<ConfigFile> {
    let moon_apps: Vec<MoonApp> = apps(entries, variables)
        .into_iter()
        .map(|(entry, vars)| {
            let app = resolve_app(entry, vars);
            let commands = app_commands(&app);
            let mut tasks = vec![MoonTask {
                name: "dev".to_owned(),
                command: commands.dev,
                deps: Vec::new(),
            }];
            let mut test_deps = Vec::new();
            if let Some(command) = commands.build {
                tasks.push(MoonTask {
                    name: "build".to_owned(),
                    command,
                    deps: Vec::new(),
                });
                test_deps.push("build".to_owned());
            }
            tasks.push(MoonTask {
                name: "test".to_owned(),
                command: commands.test,
                deps: test_deps,
            });
            MoonApp {
                id: entry.manifest.id.clone(),
                app_dir: app.app_dir,
                tasks,
            }
        })
        .collect();

    let mut files = vec![(
        Path::new(".moon").join("workspace.yml"),
        generate_workspace(&moon_apps),
    )];
    for app in &moon_apps {
        files.push((
            Path::new(&app.app_dir).join("moon.yml"),
            generate_project(app),
        ));
    }
    return files;
}

/// Where one application lives, and how its tasks are run there.
fn resolve_app(entry: &CatalogEntry, vars: &Variables) -> CulmApp {
    let requires = |toolchain: &str| entry.manifest.requires.iter().any(|id| id == toolchain);
    let toolchain = if requires("toolchain/rust-cargo") {
        Toolchain::Rust
    } else if requires("toolchain/go-mod") {
        Toolchain::Go
    } else {
        Toolchain::Node
    };
    /* A Rust app is a workspace member wherever its own `Cargo.toml`
     * lands, `crates/<id>`, not under `{{app_dir}}`. */
    let app_dir = match toolchain {
        Toolchain::Rust => entry
            .manifest
            .files
            .iter()
            .find_map(|file| {
                (file.to.file_name()? == "Cargo.toml")
                    .then(|| file.to.parent())
                    .flatten()
            })
            .map(|dir| dir.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("crates/{}", entry.manifest.id)),
        _ => vars.get("app_dir").unwrap_or("src").to_owned(),
    };
    let build = match &entry.manifest.build {
        Some(spec) => AppBuild::Cached(spec.clone()),
        None if toolchain == Toolchain::Node && !entry.manifest.has_script("build") => {
            AppBuild::Missing
        }
        None => AppBuild::Uncached,
    };
    let depth = std::path::Path::new(&app_dir).components().count();
    let to_root = "../".repeat(depth);
    let package_dir = if vars.get("pkg_target") == Some("package.json") {
        to_root.trim_end_matches('/').to_owned()
    } else {
        ".".to_owned()
    };
    return CulmApp {
        to_root,
        package_dir,
        app_dir,
        toolchain,
        build,
    };
}

fn culm_config(entries: &[&CatalogEntry], variables: &[Variables]) -> Vec<ConfigFile> {
    let mut files = vec![(
        PathBuf::from("culm.toml"),
        culm_toml::generate_root(&root_tasks(entries)),
    )];

    for (entry, vars) in apps(entries, variables) {
        let app = resolve_app(entry, vars);
        files.push((
            Path::new(&app.app_dir).join("culm.toml"),
            culm_toml::generate_project(&app),
        ));
    }
    return files;
}

fn nx_config(entries: &[&CatalogEntry], variables: &[Variables]) -> Vec<ConfigFile> {
    let nx_apps: Vec<NxApp> = apps(entries, variables)
        .into_iter()
        .map(|(entry, vars)| NxApp {
            id: entry.manifest.id.clone(),
            app_dir: vars.get("app_dir").unwrap_or("src").to_owned(),
        })
        .collect();

    let doc = generate_nx(&nx_apps);
    return vec![(PathBuf::from("nx.json"), doc)];
}

// === Tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer::{LayerSource, Manifest};

    fn write_root_config(
        entries: &[&CatalogEntry],
        variables: &[Variables],
        root: &Path,
    ) -> Result<()> {
        return write_config(&root_config(entries, variables), root);
    }

    fn entry(source: &str) -> CatalogEntry {
        CatalogEntry {
            manifest: Manifest::parse("layer.toml", source).unwrap(),
            source: LayerSource::Disk(PathBuf::from("unused")),
        }
    }

    #[test]
    fn no_backend_for_runner_none_writes_nothing() {
        let none = entry("id = \"none\"\ncategory = \"runner\"\n");
        let dir = tempfile::tempdir().unwrap();
        write_root_config(&[&none], &[Variables::new()], dir.path()).unwrap();
        assert!(!dir.path().join("turbo.json").exists());
        assert!(!dir.path().join("nx.json").exists());
        assert!(!dir.path().join(".moon").exists());
    }

    #[test]
    fn turborepo_writes_turbo_json_with_the_apps_own_tasks() {
        let runner = entry("id = \"turborepo\"\ncategory = \"runner\"\n");
        let frontend = entry("id = \"react-vite\"\ncategory = \"frontend\"\n");
        let vars = Variables::new().with("pkg_name", "demo-react-vite");
        let dir = tempfile::tempdir().unwrap();

        write_root_config(&[&runner, &frontend], &[Variables::new(), vars], dir.path()).unwrap();

        let doc = fs::read_to_string(dir.path().join("turbo.json")).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&doc).unwrap();
        assert!(parsed["tasks"]["build"].is_object());
        assert!(parsed["tasks"]["dev"]["persistent"] == true);
    }

    #[test]
    fn nx_writes_nx_json_registering_every_app_by_its_app_dir() {
        let runner = entry("id = \"nx\"\ncategory = \"runner\"\n");
        let backend = entry("id = \"axum\"\ncategory = \"backend\"\n");
        let vars = Variables::new().with("app_dir", "src/axum");
        let dir = tempfile::tempdir().unwrap();

        write_root_config(&[&runner, &backend], &[Variables::new(), vars], dir.path()).unwrap();

        let doc = fs::read_to_string(dir.path().join("nx.json")).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&doc).unwrap();
        assert_eq!(parsed["projects"]["axum"], "src/axum");
    }

    #[test]
    fn moon_writes_the_workspace_file_and_one_project_file_per_app() {
        let runner = entry("id = \"moon\"\ncategory = \"runner\"\n");
        let frontend = entry("id = \"nuxt\"\ncategory = \"frontend\"\n");
        let vars = Variables::new().with("app_dir", "src/nuxt");
        let dir = tempfile::tempdir().unwrap();

        write_root_config(&[&runner, &frontend], &[Variables::new(), vars], dir.path()).unwrap();

        assert!(dir.path().join(".moon/workspace.yml").exists());
        assert!(dir.path().join("src/nuxt/moon.yml").exists());
    }

    #[test]
    fn moon_runs_each_app_with_its_own_toolchain_and_no_missing_build() {
        let runner = entry("id = \"moon\"\ncategory = \"runner\"\n");
        let express = entry(
            "id = \"express\"\ncategory = \"backend\"\nrequires = [\"toolchain/node-pnpm\"]\n",
        );
        let axum =
            entry("id = \"axum\"\ncategory = \"backend\"\nrequires = [\"toolchain/rust-cargo\"]\n");
        let vars = Variables::new().with("app_dir", "src/express");
        let dir = tempfile::tempdir().unwrap();

        write_root_config(
            &[&runner, &express, &axum],
            &[Variables::new(), vars, Variables::new()],
            dir.path(),
        )
        .unwrap();

        let express = fs::read_to_string(dir.path().join("src/express/moon.yml")).unwrap();
        assert!(!express.contains("build"));
        assert!(express.contains("pnpm run test"));
        let axum = fs::read_to_string(dir.path().join("crates/axum/moon.yml")).unwrap();
        assert!(axum.contains("cargo build"));
        assert!(!axum.contains("pnpm"));
    }

    #[test]
    fn root_tasks_only_appear_when_their_quality_layer_is_selected() {
        let runner = entry("id = \"turborepo\"\ncategory = \"runner\"\n");
        let eslint = entry("id = \"eslint\"\ncategory = \"quality\"\n");
        let dir = tempfile::tempdir().unwrap();

        write_root_config(
            &[&runner, &eslint],
            &[Variables::new(), Variables::new()],
            dir.path(),
        )
        .unwrap();

        let doc = fs::read_to_string(dir.path().join("turbo.json")).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&doc).unwrap();
        assert!(parsed["tasks"].get("//#lint").is_some());
        assert!(parsed["tasks"].get("//#format").is_none());
    }
}
