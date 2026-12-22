// === The interactive wizard

/* Deliberately last, per docs/CONTEXT.md: flags have to work anyway, and a
 * tool whose only entry point is prompts cannot be scripted. This module
 * never becomes a second way to scaffold - it only builds the same
 * `Vec<LayerId>` a `--layer` list would, then hands off to the ordinary path
 * in `cli::new`, which is what keeps the merge engine, validation, and
 * install logic from needing to know a human was involved.
 *
 * Order follows docs/DESIGN.md section 2.4, minus the project name step:
 * that is still a required positional argument, so by the time this runs it
 * is already known. Toolchain is asked only under `tooling-only`, the one
 * shape where nothing else implies it (decision 4); every other shape never
 * asks, the same as a flag-driven run never names a toolchain directly. Data
 * follows backend, and offers only the data layers whose toolchain an app
 * already chosen brings: `sqlx` beside a Rust service, `prisma` and
 * `drizzle` beside a Node one. Nothing chosen offers nothing, and the screen
 * is skipped. */

pub(crate) mod draft;
pub(crate) mod modal;
mod picker;
pub(crate) mod review;
mod screen;
pub(crate) mod splash;
pub(crate) mod start;

use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;

use crate::layer::{Cardinality, Catalog, CatalogEntry, Category, Shape, shape_of};
use crate::merge::LayerId;

use draft::Draft;
use modal::Button;
use picker::Picked;
pub(crate) use screen::Screen;

/// Every question, in the order it is asked. A step the selection gives no choice in is skipped.
const STEPS: [Category; 9] = [
    Category::Shape,
    Category::Frontend,
    Category::Backend,
    Category::Data,
    Category::Toolchain,
    Category::Quality,
    Category::Infra,
    Category::Editor,
    Category::Runner,
];

/// How a wizard session ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Every screen was answered.
    Chosen {
        /// The qualified layer ids chosen.
        layers: Vec<String>,
        /// The default layers that were unticked, which would otherwise come back as defaults.
        without: Vec<String>,
        /// The screens whose answer differed from their default, for telemetry.
        changed: Vec<String>,
    },
    /// Back was pressed on the first question.
    Back,
    /// The user quit on the screen for this category.
    /// Named so telemetry can say where people give up, never what they had picked.
    Cancelled(Category),
}

/// Plays the intro, then runs the wizard on a screen of its own, for the project at `root`.
/// Quitting saves the answers, and is an error when they cannot be saved.
pub fn run(catalog: &Catalog, root: &Path) -> Result<Outcome> {
    let mut screen = Screen::open(false);
    splash::play(&mut screen)?;
    let mut draft = resume(&mut screen, root, Draft::default())?;
    loop {
        let outcome = choose(&mut screen, catalog, &mut draft)?;
        match &outcome {
            Outcome::Back => continue,
            Outcome::Cancelled(_) => draft.save(root)?,
            /* A convenience here, not a promise: the run carries on either way. */
            Outcome::Chosen { .. } => drop(draft.save(root)),
        }
        return Ok(outcome);
    }
}

/// Offers the answers saved for `root`, if there are any.
/// `current` is what to carry on with otherwise.
pub(crate) fn resume(screen: &mut Screen, root: &Path, current: Draft) -> Result<Draft> {
    let Some(saved) = Draft::load(root) else {
        return Ok(current);
    };
    let buttons = [
        Button {
            label: "Continue where you left off",
            key: 'c',
        },
        Button {
            label: "Start over",
            key: 's',
        },
    ];
    let text = [format!("You have saved answers for {}.", root.display())];
    let answer = modal::ask(screen, "Welcome back", &text, &buttons, &mut |_, _| {})?;
    return Ok(if answer == 0 { saved } else { current });
}

