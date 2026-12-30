//! Talks to `shittd mcp` the way a client does: a line of JSON at a time.
#![cfg(all(unix, feature = "mcp"))]
mod common;

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Stdio},
};

use common::Home;
use serde_json::{json, Value};

struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Client {
    fn new(home: &Home) -> Client {
        let mut child = home
            .command(&["mcp"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut client = Client {
            stdin: child.stdin.take(),
            stdout: BufReader::new(child.stdout.take().unwrap()),
            child,
            next: 0,
        };
        let hello = client.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" },
            }),
        );
        assert_eq!(hello["serverInfo"]["name"], "shittd");
        assert_eq!(hello["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
        client.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        client
    }

    fn send(&mut self, message: Value) {
        writeln!(self.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params }));
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        // Anything else printed to stdout would break this
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], self.next, "{reply}");
        reply["result"].clone()
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let result = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        let text = result["content"][0]["text"].as_str().unwrap().to_string();
        if result["isError"] == true {
            return Err(text);
        }
        Ok(serde_json::from_str(&text).unwrap())
    }

    /// Hangs up, and checks that the server stops by itself.
    fn close(mut self) {
        self.stdin = None;
        assert!(self.child.wait().unwrap().success());
    }
}

#[test]
fn offers_only_what_it_should() {
    let home = Home::new();
    let mut client = Client::new(&home);
    let tools = client.request("tools/list", json!({}));
    let mut names: Vec<_> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "add_tasks",
            "check_tasks",
            "finish_tasks",
            "list_tasks",
            "sync_tasks",
            "update_tasks"
        ]
    );
    client.close();
}

#[test]
fn manages_tasks_and_agrees_with_the_command_line() {
    let home = Home::new();
    let mut client = Client::new(&home);
    let added = client
        .call("add_tasks", json!({ "names": ["a", "b"], "project": "p" }))
        .unwrap();
    let id = added["added"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(home.id("a"), id);

    // Added behind the server's back
    home.run(&["add", "from the cli"]);
    let listed = client.call("list_tasks", json!({})).unwrap();
    assert_eq!(listed["tasks"].as_array().unwrap().len(), 3);
    assert!(listed["today"].is_string());

    let updated = client
        .call(
            "update_tasks",
            json!({ "ids": [&id], "due_date": "2030-01-01" }),
        )
        .unwrap();
    assert_eq!(updated["updated"][0]["name"], "a");
    assert_eq!(home.task("a").project.as_deref(), Some("p"));
    let args = json!({ "timeframe": "all", "project": "p" });
    let all = client.call("list_tasks", args).unwrap();
    assert_eq!(all["tasks"].as_array().unwrap().len(), 2);
    let today = client
        .call("list_tasks", json!({ "project": "p" }))
        .unwrap();
    assert_eq!(today["tasks"].as_array().unwrap().len(), 1);

    client
        .call("finish_tasks", json!({ "ids": [&id] }))
        .unwrap();
    assert!(home.task("a").complete);
    assert_eq!(
        client.call("check_tasks", json!({})).unwrap()["problems"],
        json!([])
    );
    client.close();
}

#[test]
fn mistakes_are_explained_and_change_nothing() {
    let home = Home::new();
    home.run(&["add", "a"]);
    let id = home.id("a");
    let mut client = Client::new(&home);
    for (tool, args, says) in [
        (
            "finish_tasks",
            json!({ "ids": [&id, "lll"] }),
            "no task `lll`",
        ),
        ("finish_tasks", json!({ "ids": [] }), "at least one ID"),
        (
            "update_tasks",
            json!({ "ids": [&id] }),
            "new project or due date",
        ),
        (
            "update_tasks",
            json!({ "ids": [&id], "due_date": "soon" }),
            "isn't a date",
        ),
        ("add_tasks", json!({ "names": [""] }), "needs a name"),
        ("add_tasks", json!({ "names": [] }), "at least one name"),
        ("sync_tasks", json!({}), "syncing isn't set up"),
    ] {
        let error = client.call(tool, args).unwrap_err();
        assert!(error.contains(says), "{tool}: {error}");
    }
    assert_eq!(home.tasks().len(), 1);
    assert!(!home.task("a").complete);
    client.close();
}

#[test]
fn never_migrates_by_itself() {
    let home = Home::new();
    fs::write(home.path().join(".shittd.json"), "[]").unwrap();
    let mut client = Client::new(&home);
    let error = client.call("list_tasks", json!({})).unwrap_err();
    assert!(error.contains("shittd migrate"), "{error}");
    assert!(!home.tasks_dir.exists());
    client.close();
}

#[test]
fn passes_on_overbooked_days() {
    let home = Home::new();
    home.config("task_load_warning = 1\n");
    let mut client = Client::new(&home);
    let warning = json!(["Tue, Jan 1, 2030 is overbooked: 2 tasks (your limit is 1)"]);

    let args = json!({ "names": ["a", "b"], "due_date": "2030-01-01" });
    assert_eq!(client.call("add_tasks", args).unwrap()["warnings"], warning);
    let args = json!({ "timeframe": "all" });
    let listed = client.call("list_tasks", args).unwrap();
    assert_eq!(listed["warnings"], warning);

    let id = home.id("a");
    let args = json!({ "ids": [&id], "due_date": "2030-01-02" });
    let moved = client.call("update_tasks", args).unwrap();
    assert_eq!(moved["warnings"], json!([]));
    let args = json!({ "ids": [&id], "due_date": "2030-01-01" });
    let moved = client.call("update_tasks", args).unwrap();
    assert_eq!(moved["warnings"], warning);
    client.close();
}
