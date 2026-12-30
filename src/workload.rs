//! Warns about days with too much to do. It never changes or refuses anything.

use std::{collections::BTreeSet, fmt, num::NonZeroUsize};

use jiff::{civil::Date, ToSpan};

use crate::{dates::today, task::Task};

/// A day with more unfinished tasks than the limit.
#[derive(Debug, Clone, PartialEq)]
pub struct Overbooked {
    pub day: Date,
    pub count: usize,
    /// How many of them were due before today
    pub overdue: usize,
    pub limit: NonZeroUsize,
    today: Date,
}

impl fmt::Display for Overbooked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.day == self.today {
            write!(f, "Today")?;
        } else if self.day < self.today + 1.year() {
            write!(f, "{}", self.day.strftime("%a, %b %-d"))?;
        } else {
            write!(f, "{}", self.day.strftime("%a, %b %-d, %Y"))?;
        }
        let s = if self.count == 1 { "" } else { "s" };
        write!(f, " is overbooked: {} task{s}", self.count)?;
        if self.overdue > 0 {
            write!(f, ", {} of them overdue", self.overdue)?;
        }
        write!(f, " (your limit is {})", self.limit)
    }
}

/// The days that `concerning` falls on which are over the limit, counting every task in `all`.
///
/// Overdue tasks count towards today. Finished tasks and ones with no date don't count.
pub fn overbooked(
    all: &[Task],
    concerning: &[Task],
    limit: Option<NonZeroUsize>,
) -> Vec<Overbooked> {
    overbooked_on(today(), all, concerning, limit)
}

fn overbooked_on(
    today: Date,
    all: &[Task],
    concerning: &[Task],
    limit: Option<NonZeroUsize>,
) -> Vec<Overbooked> {
    let Some(limit) = limit else {
        return Vec::new();
    };
    let due = |task: &Task| task.due_date.filter(|_| !task.complete);
    let days: BTreeSet<Date> = concerning
        .iter()
        .filter_map(due)
        .map(|date| date.max(today))
        .collect();
    days.into_iter()
        .filter_map(|day| {
            let dates = || all.iter().filter_map(due);
            let count = dates().filter(|date| (*date).max(today) == day).count();
            let overdue = match day == today {
                true => dates().filter(|date| *date < today).count(),
                false => 0,
            };
            (count > limit.get()).then_some(Overbooked {
                day,
                count,
                overdue,
                limit,
                today,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::{civil::date, Timestamp};

    fn task(due_date: Option<Date>, complete: bool) -> Task {
        Task {
            id: "k3f".to_string(),
            name: "a".to_string(),
            project: None,
            due_date,
            invalid_date: None,
            complete,
            created: Timestamp::UNIX_EPOCH,
        }
    }

    fn warnings(all: &[Task], concerning: &[Task], limit: usize) -> Vec<String> {
        let today = date(2026, 12, 30);
        overbooked_on(today, all, concerning, NonZeroUsize::new(limit))
            .iter()
            .map(|day| day.to_string())
            .collect()
    }

    #[test]
    fn warns_only_over_the_limit() {
        let tasks = vec![task(Some(date(2027, 1, 4)), false); 3];
        assert!(warnings(&tasks, &tasks, 3).is_empty());
        assert_eq!(
            warnings(&tasks, &tasks, 2),
            ["Mon, Jan 4 is overbooked: 3 tasks (your limit is 2)"]
        );
        // No limit
        assert!(warnings(&tasks, &tasks, 0).is_empty());
    }

    #[test]
    fn overdue_tasks_count_towards_today() {
        let tasks = [
            task(Some(date(2026, 12, 1)), false),
            task(Some(date(2026, 12, 30)), false),
        ];
        assert_eq!(
            warnings(&tasks, &tasks[..1], 1),
            ["Today is overbooked: 2 tasks, 1 of them overdue (your limit is 1)"]
        );
    }

    #[test]
    fn finished_and_undated_tasks_do_not_count() {
        let day = Some(date(2027, 1, 4));
        let tasks = [task(day, false), task(day, true), task(None, false)];
        assert!(warnings(&tasks, &tasks, 1).is_empty());
    }

    #[test]
    fn only_mentions_the_days_asked_about() {
        let mut tasks = vec![task(Some(date(2027, 1, 4)), false); 2];
        tasks.extend(vec![task(Some(date(2030, 1, 1)), false); 2]);
        assert_eq!(
            warnings(&tasks, &tasks[3..], 1),
            ["Tue, Jan 1, 2030 is overbooked: 2 tasks (your limit is 1)"]
        );
    }
}