/// Asks every question from the one `draft` is open on, keeping `draft` up to date.
/// Nothing is scaffolded here, so leaving at any point costs nothing.
pub(crate) fn choose(screen: &mut Screen, catalog: &Catalog, draft: &mut Draft) -> Result<Outcome> {
    /* A saved draft can come from an older culm whose layers have since gone. */
    for ids in draft.answers.values_mut() {
        ids.retain(|id| catalog.get(&LayerId::new(id)).is_some());
    }
    draft.step = draft.step.min(STEPS.len() - 1);
    if chosen_shape(catalog, draft).is_none() {
        draft.step = 0;
    }

    let mut forward = true;
    while let Some(&category) = STEPS.get(draft.step) {
        let key = category.to_string();
        let Some(question) = question_for(catalog, draft, category) else {
            draft.answers.remove(&key);
            /* The first step is always a question, so this never passes it. */
            draft.step = if forward {
                draft.step + 1
            } else {
                draft.step.saturating_sub(1)
            };
            continue;
        };

        let start = draft.answers.get(&key).unwrap_or(&question.default);
        match question.ask(screen, start)? {
            Picked::Chosen(ids) => {
                let unanswered = question.kind == Kind::AtLeastOne && ids.is_empty();
                draft.answers.insert(key, ids);
                if !unanswered {
                    draft.step += 1;
                }
                forward = true;
            }
            Picked::Back(ids) => {
                draft.answers.insert(key, ids);
                if draft.step == 0 {
                    return Ok(Outcome::Back);
                }
                draft.step -= 1;
                forward = false;
            }
            Picked::Quit(ids) => {
                draft.answers.insert(key, ids);
                return Ok(Outcome::Cancelled(category));
            }
        }
    }
    return Ok(collect(catalog, draft));
}

/// Turns a full set of answers into a selection.
fn collect(catalog: &Catalog, draft: &Draft) -> Outcome {
    let mut layers: Vec<String> = Vec::new();
    let mut without: Vec<String> = Vec::new();
    let mut changed: Vec<String> = Vec::new();
    for category in STEPS {
        let Some(question) = question_for(catalog, draft, category) else {
            continue;
        };
        let picked = draft
            .answers
            .get(&category.to_string())
            .cloned()
            .unwrap_or_default();
        note_change(&mut changed, category, &picked, &question.default);
        if matches!(question.kind, Kind::Many | Kind::AtLeastOne) {
            let unticked = question.default.iter().filter(|id| !picked.contains(id));
            without.extend(unticked.cloned());
        }
        layers.extend(picked);
    }
    return Outcome::Chosen {
        layers,
        without,
        changed,
    };
}

// == Questions

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    One,
    Optional,
    Many,
    AtLeastOne,
}

/// One screen: what it offers, and what it starts on when nothing was answered yet.
#[derive(Debug)]
struct Question {
    title: String,
    noun: &'static str,
    kind: Kind,
    options: Vec<String>,
    default: Vec<String>,
}

impl Question {
    /// Asks it, starting on `start`. Ids no longer on offer are ignored.
    fn ask(&self, screen: &mut Screen, start: &[String]) -> Result<Picked<Vec<String>>> {
        if matches!(self.kind, Kind::Many | Kind::AtLeastOne) {
            let checked: Vec<bool> = self.options.iter().map(|id| start.contains(id)).collect();
            let picked = picker::pick_multi(screen, &self.title, &self.options, &checked)?;
            return Ok(picked.map(|indices| {
                indices
                    .into_iter()
                    .map(|index| self.options[index].clone())
                    .collect()
            }));
        }

        let mut labels = self.options.clone();
        if self.kind == Kind::Optional {
            labels.insert(0, format!("(no {})", self.noun));
        }
        let at = labels.iter().position(|id| start.contains(id)).unwrap_or(0);
        let picked = picker::pick_single(screen, &self.title, &labels, at)?;
        return Ok(picked.map(|index| {
            if self.kind == Kind::Optional && index == 0 {
                Vec::new()
            } else {
                vec![labels[index].clone()]
            }
        }));
    }
}

/// The question for one step, or `None` when the answers so far leave nothing to choose.
fn question_for(catalog: &Catalog, draft: &Draft, category: Category) -> Option<Question> {
    if category == Category::Shape {
        return Some(Question {
            title: "Shape".to_owned(),
            noun: "shape",
            kind: Kind::One,
            options: offered(catalog, category, &|_| true),
            default: single_default(catalog, category),
        });
    }

    let shape = chosen_shape(catalog, draft)?;
    /* Everywhere else the apps imply their toolchain (decision 4). */
    if category == Category::Toolchain && shape != Shape::ToolingOnly {
        return None;
    }
    let kind = match category.cardinality(shape) {
        Cardinality::None => return None,
        Cardinality::ExactlyOne => Kind::One,
        Cardinality::ZeroOrOne => Kind::Optional,
        Cardinality::OneOrMore => Kind::AtLeastOne,
        Cardinality::ZeroOrMore => Kind::Many,
    };

    let toolchains = implied_toolchains(catalog, &app_layers(draft));
    let fits = |entry: &CatalogEntry| category != Category::Data || data_fits(entry, &toolchains);
    let options = offered(catalog, category, &fits);
    /* A screen with nothing to choose is only a keypress to get past. */
    if options.is_empty() {
        return None;
    }

    let noun = noun_of(category);
    let hint = match kind {
        Kind::One => "",
        Kind::Optional => ", optional",
        Kind::Many => ", any number",
        Kind::AtLeastOne => ", at least one",
    };
    let default = if kind == Kind::One {
        single_default(catalog, category)
    } else {
        screen_default(catalog, category, shape, &fits)
    };
    return Some(Question {
        title: format!("{} ({}{})", category, noun, hint),
        noun,
        kind,
        options,
        default,
    });
}

