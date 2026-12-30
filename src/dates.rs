use crate::task::Task;
use clap::ValueEnum;
use jiff::{civil::Date, ToSpan, ZonedDateTime};

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, ValueEnum, Debug)]
#[cfg_attr(
    feature = "mcp",
    derive(serde::Deserialize, rmcp::schemars::JsonSchema),
    serde(rename_all = "lowercase"),
    schemars(crate = "rmcp::schemars", inline)
)]
pub enum Timeframe {
    Today,
    Tomorrow,
    Week,
    Soon,
    All,
}

pub fn today() -> Date {
    ZonedDateTime::now().date()
}

/// `Mon, Jan 4`, with the year if it's a year or more away.
pub fn day_name(day: Date, today: Date) -> String {
    let format = if day < today + 1.year() {
        "%a, %b %-d"
    } else {
        "%a, %b %-d, %Y"
    };
    day.strftime(format).to_string()
}

pub fn task_in_timeframe(task: &Task, timeframe: Timeframe) -> bool {
    let today = today();
    match timeframe {
        Timeframe::Today => task.due_date <= Some(today),
        Timeframe::Tomorrow => task.due_date <= Some(today + 1.day()),
        Timeframe::Week => {
            let until_sunday = 7 - today.weekday().to_monday_one_offset();
            task.due_date <= Some(today + until_sunday.days())
        }
        Timeframe::Soon => task.due_date <= Some(today + 3.days()),
        Timeframe::All => true,
    }
}
