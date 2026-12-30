use anyhow::Result;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json;
use std::{fs, path::Path};

use crate::{
    dates::{task_in_timeframe, Timeframe},
    task::{task_in_project, Task},
};

pub enum TaskFilter {
    Time(Timeframe),
    Project(String),
    Completed(bool),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Db {
    pub db_path: Box<Path>,
    pub tasks: Vec<Task>,
    // config TK
}

impl Default for Db {
    fn default() -> Self {
        let home = match home::home_dir() {
            Some(path) if !path.as_os_str().is_empty() => path,
            _ => panic!("Unable to get your home dir!"),
        };
        let default_db_path = home.join(".shittd.json");
        Db {
            db_path: default_db_path.into_boxed_path(),
            tasks: Vec::new(),
        }
    }
}
impl Db {
    pub fn init(&mut self) -> Result<()> {
        // Opens the file at the object's path; if there isn't one yet, `save` will create it
        if self.db_path.exists() {
            self.open()
        } else {
            Ok(())
        }
    }

    pub fn all_tasks(&self) -> Vec<Task> {
        self.tasks.clone()
    }

    pub fn todays_tasks(&self) -> Vec<Task> {
        self.filter_tasks(vec![TaskFilter::Time(Timeframe::Today)])
    }

    pub fn filter_tasks(&self, filters: Vec<TaskFilter>) -> Vec<Task> {
        let mut tasks = self.all_tasks();

        for f in filters.iter() {
            match f {
                TaskFilter::Time(timeframe) => tasks.retain(|t| task_in_timeframe(t, *timeframe)),
                TaskFilter::Project(project) => tasks.retain(|t| task_in_project(t, project)),
                TaskFilter::Completed(complete) => tasks.retain(|t| t.complete == *complete),
            }
        }
        tasks
    }

    pub fn update(&mut self) -> Result<()> {
        #[derive(Serialize, Deserialize, Debug)]
        struct OldFormat {
            id: u8,
            name: String,
            complete: bool,
        }
        let read_file =
            fs::read_to_string(self.db_path.as_os_str()).expect("Unable to read in data file");
        let prior_tasks: Vec<OldFormat> =
            serde_json::from_str(&read_file).expect("Invalid data file.");
        self.tasks = prior_tasks
            .iter()
            .map(|t| Task {
                id: t.id,
                name: t.name.clone(),
                complete: t.complete,
                ..Default::default()
            })
            .collect();
        Ok(())
    }

    pub fn open(&mut self) -> Result<()> {
        let read_file =
            fs::read_to_string(self.db_path.as_os_str()).expect("Unable to read in data file");
        // Before 0.3.4, a first run that failed could leave an empty object behind
        if read_file.trim() == "{}" {
            self.tasks = Vec::new();
            return Ok(());
        }
        self.tasks = serde_json::from_str(&read_file)?;
        Ok(())
    }

    pub fn save(self) -> Result<()> {
        fs::write(
            self.db_path,
            serde_json::to_string_pretty(&self.tasks).unwrap(),
        )
        .expect("Unable to write data file.");
        Ok(())
    }

    pub fn get_next_id(&self) -> Option<u8> {
        let max_id = &self.tasks.iter().max_by_key(|task| task.id)?;
        Some(max_id.id + 1)
    }

    pub fn insert_task(
        &mut self,
        task_name: String,
        project: Option<String>,
        due_date: Option<NaiveDate>,
    ) {
        let next_id = self.get_next_id().unwrap_or(1);

        self.tasks.push(Task {
            id: next_id,
            name: task_name,
            project,
            due_date,
            invalid_date: None, // TODO
            complete: false,
        });
        self.order_tasks()
    }

    pub fn update_tasks(
        &mut self,
        tasks_to_finish: Vec<u8>,
        project: Option<String>,
        date: Option<NaiveDate>,
    ) {
        self.tasks
            .iter_mut()
            .filter(|task| tasks_to_finish.contains(&task.id))
            .for_each(|t| t.update(project.clone(), date));
        self.order_tasks()
    }

    pub fn finish_tasks(&mut self, tasks_to_finish: Vec<u8>) {
        self.tasks
            .iter_mut()
            .filter(|task| tasks_to_finish.contains(&task.id))
            .for_each(|t| t.finish());

        self.order_tasks()
    }

    pub fn remove_finished_tasks(&mut self) {
        self.tasks.retain(|t| !t.complete);
        self.order_tasks()
    }

    // Renumbers tasks starting at 1 again
    pub fn renumber_tasks(&mut self) {
        self.order_tasks();
        for (next_id, task) in (1..).zip(self.tasks.iter_mut()) {
            task.renumber(next_id);
        }
    }

    // Orders tasks by complete and then ID
    pub fn order_tasks(&mut self) {
        self.tasks.sort_by_key(|t| (t.complete, t.due_date));
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Days, Local};

    use super::*;

    #[test]
    fn test_order() {
        let first = Task {
            name: "Incomplete Soonest".to_string(),
            ..Default::default()
        };
        let second = Task {
            name: "Incomplete later".to_string(),
            due_date: Some(Local::now().date_naive() + Days::new(3)),
            ..Default::default()
        };
        let third = Task {
            name: "Complete Sooner".to_string(),
            complete: true,
            ..Default::default()
        };
        let fourth = Task {
            name: "Complete later".to_string(),
            due_date: Some(Local::now().date_naive() + Days::new(3)),
            complete: true,
            ..Default::default()
        };

        let mut db = Db {
            tasks: vec![fourth.clone(), third.clone(), second.clone(), first.clone()],
            ..Default::default()
        };
        db.order_tasks();
        let mut tasks_iter = db.tasks.iter();
        assert_eq!(tasks_iter.next().unwrap().name, first.name);
        assert_eq!(tasks_iter.next().unwrap().name, second.name);
        assert_eq!(tasks_iter.next().unwrap().name, third.name);
        assert_eq!(tasks_iter.next().unwrap().name, fourth.name);
    }
}
