//! Which states of a project an edit may leave behind.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::check::{merged, Finding};
use super::kept::Last;
use super::ops::NAME;
use super::path::{overlap, Place};
use super::read::suggestion;
use super::refs::{Gap, Index, Kind};
use super::variant::{self, Names};
use super::Project;

/// Elements inside each other. Drawing and reading go one call deeper for each.
const DEEPEST: usize = 32;

/// The faults of a state that are a reason to refuse it.
struct Faults {
    findings: Vec<Finding>,
    /// Changes of elements that the scene does not have, with the scene. A scene may keep them when its layout changes.
    strays: Vec<(String, Finding)>,
    /// Without usable variant names nobody can tell which values are choices.
    names_known: bool,
}

/// Refuses an edit that adds a fault, or that leaves a broken film alone instead of repairing it.
/// Taking an edit back may also bring back a change of an element that the scene no longer has.
pub fn check(before: &Project, after: &Project, touched: &[String], is_undo: bool) -> Result<(), Vec<Finding>> {
    let (old, new) = (faults(before), faults(after));
    let was_broken = !old.findings.is_empty();
    let names = Names::of(&after.script).unwrap_or_default();
    let touches = |path: &str| touched.iter().any(|touched| overlap(&plain(touched, &names), &plain(path, &names)));

    let mut known = count(&old.findings);
    let mut added: Vec<Finding> = Vec::new();
    for finding in &new.findings {
        let left = known.entry(key(finding)).or_default();
        if *left > 0 {
            *left -= 1;
            continue;
        }
        // One fault can hide others, which nobody added.
        let was_seen = finding.code == "unknown-reference" && old.names_known;
        let is_caused = places(finding).iter().any(|path| touches(path)) || finding.code == "duplicate-id" && repeats(finding, touched);
        if !was_broken || was_seen || is_caused {
            added.push(finding.clone());
        }
    }
    for (scene, stray) in &new.strays {
        let home = format!("script/scenes/{scene}");
        let is_renamed = touched.contains(&format!("{home}{NAME}"));
        let is_same = |(from, known): &(String, Finding)| {
            let old_home = format!("script/scenes/{from}");
            let moved = known.path.strip_prefix(&old_home).map(|rest| format!("{home}{rest}"));
            known.path == stray.path || is_renamed && moved.as_ref() == Some(&stray.path)
        };
        let is_known = old.strays.iter().any(is_same);
        // A path such as `chapters/filter/label` also stops fitting when the scene `filter` gets another layout.
        let shown = stray.element.iter().flat_map(|key| key.split('/').skip(1).step_by(2));
        let is_moved = shown.chain([scene.as_str()]).any(|scene| touches(&format!("script/scenes/{scene}/layout")));
        if !is_known && !is_undo && (touches(&stray.path) || !is_moved) {
            added.push(stray.clone());
        }
    }
    if !added.is_empty() {
        return Err(merged(added));
    }
    let is_repair = new.findings.len() < old.findings.len() || old.findings.iter().flat_map(places).any(|path| touches(&path));
    if was_broken && !is_repair {
        return Err(merged(old.findings.clone()));
    }
    Ok(())
}

/// Names that lead nowhere, also in layouts that no scene uses, and changes of elements that the scene does not have.
pub fn loose_ends(project: &Project) -> (Vec<Finding>, Vec<Finding>) {
    let faults = faults(project);
    let gaps = faults.findings.iter().filter(|finding| finding.code == "unknown-reference").cloned();
    (gaps.collect(), faults.strays.iter().map(|(_, stray)| stray.clone()).collect())
}

