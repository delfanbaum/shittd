//! `shittd mcp`: a server that lets an AI assistant manage tasks over stdin and stdout.
//!
//! It's a thin layer over what the commands do, and offers nothing they don't. The config and
//! tasks are read again on every call, so it always agrees with the command line.

use std::env;

use anyhow::{bail, Context, Error, Result};
use jiff::civil::Date;
use rmcp::{
    handler::server::wrapper::Parameters,
    schemars::{self, JsonSchema},
    tool, tool_handler, tool_router,
    transport::stdio,
    ServiceExt,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    check::check,
    config::Config,
    dates::{today, Timeframe},
    store::{Store, TaskFilter},
    sync::sync,
    task::{parse_date, Changes, Task},
    workload::overbooked,
};

struct Server;

#[derive(Deserialize, JsonSchema)]
struct ListArgs {
    /// Which tasks to show, by due date. Every choice includes overdue tasks and ones with no
    /// date. `soon` is the next three days. Leave out for `today`.
    timeframe: Option<Timeframe>,
    /// Only show this project
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct AddArgs {
    /// One name for each task to add
    names: Vec<String>,
    /// A project for all of them
    project: Option<String>,
    /// When all of them are due, as `today`, `tomorrow` or YYYY-MM-DD
    due_date: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct UpdateArgs {
    /// IDs from `list_tasks`, such as `k3f`
    ids: Vec<String>,
    /// The new project. Leave out to keep the current one
    project: Option<String>,
    /// The new due date, as `today`, `tomorrow` or YYYY-MM-DD. Leave out to keep the current one
    due_date: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct FinishArgs {
    /// IDs from `list_tasks`, such as `k3f`
    ids: Vec<String>,
}

#[tool_router]
impl Server {
    #[tool(
        description = "List tasks, with their IDs and today's date. Files that can't be read are listed as problems, and days with more tasks than the user's limit as warnings.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_tasks(&self, Parameters(args): Parameters<ListArgs>) -> Result<String, String> {
        blocking(move || {
            let mut filters = vec![TaskFilter::Time(args.timeframe.unwrap_or(Timeframe::Today))];
            filters.extend(args.project.map(TaskFilter::Project));
            let config = Config::load()?;
            let loaded = Store::open(&config)?.load()?;
            let tasks = loaded.filter(&filters);
            let problems: Vec<String> = loaded.problems.iter().map(|p| p.to_string()).collect();
            Ok(json!({
                "today": today(),
                "tasks": describe(&tasks),
                "problems": problems,
                "warnings": warnings(&config, &loaded.tasks, &tasks),
            }))
        })
        .await
    }

    #[tool(
        description = "Add one or more tasks. Returns them with their new IDs, and a warning if that day is now over the user's limit: tell the user.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn add_tasks(&self, Parameters(args): Parameters<AddArgs>) -> Result<String, String> {
        blocking(move || {
            if args.names.is_empty() {
                bail!("give at least one name");
            }
            let due_date = date_from(args.due_date)?;
            let config = Config::load()?;
            let store = Store::open(&config)?;
            let added = store.add(&args.names, args.project, due_date)?;
            Ok(json!({
                "added": describe(&added),
                "warnings": warnings_after(&config, &store, &added),
            }))
        })
        .await
    }

    #[tool(
        description = "Change the project or due date of tasks. Returns the changed tasks: check their names are the ones you meant. Also returns a warning if the new day is over the user's limit: tell the user. If any ID is wrong, nothing changes.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn update_tasks(
        &self,
        Parameters(args): Parameters<UpdateArgs>,
    ) -> Result<String, String> {
        blocking(move || {
            if args.project.is_none() && args.due_date.is_none() {
                bail!("give a new project or due date");
            }
            let due_date = date_from(args.due_date)?;
            let changes = Changes {
                name: None,
                project: args.project.map(Some),
                due_date: due_date.map(Some),
            };
            let config = Config::load()?;
            let store = Store::open(&config)?;
            let changed = store.change(&some(args.ids)?, |task| task.update(&changes))?;
            let moved = if due_date.is_some() {
                &changed[..]
            } else {
                &[]
            };
            Ok(json!({
                "updated": describe(&changed),
                "warnings": warnings_after(&config, &store, moved),
            }))
        })
        .await
    }

