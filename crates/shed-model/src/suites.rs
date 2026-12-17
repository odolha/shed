//! Suites: named lists of benches that work together. Switching to a suite
//! closes the running benches outside it and opens its own; a bench may be
//! in several. Benches are named (so closed ones count), and renaming or
//! deleting a bench changes its suites with it. The keeper owns them
//! (`suites.toml` in Shed's data folder) and carries them in the tree.

use serde::{Deserialize, Serialize};

use crate::{Bench, Shed};

/// A named list of benches, in the order they are pinned and listed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suite {
    pub name: String,
    #[serde(default)]
    pub benches: Vec<String>,
}

impl Suite {
    pub fn has(&self, bench: &str) -> bool {
        self.benches.iter().any(|b| b == bench)
    }
}

/// A change to the suites.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SuiteEdit {
    /// A new suite, last, with these benches.
    New { name: String, benches: Vec<String> },
    Rename { name: String, to: String },
    Delete { name: String },
    /// Puts a suite at this place among the suites.
    Move { name: String, index: usize },
    /// Adds benches at the end (one already in keeps its place).
    Add { name: String, benches: Vec<String> },
    Remove { name: String, benches: Vec<String> },
    /// The suite's benches, all of them, in this order.
    SetBenches { name: String, benches: Vec<String> },
}

/// The suite named `name`.
pub fn find<'a>(suites: &'a [Suite], name: &str) -> Option<&'a Suite> {
    suites.iter().find(|s| s.name == name)
}

/// The suites `bench` is in, in their order.
pub fn of_bench<'a>(suites: &'a [Suite], bench: &'a str) -> impl Iterator<Item = &'a Suite> + 'a {
    suites.iter().filter(move |s| s.has(bench))
}

/// Applies `edit`; `current` (the suite switched to) follows a rename and
/// is cleared with a delete. The answer says what changed, for `Done`.
pub fn apply(suites: &mut Vec<Suite>, current: &mut Option<String>, edit: SuiteEdit) -> Result<String, String> {
    let at = |suites: &[Suite], name: &str| suites.iter().position(|s| s.name == name).ok_or_else(|| format!("no suite named {name:?}"));
    let fresh = |suites: &[Suite], name: &str| -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a suite needs a name".into());
        }
        if suites.iter().any(|s| s.name == name) {
            return Err(format!("a suite named {name:?} is there already"));
        }
        Ok(name.to_string())
    };
    Ok(match edit {
        SuiteEdit::New { name, benches } => {
            let name = fresh(suites, &name)?;
            let mut suite = Suite { name: name.clone(), benches: Vec::new() };
            add(&mut suite, benches);
            suites.push(suite);
            format!("made the suite {name}")
        }
        SuiteEdit::Rename { name, to } => {
            let i = at(suites, &name)?;
            if to.trim() == name {
                return Ok(format!("{name} kept its name"));
            }
            let to = fresh(suites, &to)?;
            suites[i].name = to.clone();
            if current.as_deref() == Some(name.as_str()) {
                *current = Some(to.clone());
            }
            format!("renamed the suite {name} to {to}")
        }
        SuiteEdit::Delete { name } => {
            let i = at(suites, &name)?;
            suites.remove(i);
            if current.as_deref() == Some(name.as_str()) {
                *current = None;
            }
            format!("deleted the suite {name}")
        }
        SuiteEdit::Move { name, index } => {
            let i = at(suites, &name)?;
            let suite = suites.remove(i);
            suites.insert(index.min(suites.len()), suite);
            format!("moved the suite {name}")
        }
        SuiteEdit::Add { name, benches } => {
            let i = at(suites, &name)?;
            let added = add(&mut suites[i], benches);
            format!("added {added} bench{} to {name}", plural(added))
        }
        SuiteEdit::Remove { name, benches } => {
            let i = at(suites, &name)?;
            let before = suites[i].benches.len();
            suites[i].benches.retain(|b| !benches.contains(b));
            let removed = before - suites[i].benches.len();
            format!("took {removed} bench{} out of {name}", plural(removed))
        }
        SuiteEdit::SetBenches { name, benches } => {
            let i = at(suites, &name)?;
            suites[i].benches.clear();
            add(&mut suites[i], benches);
            format!("arranged the suite {name}")
        }
    })
}

/// Adds benches at the end, each once; how many were new.
fn add(suite: &mut Suite, benches: Vec<String>) -> usize {
    let mut added = 0;
    for b in benches {
        let b = b.trim().to_string();
        if !b.is_empty() && !suite.has(&b) {
            suite.benches.push(b);
            added += 1;
        }
    }
    added
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "es" }
}

/// A bench was renamed: its suites say the new name. Whether any did.
pub fn rename_bench(suites: &mut [Suite], old: &str, new: &str) -> bool {
    if old == new {
        return false;
    }
    let mut changed = false;
    for suite in suites.iter_mut() {
        if suite.has(new) {
            // (Cannot happen while names are unique; never list one twice.)
            let before = suite.benches.len();
            suite.benches.retain(|b| b != old);
            changed |= suite.benches.len() != before;
            continue;
        }
        for b in suite.benches.iter_mut().filter(|b| *b == old) {
            *b = new.to_string();
            changed = true;
        }
    }
    changed
}