fn noun_of(category: Category) -> &'static str {
    return match category {
        Category::Base => "base layer",
        Category::Shape => "shape",
        Category::Frontend | Category::Backend => "app",
        Category::Data => "database",
        Category::Toolchain => "toolchain",
        Category::Quality => "quality tool",
        Category::Runner => "runner",
        Category::Infra => "infra layer",
        Category::Editor => "editor",
    };
}

/// The qualified ids one category offers, sorted.
fn offered(
    catalog: &Catalog,
    category: Category,
    offer: &dyn Fn(&CatalogEntry) -> bool,
) -> Vec<String> {
    let mut ids: Vec<String> = catalog
        .by_category(category)
        .filter(|entry| offer(entry))
        .map(|entry| entry.manifest.qualified_id().to_string())
        .collect();
    ids.sort();
    return ids;
}

/// Derived through the same `shape_of` the flag-driven path uses, rather than by parsing the id.
fn chosen_shape(catalog: &Catalog, draft: &Draft) -> Option<Shape> {
    let id = draft.answers.get(&Category::Shape.to_string())?.first()?;
    let entry = catalog.get(&LayerId::new(id))?;
    return shape_of(std::iter::once(&entry.manifest)).ok();
}

fn app_layers(draft: &Draft) -> Vec<String> {
    return [Category::Frontend, Category::Backend]
        .iter()
        .filter_map(|category| draft.answers.get(&category.to_string()))
        .flatten()
        .cloned()
        .collect();
}

/// What a single-select screen starts on: the entry marked default, else the first, as the pickers do.
fn single_default(catalog: &Catalog, category: Category) -> Vec<String> {
    let mut ids: Vec<(String, bool)> = catalog
        .by_category(category)
        .map(|entry| {
            (
                entry.manifest.qualified_id().to_string(),
                entry.manifest.default,
            )
        })
        .collect();
    ids.sort();
    let chosen = ids
        .iter()
        .find(|(_, default)| *default)
        .or_else(|| ids.first())
        .map(|(id, _)| id.clone());
    return chosen.into_iter().collect();
}

/// What a `pick_category` screen starts on, mirroring it: nothing for an
/// optional single choice, the default-marked entries for a checklist.
fn screen_default(
    catalog: &Catalog,
    category: Category,
    shape: Shape,
    offer: &dyn Fn(&CatalogEntry) -> bool,
) -> Vec<String> {
    match category.cardinality(shape) {
        Cardinality::None | Cardinality::ZeroOrOne => return Vec::new(),
        Cardinality::ExactlyOne | Cardinality::OneOrMore | Cardinality::ZeroOrMore => {}
    }
    let mut ids: Vec<String> = catalog
        .by_category(category)
        .filter(|entry| offer(entry) && entry.manifest.default)
        .map(|entry| entry.manifest.qualified_id().to_string())
        .collect();
    ids.sort();
    return ids;
}

/// Records `category` as changed when the answer is not the screen's default, compared as sets.
fn note_change(
    changed: &mut Vec<String>,
    category: Category,
    picked: &[String],
    default: &[String],
) {
    let mut picked = picked.to_vec();
    picked.sort();
    if picked != default {
        changed.push(category.to_string());
    }
}

/// Every toolchain the layers chosen so far require, as qualified ids.
fn implied_toolchains(catalog: &Catalog, chosen: &[String]) -> HashSet<String> {
    let mut toolchains = HashSet::new();
    for id in chosen {
        let Some(entry) = catalog.get(&LayerId::new(id)) else {
            continue;
        };
        for required in &entry.manifest.requires {
            if required.starts_with("toolchain/") {
                toolchains.insert(required.clone());
            }
        }
    }
    return toolchains;
}

/// Whether a data layer belongs beside the apps already chosen.
/// Only its toolchain requirements count: a data layer that also needs a quality layer, such as `eslint`, is still offered, and validation names that layer if it is later unticked.
fn data_fits(entry: &CatalogEntry, toolchains: &HashSet<String>) -> bool {
    return entry
        .manifest
        .requires
        .iter()
        .filter(|required| required.starts_with("toolchain/"))
        .all(|required| toolchains.contains(required));
}

