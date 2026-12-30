use std::process::ExitCode;

use anyhow::{bail, Error, Result};
use chrono::{Days, Local, NaiveDate};
use clap::Parser;
use shittd::{
    check::check,
    cli::{Cli, Commands},
    config::{legacy_path, Config},
    dates::Timeframe,
    display::list_std,
    migrate,
    store::{Store, TaskFilter},
    sync::sync,
    task::parse_date,
};

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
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
            today,
        } => {
            let due_date = match due_date {
                Some(date) => Some(date_from(&date)?),
                None => today.then(|| Local::now().date_naive()),
            };
            let store = Store::open(&config)?;
            for task in store.add(&tasks, project, due_date)? {
                println!("Added {}: {}", task.id, task.name);
            }
            show(&store, &[TaskFilter::Time(Timeframe::Today)])?;
        }
        Commands::List { timeframe, project } => {
            let mut filters = vec![TaskFilter::Time(timeframe)];
            filters.extend(project.map(TaskFilter::Project));
            show(&Store::open(&config)?, &filters)?;
        }
        Commands::Soon => show(&Store::open(&config)?, &[TaskFilter::Time(Timeframe::Soon)])?,
        Commands::Push { tasks, date } => {
            let date = match date {
                Some(date) => date_from(&date)?,
                None => Local::now().date_naive() + Days::new(1),
            };
            let store = Store::open(&config)?;
            store.change(&tasks, |task| task.update(None, Some(date)))?;
            show(&store, &[TaskFilter::Time(Timeframe::Today)])?;
        }
        Commands::Update {
            tasks,
            project,
            date,
        } => {
            let date = date.as_deref().map(date_from).transpose()?;
            let store = Store::open(&config)?;
            store.change(&tasks, |task| task.update(project.clone(), date))?;
            show(&store, &[TaskFilter::Time(Timeframe::Today)])?;
        }
        Commands::Finish { tasks } => {
            let store = Store::open(&config)?;
            store.change(&tasks, |task| task.finish())?;
            show(&store, &[TaskFilter::Time(Timeframe::Today)])?;
        }
        Commands::Clean => {
            let store = Store::open(&config)?;
            store.clean()?;
            show(&store, &[TaskFilter::Time(Timeframe::Today)])?;
        }
        Commands::Sync => {
            let synced = sync(&config)?;
            if synced.received == 0 && synced.sent == 0 {
                println!("Already up to date");
            } else {
                println!("Synced: {} in, {} out", synced.received, synced.sent);
            }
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

fn date_from(value: &str) -> Result<NaiveDate> {
    parse_date(value).map_err(Error::msg)
}

/// Prints the matching tasks, and a warning for each file that couldn't be read.
fn show(store: &Store, filters: &[TaskFilter]) -> Result<()> {
    let loaded = store.load()?;
    // blank line for beauty reasons
    println!("\n{}", list_std(&loaded.filter(filters)));
    for problem in &loaded.problems {
        eprintln!("warning: {problem}");
    }
    Ok(())
}
