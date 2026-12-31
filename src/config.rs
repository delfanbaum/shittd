//! The config file. It's optional: without one, tasks go in `~/.shittd` and there's no git.

use std::{
    env, fs, io,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

use anyhow::{bail, Context, Result};
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct Config {
    pub tasks_dir: PathBuf,
    /// Whether `clean` archives finished tasks instead of deleting them
    pub preserve_history: bool,
    /// Warn about days with more tasks than this
    pub task_load_warning: Option<NonZeroUsize>,
    /// Only set by people who sync with git
    pub sync: Option<SyncConfig>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SyncConfig {
    pub remote: String,
    pub branch: String,
}

impl Default for SyncConfig {
    fn default() -> Self {
        SyncConfig {
            remote: "origin".to_string(),
            branch: "main".to_string(),
        }
    }
}

/// The file as written. A misspelled setting is an error: ignoring one could put tasks in the
/// wrong place.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ConfigFile {
    tasks_dir: Option<String>,
    preserve_history: bool,
    task_load_warning: Option<NonZeroUsize>,
    sync: Option<SyncConfig>,
}

fn home() -> Result<PathBuf> {
    env::home_dir()
        // The standard library doesn't look for one under WASI
        .or_else(|| env::var_os("HOME").map(PathBuf::from))
        .filter(|home| !home.as_os_str().is_empty())
        .context("can't find your home folder")
}

/// `$SHITTD_CONFIG`, or else `shittd/config.toml` in `$XDG_CONFIG_HOME` or `~/.config`.
pub fn config_path() -> Result<PathBuf> {
    let var = |name| env::var_os(name).filter(|value| !value.is_empty());
    if let Some(path) = var("SHITTD_CONFIG") {
        return Ok(path.into());
    }
    let base = match var("XDG_CONFIG_HOME") {
        Some(base) => base.into(),
        None => home()?.join(".config"),
    };
    Ok(base.join("shittd").join("config.toml"))
}

/// Where versions before 0.4 kept everything.
pub fn legacy_path() -> Result<PathBuf> {
    Ok(home()?.join(".shittd.json"))
}

/// Where tasks go when there's no `tasks_dir`.
pub fn default_tasks_dir() -> Result<PathBuf> {
    Ok(home()?.join(".shittd"))
}

impl Config {
    pub fn load() -> Result<Config> {
        let path = config_path()?;
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            // A file asked for by name should be there
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    && env::var_os("SHITTD_CONFIG").is_none() =>
            {
                String::new()
            }
            Err(e) => return Err(e).with_context(|| format!("can't read {}", path.display())),
        };
        Self::parse(&text, &home()?).with_context(|| format!("in {}", path.display()))
    }

    fn parse(text: &str, home: &Path) -> Result<Config> {
        let file: ConfigFile = toml::from_str(text)?;
        let tasks_dir = match file.tasks_dir.as_deref() {
            None => home.join(".shittd"),
            Some(dir) => match dir.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None => PathBuf::from(dir),
            },
        };
        if !tasks_dir.is_absolute() {
            bail!("`tasks_dir` must be a full path, or start with `~/`");
        }
        if let Some(sync) = &file.sync {
            for (name, value) in [("remote", &sync.remote), ("branch", &sync.branch)] {
                // git would read a leading dash as an option
                if value.is_empty() || value.starts_with('-') {
                    bail!("`{name}` in `[sync]` isn't a valid name");
                }
            }
        }
        Ok(Config {
            tasks_dir,
            preserve_history: file.preserve_history,
            task_load_warning: file.task_load_warning,
            sync: file.sync,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Config> {
        Config::parse(text, Path::new("/home/me"))
    }

    #[test]
    fn an_empty_config_is_the_default() {
        let config = parse("").unwrap();
        assert_eq!(config.tasks_dir, Path::new("/home/me/.shittd"));
        assert!(!config.preserve_history);
        assert!(config.task_load_warning.is_none());
        assert!(config.sync.is_none());
    }

    #[test]
    fn reads_every_setting() {
        let config = parse(
            "tasks_dir = \"~/repo/tasks\"\npreserve_history = true\ntask_load_warning = 5\n[sync]\nbranch = \"trunk\"\n",
        )
        .unwrap();
        assert_eq!(config.tasks_dir, Path::new("/home/me/repo/tasks"));
        assert!(config.preserve_history);
        assert_eq!(config.task_load_warning, NonZeroUsize::new(5));
        let sync = config.sync.unwrap();
        assert_eq!(
            (sync.remote.as_str(), sync.branch.as_str()),
            ("origin", "trunk")
        );
    }

    #[test]
    fn rejects_mistakes() {
        assert!(parse("task_dir = \"/x\"").is_err());
        assert!(parse("tasks_dir = \"relative\"").is_err());
        assert!(parse("task_load_warning = 0").is_err());
        assert!(parse("[sync]\nremote = \"--upload-pack=x\"").is_err());
    }
}
