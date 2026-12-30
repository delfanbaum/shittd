//! Runs the real binary against a temporary home directory.
#![cfg(unix)]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use shittd::task::Task;
use tempfile::tempdir;

fn shittd(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_shittd"))
        .env("HOME", home)
        .args(args)
        .output()
        .unwrap()
}

fn run(home: &Path, args: &[&str]) {
    let output = shittd(home, args);
    assert!(output.status.success(), "{args:?} failed: {output:?}");
}

fn tasks(home: &Path) -> Vec<Task> {
    serde_json::from_str(&fs::read_to_string(home.join(".shittd.json")).unwrap()).unwrap()
}

fn due(task: &Task) -> String {
    task.due_date.unwrap().to_string()
}

#[test]
fn push_moves_a_task_that_already_has_a_date() {
    let home = tempdir().unwrap();
    run(home.path(), &["add", "a", "-d", "2030-01-01"]);
    run(home.path(), &["push", "1", "-d", "2030-02-01"]);
    assert_eq!(due(&tasks(home.path())[0]), "2030-02-01");
}

#[test]
fn update_replaces_only_what_it_is_given() {
    let home = tempdir().unwrap();
    run(home.path(), &["add", "a", "-p", "old", "-d", "2030-01-01"]);

    run(home.path(), &["update", "1", "-p", "new"]);
    let task = &tasks(home.path())[0];
    assert_eq!(task.project.as_deref(), Some("new"));
    assert_eq!(due(task), "2030-01-01");

    run(home.path(), &["update", "1", "-d", "2030-03-01"]);
    let task = &tasks(home.path())[0];
    assert_eq!(task.project.as_deref(), Some("new"));
    assert_eq!(due(task), "2030-03-01");
}

#[test]
fn a_bad_date_on_the_first_run_does_not_break_later_ones() {
    let home = tempdir().unwrap();
    assert!(!shittd(home.path(), &["add", "a", "-d", "nope"])
        .status
        .success());
    run(home.path(), &["add", "b"]);
    assert_eq!(tasks(home.path())[0].name, "b");
}

#[test]
fn an_empty_object_left_by_an_older_version_still_opens() {
    let home = tempdir().unwrap();
    fs::write(home.path().join(".shittd.json"), "{}").unwrap();
    run(home.path(), &["add", "a"]);
    assert_eq!(tasks(home.path()).len(), 1);
}