type Key = (&'static str, String, Vec<String>);

/// What makes two faults the same one. A reference is judged for the whole film, whatever outputs are listed.
fn key(finding: &Finding) -> Key {
    let outputs = if finding.code == "unknown-reference" { Vec::new() } else { finding.outputs.clone() };
    (finding.code, finding.path.clone(), outputs)
}

fn count(findings: &[Finding]) -> BTreeMap<Key, usize> {
    let mut counts = BTreeMap::new();
    findings.iter().for_each(|finding| *counts.entry(key(finding)).or_default() += 1);
    counts
}

/// A path without the steps that choose between variants, since a finding names a value and not its variant.
fn plain(path: &str, names: &Names) -> String {
    path.split('/').filter(|step| !names.is_choice_key(step)).collect::<Vec<_>>().join("/")
}

/// Where a repair of the fault can be made.
fn places(finding: &Finding) -> Vec<String> {
    match finding.code {
        "invalid-variant" => ["languages", "cuts", "formats", "outputs"].map(|key| format!("script/{key}")).into(),
        _ => vec![finding.path.clone()],
    }
}

/// Whether an id is there twice because of the edit: a layout and a scene that uses it share their ids.
fn repeats(finding: &Finding, touched: &[String]) -> bool {
    let element = finding.element.as_ref().map(|id| format!("/elements/{id}"));
    let scene = finding.scene.as_ref().map(|id| format!("script/scenes/{id}"));
    let is_element = |path: &String| element.as_ref().is_some_and(|element| path.ends_with(element));
    touched.iter().any(|path| is_element(path) || scene.as_ref().is_some_and(|scene| overlap(path, scene)))
}

/// Asked for the state before and after every edit, and for the findings.
fn faults(project: &Project) -> Arc<Faults> {
    static KEPT: Last<Faults> = Last::new(4);
    KEPT.get(project, project.revision(), || (found(project), Some(Vec::new())))
}

fn found(project: &Project) -> Faults {
    let names = Names::of(&project.script);
    let names_known = names.is_ok();
    let names = names.unwrap_or_default();
    let mut found = Faults { findings: Vec::new(), strays: Vec::new(), names_known };
    let outputs = variant::outputs(&project.script).unwrap_or_else(|e| {
        found.findings.push(Finding::error("invalid-variant", "script", format!("script: {e:#}"), None));
        Vec::new()
    });

    for root in ["script", "template"] {
        let Some(root) = Place::root(project, &names, root) else { continue };
        let holders = ["scenes", "layouts"].into_iter().filter_map(|key| root.key(key));
        let own = if root.path == "script" { vec![root.clone()] } else { Vec::new() };
        for holder in own.into_iter().chain(holders.flat_map(|holders| {
            if holders.value.is_array() || holders.is_choice() {
                holders.items()
            } else {
                holders.inside()
            }
        })) {
            for list in holder.variants().iter().filter_map(|holder| holder.key("elements")) {
                let nesting = list.nesting();
                if nesting > DEEPEST {
                    let message = format!("{}: elements are nested {nesting} deep, more than the {DEEPEST} allowed", list.path);
                    let fix = "take elements out of their groups".to_string();
                    found.findings.push(Finding::error("invalid-value", &list.touch, message, Some(fix)));
                }
            }
        }
    }
    let all: Vec<Finding> = outputs.iter().filter_map(|output| project.typed(output).err()).flatten().collect();
    // Texts are translated and variants written one after the other, so a value that is still missing is no reason.
    found.findings.extend(all.into_iter().filter(|f| !["no-value", "ambiguous-value"].contains(&f.code)));
    with_references(found, project, &names, &outputs)
}

fn with_references(mut found: Faults, project: &Project, names: &Names, outputs: &[variant::Output]) -> Faults {
    let index = Index::of(project, names);
    for (gap, known) in index.gaps() {
        // A scene may get its fields, cues and clips later than the layout that uses them.
        let is_from_layout = gap.path.starts_with("template/");
        if matches!(gap.kind, Kind::Cue | Kind::Field) || gap.kind == Kind::Clip && is_from_layout {
            continue;
        }
        let scene = index.scenes.iter().find(|scene| gap.path.starts_with(&format!("script/scenes/{}/", scene.id)));
        let concerned = outputs.iter().filter(|o| scene.is_none_or(|scene| o.includes(scene.only.iter().map(String::as_str))));
        let mut finding = reference(&gap, &known);
        finding.outputs = concerned.map(|o| o.name.clone()).collect();
        if gap.is_override {
            finding.element = Some(gap.name);
            found.strays.push((gap.home, finding));
        } else {
            found.findings.push(finding);
        }
    }
    found
}

fn reference(gap: &Gap, known: &[String]) -> Finding {
    let what = gap.kind.name();
    let (hint, fix) = match known.is_empty() {
        true => (String::new(), format!("add the {what} first")),
        false => suggestion(&gap.name, known.iter().map(String::as_str)),
    };
    let home = if gap.home.is_empty() { String::new() } else { format!(" in \"{}\"", gap.home) };
    let message = format!("{}: there is no {what} \"{}\"{home}{hint}", gap.path, gap.name);
    Finding::error("unknown-reference", &gap.path, message, Some(fix))
}
