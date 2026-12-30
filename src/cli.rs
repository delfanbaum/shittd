use crate::dates::Timeframe;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(name = "shittd", version)]
#[command(about="A manager for your shit to do", long_about = None)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    #[command(arg_required_else_help = true)]
    /// Adds one or more tasks to the list
    Add {
        #[arg(value_name = "TASK_NAME")]
        tasks: Vec<String>,
        /// Optionally provide a project name for a task (for sorting)
        #[arg(short, long)]
        project: Option<String>,
        /// Optionally provide a due date: `today`, `tomorrow`, or one like 2027-01-31
        #[arg(short, long)]
        due_date: Option<String>,

        /// Optionally, set the due date to today
        #[arg(short, long, conflicts_with = "due_date")]
        today: bool,
    },
    /// Lists incomplete and completed tasks
    #[command(aliases = ["ls"])]
    List {
        #[arg(value_enum, default_value = "today")]
        timeframe: Timeframe,

        #[arg(short, long)]
        project: Option<String>,
    },
    #[command(arg_required_else_help = true, aliases=["complete"])]
    /// Finishes one or many tasks by ID
    Finish {
        #[arg(value_name = "TASK_ID")]
        tasks: Vec<String>,
    },
    /// Reopens finished tasks by ID
    #[command(arg_required_else_help = true)]
    Reopen {
        #[arg(value_name = "TASK_ID")]
        tasks: Vec<String>,
    },
    /// Pushes task(s) off to the following day, or optionally a specific calendar date
    #[command(arg_required_else_help = true)]
    Push {
        #[arg(value_name = "TASK_ID")]
        tasks: Vec<String>,

        /// The new due date: `today`, `tomorrow`, or one like 2027-01-31
        #[arg(short, long)]
        date: Option<String>,
    },
    /// Updates task(s) by name, project and/or date
    #[command(arg_required_else_help = true)]
    Update {
        #[arg(value_name = "TASK_ID")]
        tasks: Vec<String>,

        /// A new name, for one task at a time
        #[arg(short, long)]
        name: Option<String>,

        #[arg(short, long)]
        project: Option<String>,

        /// Take the task(s) out of their project
        #[arg(long, conflicts_with = "project")]
        no_project: bool,

        /// The new due date: `today`, `tomorrow`, or one like 2027-01-31
        #[arg(short, long)]
        date: Option<String>,

        /// Remove the due date
        #[arg(long, conflicts_with = "date")]
        no_date: bool,
    },
    /// Lists the tasks due in the next three days
    Soon,
    /// Removes completed tasks from the list
    #[command(aliases = ["clear"])]
    Clean,
    /// Syncs tasks with a git remote, if you've set one up
    Sync,
    /// Looks for problems with your tasks and config, without changing anything
    Check,
    /// Brings over tasks from before version 0.4
    Migrate {
        /// The old file, if it isn't ~/.shittd.json
        file: Option<PathBuf>,

        /// Add them to a folder that has other tasks in it already
        #[arg(long)]
        add: bool,

        /// Show what would happen without doing it
        #[arg(long)]
        dry_run: bool,
    },
    /// Runs an MCP server, so an AI assistant can manage your tasks
    #[command(hide = cfg!(not(feature = "mcp")))]
    Mcp,
    /// Gone, as IDs no longer change; kept to say so
    #[command(hide = true)]
    Renumber,
}
