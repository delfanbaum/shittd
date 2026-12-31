//! Tasks on disk: a folder with one small TOML file per task, so git can merge separate changes.
//!
//! Every change takes the lock, reads the files again, and replaces each one atomically. Reading
//! never writes anything.

use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use anyhow::{bail, Context, Result};
use jiff::{civil::Date, Timestamp, ToSpan};

use crate::{
    config::{default_tasks_dir, legacy_path, Config},
    dates::{task_in_timeframe, Timeframe},
    migrate::Record,
    task::{is_valid_id, order_tasks, random_id, task_in_project, Task},
};

/// Where `clean` puts finished tasks when `preserve_history` is on
pub const ARCHIVE_DIR: &str = "done";
/// Says that a folder holds tasks, and in which format
pub const FORMAT_FILE: &str = ".shittd-format";
const FORMAT: u32 = 1;
pub const LOCK_FILE: &str = ".shittd.lock";
pub const TEMP_PREFIX: &str = ".shittd-tmp-";

pub enum TaskFilter {
    Time(Timeframe),
    Project(String),
    Completed(bool),
}

/// A file that couldn't be used, and why.
#[derive(Debug, Clone)]
pub struct Problem {
    pub path: PathBuf,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.message)
    }
}

/// The tasks that could be read, in order, and the files that couldn't.
#[derive(Debug, Default)]
pub struct Loaded {
    pub tasks: Vec<Task>,
    pub problems: Vec<Problem>,
}

impl Loaded {
    pub fn filter(&self, filters: &[TaskFilter]) -> Vec<Task> {
        self.tasks
            .iter()
            .filter(|task| {
                filters.iter().all(|filter| match filter {
                    TaskFilter::Time(timeframe) => task_in_timeframe(task, *timeframe),
                    TaskFilter::Project(project) => task_in_project(task, project),
                    TaskFilter::Completed(complete) => task.complete == *complete,
                })
            })
            .cloned()
            .collect()
    }
}

/// Held while changing tasks. The OS lets go of it if the process dies.
pub struct StoreLock {
    _file: File,
}

pub struct Store {
    pub dir: PathBuf,
    preserve_history: bool,
}

impl Store {
    /// The configured tasks, unless there are others that would be left behind: ones that haven't
    /// been migrated, or in the default folder when this one is new.
    pub fn open(config: &Config) -> Result<Store> {
        let store = Store::at(config);
        let new = store.format()?.is_none();
        let old = legacy_path()?;
        if old.exists() {
            match Record::read(&old)? {
                Some(record) if record.done => {}
                Some(_) => bail!(
                    "moving your tasks from {} was interrupted. Run `shittd migrate` again to \
                     start it over.",
                    old.display()
                ),
                None if new => bail!(
                    "your tasks are still in {}, and this version keeps them in {}.\n\
                     Run `shittd migrate` to move them over, or `shittd migrate --dry-run` to see \
                     what it would do.\nTo start afresh instead, rename the old file.",
                    old.display(),
                    store.dir.display()
                ),
                None => bail!(
                    "there are older tasks in {} that aren't in {} yet.\n\
                     Run `shittd migrate --add` to add them to the ones there.\nTo leave them out \
                     instead, rename the old file.",
                    old.display(),
                    store.dir.display()
                ),
            }
        }
        if new {
            store.stop_if_stranding()?;
        }
        Ok(store)
    }

    /// Stops if this folder is new and there are tasks in the default one, as they'd seem to vanish.
    pub fn stop_if_stranding(&self) -> Result<()> {
        let default = Store::in_dir(default_tasks_dir()?);
        if default.dir == self.dir
            || self.format()?.is_some()
            || !default.dir.join(FORMAT_FILE).exists()
            || default.used_ids()?.is_empty()
        {
            return Ok(());
        }
        let (from, to) = (quoted(&default.dir), quoted(&self.dir));
        bail!(
            "your tasks are in {}, but `tasks_dir` is now {}.\nTo move them there, run:\n  \
             mkdir -p {to} && mv -n {from}/* {from}/{FORMAT_FILE} {to}/\n\
             To start a separate list there instead, run:\n  \
             mkdir -p {to} && echo {FORMAT} > {to}/{FORMAT_FILE}",
            default.dir.display(),
            self.dir.display()
        );
    }

    /// The configured tasks folder, without looking for older tasks.
    pub fn at(config: &Config) -> Store {
        Store {
            dir: config.tasks_dir.clone(),
            preserve_history: config.preserve_history,
        }
    }

    pub fn in_dir(dir: PathBuf) -> Store {
        Store {
            dir,
            preserve_history: false,
        }
    }