    #[tool(
        description = "Mark tasks as finished. This can't be undone from here. Returns the finished tasks: check their names are the ones you meant. If any ID is wrong, nothing changes.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn finish_tasks(
        &self,
        Parameters(args): Parameters<FinishArgs>,
    ) -> Result<String, String> {
        blocking(move || {
            let finished = open()?.change(&some(args.ids)?, Task::finish)?;
            Ok(json!({ "finished": describe(&finished) }))
        })
        .await
    }

    #[tool(
        description = "Sync tasks with the user's git remote: commits, merges and pushes. Only use this when the user asks to sync. If a task conflicts, nothing is merged and the error says what to do.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = true
        )
    )]
    async fn sync_tasks(&self) -> Result<String, String> {
        blocking(|| {
            let synced = sync(&Config::load()?)?;
            Ok(json!({ "commits_received": synced.received, "commits_sent": synced.sent }))
        })
        .await
    }

    #[tool(
        description = "Look for problems with the task files, config and sync setup. Changes nothing.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn check_tasks(&self) -> Result<String, String> {
        blocking(|| {
            let problems = check(&Config::load()?)?;
            let problems: Vec<String> = problems.iter().map(|p| p.to_string()).collect();
            Ok(json!({ "problems": problems }))
        })
        .await
    }
}

#[tool_handler(
    name = "shittd",
    instructions = "The user's own to-do list. Call list_tasks to get IDs before changing anything, as they can't be guessed. Never sync unless the user asks."
)]
impl rmcp::ServerHandler for Server {}

/// Runs until the client goes away.
pub fn serve() -> Result<()> {
    // Stdin belongs to the client, and nobody is there to answer. git and ssh should fail rather
    // than ask for a password.
    env::set_var("GIT_TERMINAL_PROMPT", "0");
    env::set_var("SSH_ASKPASS_REQUIRE", "force");
    env::set_var("SSH_ASKPASS", "false");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("can't start the MCP server")?;
    runtime.block_on(async {
        let server = Server
            .serve(stdio())
            .await
            .context("the MCP client didn't start properly")?;
        server.waiting().await?;
        Ok(())
    })
}

/// Files, locks and git all block, so they run away from the thread that talks to the client.
async fn blocking(work: impl FnOnce() -> Result<Value> + Send + 'static) -> Result<String, String> {
    let done = tokio::task::spawn_blocking(work).await;
    match done.map_err(Error::from).and_then(|result| result) {
        Ok(value) => Ok(value.to_string()),
        Err(e) => Err(format!("{e:#}")),
    }
}

fn open() -> Result<Store> {
    Store::open(&Config::load()?)
}

fn some(ids: Vec<String>) -> Result<Vec<String>> {
    if ids.is_empty() {
        bail!("give at least one ID");
    }
    Ok(ids)
}

fn date_from(value: Option<String>) -> Result<Option<Date>> {
    value
        .map(|date| parse_date(&date).map_err(Error::msg))
        .transpose()
}

fn warnings(config: &Config, all: &[Task], concerning: &[Task]) -> Vec<String> {
    overbooked(all, concerning, config.task_load_warning)
        .iter()
        .map(|day| day.to_string())
        .collect()
}

/// For after a change. It's already saved, so trouble reading it back isn't reported as a failure:
/// the assistant might try again and add everything twice.
fn warnings_after(config: &Config, store: &Store, moved: &[Task]) -> Vec<String> {
    match store.load() {
        Ok(loaded) => warnings(config, &loaded.tasks, moved),
        Err(_) => Vec::new(),
    }
}

fn describe(tasks: &[Task]) -> Vec<Value> {
    tasks
        .iter()
        .map(|task| {
            json!({
                "id": task.id,
                "name": task.name,
                "project": task.project,
                "due_date": task.due_date,
                "complete": task.complete,
            })
        })
        .collect()
}
