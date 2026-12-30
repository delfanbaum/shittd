//! Two devices syncing through a bare repository.
#![cfg(unix)]
mod common;

use std::{fs, path::Path, process::Command};

use common::Home;
use tempfile::{tempdir, TempDir};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn remote() -> TempDir {
    let remote = tempdir().unwrap();
    git(remote.path(), &["init", "-q", "--bare", "-b", "main"]);
    remote
}

/// A device with the repository cloned to `~/repo`, and its tasks in `~/repo/tasks`.
fn device(remote: &Path) -> Home {
    let mut home = Home::new();
    let config = "[user]\nname = t\nemail = t@example.com\n[init]\ndefaultBranch = main\n";
    fs::write(home.path().join(".gitconfig"), config).unwrap();
    git(
        home.path(),
        &["clone", "-q", remote.to_str().unwrap(), "repo"],
    );
    git(
        &home.path().join("repo"),
        &["symbolic-ref", "HEAD", "refs/heads/main"],
    );
    if home
        .path()
        .join("repo/.git/refs/remotes/origin/main")
        .exists()
    {
        git(
            &home.path().join("repo"),
            &["reset", "-q", "--hard", "origin/main"],
        );
    }
    home.tasks_dir = home.path().join("repo/tasks");
    home.config("tasks_dir = \"~/repo/tasks\"\n[sync]\n");
    home
}

fn log(dir: &Path) -> String {
    git(dir, &["log", "--oneline", "main"])
}

/// Two devices that both have a task called "shared".
fn pair(remote: &Path) -> (Home, Home) {
    let a = device(remote);
    a.run(&["add", "shared"]);
    a.run(&["sync"]);
    let b = device(remote);
    assert_eq!(b.tasks().len(), 1);
    (a, b)
}

#[test]
fn separate_changes_reach_both_devices() {
    let remote = remote();
    let (a, b) = pair(remote.path());
    a.run(&["add", "from a"]);
    a.run(&["sync"]);
    b.run(&["add", "from b"]);
    b.run(&["finish", &b.id("shared")]);
    b.run(&["sync"]);
    a.run(&["sync"]);
    assert_eq!(a.tasks(), b.tasks());
    assert_eq!(a.tasks().len(), 3);
    assert!(a.task("shared").complete);

    let before = log(remote.path());
    assert!(a.run(&["sync"]).contains("Already up to date"));
    assert_eq!(before, log(remote.path()));
    a.run(&["check"]);
    assert_eq!(git(&a.tasks_dir, &["status", "--porcelain"]), "");
}

#[test]
fn a_conflict_is_undone_and_named() {
    let remote = remote();
    let (a, b) = pair(remote.path());
    a.run(&["push", &a.id("shared"), "-d", "2030-01-01"]);
    a.run(&["sync"]);
    b.run(&["push", &b.id("shared"), "-d", "2030-02-02"]);
    let before = log(remote.path());

    let error = b.fail(&["sync"]);
    assert!(
        error.contains(&format!("{}: shared", b.id("shared"))),
        "{error}"
    );
    assert_eq!(common::due(&b.task("shared")), "2030-02-02");
    assert_eq!(before, log(remote.path()));
    // Not left half merged
    b.run(&["check"]);
    assert_eq!(git(&b.tasks_dir, &["status", "--porcelain"]), "");
}

#[test]
fn an_edit_never_lands_in_a_similar_task() {
    let remote = remote();
    let (a, b) = pair(remote.path());
    // On one device the task goes and a near copy arrives; on the other it's edited
    a.run(&["finish", &a.id("shared")]);
    a.run(&["clean"]);
    a.run(&["add", "shared!"]);
    a.run(&["sync"]);
    b.run(&["update", &b.id("shared"), "-p", "edited"]);
    assert!(b.fail(&["sync"]).contains(": shared"));
    assert_eq!(b.task("shared").project.as_deref(), Some("edited"));
}

#[test]
fn archived_and_deleted_tasks_sync() {
    let remote = remote();
    let (a, b) = pair(remote.path());
    a.config("tasks_dir = \"~/repo/tasks\"\npreserve_history = true\n[sync]\n");
    a.run(&["finish", &a.id("shared")]);
    a.run(&["clean"]);
    a.run(&["sync"]);
    b.run(&["sync"]);
    assert!(b.tasks().is_empty());
    assert_eq!(common::tasks_in(&b.tasks_dir.join("done")).len(), 1);
}

#[test]
fn only_task_files_are_committed() {
    let remote = remote();
    let (a, _) = pair(remote.path());
    let repo = a.path().join("repo");
    fs::write(repo.join("staged.txt"), "x").unwrap();
    git(&repo, &["add", "staged.txt"]);
    fs::write(a.tasks_dir.join("notes.md"), "x").unwrap();
    a.run(&["add", "another"]);
    a.run(&["sync"]);

    let files = git(remote.path(), &["ls-tree", "-r", "--name-only", "main"]);
    assert!(
        !files.contains("staged.txt") && !files.contains("notes.md"),
        "{files}"
    );
    assert!(!files.contains(".shittd.lock"), "{files}");
    let status = git(&repo, &["status", "--porcelain"]);
    assert!(status.contains("A  staged.txt"), "{status}");
}

