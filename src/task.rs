use chrono::{DateTime, Local, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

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
    pub due_date: Option<NaiveDate>,
    /// Date after which task is no longer valid and can be removed
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invalid_date: Option<NaiveDate>,
    pub complete: bool,
    /// Keeps tasks in the order they were added, as IDs are random
    pub created: DateTime<Utc>,
}

impl Task {
    pub fn update(&mut self, project: Option<String>, due_date: Option<NaiveDate>) {
        if project.is_some() {
            self.project = project;
        }
        if due_date.is_some() {
            self.due_date = due_date;
        }
    }

    pub fn finish(&mut self) {
        self.complete = true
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

/// Incomplete tasks first, then by due date, then in the order they were added
pub fn order_tasks(tasks: &mut [Task]) {
    tasks.sort_by(|a, b| {
        (a.complete, a.due_date, a.created, &a.id).cmp(&(b.complete, b.due_date, b.created, &b.id))
    });
}

pub fn parse_date(value: &str) -> Result<NaiveDate, String> {
    if let Ok(date) = value.parse::<DateTime<Local>>() {
        return Ok(date.date_naive());
    }
    value
        .parse::<NaiveDate>()
        .map_err(|_| format!("`{value}` isn't a date. Write it like 2027-01-31"))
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
            created: DateTime::from_timestamp(created, 0).unwrap(),
        }
    }

    #[test]
    fn orders_by_complete_then_date_then_age() {
        let mut tasks = vec![
            task("f", true, Some("2030-01-01"), 1),
            task("e", true, None, 1),
            task("d", false, Some("2030-01-02"), 1),
            task("b", false, Some("2030-01-01"), 2),
            task("c", false, Some("2030-01-01"), 3),
            task("a", false, None, 9),
        ];
        order_tasks(&mut tasks);
        let ids: String = tasks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, "abcdef");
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
