//! Exact path comparison first. Only call a move plausible if a digest
//! appears once per complete snapshot and neither path survives the change.
use crate::manifest::{Hash, Manifest};
use std::collections::HashMap;

#[derive(Default)]
struct Candidates<'a> {
    before: usize,
    after: usize,
    left: Option<&'a str>,
    right: Option<&'a str>,
}

impl Candidates<'_> {
    fn unique(&self) -> bool {
        self.before == 1 && self.after == 1 && self.left.is_some() && self.right.is_some()
    }
    fn ambiguous(&self) -> bool {
        self.left.is_some() && self.right.is_some() && !self.unique()
    }
}

#[derive(Debug, PartialEq)]
pub enum Change<'a> {
    Changed(&'a str),
    Removed(&'a str, bool),
    Added(&'a str, bool),
    PossibleMove(&'a str, &'a str),
}

#[derive(Default)]
pub struct Diff<'a> {
    pub same: usize,
    pub changed: usize,
    pub removed: usize,
    pub added: usize,
    pub moves: usize,
    pub ambiguous_groups: usize,
    pub entries: Vec<Change<'a>>,
}

pub fn compare<'a>(before: &'a Manifest, after: &'a Manifest) -> Diff<'a> {
    let mut candidates: HashMap<Hash, Candidates<'a>> = HashMap::new();
    for (name, row) in before {
        let c = candidates.entry(row.digest).or_default();
        c.before += 1;
        if !after.contains_key(name) {
            c.left = Some(name);
        }
    }
    for (name, row) in after {
        let c = candidates.entry(row.digest).or_default();
        c.after += 1;
        if !before.contains_key(name) {
            c.right = Some(name);
        }
    }
    let mut diff = Diff {
        ambiguous_groups: candidates.values().filter(|c| c.ambiguous()).count(),
        ..Default::default()
    };
    for (name, row) in before {
        match after.get(name) {
            Some(other) if other.digest == row.digest => diff.same += 1,
            Some(_) => {
                diff.changed += 1;
                diff.entries.push(Change::Changed(name));
            }
            None => {
                let c = &candidates[&row.digest];
                if c.unique() {
                    diff.moves += 1;
                    diff.entries
                        .push(Change::PossibleMove(name, c.right.unwrap()));
                } else {
                    diff.removed += 1;
                    diff.entries.push(Change::Removed(name, c.ambiguous()));
                }
            }
        }
    }
    for (name, row) in after {
        if before.contains_key(name) {
            continue;
        }
        let c = &candidates[&row.digest];
        if !c.unique() {
            diff.added += 1;
            diff.entries.push(Change::Added(name, c.ambiguous()));
        }
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest;
    fn manifest(rows: &[(&str, char)]) -> Manifest {
        let text = rows
            .iter()
            .map(|(key, value)| format!("{}  {key}\n", value.to_string().repeat(64)))
            .collect::<String>();
        manifest::read(text.as_bytes()).unwrap()
    }
    #[test]
    fn all_five_categories() {
        let b = manifest(&[("a", '1'), ("b", '2'), ("c", '3'), ("d", '4')]);
        let a = manifest(&[("b", '3'), ("c", '3'), ("y", '4'), ("e", '5')]);
        let d = compare(&b, &a);
        assert_eq!(
            (d.same, d.changed, d.added, d.removed, d.moves),
            (1, 1, 1, 1, 1)
        );
        assert_eq!(
            d.entries,
            [
                Change::Removed("a", false),
                Change::Changed("b"),
                Change::PossibleMove("d", "y"),
                Change::Added("e", false)
            ]
        );
    }
    #[test]
    fn content_repeated_at_stable_path_prevents_guess() {
        let b = manifest(&[("a", '1'), ("stable", '1')]);
        let a = manifest(&[("b", '1'), ("stable", '1')]);
        let d = compare(&b, &a);
        assert_eq!((d.moves, d.ambiguous_groups), (0, 1));
        assert_eq!(
            d.entries,
            [Change::Removed("a", true), Change::Added("b", true)]
        );
    }
    #[test]
    fn multiple_destinations_not_assigned_heuristically() {
        let b = manifest(&[("a", '1')]);
        let a = manifest(&[("b", '1'), ("c", '1')]);
        let d = compare(&b, &a);
        assert_eq!(
            (d.added, d.removed, d.moves, d.ambiguous_groups),
            (2, 1, 0, 1)
        );
    }
    #[test]
    fn content_swap_is_two_modifications() {
        let b = manifest(&[("a", '1'), ("b", '2')]);
        let a = manifest(&[("a", '2'), ("b", '1')]);
        let d = compare(&b, &a);
        assert_eq!((d.changed, d.moves), (2, 0));
    }
    #[test]
    fn path_strings_not_traversed_or_normalized() {
        let b = manifest(&[("../none", '1'), (r"C:\not-here", '2'), ("a/b", '3')]);
        let a = manifest(&[("../none", '1'), (r"C:\not-here", '2'), (r"a\b", '3')]);
        let d = compare(&b, &a);
        assert_eq!((d.same, d.moves), (2, 1));
    }
}
