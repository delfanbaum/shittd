//! Looks for problems without changing anything.

use std::fs;

use anyhow::Result;

use crate::{
    config::Config,
    store::{Problem, Store, ARCHIVE_DIR},
    sync::{ignored, setup_problem},
};

/// Everything wrong with the tasks folder and, if it's set up, syncing.
pub fn check(config: &Config) -> Result<Vec<Problem>> {
    let store = Store::open(config)?;
    let mut problems = Vec::new();
    let dir_problem = |message: &str| Problem {
        path: store.dir.clone(),
        message: message.to_string(),
    };
    match fs::metadata(&store.dir) {
        Ok(meta) if !meta.is_dir() => {
            return Ok(vec![dir_problem("should be a folder, but it's a file")]);
        }
        // WASI has no file permissions, so everything looks read-only
        Ok(meta) if !cfg!(target_family = "wasm") && meta.permissions().readonly() => {
            problems.push(dir_problem("can't be written to. Check its permissions"));
        }
        _ => {}
    }
    problems.extend(task_problems(&store)?);
    if let Some(sync) = &config.sync {
        if let Some(message) = setup_problem(&store.dir, sync)? {
            problems.push(Problem {
                path: "sync".into(),
                message,
            });
        } else {
            problems.extend(ignored(&store.dir)?);
        }
    }
    Ok(problems)
}

/// Files that aren't valid tasks, and IDs used twice.
pub fn task_problems(store: &Store) -> Result<Vec<Problem>> {
    let current = store.load()?;
    let archive = store.load_archive()?;
    let mut problems = current.problems;
    problems.extend(archive.problems);
    for task in &archive.tasks {
        if current.tasks.iter().any(|t| t.id == task.id) {
            let file = format!("{}.toml", task.id);
            problems.push(Problem {
                path: store.dir.join(ARCHIVE_DIR).join(&file),
                message: format!("has the same ID as a current task. Remove or rename one {file}"),
            });
        }
    }
    Ok(problems)
}
