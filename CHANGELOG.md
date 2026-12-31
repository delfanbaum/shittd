# Changelog

## 0.4.1

- Lists now show tasks with a due date before those without one.
- Fix the WASI build, which couldn't find your home folder or change a task.
- The TUI has more color and more room: each project has its own color, the
  selected task has a bar beside it, and each day says how many tasks are left.
- The table that `list` and other commands print has matching colors, and rounded
  corners. Set `NO_COLOR` to turn the colors off.

## 0.4.0

**After upgrading, run `shittd migrate`** to bring your tasks over. Until you do,
other commands will stop and remind you. The old file is left alone. If you've
already synced tasks from another computer, use `shittd migrate --add`.

- Tasks are now small TOML files in `~/.shittd`, one each, instead of a single
  `~/.shittd.json`.
- IDs are three characters, like `k3f`, and never change. `renumber` is gone.
- New `shittd sync` shares tasks through a git repository.
- New `shittd check` looks for problems without changing anything.
- `shittd` with no command opens a terminal UI: your tasks as a list by day, or on
  a board. Build with `--no-default-features` to leave it out.
- New `shittd reopen` for tasks that weren't finished after all.
- `update` can rename a task with `--name`, and remove its project or date with
  `--no-project` and `--no-date`.
- New optional `shittd mcp` server, so an AI assistant can manage your tasks.
  Install with `--features mcp` to get it.
- New optional config file: where tasks live, whether `clean` keeps finished
  tasks, and syncing.
- New `task_load_warning` setting warns you when a day has too many tasks.
- `list --project` shows one project.
- `list` shows whole project names, instead of the first seven letters.
- Dates can be `today` or `tomorrow`, as in `shittd push k3f --date tomorrow`.
- `add` with both `--due-date` and `--today` is an error, rather than ignoring
  `--today`.
- Dates are handled by `jiff`, as `chrono` is no longer maintained.
- An ID that doesn't exist is an error, rather than being ignored.
- Mistakes such as a bad date give a short message instead of a crash.
- Listing tasks with accents or emoji, or in a narrow terminal, no longer crashes.
- Two copies of shittd running at once can't overwrite each other's changes.

## 0.3.4

- `push` and `update` replace an existing date or project, instead of only
  filling in empty ones.
- A bad date on the first run no longer breaks every later command.
