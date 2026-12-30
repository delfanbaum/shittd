#![cfg(unix)]
mod common;

use std::fs;

use common::{due, tasks_in, Home};

#[test]
fn push_moves_a_task_that_already_has_a_date() {
    let home = Home::new();
    home.run(&["add", "a", "-d", "2030-01-01"]);
    home.run(&["push", &home.id("a"), "-d", "2030-02-01"]);
    assert_eq!(due(&home.task("a")), "2030-02-01");
}

#[test]
fn update_replaces_only_what_it_is_given() {
    let home = Home::new();
    home.run(&["add", "a", "-p", "old", "-d", "2030-01-01"]);
    let id = home.id("a");

    home.run(&["update", &id, "-p", "new"]);
    assert_eq!(home.task("a").project.as_deref(), Some("new"));
    assert_eq!(due(&home.task("a")), "2030-01-01");

    home.run(&["update", &id, "-d", "2030-03-01"]);
    assert_eq!(home.task("a").project.as_deref(), Some("new"));
    assert_eq!(due(&home.task("a")), "2030-03-01");
}

#[test]
fn finish_takes_ids_in_any_case_and_changes_all_or_nothing() {
    let home = Home::new();
    home.run(&["add", "a", "b"]);
    let id = home.id("a");
    // `l` is never in an ID
    let error = home.fail(&["finish", &id, "lll"]);
    assert!(error.contains("no task `lll`"), "{error}");
    assert!(!home.task("a").complete);

    home.run(&["finish", &id.to_uppercase()]);
    assert!(home.task("a").complete);
    assert!(!home.task("b").complete);
}

#[test]
fn a_bad_date_changes_nothing() {
    let home = Home::new();
    let error = home.fail(&["add", "a", "-d", "nope"]);
    assert!(error.contains("isn't a date"), "{error}");
    assert!(!home.tasks_dir.exists());
    home.run(&["add", "b"]);
}

#[test]
fn today_and_tomorrow_work_wherever_a_date_does() {
    let home = Home::new();
    let today = shittd::dates::today();
    let tomorrow = today.tomorrow().unwrap().to_string();
    let today = today.to_string();

    home.run(&["add", "a", "-d", "tomorrow"]);
    assert_eq!(due(&home.task("a")), tomorrow);
    let id = home.id("a");
    home.run(&["update", &id, "-d", "Today"]);
    assert_eq!(due(&home.task("a")), today);
    home.run(&["push", &id, "-d", "TOMORROW"]);
    assert_eq!(due(&home.task("a")), tomorrow);
}