#[test]
fn offline_changes_are_kept_for_next_time() {
    let remote = remote();
    let (a, b) = pair(remote.path());
    let away = remote.path().with_extension("away");
    fs::rename(remote.path(), &away).unwrap();
    a.run(&["add", "offline"]);
    assert!(a.fail(&["sync"]).contains("can't reach the remote"));
    fs::rename(&away, remote.path()).unwrap();
    a.run(&["sync"]);
    b.run(&["sync"]);
    b.task("offline");
}

#[test]
fn a_broken_task_is_never_sent() {
    let remote = remote();
    let (a, _) = pair(remote.path());
    fs::write(a.tasks_dir.join("bad.toml"), "name = ").unwrap();
    let before = log(remote.path());
    assert!(a.fail(&["sync"]).contains("bad.toml"));
    assert_eq!(before, log(remote.path()));
}

#[test]
fn says_what_is_missing() {
    let home = Home::new();
    assert!(home.fail(&["sync"]).contains("[sync]"));
    home.run(&["add", "a"]);
    home.config("[sync]\n");
    assert!(home.fail(&["sync"]).contains("isn't in a git repository"));
    assert_eq!(home.try_run(&["check"]).status.code(), Some(1));

    let remote = remote();
    let (a, _) = pair(remote.path());
    git(&a.tasks_dir, &["checkout", "-q", "-b", "other"]);
    assert!(a.fail(&["sync"]).contains("`other`"));
}

#[test]
fn two_tasks_with_the_same_id_can_both_be_kept() {
    let remote = remote();
    let (a, b) = pair(remote.path());
    for (home, name) in [(&a, "file taxes"), (&b, "buy milk")] {
        home.run(&["add", name]);
        let from = home.tasks_dir.join(format!("{}.toml", home.id(name)));
        fs::rename(from, home.tasks_dir.join("abc.toml")).unwrap();
    }
    a.run(&["sync"]);
    let error = b.fail(&["sync"]);
    assert!(
        error.contains("abc: \"buy milk\" here, and \"file taxes\" on the remote"),
        "{error}"
    );
    // Doing what it says keeps both
    let command = error.lines().find(|line| line.contains("  mv ")).unwrap();
    let status = Command::new("sh").args(["-c", command]).status();
    assert!(status.unwrap().success());
    b.run(&["sync"]);
    a.run(&["sync"]);
    assert_eq!(a.id("file taxes"), "abc");
    assert_ne!(a.id("buy milk"), "abc");
    assert_eq!(a.tasks(), b.tasks());
}

#[test]
fn ignored_tasks_are_reported() {
    let remote = remote();
    let (a, _) = pair(remote.path());
    for rule in ["*.toml\n", "tasks/\n"] {
        fs::write(a.path().join("repo/.git/info/exclude"), rule).unwrap();
        a.run(&["add", "hidden"]);
        assert!(a.fail(&["sync"]).contains("ignored by git"), "{rule}");
        assert_eq!(a.try_run(&["check"]).status.code(), Some(1));
    }
}

#[test]
fn a_new_empty_remote_gets_everything() {
    let old = remote();
    let (a, _) = pair(old.path());
    let new = remote();
    let url = new.path().to_str().unwrap();
    git(&a.tasks_dir, &["remote", "set-url", "origin", url]);
    assert!(a.run(&["sync"]).contains("1 out"));
    assert_eq!(log(old.path()), log(new.path()));
}

#[test]
fn a_gitignore_with_other_rules_is_left_alone() {
    let remote = remote();
    let (a, _) = pair(remote.path());
    let ignore = a.tasks_dir.join(".gitignore");
    let text = fs::read_to_string(&ignore).unwrap();
    fs::write(&ignore, text + "mine\n").unwrap();
    a.run(&["add", "another"]);
    a.run(&["sync"]);
    let sent = git(remote.path(), &["show", "main:tasks/.gitignore"]);
    assert!(!sent.contains("mine"), "{sent}");
}

#[cfg(feature = "mcp")]
#[test]
fn syncs_through_the_mcp_server() {
    use std::io::Write;
    let remote = remote();
    let (a, b) = pair(remote.path());
    a.run(&["add", "sent by mcp"]);
    let mut command = a.command(&["mcp"]);
    let mut child = command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = std::io::BufRead::lines(std::io::BufReader::new(child.stdout.take().unwrap()));
    let hello = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#;
    writeln!(stdin, "{hello}").unwrap();
    lines.next().unwrap().unwrap();
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
    )
    .unwrap();
    writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"sync_tasks","arguments":{{}}}}}}"#).unwrap();
    let reply = lines.next().unwrap().unwrap();
    assert!(reply.contains(r#"commits_sent\":1"#), "{reply}");
    drop(stdin);
    child.wait().unwrap();
    b.run(&["sync"]);
    b.task("sent by mcp");
}
