//! Brings tasks over from the single JSON file that versions before 0.4 used.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{bail, Context, Result};
use jiff::{civil::Date, Timestamp};
use serde::{Deserialize, Serialize};

use crate::{
    store::{atomic_write, Store},
    task::Task,
};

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

/// What's been done with an old file, kept beside it as `<file>.migrated`. Without it, there'd be no
/// telling whether its tasks are among those in a folder that came from another computer.
#[derive(Debug, Serialize, Deserialize)]
pub struct Record {
    pub tasks_dir: PathBuf,
    /// Written before the tasks are, so that an interrupted migration can be undone
    pub ids: Vec<String>,
    pub done: bool,
}

impl Record {
    fn path(old: &Path) -> PathBuf {
        let mut name = old.as_os_str().to_owned();
        name.push(".migrated");
        name.into()
    }

    pub fn read(old: &Path) -> Result<Option<Record>> {
        let path = Record::path(old);
        let context = || format!("can't read {}", path.display());
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(context),
        };
        toml::from_str(&text).map(Some).with_context(context)
    }

    fn write(&self, old: &Path) -> Result<()> {
        let path = Record::path(old);
        let text = toml::to_string(self).context("can't record the migration")?;
        atomic_write(&path, text.as_bytes())
            .with_context(|| format!("can't write {}", path.display()))
    }
}

/// Stops if migrating would lose track of tasks or make two of them. With `add`, there can be
/// other tasks in the folder already.
pub fn check_ready(store: &Store, file: &Path, add: bool) -> Result<()> {
    store.format()?;
    // What an interrupted attempt left will be undone
    let mut leftover = Vec::new();
    match Record::read(file)? {
        Some(record) if record.done => bail!(
            "the tasks in {} were already moved to {}, so nothing was migrated.\n\
             To do it again anyway, delete {} first",
            file.display(),
            record.tasks_dir.display(),
            Record::path(file).display()
        ),
        Some(record) if record.tasks_dir == store.dir => leftover = record.ids,
        Some(_) => {}
        None => store.stop_if_stranding()?,
    }
    if add {
        return Ok(());
    }
    for loaded in [store.load()?, store.load_archive()?] {
        let others = loaded.tasks.iter().any(|task| !leftover.contains(&task.id));
        if others || !loaded.problems.is_empty() {
            bail!(
                "{} already has tasks in it, so nothing was migrated.\n\
                 To add the old ones to them, run `shittd migrate --add`",
                store.dir.display()
            );
        }
    }
    Ok(())
}

/// Removes what an interrupted migration of `file` had written.
fn undo_interrupted(file: &Path) -> Result<()> {
    let Some(record) = Record::read(file)?.filter(|record| !record.done) else {
        return Ok(());
    };
    let store = Store::in_dir(record.tasks_dir);
    let lock = store.lock()?;
    // It may not have been interrupted, but still going until we got the lock
    match Record::read(file)? {
        Some(record) if !record.done && record.tasks_dir == store.dir => {
            store.remove(&lock, &record.ids)
        }
        _ => Ok(()),
    }
}

/// Saves the old tasks, all or none. The old file is left as it was.
pub fn migrate(
    store: &Store,
    file: &Path,
    old: Vec<(u64, Task)>,
    add: bool,
) -> Result<Vec<(u64, Task)>> {
    check_ready(store, file, add)?;
    undo_interrupted(file)?;
    let lock = store.lock()?;
    check_ready(store, file, add)?;
    let (numbers, tasks): (Vec<_>, Vec<_>) = old.into_iter().unzip();
    let mut record = Record {
        tasks_dir: store.dir.clone(),
        ids: Vec::new(),
        done: false,
    };
    let tasks = store.insert(&lock, tasks, |tasks| {
        record.ids = tasks.iter().map(|task| task.id.clone()).collect();
        record.write(file)
    })?;
    record.done = true;
    record.write(file)?;
    Ok(numbers.into_iter().zip(tasks).collect())
}
