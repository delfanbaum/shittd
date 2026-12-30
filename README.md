# Shittd

A simple CLI tool for managing the shit you've got to do.


## Usage

```
$ shittd --help
A manager for your shit to do

Usage: shittd [COMMAND]

Commands:
  add      Adds one or more tasks to the list
  list     Lists incomplete and completed tasks
  finish   Finishes one or many tasks by ID
  reopen   Reopens finished tasks by ID
  push     Pushes task(s) off to the following day, or optionally a specific
           calendar date
  update   Updates task(s) by name, project and/or date
  soon     Lists the tasks due in the next three days
  clean    Removes completed tasks from the list
  sync     Syncs tasks with a git remote, if you've set one up
  check    Looks for problems with your tasks and config, without changing
           anything
  migrate  Brings over tasks from before version 0.4
  help     Print this message or the help of the given subcommand(s)
```

For information about individual commands, run:

```
$ shittd <COMMAND> --help
```

**Pro tip**: I like to alias it to `std` to save some keystrokes. That said, `std`
wasn't really what I wanted to have the package listed as, so.

## The TUI

`shittd` on its own opens your tasks in the terminal, as a list by day. `v`
switches to a board, with a column for each of the next few days and then the
rest. `?` lists all the keys:

* `j`/`k` (and `h`/`l` on the board) move around
* `space` finishes a task, or reopens it
* `a` adds a task and `e` edits one: its name, project and date
* `t` and `T` move it to today or tomorrow, and `H`/`L` a day earlier or later
* `f` shows one project at a time, and `D` shows or hides finished tasks
* `S` syncs, if you've set that up, and `r` reloads

Everything it does, the commands can do too.

## Task Model

A task is made up of a few things:

* An `id`, three characters like `k3f`, that you use for saying something's
finished or updating it. It never changes
* An optional `project` if you like to organize things like that
(`shittd list --project <name>` shows just one)
* An optional `due_date` that will determine what shows up in the default `list`
(as well as `soon`). Write it as `today`, `tomorrow` or a date like `2027-01-31`
* A yet-to-be-utilized optional `invalid_date` after which an item will no
longer show up on the list
* A completion Boolean
* And, finally, when it was `created`, which keeps the list in order

## Where tasks live

Each task is a small TOML file in `~/.shittd`, named after its ID.

**Upgrading from before 0.4?** Your tasks were in `~/.shittd.json`. Run
`shittd migrate --dry-run` to see what will happen, then `shittd migrate`. It
leaves the old file alone, and notes that it's done in `~/.shittd.json.migrated`
beside it. If you want your tasks in a git repository, set `tasks_dir` (below)
first. If that already has tasks from another computer, `shittd migrate --add`
adds this one's to them.

## Configuration

You don't need any. To change something, create `~/.config/shittd/config.toml`
(or set `$SHITTD_CONFIG` to a file somewhere else):

```toml
# Where to keep tasks. A full path, or one starting with ~/
tasks_dir = "~/Repos/my-tasks/tasks"

# Have `clean` move finished tasks to a done/ folder instead of deleting them
preserve_history = false

# Warn about days with more tasks than this. Leave it out for no warnings
task_load_warning = 5

# Only if you want to sync with git
[sync]
remote = "origin"
branch = "main"
```

With `task_load_warning` set, shittd tells you when a day you're listing, or
moving something to, has too much on it. It's only a warning. Overdue tasks count
towards today; finished ones, and ones with no date, don't count.

## Syncing

`shittd sync` shares your tasks between computers through a git repository. Use
a private one, unless you'd like everyone to know what you've got to do.

1. Create the repository and clone it.
2. Set `tasks_dir` to a folder inside the clone, and add the `[sync]` section.
3. Run `shittd sync`, and again whenever you want to send or receive changes.
   It never runs by itself.

It commits your tasks (and nothing else in the repository), merges what's on the
remote, and pushes. If a task was changed in both places, it undoes the merge,
tells you which one, and leaves your tasks as they were.

## Letting an AI assistant manage your tasks

The command line is the main way to use shittd. If you'd also like to tell
Claude (or another assistant that speaks MCP) to do it, install shittd with the
optional server:

```
cargo install shittd --features mcp
```

Then, for Claude Code:

```
claude mcp add --scope user shittd -- shittd mcp
```

It can list, add, update and finish tasks, look for problems, and sync if you've
set that up. It can't clean or migrate. It uses the same config and tasks as the
command line, so you can switch between them freely.

## Installation

To install the project on your machine, run `cargo install shittd`
or clone the repo and run `cargo install --path <path-to-clone>`. Add
`--no-default-features` for just the commands, without the TUI.
