use std::collections::BTreeSet;

use super::ops::{replay, Op};
use super::path::{join, usable, Place, Step};
use super::variant::Names;
use super::{same, Project};

/// The operations that lead from one state of a project to another, item by item.
pub fn diff(old: &Project, new: &Project) -> Vec<Op> {
    let (old_names, new_names) = (Names::of(&old.script).unwrap_or_default(), Names::of(&new.script).unwrap_or_default());
    let mut found = Found::default();
    for root in ["script", "template"] {
        let places = (Place::root(old, &old_names, root), Place::root(new, &new_names, root));
        if let (Some(old_root), Some(new_root)) = places {
            found.compare(old, &old_root, &new_root);
        }
    }
    let ops = [found.removed, found.changed, found.inserted].concat();
    let mut result = old.clone();
    if replay(&mut result, &ops, |_| false, None).is_ok() && same(&result.script, &new.script) && same(&result.template, &new.template) {
        return ops;
    }
    // Some states have no such description, for example ones with an id used twice.
    let whole = [("script", &old.script, &new.script), ("template", &old.template, &new.template)];
    let changed = whole.into_iter().filter(|(_, old, new)| !same(old, new));
    changed.map(|(root, _, new)| Op::Set { path: root.into(), value: new.clone() }).collect()
}

/// An element can move to another parent, so it is taken out everywhere before anything is put in.
#[derive(Default)]
struct Found {
    removed: Vec<Op>,
    changed: Vec<Op>,
    inserted: Vec<Op>,
}

impl Found {
    fn compare(&mut self, project: &Project, old: &Place, new: &Place) {
        if same(old.value, new.value) {
            return;
        }
        if old.level.holds_items() {
            if let (Some(old_ids), Some(new_ids)) = (ids(old), ids(new)) {
                return self.compare_items(project, old, new, &old_ids, &new_ids);
            }
        }
        if let (Some(old_keys), Some(new_keys)) = (keys(old), keys(new)) {
            let is_alike = old.is_choice() == new.is_choice() && old.is_extra() == new.is_extra() && old.id() == new.id();
            let is_plain_extra = !old.is_extra() || old_keys.iter().chain(&new_keys).all(|key| key == "after" || key == "element");
            if is_alike && is_plain_extra {
                return self.compare_keys(project, old, new, &old_keys, &new_keys);
            }
        }
        let path = match (old.steps.last(), old.parent(project)) {
            (Some(Step::Key(key)), Some(parent)) if old.steps.len() > 1 => join(&parent.path, key),
            _ => old.path.clone(),
        };
        self.changed.push(Op::Set { path, value: new.value.clone() });
    }

    fn compare_keys(&mut self, project: &Project, old: &Place, new: &Place, old_keys: &[String], new_keys: &[String]) {
        let (gone, kept): (Vec<&String>, Vec<&String>) = old_keys.iter().partition(|key| !new_keys.contains(key));
        self.removed.extend(gone.into_iter().map(|key| Op::Remove { path: join(&old.path, key) }));
        for key in &kept {
            if let (Some(old), Some(new)) = (old.key(key), new.key(key)) {
                self.compare(project, &old, &new);
            }
        }
        let mut order: Vec<String> = kept.into_iter().cloned().collect();
        for key in new_keys.iter().filter(|key| !old_keys.contains(key)) {
            let value = new.value[key.as_str()].clone();
            self.changed.push(Op::Set { path: join(&old.path, key), value });
            order.push(key.clone());
        }
        let moves = moves(&order, new_keys).into_iter();
        self.changed.extend(moves.map(|(key, before)| Op::Move { path: join(&old.path, &key), before }));
    }

    fn compare_items(&mut self, project: &Project, old: &Place, new: &Place, old_ids: &[String], new_ids: &[String]) {
        let (old_items, new_items) = (old.inside(), new.inside());
        let mut kept = Vec::new();
        for (item, id) in old_items.iter().zip(old_ids) {
            match new_ids.iter().position(|new| new == id) {
                Some(i) => {
                    kept.push(id.clone());
                    self.compare(project, item, &new_items[i]);
                }
                None => self.removed.push(Op::Remove { path: item.path.clone() }),
            }
        }
        let target: Vec<String> = new_ids.iter().filter(|id| kept.contains(id)).cloned().collect();
        for (id, before) in moves(&kept, &target) {
            let item = old_ids.iter().position(|old| *old == id).map(|i| old_items[i].path.clone());
            self.changed.extend(item.map(|path| Op::Move { path, before }));
        }
        for (i, _) in new_ids.iter().enumerate().rev().filter(|(_, id)| !kept.contains(id)) {
            let value = new_items[i].value.clone();
            self.inserted.push(Op::Insert { path: old.path.clone(), value, before: new_ids.get(i + 1).cloned() });
        }
    }
}

/// The ids of a list whose items can all be told apart by them.
fn ids(list: &Place) -> Option<Vec<String>> {
    list.value.as_array()?;
    let ids: Option<Vec<String>> = list.inside().iter().map(|item| item.id().filter(|id| usable(id)).map(String::from)).collect();
    ids.filter(|ids| ids.iter().collect::<BTreeSet<_>>().len() == ids.len())
}

fn keys(object: &Place) -> Option<Vec<String>> {
    let keys: Vec<String> = object.value.as_object()?.keys().cloned().collect();
    // A whole object goes at once if a path could not name what is in it.
    keys.iter().all(|key| usable(key)).then_some(keys)
}

/// Few moves from one order to another of the same names: the longest run that is in order already stays.
fn moves(now: &[String], target: &[String]) -> Vec<(String, Option<String>)> {
    let position: Vec<usize> = target.iter().filter_map(|id| now.iter().position(|other| other == id)).collect();
    // For each name, the length of the best run that starts there, and the next name in it.
    let mut runs: Vec<(usize, Option<usize>)> = vec![(1, None); position.len()];
    for i in (0..position.len()).rev() {
        let next = (i + 1..position.len()).filter(|j| position[*j] > position[i]).max_by_key(|j| runs[*j].0);
        runs[i] = next.map_or((1, None), |j| (runs[j].0 + 1, Some(j)));
    }
    let mut staying = vec![false; position.len()];
    let mut at = (0..runs.len()).max_by_key(|i| runs[*i].0);
    while let Some(i) = at {
        staying[i] = true;
        at = runs[i].1;
    }
    let moving = (0..position.len()).rev().filter(|i| !staying[*i]);
    moving.map(|i| (target[i].clone(), target.get(i + 1).cloned())).collect()
}
