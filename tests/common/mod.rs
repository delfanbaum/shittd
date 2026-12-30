//! Runs the real binary against a temporary home directory.
#![allow(dead_code)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use shittd::task::Task;
use tempfile::{tempdir, TempDir};

pub struct Home {
    dir: TempDir,
    pub tasks_dir: PathBuf,
}

impl Home {
    pub fn new() -> Home {
        let dir = tempdir().unwrap();
        let tasks_dir = dir.path().join(".shittd");
        Home { dir, tasks_dir }
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn config(&self, text: &str) {
        let dir = self.path().join(".config/shittd");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config.toml"), text).unwrap();
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_shittd"));
        command
            .env("HOME", self.path())
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("SHITTD_CONFIG")
            .env("GIT_CONFIG_GLOBAL", self.path().join(".gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(args);
        command
    }

    pub fn try_run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    pub fn run(&self, args: &[&str]) -> String {
        let output = self.try_run(args);
        assert!(output.status.success(), "{args:?} failed: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// Runs a command that should fail cleanly, and returns its error.
    pub fn fail(&self, args: &[&str]) -> String {
        let output = self.try_run(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        String::from_utf8(output.stderr).unwrap()
    }

    pub fn tasks(&self) -> Vec<Task> {
        tasks_in(&self.tasks_dir)
    }

    pub fn task(&self, name: &str) -> Task {
        let found = self.tasks().into_iter().find(|t| t.name == name);
        found.unwrap_or_else(|| panic!("no task called {name}"))
    }

    pub fn id(&self, name: &str) -> String {
        self.task(name).id
    }
}

pub fn tasks_in(dir: &Path) -> Vec<Task> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut tasks: Vec<Task> = entries
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .map(|path| {
            let mut task: Task = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
            task.id = path.file_stem().unwrap().to_str().unwrap().to_string();
            task
        })
        .collect();
    tasks.sort_by_key(|task| task.created);
    tasks
}

pub fn due(task: &Task) -> String {
    task.due_date.unwrap().to_string()
}
