#[cfg(feature = "tui")]
use std::io::{stdin, stdout, IsTerminal};
use std::process::ExitCode;

use anyhow::{bail, Error, Result};
use clap::{CommandFactory, Parser};
use jiff::{civil::Date, ToSpan};
use shittd::{
    check::check,
    cli::{Cli, Commands},
    config::{legacy_path, Config},
    dates::{today, Timeframe},
    display::list_std,
    migrate,
    store::{Store, TaskFilter},
    sync::sync,
    task::{parse_date, Changes, Task},
    workload::overbooked,
};

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Some(command) => run(command),
        None => run_bare(),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// `shittd` with no command opens the TUI, if there's someone there to use it.
fn run_bare() -> Result<ExitCode> {
    #[cfg(feature = "tui")]
    if stdin().is_terminal() && stdout().is_terminal() {
        let config = Config::load()?;
        let store = Store::open(&config)?;
        shittd::tui::run(config, store)?;
        return Ok(ExitCode::SUCCESS);
    }
    eprint!("{}", Cli::command().render_help());
    // What clap uses when a command is missing
    Ok(ExitCode::from(2))
}

fn run(command: Commands) -> Result<ExitCode> {
    if let Commands::Renumber = command {
        bail!("`renumber` is gone: each task now keeps the same ID for good");
    }
    if let Commands::Mcp = command {
        #[cfg(feature = "mcp")]
        shittd::mcp::serve()?;
        #[cfg(not(feature = "mcp"))]
        bail!(
            "this shittd was built without the MCP server. To add it, run \
             `cargo install shittd --features mcp`"
        );
        #[cfg(feature = "mcp")]
        return Ok(ExitCode::SUCCESS);
    }
    let config = Config::load()?;

    match command {
        Commands::Add {
            tasks,
            project,
            due_date,
            today: due_today,
        } => {
            let due_date = match due_date {
                Some(date) => Some(date_from(&date)?),
                None => due_today.then(today),
            };
            let store = Store::open(&config)?;
            let added = store.add(&tasks, project, due_date)?;
            for task in &added {
                println!("Added {}: {}", task.id, task.name);
            }
            show(
                &config,
                &store,
                &[TaskFilter::Time(Timeframe::Today)],
                &added,
            )?;
        }
        Commands::List { timeframe, project } => {
            let mut filters = vec![TaskFilter::Time(timeframe)];
            filters.extend(project.map(TaskFilter::Project));
            show(&config, &Store::open(&config)?, &filters, &[])?;
        }
        Commands::Soon => show(
            &config,
            &Store::open(&config)?,
            &[TaskFilter::Time(Timeframe::Soon)],
            &[],
        )?,
        Commands::Push { tasks, date } => {
            let date = match date {
                Some(date) => date_from(&date)?,
                None => today() + 1.day(),
            };
            let store = Store::open(&config)?;
            let moved = store.change(&tasks, |task| task.update(&Changes::due(date)))?;
            show(
                &config,
                &store,
                &[TaskFilter::Time(Timeframe::Today)],
                &moved,
            )?;
        }
        Commands::Update {
            tasks,
            name,
            project,
            no_project,
            date,
            no_date,
        } => {
            if name.is_some() && tasks.len() > 1 {
                bail!("`--name` only works on one task at a time");
            }
            let date = date.as_deref().map(date_from).transpose()?;
            let changes = Changes {
                name,
                project: project.map(Some).or(no_project.then_some(None)),
                due_date: date.map(Some).or(no_date.then_some(None)),
            };
            let store = Store::open(&config)?;
            let changed = store.change(&tasks, |task| task.update(&changes))?;
            let moved = if date.is_some() { &changed[..] } else { &[] };
            show(
                &config,
                &store,
                &[TaskFilter::Time(Timeframe::Today)],
                moved,
            )?;
        }
        Commands::Finish { tasks } => {
            let store = Store::open(&config)?;
            store.change(&tasks, |task| task.finish())?;
            show(&config, &store, &[TaskFilter::Time(Timeframe::Today)], &[])?;
        }
        Commands::Reopen { tasks } => {
            let store = Store::open(&config)?;
            let reopened = store.change(&tasks, |task| task.reopen())?;
            show(
                &config,
                &store,
                &[TaskFilter::Time(Timeframe::Today)],
                &reopened,
            )?;
        }
        Commands::Clean => {
            let store = Store::open(&config)?;
            store.clean()?;
            show(&config, &store, &[TaskFilter::Time(Timeframe::Today)], &[])?;
        }
        Commands::Sync => {
            println!("{}", sync(&config)?);
        }
        Commands::Check => {
            let problems = check(&config)?;
            if problems.is_empty() {
                println!("No problems found in {}", config.tasks_dir.display());
                return Ok(ExitCode::SUCCESS);
            }
            for problem in &problems {
                println!("{problem}");
            }
            return Ok(ExitCode::FAILURE);
        }
        Commands::Migrate { file, dry_run } => {
            let file = match file {
                Some(file) => file,
                None => legacy_path()?,
            };
            let old = migrate::read_old(&file)?;
            let store = Store::at(&config);
            let (from, to) = (file.display(), store.dir.display());
            if dry_run {
                store.format()?;
                migrate::check_empty(&store)?;
                println!("Would move {} task(s) from {from} to {to}:", old.len());
                for (number, task) in &old {
                    println!("{number}: {}", task.name);
                }
            } else {
                let moved = migrate::migrate(&store, old)?;
                println!("Moved {} task(s) from {from} to {to}:", moved.len());
                for (number, task) in &moved {
                    println!("{number} is now {}: {}", task.id, task.name);
                }
                println!("The old file is still there, and you can delete it when you're happy.");
            }
        }
        Commands::Mcp | Commands::Renumber => unreachable!("handled above"),
    }
    Ok(ExitCode::SUCCESS)
}

fn date_from(value: &str) -> Result<Date> {
    parse_date(value).map_err(Error::msg)
}

/// Prints the matching tasks, and warnings: files that couldn't be read, and overbooked days among
/// the tasks shown or just `moved`.
fn show(config: &Config, store: &Store, filters: &[TaskFilter], moved: &[Task]) -> Result<()> {
    let loaded = store.load()?;
    // blank line for beauty reasons
    let mut shown = loaded.filter(filters);
    println!("\n{}", list_std(&shown));
    for problem in &loaded.problems {
        eprintln!("warning: {problem}");
    }
    shown.extend_from_slice(moved);
    for day in overbooked(&loaded.tasks, &shown, config.task_load_warning) {
        eprintln!("warning: {day}");
    }
    Ok(())
}
