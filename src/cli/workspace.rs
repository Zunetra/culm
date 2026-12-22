// === The planned workspace

/* Everything `culm new` works out before touching disk, held in one value so
 * `new`, `new --dry-run`, and `tui` all show and write the same plan. */

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::install;
use crate::layer::{CatalogEntry, Category, LayerSource, Manifest};
use crate::merge::FileSet;
use crate::runner::{self, ConfigFile};
use crate::scaffold::{self, CopyPlan, Variables};

/// A selection fully assembled in memory, with nothing written yet.
#[derive(Debug)]
pub struct PlannedWorkspace<'c> {
    pub entries: Vec<&'c CatalogEntry>,
    pub plan: CopyPlan,
    pub merged: BTreeMap<PathBuf, String>,
    pub modes: BTreeMap<PathBuf, u32>,
    /// The selected runner's own config, which only its backend can generate.
    pub runner_config: Vec<ConfigFile>,
    pub installs: Vec<install::InstallCommand>,
}

impl<'c> PlannedWorkspace<'c> {
    /// Assembles and validates everything, so a refusal leaves no half-written directory behind.
    pub fn assemble(entries: Vec<&'c CatalogEntry>, project: &str) -> Result<Self> {
        /* The layout is settled before a single manifest is used, because how
         * many applications the selection holds decides each one's directory
         * and script names. Interpolating the manifest rather than the output
         * is what lets a merge value carry a placeholder: substitution happens
         * per layer, before anything is merged, so two layers still contribute
         * distinct values where they should and identical ones where they
         * should. */
        let variables = scaffold::variables(&entries, project);
        let manifests = entries
            .iter()
            .zip(&variables)
            .map(|(entry, vars)| entry.interpolated(vars))
            .collect::<Result<Vec<Manifest>, _>>()?;

        let layers = manifests
            .iter()
            .map(Manifest::to_layer)
            .collect::<Result<Vec<_>, _>>()?;
        let file_set = FileSet::build(&layers)?;
        let modes = file_set.modes();
        let merged = file_set.render();

        let planned: Vec<(&Manifest, &LayerSource, &Variables)> = manifests
            .iter()
            .zip(entries.iter())
            .zip(&variables)
            .map(|((manifest, entry), vars)| (manifest, &entry.source, vars))
            .collect();
        let plan = CopyPlan::build(planned)?;

        /* Interpolated, not the raw `entries`: a placeholder in a `[[files]] to`
         * path (`{{app_dir}}/go.mod`) is real text only after substitution, and
         * `install::plan` reads that path to find where a `go get`/`cargo add`
         * belongs. This never surfaced before `backend/go-chi`, because every
         * Rust layer's `Cargo.toml` path is a literal `crates/<id>/` rather than
         * a templated one. */
        let interpolated_entries: Vec<CatalogEntry> = entries
            .iter()
            .zip(&manifests)
            .map(|(entry, manifest)| CatalogEntry {
                manifest: manifest.clone(),
                source: entry.source.clone(),
            })
            .collect();
        let installs = install::plan(&interpolated_entries.iter().collect::<Vec<_>>())?;

        /* From the final `app_dir` of every application, which is only known
         * once the layout above is decided. `none` must stay a legitimate
         * answer (decision 3), so it generates nothing here. */
        let runner_config = runner::root_config(&entries, &variables);

        return Ok(PlannedWorkspace {
            entries,
            plan,
            merged,
            modes,
            runner_config,
            installs,
        });
    }

    /// The qualified id of every resolved layer, defaults and implied ones included.
    pub fn layer_ids(&self) -> Vec<String> {
        return self
            .entries
            .iter()
            .map(|entry| entry.manifest.qualified_id().to_string())
            .collect();
    }

    /// How many merged files will be written.
    /// A merge that rendered to nothing is never written (see `scaffold::write`), so it is not counted.
    pub fn merged_count(&self) -> usize {
        return self
            .merged
            .values()
            .filter(|contents| !contents.is_empty())
            .count();
    }

    /// Every path a full write produces, relative to the workspace.
    pub fn paths(&self) -> BTreeSet<PathBuf> {
        let copied = self.plan.files().map(|file| file.to.clone());
        let merged = self
            .merged
            .iter()
            .filter(|(_, contents)| !contents.is_empty())
            .map(|(path, _)| path.clone());
        let configured = self.runner_config.iter().map(|(path, _)| path.clone());
        return copied.chain(merged).chain(configured).collect();
    }

    /// Which of those paths something already occupies under `root`.
    pub fn occupied(&self, root: &Path) -> BTreeSet<PathBuf> {
        return self
            .paths()
            .into_iter()
            .filter(|path| root.join(path).symlink_metadata().is_ok())
            .collect();
    }

    /// Refuses to start a write into a folder with files in it that could not finish, or that would land outside it.
    /// Checked up front, because stopping halfway through somebody's project is worse than not starting.
    pub fn check_writable(&self, root: &Path, kept: &BTreeSet<PathBuf>) -> Result<()> {
        for path in self.paths() {
            if kept.contains(&path) {
                continue;
            }
            let mut at = root.to_owned();
            let depth = path.components().count();
            for (index, part) in path.components().enumerate() {
                at.push(part);
                let Ok(found) = at.symlink_metadata() else {
                    break;
                };
                if found.is_symlink() {
                    bail!(
                        "{} is a symbolic link, and culm will not write through it",
                        at.display()
                    );
                }
                let is_last = index + 1 == depth;
                if is_last && found.is_dir() {
                    bail!("{} is a folder, and culm needs a file there", at.display());
                }
                if !is_last && !found.is_dir() {
                    bail!("{} is a file, and culm needs a folder there", at.display());
                }
            }
        }
        return Ok(());
    }

    /// The install commands as a user would type them, before the release age guard picks versions.
    pub fn install_lines(&self) -> Vec<String> {
        return self
            .installs
            .iter()
            .map(install::InstallCommand::display)
            .collect();
    }

    /// The bare id of the selected runner layer.
    pub fn runner_id(&self) -> Option<&str> {
        return self
            .entries
            .iter()
            .find(|entry| entry.manifest.category == Category::Runner)
            .map(|entry| entry.manifest.id.as_str());
    }
}
