// === Saved answers

/* Kept in culm's own data directory and never in the project, since a project
 * that was not created has nowhere to keep them. Keyed by the project's full
 * path, so two projects of the same name in different folders stay apart. */

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// What has been answered so far, and which question is open.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Draft {
    /// An index into the wizard's steps.
    pub step: usize,
    /// Qualified layer ids by category.
    pub answers: BTreeMap<String, Vec<String>>,
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        return self.answers.is_empty();
    }

    /// The answers saved for the project at `root`.
    /// An unreadable file counts as none, because starting over is always possible.
    pub fn load(root: &Path) -> Option<Self> {
        return Self::load_from(&default_dir()?, root);
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        let dir = default_dir()
            .context("cannot save your answers: this platform has no data directory")?;
        return self.save_in(&dir, root);
    }

    fn load_from(dir: &Path, root: &Path) -> Option<Self> {
        let text = fs::read_to_string(file_for(dir, root)).ok()?;
        let draft: Self = toml::from_str(&text).ok()?;
        return (!draft.is_empty()).then_some(draft);
    }

    fn save_in(&self, dir: &Path, root: &Path) -> Result<()> {
        let path = file_for(dir, root);
        let text = toml::to_string(self).context("cannot save your answers")?;
        fs::create_dir_all(dir)
            .and_then(|()| fs::write(&path, text))
            .with_context(|| format!("cannot save your answers in {}", path.display()))?;
        return Ok(());
    }
}

/// Drops the answers for a project that now exists.
/// Failing to is harmless: the worst outcome is an offer to continue from them.
pub(crate) fn forget(root: &Path) {
    if let Some(dir) = default_dir() {
        let _ = fs::remove_file(file_for(&dir, root));
    }
}

fn default_dir() -> Option<PathBuf> {
    return dirs::data_dir().map(|dir| dir.join("culm").join("drafts"));
}

fn file_for(dir: &Path, root: &Path) -> PathBuf {
    let key = blake3::hash(root.to_string_lossy().as_bytes()).to_hex();
    return dir.join(format!("{}.toml", key));
}

// === Tests

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Draft {
        let answers = BTreeMap::from([
            ("shape".to_owned(), vec!["shape/monorepo".to_owned()]),
            ("frontend".to_owned(), Vec::new()),
        ]);
        return Draft { step: 2, answers };
    }

    #[test]
    fn what_is_saved_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = Path::new("/work/shop");
        draft().save_in(dir.path(), root).unwrap();
        assert_eq!(Draft::load_from(dir.path(), root), Some(draft()));
    }

    #[test]
    fn the_same_name_elsewhere_is_another_project() {
        let dir = tempfile::tempdir().unwrap();
        draft()
            .save_in(dir.path(), Path::new("/work/shop"))
            .unwrap();
        assert_eq!(Draft::load_from(dir.path(), Path::new("/play/shop")), None);
    }

    #[test]
    fn a_damaged_file_counts_as_none() {
        let dir = tempfile::tempdir().unwrap();
        let root = Path::new("/work/shop");
        fs::write(file_for(dir.path(), root), "not = [valid").unwrap();
        assert_eq!(Draft::load_from(dir.path(), root), None);
    }
}
