//! Syncs the tasks folder with a git remote, using the installed `git` so existing keys and logins
//! work.
//!
//! Only shittd's own files are committed. A merge that conflicts is undone, and nothing is ever
//! force-pushed.

use std::{
    ffi::OsStr,
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

use anyhow::{anyhow, bail, Context, Result};

use crate::{
    check::task_problems,
    config::{config_path, Config, SyncConfig},
    store::{
        atomic_write, quoted, Problem, Store, ARCHIVE_DIR, FORMAT_FILE, LOCK_FILE, TEMP_PREFIX,
    },
    task::Task,
};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Synced {
    /// Files committed here
    pub committed: usize,
    /// Commits that came from the remote
    pub received: usize,
    /// Commits that went to the remote
    pub sent: usize,
}

impl std::fmt::Display for Synced {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.received == 0 && self.sent == 0 {
            write!(f, "Already up to date")
        } else {
            write!(f, "Synced: {} in, {} out", self.received, self.sent)
        }
    }
}

pub(crate) struct Git<'a> {
    pub dir: &'a Path,
}

impl Git<'_> {
    fn command<S: AsRef<OsStr>>(&self, args: &[S]) -> Command {
        let mut command = Command::new("git");
        command.arg("-C").arg(self.dir).args(args);
        // Set when run from a git hook, and they'd point at the wrong repository
        for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"] {
            command.env_remove(name);
        }
        command
    }

    fn output<S: AsRef<OsStr>>(&self, args: &[S]) -> Result<Output> {
        self.command(args)
            .output()
            .context("can't run git. Is it installed?")
    }

    /// What git printed, or `None` if it failed.
    pub fn ask(&self, args: &[&str]) -> Result<Option<String>> {
        let output = self.output(args)?;
        Ok(output.status.success().then(|| {
            String::from_utf8_lossy(&output.stdout)
                .trim_end()
                .to_string()
        }))
    }

    fn run(&self, args: &[&str]) -> Result<String> {
        let output = self.output(args)?;
        if !output.status.success() {
            return Err(failure(args[0], &output));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Runs git on exactly these files, which are relative to the top of the repository.
    fn run_on(&self, args: &[&str], files: &[String]) -> Result<()> {
        let mut args = args.to_vec();
        args.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        let mut child = self
            .command(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("can't run git. Is it installed?")?;
        let list: String = files
            .iter()
            .map(|file| format!(":(top,literal){file}\0"))
            .collect();
        // If git stops early, its own message says more than a broken pipe would
        let _ = child
            .stdin
            .take()
            .expect("stdin is piped")
            .write_all(list.as_bytes());
        let output = child.wait_with_output()?;
        if !output.status.success() {
            return Err(failure(args[0], &output));
        }
        Ok(())
    }
}

fn failure(command: &str, output: &Output) -> anyhow::Error {
    let mut said = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if said.is_empty() {
        said = String::from_utf8_lossy(&output.stdout).trim().to_string();
    }
    anyhow!("git {command} failed:\n{said}")
}

/// What stops the tasks folder from being synced, if anything does.
pub fn setup_problem(dir: &Path, sync: &SyncConfig) -> Result<Option<String>> {
    if !dir.exists() {
        return Ok(Some(format!("{} doesn't exist yet", dir.display())));
    }
    let git = Git { dir };
    if git.ask(&["rev-parse", "--is-inside-work-tree"])?.as_deref() != Some("true") {
        return Ok(Some(format!(
            "{} isn't in a git repository. Set `tasks_dir` to a folder in one",
            dir.display()
        )));
    }
    for (state, name) in [
        ("MERGE_HEAD", "merge"),
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
    ] {
        let path = git.run(&["rev-parse", "--git-path", state])?;
        if dir.join(path.trim_end()).exists() {
            return Ok(Some(format!(
                "a {name} is half done in {}. Finish it, or undo it with `git {name} --abort`",
                dir.display()
            )));
        }
    }
    let branch = git.ask(&["symbolic-ref", "--short", "HEAD"])?;
    if branch.as_deref() != Some(sync.branch.as_str()) {
        return Ok(Some(format!(
            "the repository is on {}, but the config says to sync `{}`",
            branch.map_or("no branch".to_string(), |b| format!("`{b}`")),
            sync.branch
        )));
    }
    if git.ask(&["remote", "get-url", &sync.remote])?.is_none() {
        return Ok(Some(format!(
            "the repository has no remote called `{}`",
            sync.remote
        )));
    }
    Ok(None)
}

/// Task files that git is told to ignore, and so would never be sent.
pub fn ignored(dir: &Path) -> Result<Vec<Problem>> {
    let archive = format!(":(glob){ARCHIVE_DIR}/*.toml");
    let files = Git { dir }.run(&[
        "ls-files",
        "--others",
        "--ignored",
        "--exclude-standard",
        "-z",
        "--",
        ":(glob)*.toml",
        &archive,
        FORMAT_FILE,
    ])?;
    let files = files.split('\0').filter(|file| !file.is_empty());
    Ok(files
        .map(|file| Problem {
            path: dir.join(file),
            message: "is ignored by git, so it can't be synced. `git check-ignore -v` on it says \
                      which rule to change"
                .to_string(),
        })
        .collect())
}

pub fn sync(config: &Config) -> Result<Synced> {
    let Some(sync) = &config.sync else {
        bail!(
            "syncing isn't set up. Put your tasks in a git repository, then add this to {}:\n\n\
             tasks_dir = \"~/path/to/repo/tasks\"\n\n[sync]\nremote = \"origin\"\nbranch = \"main\"",
            config_path()?.display()
        );
    };
    let store = Store::open(config)?;
    if let Some(problem) = setup_problem(&store.dir, sync)? {
        bail!("{problem}");
    }
    let git = Git { dir: &store.dir };
    let tracking = format!("refs/remotes/{}/{}", sync.remote, sync.branch);
    let mut synced = Synced::default();

    {
        let _lock = store.lock()?;
        stop_on(ignored(&store.dir)?, "so nothing was synced")?;
        stop_on_problems(&store, "so nothing was synced")?;
        synced.committed = commit(&store, &git)?;
    }

    // Pruned, or a branch that's gone from the remote would seem to be up to date
    git.run(&["fetch", "--prune", &sync.remote])
        .context("can't reach the remote. Your changes are committed here, so sync again later")?;

    // A remote that's still empty has nothing to merge
    let has_remote_branch = |git: &Git| -> Result<bool> {
        Ok(git
            .ask(&["rev-parse", "--verify", "--quiet", &tracking])?
            .is_some())
    };
    let has_commits = git
        .ask(&["rev-parse", "--verify", "--quiet", "HEAD"])?
        .is_some();
    if has_remote_branch(&git)? {
        synced.received = if has_commits {
            count(&git, &format!("HEAD..{tracking}"))?
        } else {
            count(&git, &tracking)?
        };
        if synced.received > 0 {
            let _lock = store.lock()?;
            merge(&store, &git, &tracking)?;
            stop_on_problems(&store, "so the merged tasks weren't sent")?;
        }
        synced.sent = count(&git, &format!("{tracking}..HEAD"))?;
    } else if has_commits {
        synced.sent = count(&git, "HEAD")?;
    }

    if synced.sent > 0 {
        let to = format!("HEAD:refs/heads/{}", sync.branch);
        git.run(&["push", &sync.remote, &to])
            .context("can't send your changes. They're committed here, so sync again")?;
    }
    Ok(synced)
}

fn stop_on_problems(store: &Store, so: &str) -> Result<()> {
    store.format()?;
    stop_on(task_problems(store)?, so)
}

fn stop_on(problems: Vec<Problem>, so: &str) -> Result<()> {
    if problems.is_empty() {
        return Ok(());
    }
    let list: Vec<String> = problems.iter().map(|p| format!("- {p}")).collect();
    bail!("some tasks need fixing, {so}:\n{}", list.join("\n"))
}

fn count(git: &Git, range: &str) -> Result<usize> {
    let count = git.run(&["rev-list", "--count", range, "--"])?;
    count.trim().parse().context("git gave an odd answer")
}

/// Commits shittd's own files, and nothing else that's changed or staged in the repository.
fn commit(store: &Store, git: &Git) -> Result<usize> {
    let ignore = store.dir.join(".gitignore");
    let ours = format!("{LOCK_FILE}\n{TEMP_PREFIX}*\n");
    if !ignore.exists() {
        atomic_write(&ignore, ours.as_bytes())
            .with_context(|| format!("can't write {}", ignore.display()))?;
    }
    // If it says anything else, someone has written in it, and it's theirs to commit
    let is_ours = fs::read_to_string(&ignore).is_ok_and(|text| text == ours);
    let archive = format!(":(glob){ARCHIVE_DIR}/*.toml");
    let mut args = vec![
        "status",
        "--porcelain",
        "-z",
        "--no-renames",
        "--untracked-files=all",
        "--",
        ":(glob)*.toml",
        &archive,
        FORMAT_FILE,
    ];
    if is_ours {
        args.push(".gitignore");
    }
    let status = git.run(&args)?;
    // Each entry is two status letters, a space and the path
    let files: Vec<String> = status
        .split('\0')
        .filter_map(|entry| entry.get(3..))
        .map(str::to_string)
        .collect();
    if !files.is_empty() {
        git.run_on(&["add", "--all"], &files)?;
        git.run_on(&["commit", "--quiet", "-m", "Sync tasks"], &files)?;
    }
    Ok(files.len())
}

/// Merges the remote's changes, or puts everything back and says which tasks conflict.
fn merge(store: &Store, git: &Git, tracking: &str) -> Result<()> {
    let args = [
        "merge",
        "--ff",
        "--no-edit",
        "--quiet",
        // Task files look alike, so git could take one deleted and one added for a rename, and
        // put an edit in the wrong task
        "-X",
        "no-renames",
        tracking,
    ];
    let output = git.output(&args)?;
    if output.status.success() {
        return Ok(());
    }
    let conflicts = git.run(&["diff", "--name-only", "--diff-filter=U", "-z"])?;
    let conflicts: Vec<&str> = conflicts.split('\0').filter(|f| !f.is_empty()).collect();
    if git
        .ask(&["rev-parse", "--verify", "--quiet", "MERGE_HEAD"])?
        .is_some()
    {
        git.run(&["merge", "--abort"])
            .context("a merge conflicted and couldn't be undone")?;
    }
    if conflicts.is_empty() {
        return Err(failure("merge", &output));
    }
    let top = git.run(&["rev-parse", "--show-toplevel"])?;
    let top = Path::new(top.trim_end_matches('\n'));
    let (mut edited, mut clashes) = (Vec::new(), Vec::new());
    for file in conflicts {
        let sides = ["HEAD", tracking].map(|side| task_at(git, side, file));
        match sides {
            // Made separately, so they only happen to have the same ID
            [Some(here), Some(there)] if here.created != there.created => {
                let path = top.join(file);
                let to = path.with_file_name(format!("{}.toml", store.unused_id()?));
                clashes.push(format!(
                    "- {}: \"{}\" here, and \"{}\" on the remote\n  mv {} {}",
                    id_of(file),
                    here.name,
                    there.name,
                    quoted(&path),
                    quoted(&to)
                ));
            }
            [Some(here), Some(there)] if here.name != there.name => edited.push(format!(
                "- {}: {} (\"{}\" on the remote)",
                id_of(file),
                here.name,
                there.name
            )),
            [Some(task), _] | [_, Some(task)] => {
                edited.push(format!("- {}: {}", id_of(file), task.name))
            }
            _ => edited.push(format!("- {file}")),
        }
    }
    let mut said = vec!["nothing was merged, and your tasks are as you left them.".to_string()];
    if !clashes.is_empty() {
        said.push(format!(
            "These are different tasks that got the same ID by chance. To keep both, give yours a \
             new one by running the command under it:\n{}",
            clashes.join("\n")
        ));
    }
    if !edited.is_empty() {
        said.push(format!(
            "These changed both here and on the remote:\n{}\n\
             To sort it out, run this and edit the files git names:\n  \
             cd {} && git merge -X no-renames {}\n\
             Then `git add` them and `git commit`.",
            edited.join("\n"),
            quoted(&store.dir),
            tracking.trim_start_matches("refs/remotes/")
        ));
    }
    said.push("After that, run `shittd sync` again.".to_string());
    bail!("{}", said.join("\n\n"))
}

/// The task in this file on one side of a merge, if it's there and can be read.
fn task_at(git: &Git, side: &str, file: &str) -> Option<Task> {
    let text = git.ask(&["show", &format!("{side}:{file}")]).ok()??;
    toml::from_str(&text).ok()
}

fn id_of(file: &str) -> String {
    let stem = Path::new(file).file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}
