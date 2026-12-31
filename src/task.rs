use jiff::{civil::Date, tz::TimeZone, Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use crate::dates::today;

/// Lowercase letters and digits, without the lookalikes `l`, `1`, `o` and `0`
const ID_ALPHABET: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
pub const ID_LENGTH: usize = 3;

/// One task, stored as `<id>.toml`.
///
/// Unknown fields are an error, because rewriting the file would lose them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Task {
    /// The file's name, so it isn't repeated inside
    #[serde(skip)]
    pub id: String,
    pub name: String,
    /// Eventually this will be like a foreign key
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Date at which at ask is actually due
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_date: Option<Date>,
    /// Date after which task is no longer valid and can be removed
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invalid_date: Option<Date>,
    pub complete: bool,
    /// Keeps tasks in the order they were added, as IDs are random
    pub created: Timestamp,
}

/// What to change about a task. `None` leaves that part alone, and `Some(None)` removes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    pub name: Option<String>,
    pub project: Option<Option<String>>,
    pub due_date: Option<Option<Date>>,
}

impl Changes {
    pub fn due(date: Date) -> Changes {
        Changes {
            due_date: Some(Some(date)),
            ..Changes::default()
        }
    }
}

impl Task {
    pub fn update(&mut self, changes: &Changes) {
        if let Some(name) = &changes.name {
            self.name = name.clone();
        }
        if let Some(project) = &changes.project {
            self.project = project.clone();
        }
        if let Some(due_date) = changes.due_date {
            self.due_date = due_date;
        }
    }

    pub fn finish(&mut self) {
        self.complete = true
    }

    pub fn reopen(&mut self) {
        self.complete = false
    }
}

pub fn random_id() -> String {
    (0..ID_LENGTH)
        .map(|_| ID_ALPHABET[fastrand::usize(..ID_ALPHABET.len())] as char)
        .collect()
}

pub fn is_valid_id(id: &str) -> bool {
    id.len() == ID_LENGTH && id.bytes().all(|b| ID_ALPHABET.contains(&b))
}

/// Incomplete tasks first, then by due date with undated ones last, then in the order they were added
pub fn order_tasks(tasks: &mut [Task]) {
    tasks.sort_by(|a, b| {
        let key = |t: &Task| (t.complete, t.due_date.is_none(), t.due_date, t.created);
        key(a).cmp(&key(b)).then_with(|| a.id.cmp(&b.id))
    });
}

/// Reads `today`, `tomorrow` or a calendar date.
pub fn parse_date(value: &str) -> Result<Date, String> {
    match value.trim().to_lowercase().as_str() {
        "today" => return Ok(today()),
        "tomorrow" => return Ok(today() + 1.day()),
        _ => {}
    }
    if let Ok(time) = value.parse::<Timestamp>() {
        return Ok(time.to_zoned_datetime(TimeZone::system()).date());
    }
    // Unlike `parse`, this allows 2027-1-31
    Date::strptime("%Y-%m-%d", value)
        .ok()
        // It also allows 27-01-31, as in the year 27
        .filter(|date| date.year() >= 1000)
        .ok_or_else(|| {
            format!("`{value}` isn't a date. Use `today`, `tomorrow`, or a date like 2027-01-31")
        })
}

pub fn task_in_project(task: &Task, project: &str) -> bool {
    task.project.as_deref() == Some(project)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, complete: bool, due: Option<&str>, created: i64) -> Task {
        Task {
            id: id.to_string(),
            name: id.to_string(),
            project: None,
            due_date: due.map(|d| parse_date(d).unwrap()),
            invalid_date: None,
            complete,
            created: Timestamp::from_second(created).unwrap(),
        }
    }

    #[test]
    fn orders_by_complete_then_date_then_age() {
        let mut tasks = vec![
            task("e", true, Some("2030-01-01"), 1),
            task("g", true, None, 1),
            task("d", false, Some("2030-01-02"), 1),
            task("b", false, Some("2030-01-01"), 2),
            task("c", false, Some("2030-01-01"), 3),
            task("a", false, Some("2029-12-31"), 9),
            task("d2", false, None, 0),
        ];
        order_tasks(&mut tasks);
        let ids: String = tasks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, "abcdd2eg");
    }

    #[test]
    fn reads_dates() {
        let day = jiff::civil::date(2030, 1, 5);
        for good in ["2030-01-05", "2030-1-5"] {
            assert_eq!(parse_date(good), Ok(day), "{good}");
        }
        for bad in [
            "",
            "2030-02-30",
            "2030-01-05x",
            "27-01-31",
            "0027-01-31",
            "yesterday",
            "todayish",
        ] {
            assert!(parse_date(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn random_ids_are_valid() {
        assert!((0..1000).all(|_| is_valid_id(&random_id())));
        for bad in ["", "ab", "abcd", "ab1", "ABC", "a/b", "é2"] {
            assert!(!is_valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn a_task_survives_its_file() {
        let mut before = task("k3f", false, Some("2030-01-01"), 5);
        before.name = "Buy \"milk\"\nand = eggs ☕".to_string();
        let mut after: Task = toml::from_str(&toml::to_string(&before).unwrap()).unwrap();
        after.id = "k3f".to_string();
        assert_eq!(before, after);
    }
}
