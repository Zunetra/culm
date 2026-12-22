// === culm list

use std::io::{self, Write};

use anyhow::Result;
use clap::{Args, Subcommand};
use serde::Serialize;

use crate::layer::{ALL_CATEGORIES, Catalog, CatalogEntry};
use crate::preset;

#[derive(Debug, Args)]
pub struct ListArgs {
    #[command(subcommand)]
    pub command: ListCommand,

    /// Print JSON instead of text.
    #[arg(long, global = true)]
    pub json: bool,
}

#[derive(Debug, Clone, Copy, Subcommand)]
pub enum ListCommand {
    /// Every layer `--layer` accepts, by category.
    Layers,

    /// Every preset `--preset` accepts by name, and the layers in it.
    Presets,
}

#[derive(Debug, Serialize)]
struct ListedLayer {
    id: String,
    category: String,
    default: bool,
    requires: Vec<String>,
}

impl ListedLayer {
    fn new(entry: &CatalogEntry) -> Self {
        return ListedLayer {
            id: entry.manifest.qualified_id().to_string(),
            category: entry.manifest.category.to_string(),
            default: entry.manifest.default,
            requires: entry.manifest.requires.clone(),
        };
    }
}

pub fn run_list(args: &ListArgs) -> Result<()> {
    return run_list_to(args, &mut io::stdout());
}

/// The same command, writing where the caller says, so a test can read it.
pub fn run_list_to(args: &ListArgs, out: &mut impl Write) -> Result<()> {
    return match args.command {
        ListCommand::Layers => list_layers(args.json, out),
        ListCommand::Presets => list_presets(args.json, out),
    };
}

fn list_layers(json: bool, out: &mut impl Write) -> Result<()> {
    let catalog = Catalog::embedded()?;
    if json {
        let layers: Vec<ListedLayer> = catalog.entries().map(ListedLayer::new).collect();
        writeln!(out, "{}", serde_json::to_string_pretty(&layers)?)?;
        return Ok(());
    }

    for category in ALL_CATEGORIES {
        writeln!(out, "{}", category)?;
        for entry in catalog.by_category(category) {
            let note = if entry.manifest.default {
                "  (default)"
            } else {
                ""
            };
            writeln!(out, "  {}{}", entry.manifest.qualified_id(), note)?;
        }
        writeln!(out)?;
    }
    writeln!(out, "Use one with `culm new <PROJECT> --layer <ID>`.")?;
    return Ok(());
}

fn list_presets(json: bool, out: &mut impl Write) -> Result<()> {
    let presets = preset::all()?;
    if json {
        writeln!(out, "{}", serde_json::to_string_pretty(&presets)?)?;
        return Ok(());
    }

    for preset in &presets {
        writeln!(out, "{}", preset.name)?;
        writeln!(out, "  {}", preset.description)?;
        writeln!(out, "  {}\n", preset.layers.join(", "))?;
    }
    writeln!(out, "Use one with `culm new <PROJECT> --preset <NAME>`.")?;
    return Ok(());
}