/// A bench was deleted: no suite lists it any more. Whether any did.
pub fn drop_bench(suites: &mut [Suite], name: &str) -> bool {
    let mut changed = false;
    for suite in suites.iter_mut() {
        let before = suite.benches.len();
        suite.benches.retain(|b| b != name);
        changed |= suite.benches.len() != before;
    }
    changed
}

impl Shed {
    /// The suite switched to last, if it is still there.
    pub fn current_suite(&self) -> Option<&Suite> {
        find(&self.suites, self.suite.as_deref()?)
    }

    /// The running benches switching to `suite` closes: those outside it
    /// (not already closing). `None` (all benches) closes none.
    pub fn closed_by_switch(&self, suite: Option<&Suite>) -> Vec<&Bench> {
        let Some(suite) = suite else { return Vec::new() };
        self.benches.iter().filter(|b| !b.closing && !suite.has(&b.name)).collect()
    }
}

/// "a", "a and b", "a, b and c".
pub fn names_list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(suites: &[Suite]) -> Vec<(&str, Vec<&str>)> {
        suites.iter().map(|s| (s.name.as_str(), s.benches.iter().map(String::as_str).collect())).collect()
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn suites_are_made_renamed_moved_and_deleted() {
        let (mut suites, mut current) = (Vec::new(), None);
        apply(&mut suites, &mut current, SuiteEdit::New { name: " work ".into(), benches: strings(&["api", "web", "api"]) }).unwrap();
        apply(&mut suites, &mut current, SuiteEdit::New { name: "home".into(), benches: Vec::new() }).unwrap();
        assert!(apply(&mut suites, &mut current, SuiteEdit::New { name: "work".into(), benches: Vec::new() }).is_err(), "names are unique");
        assert!(apply(&mut suites, &mut current, SuiteEdit::New { name: "  ".into(), benches: Vec::new() }).is_err());
        assert_eq!(names(&suites), [("work", vec!["api", "web"]), ("home", vec![])]);

        current = Some("work".into());
        apply(&mut suites, &mut current, SuiteEdit::Rename { name: "work".into(), to: "job".into() }).unwrap();
        assert_eq!(current.as_deref(), Some("job"), "the current suite follows its name");
        assert!(apply(&mut suites, &mut current, SuiteEdit::Rename { name: "job".into(), to: "home".into() }).is_err());
        apply(&mut suites, &mut current, SuiteEdit::Move { name: "home".into(), index: 0 }).unwrap();
        assert_eq!(names(&suites)[0].0, "home");
        apply(&mut suites, &mut current, SuiteEdit::Add { name: "home".into(), benches: strings(&["web", "notes"]) }).unwrap();
        apply(&mut suites, &mut current, SuiteEdit::Remove { name: "job".into(), benches: strings(&["api"]) }).unwrap();
        apply(&mut suites, &mut current, SuiteEdit::SetBenches { name: "home".into(), benches: strings(&["notes", "web"]) }).unwrap();
        assert_eq!(names(&suites), [("home", vec!["notes", "web"]), ("job", vec!["web"])]);
        assert_eq!(of_bench(&suites, "web").map(|s| s.name.as_str()).collect::<Vec<_>>(), ["home", "job"]);

        apply(&mut suites, &mut current, SuiteEdit::Delete { name: "job".into() }).unwrap();
        assert_eq!(current, None, "deleting the current suite leaves none current");
        assert!(apply(&mut suites, &mut current, SuiteEdit::Delete { name: "job".into() }).is_err());
    }

    #[test]
    fn renamed_and_deleted_benches_follow() {
        let mut suites = vec![
            Suite { name: "a".into(), benches: strings(&["api", "web"]) },
            Suite { name: "b".into(), benches: strings(&["web"]) },
            Suite { name: "c".into(), benches: strings(&["db"]) },
        ];
        assert!(rename_bench(&mut suites, "web", "site"));
        assert!(!rename_bench(&mut suites, "nothing", "else"));
        assert!(!rename_bench(&mut suites, "api", "api"), "the same name changes nothing");
        assert_eq!(names(&suites), [("a", vec!["api", "site"]), ("b", vec!["site"]), ("c", vec!["db"])]);
        assert!(drop_bench(&mut suites, "site"));
        assert_eq!(names(&suites), [("a", vec!["api"]), ("b", vec![]), ("c", vec!["db"])]);
        assert!(!drop_bench(&mut suites, "site"));
    }

    #[test]
    fn lists_read_as_sentences() {
        assert_eq!(names_list(&[]), "");
        assert_eq!(names_list(&["a"]), "a");
        assert_eq!(names_list(&["a", "b"]), "a and b");
        assert_eq!(names_list(&["a", "b", "c"]), "a, b and c");
    }
}