// === Tests

#[cfg(test)]
mod tests {
    use super::*;

    fn offered_data(chosen: &[&str]) -> Vec<String> {
        let catalog = Catalog::embedded().unwrap();
        let chosen: Vec<String> = chosen.iter().map(|s| (*s).to_owned()).collect();
        let toolchains = implied_toolchains(&catalog, &chosen);
        let mut offered: Vec<String> = catalog
            .by_category(Category::Data)
            .filter(|entry| data_fits(entry, &toolchains))
            .map(|entry| entry.manifest.qualified_id().to_string())
            .collect();
        offered.sort();
        return offered;
    }

    #[test]
    fn a_rust_service_is_offered_sqlx_only() {
        assert_eq!(
            offered_data(&["shape/single-app", "backend/axum"]),
            vec!["data/sqlx"]
        );
    }

    #[test]
    fn a_node_app_is_offered_the_node_orms_only() {
        assert_eq!(
            offered_data(&["shape/single-app", "frontend/nuxt"]),
            vec!["data/drizzle", "data/prisma"]
        );
    }

    #[test]
    fn a_polyglot_monorepo_is_offered_all_three() {
        assert_eq!(
            offered_data(&["shape/monorepo", "frontend/nuxt", "backend/axum"]),
            vec!["data/drizzle", "data/prisma", "data/sqlx"]
        );
    }

    #[test]
    fn keeping_every_default_changes_nothing() {
        let catalog = Catalog::embedded().unwrap();
        let mut changed = Vec::new();
        let quality = screen_default(&catalog, Category::Quality, Shape::SingleApp, &|_| true);
        note_change(&mut changed, Category::Quality, &quality, &quality);
        let runner = single_default(&catalog, Category::Runner);
        note_change(&mut changed, Category::Runner, &runner, &runner);
        assert!(changed.is_empty());
    }

    #[test]
    fn a_different_answer_names_only_its_screen() {
        let catalog = Catalog::embedded().unwrap();
        let mut changed = Vec::new();
        let default = single_default(&catalog, Category::Runner);
        note_change(
            &mut changed,
            Category::Runner,
            &["runner/nx".to_owned()],
            &default,
        );
        assert_eq!(changed, vec!["runner"]);
    }

    #[test]
    fn an_optional_single_choice_defaults_to_nothing() {
        let catalog = Catalog::embedded().unwrap();
        let default = screen_default(&catalog, Category::Backend, Shape::SingleApp, &|_| true);
        assert!(default.is_empty());
    }

    fn answered(answers: &[(&str, &[&str])]) -> Draft {
        let answers = answers
            .iter()
            .map(|(category, ids)| {
                let ids = ids.iter().map(|id| (*id).to_owned()).collect();
                ((*category).to_owned(), ids)
            })
            .collect();
        return Draft { step: 0, answers };
    }

    #[test]
    fn an_unticked_default_is_opted_out_of() {
        let catalog = Catalog::embedded().unwrap();
        let draft = answered(&[
            ("shape", &["shape/single-app"]),
            ("backend", &["backend/axum"]),
            ("quality", &["quality/clippy", "quality/rustfmt"]),
            ("runner", &["runner/none"]),
        ]);
        let Outcome::Chosen {
            layers, without, ..
        } = collect(&catalog, &draft)
        else {
            panic!("a full draft is a selection");
        };
        assert!(without.contains(&"quality/eslint".to_owned()));
        assert!(!without.contains(&"quality/clippy".to_owned()));

        let ids = |raw: &[String]| raw.iter().map(LayerId::new).collect::<Vec<_>>();
        let entries = crate::layer::resolve(&catalog, &ids(&layers), &ids(&without)).unwrap();
        assert!(entries.iter().all(|entry| entry.manifest.id != "eslint"));
    }

    #[test]
    fn a_toolchain_is_asked_for_only_where_nothing_implies_it() {
        let catalog = Catalog::embedded().unwrap();
        let app = answered(&[("shape", &["shape/single-app"])]);
        assert!(question_for(&catalog, &app, Category::Toolchain).is_none());
        let tooling = answered(&[("shape", &["shape/tooling-only"])]);
        let question = question_for(&catalog, &tooling, Category::Toolchain).unwrap();
        assert_eq!(question.kind, Kind::AtLeastOne);
        assert!(question_for(&catalog, &tooling, Category::Frontend).is_none());
    }

    #[test]
    fn no_app_means_no_database_screen() {
        assert!(offered_data(&["shape/single-app"]).is_empty());
    }
}