#[test]
fn a_due_date_and_today_together_are_an_error() {
    let home = Home::new();
    let output = home.try_run(&["add", "a", "-d", "2030-01-01", "--today"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot be used with"));
    assert!(!home.tasks_dir.exists());
}

#[test]
fn listing_writes_nothing() {
    let home = Home::new();
    home.run(&["list"]);
    home.run(&["soon"]);
    home.run(&["check"]);
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
}

#[test]
fn lists_by_project_in_the_order_added() {
    let home = Home::new();
    home.run(&["add", "first", "second", "-p", "x"]);
    home.run(&["add", "third"]);
    let out = home.run(&["ls", "-p", "x"]);
    assert!(out.find("first").unwrap() < out.find("second").unwrap());
    assert!(!out.contains("third"));
}

#[test]
fn accents_and_emoji_can_be_listed() {
    let home = Home::new();
    let name = "é".repeat(60) + " ☕ 日本語";
    home.run(&["add", &name]);
    assert_eq!(home.tasks()[0].name, name);
}

#[test]
fn clean_deletes_finished_tasks() {
    let home = Home::new();
    home.run(&["add", "a", "b"]);
    home.run(&["finish", &home.id("a")]);
    home.run(&["clean"]);
    assert_eq!(home.tasks().len(), 1);
    assert!(!home.tasks_dir.join("done").exists());
}

#[test]
fn clean_archives_them_when_history_is_kept() {
    let home = Home::new();
    home.config("preserve_history = true\n");
    home.run(&["add", "a", "b"]);
    home.run(&["finish", &home.id("a")]);
    home.run(&["clean"]);
    assert_eq!(home.tasks()[0].name, "b");
    assert_eq!(tasks_in(&home.tasks_dir.join("done"))[0].name, "a");
}

#[test]
fn a_broken_file_is_named_and_left_alone() {
    let home = Home::new();
    home.run(&["add", "good"]);
    let bad = home.tasks_dir.join("bad.toml");
    let text = "<<<<<<< HEAD\nname = \"a\"\n=======\nname = \"b\"\n>>>>>>> x\n";
    fs::write(&bad, text).unwrap();
    fs::write(home.tasks_dir.join("nope 2.toml"), "").unwrap();

    let output = home.try_run(&["list"]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("good"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("conflict markers"));
    assert!(home.fail(&["finish", "bad"]).contains("conflict markers"));

    let check = home.try_run(&["check"]);
    assert_eq!(check.status.code(), Some(1));
    let said = String::from_utf8_lossy(&check.stdout);
    assert!(
        said.contains("bad.toml") && said.contains("nope 2.toml"),
        "{said}"
    );
    assert_eq!(fs::read_to_string(&bad).unwrap(), text);
}

#[test]
fn adding_from_many_processes_at_once_loses_nothing() {
    let home = Home::new();
    let children: Vec<_> = (0..12)
        .map(|i| {
            let mut command = home.command(&["add", &format!("task {i}")]);
            command.stdout(std::process::Stdio::null()).spawn().unwrap()
        })
        .collect();
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    assert_eq!(home.tasks().len(), 12);
}

#[test]
fn a_misspelled_setting_is_an_error() {
    let home = Home::new();
    home.config("task_dir = \"/tmp/x\"\n");
    assert!(home.fail(&["list"]).contains("task_dir"));
}

#[test]
fn a_newer_format_is_not_touched() {
    let home = Home::new();
    home.run(&["add", "a"]);
    fs::write(home.tasks_dir.join(".shittd-format"), "2\n").unwrap();
    assert!(home.fail(&["add", "b"]).contains("newer version"));
}

const OLD: &str = r#"[
  {"id": 3, "name": "dated", "project": "p", "due_date": "2030-01-01", "invalid_date": null, "complete": false},
  {"id": 1, "name": "finished", "complete": true},
  {"id": 300, "name": "", "complete": false}
]"#;

#[test]
fn migrates_old_tasks_only_when_asked() {
    let home = Home::new();
    let old = home.path().join(".shittd.json");
    fs::write(&old, OLD).unwrap();

    for args in [&["list"][..], &["add", "x"], &["check"]] {
        assert!(home.fail(args).contains("shittd migrate"));
    }
    assert!(home.run(&["migrate", "--dry-run"]).contains("3: dated"));
    assert!(!home.tasks_dir.exists());

    let said = home.run(&["migrate"]);
    let tasks = home.tasks();
    let names: Vec<_> = tasks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["dated", "finished", "(no name)"]);
    assert_eq!(due(&tasks[0]), "2030-01-01");
    assert_eq!(tasks[0].project.as_deref(), Some("p"));
    assert!(tasks[1].complete);
    assert!(said.contains(&format!("3 is now {}: dated", tasks[0].id)));
    assert_eq!(fs::read_to_string(&old).unwrap(), OLD);

    assert!(home.fail(&["migrate"]).contains("were already moved"));
    assert_eq!(home.tasks().len(), 3);
    // Still fine once everything is cleared out, though the old file is there
    for task in home.tasks() {
        home.run(&["finish", &task.id]);
    }
    home.run(&["clean"]);
    home.run(&["list"]);
}

#[test]
fn migrates_an_empty_object_and_rejects_nonsense() {
    let home = Home::new();
    let old = home.path().join(".shittd.json");
    fs::write(&old, "[{\"id\": 1}]").unwrap();
    assert!(home.fail(&["migrate"]).contains("isn't a shittd task list"));
    assert!(!home.tasks_dir.exists());
    fs::write(&old, "{}").unwrap();
    home.run(&["migrate"]);
    home.run(&["add", "a"]);
}

#[test]
fn renumber_says_why_it_is_gone() {
    assert!(Home::new().fail(&["renumber"]).contains("same ID for good"));
}

#[cfg(not(feature = "mcp"))]
#[test]
fn a_build_without_mcp_says_how_to_get_it() {
    let home = Home::new();
    assert!(home.fail(&["mcp"]).contains("--features mcp"));
    assert!(!home.run(&["--help"]).contains("mcp"));
}

#[test]
fn warns_about_overbooked_days_without_stopping_anything() {
    let home = Home::new();
    let warnings = |args: &[&str]| {
        let output = home.try_run(args);
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    let overbooked = "Tue, Jan 1, 2030 is overbooked: 2 tasks (your limit is 1)";

    // Off unless it's asked for
    assert_eq!(warnings(&["add", "a", "b", "-d", "2030-01-01"]), "");
    home.config("task_load_warning = 1\n");
    assert_eq!(warnings(&["list"]), "");
    assert!(warnings(&["list", "all"]).contains(overbooked));

    let id = home.id("a");
    assert_eq!(warnings(&["push", &id, "-d", "2030-01-02"]), "");
    assert!(warnings(&["update", &id, "-d", "2030-01-01"]).contains(overbooked));
    assert_eq!(due(&home.task("a")), "2030-01-01");
    // Not moved, so nothing new to say
    assert_eq!(warnings(&["update", &id, "-p", "p"]), "");
    // Other projects still count
    assert!(warnings(&["list", "all", "-p", "p"]).contains(overbooked));

    home.run(&["finish", &id]);
    assert_eq!(warnings(&["list", "all"]), "");
}

#[test]
fn finished_tasks_can_be_reopened() {
    let home = Home::new();
    home.run(&["add", "a", "b"]);
    let id = home.id("a");
    home.run(&["finish", &id]);
    let error = home.fail(&["reopen", &id, "lll"]);
    assert!(error.contains("no task `lll`"), "{error}");
    assert!(home.task("a").complete);
    home.run(&["reopen", &id]);
    assert!(!home.task("a").complete);
}

#[test]
fn update_renames_one_task_at_a_time() {
    let home = Home::new();
    home.run(&["add", "a", "b"]);
    let (a, b) = (home.id("a"), home.id("b"));
    home.run(&["update", &a, "--name", "c"]);
    assert_eq!(home.id("c"), a);
    let error = home.fail(&["update", &a, &b, "--name", "d"]);
    assert!(error.contains("one task at a time"), "{error}");
    let error = home.fail(&["update", &a, "--name", " "]);
    assert!(error.contains("needs a name"), "{error}");
    assert_eq!(home.id("c"), a);
}

#[test]
fn update_can_remove_a_project_or_date() {
    let home = Home::new();
    home.run(&["add", "a", "-p", "p", "-d", "2030-01-01"]);
    let id = home.id("a");
    home.run(&["update", &id, "--no-project"]);
    assert_eq!(home.task("a").project, None);
    assert_eq!(due(&home.task("a")), "2030-01-01");
    home.run(&["update", &id, "--no-date"]);
    assert_eq!(home.task("a").due_date, None);
    let output = home.try_run(&["update", &id, "-p", "p", "--no-project"]);
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot be used with"));
}

#[test]
fn no_command_prints_help_when_nobody_is_there() {
    let output = Home::new().try_run(&[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Usage: shittd"));
}

const ONE_OLD: &str = r#"[{"id": 1, "name": "old", "complete": false}]"#;

#[test]
fn a_new_tasks_dir_never_hides_the_tasks_already_there() {
    let home = Home::new();
    fs::write(home.path().join(".shittd.json"), ONE_OLD).unwrap();
    home.run(&["migrate"]);
    home.run(&["add", "newer"]);
    home.config("tasks_dir = \"~/my repo/tasks\"\n");
    let error = home.fail(&["list"]);
    assert!(error.contains("`tasks_dir` is now"), "{error}");
    // Or the old file would come back without the newer task
    assert!(home.fail(&["migrate"]).contains("were already moved"));

    // The command it gives works, spaces and all
    let command = error.lines().find(|line| line.contains("mv -n")).unwrap();
    let status = std::process::Command::new("sh")
        .args(["-c", command])
        .status();
    assert!(status.unwrap().success());
    let listed = home.run(&["list"]);
    assert!(
        listed.contains("old") && listed.contains("newer"),
        "{listed}"
    );
    assert!(home.tasks().is_empty());
}

#[test]
fn old_tasks_can_join_ones_from_another_computer() {
    let home = Home::new();
    home.run(&["add", "from elsewhere"]);
    fs::write(home.path().join(".shittd.json"), ONE_OLD).unwrap();
    assert!(home.fail(&["list"]).contains("migrate --add"));
    assert!(home.fail(&["migrate"]).contains("migrate --add"));
    home.run(&["migrate", "--add", "--dry-run"]);
    assert_eq!(home.tasks().len(), 1);
    home.run(&["migrate", "--add"]);
    assert!(home.run(&["list"]).contains("from elsewhere"));
    home.task("old");
    // Never twice
    assert!(home
        .fail(&["migrate", "--add"])
        .contains("were already moved"));
    assert_eq!(home.tasks().len(), 2);
}

#[test]
fn an_interrupted_migration_can_be_run_again() {
    let home = Home::new();
    home.run(&["add", "from elsewhere"]);
    let old = home.path().join(".shittd.json");
    fs::write(&old, ONE_OLD).unwrap();
    home.run(&["migrate", "--add"]);
    // As if it had stopped just before the end
    let record = home.path().join(".shittd.json.migrated");
    let text = fs::read_to_string(&record).unwrap();
    fs::write(&record, text.replace("done = true", "done = false")).unwrap();
    assert!(home.fail(&["list"]).contains("was interrupted"));
    home.run(&["migrate", "--add"]);
    home.run(&["list"]);
    assert_eq!(home.tasks().len(), 2);
    home.task("from elsewhere");
    assert_eq!(fs::read_to_string(&old).unwrap(), ONE_OLD);
}
