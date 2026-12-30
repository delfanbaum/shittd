//! Brings tasks over from the single JSON file that versions before 0.4 used.

use std::{fs, path::Path};

use anyhow::{bail, Context, Result};
use jiff::{civil::Date, Timestamp};
use serde::Deserialize;

use crate::{store::Store, task::Task};

/// Every older format: the first had no project or dates.
#[derive(Debug, Deserialize)]
struct OldTask {
    id: u64,
    name: String,
    project: Option<String>,
    due_date: Option<Date>,
    invalid_date: Option<Date>,
    complete: bool,
}

/// Reads the old tasks as new ones without IDs, each with its old number.
pub fn read_old(path: &Path) -> Result<Vec<(u64, Task)>> {
    let text =
        fs::read_to_string(path).with_context(|| format!("can't read {}", path.display()))?;
    // A first run that failed could leave an empty object behind
    if text.trim() == "{}" {
        return Ok(Vec::new());
    }
    let old: Vec<OldTask> = serde_json::from_str(&text)
        .with_context(|| format!("{} isn't a shittd task list", path.display()))?;
    let now = Timestamp::now();
    Ok(old
        .into_iter()
        .map(|old| {
            let task = Task {
                id: String::new(),
                // Older versions let you add one without a name
                name: if old.name.trim().is_empty() {
                    "(no name)".to_string()
                } else {
                    old.name
                },
                project: old.project,
                due_date: old.due_date,
                invalid_date: old.invalid_date,
                complete: old.complete,
                created: now,
            };
            (old.id, task)
        })
        .collect())
}

/// Stops if there are tasks already, so migrating twice can't make two of everything.
pub fn check_empty(store: &Store) -> Result<()> {
    for loaded in [store.load()?, store.load_archive()?] {
        if !loaded.tasks.is_empty() || !loaded.problems.is_empty() {
            bail!(
                "{} already has tasks in it, so nothing was migrated",
                store.dir.display()
            );
        }
    }
    Ok(())
}

/// Saves the old tasks, all or none. The old file is left as it was.
pub fn migrate(store: &Store, old: Vec<(u64, Task)>) -> Result<Vec<(u64, Task)>> {
    store.format()?;
    let lock = store.lock()?;
    check_empty(store)?;
    let (numbers, tasks): (Vec<_>, Vec<_>) = old.into_iter().unzip();
    let tasks = store.insert(&lock, tasks)?;
    Ok(numbers.into_iter().zip(tasks).collect())
}