    /// The format of the folder, or `None` if no tasks have been saved in it yet.
    pub fn format(&self) -> Result<Option<u32>> {
        let path = self.dir.join(FORMAT_FILE);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("can't read {}", path.display())),
        };
        match text.trim().parse() {
            Ok(FORMAT) => Ok(Some(FORMAT)),
            Ok(other) if other > FORMAT => bail!(
                "{} was written by a newer version of shittd. Update this one to use it",
                self.dir.display()
            ),
            _ => bail!("{} should contain just `{FORMAT}`", path.display()),
        }
    }

    pub fn lock(&self) -> Result<StoreLock> {
        fs::create_dir_all(&self.dir)
            .with_context(|| format!("can't create {}", self.dir.display()))?;
        let path = self.dir.join(LOCK_FILE);
        let context = || format!("can't lock {}", path.display());
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .with_context(context)?;
        match file.lock() {
            // WASI has no file locks, so writes there go ahead without one.
            Err(e) if cfg!(target_family = "wasm") && e.kind() == io::ErrorKind::Unsupported => {}
            locked => locked.with_context(context)?,
        }
        Ok(StoreLock { _file: file })
    }

    pub fn load(&self) -> Result<Loaded> {
        load_dir(&self.dir)
    }

    pub fn load_archive(&self) -> Result<Loaded> {
        load_dir(&self.dir.join(ARCHIVE_DIR))
    }

    /// Adds tasks, and returns them with their new IDs.
    pub fn add(
        &self,
        names: &[String],
        project: Option<String>,
        due_date: Option<Date>,
    ) -> Result<Vec<Task>> {
        let now = Timestamp::now();
        let tasks = names
            .iter()
            .map(|name| Task {
                id: String::new(),
                name: name.clone(),
                project: project.clone(),
                due_date,
                invalid_date: None, // TODO
                complete: false,
                created: now,
            })
            .collect();
        let lock = self.lock()?;
        self.insert(&lock, tasks, |_| Ok(()))
    }

    /// Saves new tasks, all or none, giving each an ID and keeping their order. `before` sees them
    /// with their IDs just before they're saved, and can stop it.
    pub fn insert(
        &self,
        _lock: &StoreLock,
        mut tasks: Vec<Task>,
        before: impl FnOnce(&[Task]) -> Result<()>,
    ) -> Result<Vec<Task>> {
        if tasks.iter().any(|task| task.name.trim().is_empty()) {
            bail!("a task needs a name");
        }
        let mut used = self.used_ids()?;
        for (i, task) in (0i64..).zip(tasks.iter_mut()) {
            task.id = new_id(&mut used)?;
            task.created += i.microseconds();
        }
        before(&tasks)?;
        let saved = tasks.iter().try_for_each(|task| self.write(task));
        if let Err(e) = saved.and_then(|()| self.mark_format()) {
            // The IDs are new, so these can only be the ones just written
            for task in &tasks {
                let _ = fs::remove_file(self.path(&task.id));
            }
            return Err(e);
        }
        Ok(tasks)
    }

    /// Removes the files of these tasks, if they're there.
    pub fn remove(&self, _lock: &StoreLock, ids: &[String]) -> Result<()> {
        for id in ids.iter().filter(|id| is_valid_id(id)) {
            let path = self.path(id);
            match fs::remove_file(&path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    return Err(e).with_context(|| format!("can't remove {}", path.display()));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// An ID that no task here has.
    pub fn unused_id(&self) -> Result<String> {
        new_id(&mut self.used_ids()?)
    }

    /// Changes the tasks with these IDs. If any of them can't be found, nothing is changed.
    pub fn change(&self, ids: &[String], mut change: impl FnMut(&mut Task)) -> Result<Vec<Task>> {
        let _lock = self.lock()?;
        let loaded = self.load()?;
        let mut chosen: Vec<Task> = Vec::new();
        for id in ids {
            let id = id.to_lowercase();
            if chosen.iter().any(|task| task.id == id) {
                continue;
            }
            match loaded.tasks.iter().find(|task| task.id == id) {
                Some(task) => chosen.push(task.clone()),
                None => match loaded.problems.iter().find(|p| p.path == self.path(&id)) {
                    Some(problem) => bail!("can't change {id}. {problem}"),
                    None => bail!("there's no task `{id}`, so nothing was changed"),
                },
            }
        }
        let before = chosen.clone();
        chosen.iter_mut().for_each(&mut change);
        if chosen.iter().any(|task| task.name.trim().is_empty()) {
            bail!("a task needs a name");
        }
        for (task, before) in chosen.iter().zip(&before) {
            if task != before {
                self.write(task)?;
            }
        }
        Ok(chosen)
    }

    /// Deletes finished tasks, or archives them if `preserve_history` is on.
    pub fn clean(&self) -> Result<Vec<Task>> {
        let _lock = self.lock()?;
        let finished = self.load()?.filter(&[TaskFilter::Completed(true)]);
        let archive = self.dir.join(ARCHIVE_DIR);
        if self.preserve_history && !finished.is_empty() {
            fs::create_dir_all(&archive)
                .with_context(|| format!("can't create {}", archive.display()))?;
        }
        for task in &finished {
            let from = self.path(&task.id);
            if self.preserve_history {
                let to = archive.join(file_name(&task.id));
                if to.exists() {
                    bail!(
                        "{} is there already, so {} wasn't moved",
                        to.display(),
                        task.id
                    );
                }
                fs::rename(&from, &to)
            } else {
                fs::remove_file(&from)
            }
            .with_context(|| format!("can't clean up {}", from.display()))?;
        }
        Ok(finished)
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(file_name(id))
    }

    fn write(&self, task: &Task) -> Result<()> {
        let path = self.path(&task.id);
        let text = toml::to_string(task).context("can't save the task")?;
        atomic_write(&path, text.as_bytes())
            .with_context(|| format!("can't write {}", path.display()))
    }

    fn mark_format(&self) -> Result<()> {
        let path = self.dir.join(FORMAT_FILE);
        if path.exists() {
            return Ok(());
        }
        atomic_write(&path, format!("{FORMAT}\n").as_bytes())
            .with_context(|| format!("can't write {}", path.display()))
    }

    /// The IDs of current and archived tasks, including files that can't be read.
    fn used_ids(&self) -> Result<HashSet<String>> {
        let mut used = HashSet::new();
        for dir in [self.dir.clone(), self.dir.join(ARCHIVE_DIR)] {
            used.extend(task_files(&dir)?.iter().filter_map(|path| stem(path)));
        }
        Ok(used)
    }
}

/// A path to paste into a shell.
pub fn quoted(path: &Path) -> String {
    let path = path.display().to_string();
    let plain = |c: char| c.is_alphanumeric() || "/._-+".contains(c);
    if path.chars().all(plain) {
        path
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

fn file_name(id: &str) -> String {
    format!("{id}.toml")
}

fn stem(path: &Path) -> Option<String> {
    Some(path.file_stem()?.to_string_lossy().into_owned())
}

fn new_id(used: &mut HashSet<String>) -> Result<String> {
    for _ in 0..10_000 {
        let id = random_id();
        if used.insert(id.clone()) {
            return Ok(id);
        }
    }
    bail!("nearly every task ID is taken; clear out some old tasks first")
}

/// The `.toml` files in a folder, by name. A folder that isn't there has none.
fn task_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let context = || format!("can't read {}", dir.display());
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(context),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.with_context(context)?.path();
        let hidden = path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with('.'));
        if !hidden && path.extension().is_some_and(|ext| ext == "toml") {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn load_dir(dir: &Path) -> Result<Loaded> {
    let mut loaded = Loaded::default();
    for path in task_files(dir)? {
        match read_task(&path) {
            Ok(task) => loaded.tasks.push(task),
            Err(message) => loaded.problems.push(Problem { path, message }),
        }
    }
    order_tasks(&mut loaded.tasks);
    Ok(loaded)
}

fn read_task(path: &Path) -> Result<Task, String> {
    let id = stem(path).unwrap_or_default();
    if !is_valid_id(&id) {
        return Err(format!(
            "`{id}` isn't a task ID, which is three characters like `k3f`. Rename or remove the file"
        ));
    }
    let text = fs::read_to_string(path).map_err(|e| format!("can't be read: {e}"))?;
    let mut task: Task = toml::from_str(&text).map_err(|e| {
        if text.lines().any(|line| line.starts_with("<<<<<<< ")) {
            "has git conflict markers. Edit it to keep one version".to_string()
        } else {
            let line = e
                .span()
                .and_then(|span| text.get(..span.start))
                .map(|before| format!(" on line {}", before.matches('\n').count() + 1))
                .unwrap_or_default();
            format!("isn't a valid task{line}: {}", e.message().trim())
        }
    })?;
    if task.name.trim().is_empty() {
        return Err("has an empty name. Give it one, or remove the file".to_string());
    }
    task.id = id;
    Ok(task)
}

/// Writes a temporary file beside `path`, then renames it into place.
pub fn atomic_write(path: &Path, contents: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut temp = tempfile::Builder::new()
        .prefix(TEMP_PREFIX)
        .tempfile_in(dir)?;
    temp.write_all(contents)?;
    if let Ok(existing) = fs::metadata(path) {
        match temp.as_file().set_permissions(existing.permissions()) {
            // WASI has no file permissions to carry over.
            Err(e) if cfg!(target_family = "wasm") && e.kind() == io::ErrorKind::Unsupported => {}
            set => set?,
        }
    }
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    // Make the rename itself last through a crash
    if let Ok(dir) = File::open(dir) {
        let _ = dir.sync_all();
    }
    Ok(())
}
