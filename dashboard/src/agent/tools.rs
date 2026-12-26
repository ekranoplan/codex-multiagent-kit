//! Tool activities retain only a short description and execution time.
use serde_json::Value;

use super::{Agent, Time, push_recent, string};
use crate::traffic::{Message, call_target};

impl Agent {
    pub(super) fn start_call(&mut self, at: Time, p: &Value) {
        let parsed = serde_json::from_str::<Value>(string(&p["arguments"])).ok();
        let args = parsed.as_ref().unwrap_or(&p["arguments"]);
        let (label, text) = if let Some(msg) = Message::outgoing(at, string(&p["name"]), args) {
            let label = if msg.kind == "起動" {
                "起動"
            } else {
                "送信"
            };
            let text = format!("→ {}  {}", msg.peer, msg.body);
            push_recent(&mut self.messages, msg);
            (label, text)
        } else {
            describe_call(p, args)
        };
        self.calls += 1;
        self.add(at, label, &text);
        if let Some(event) = self.events.back_mut() {
            event.pending = p["call_id"].as_str().map(String::from);
        }
    }

    pub(super) fn finish_call(&mut self, at: Time, p: &Value) {
        let Some(id) = p["call_id"].as_str() else {
            return;
        };
        if let Some(call) = self
            .events
            .iter_mut()
            .rev()
            .find(|e| e.pending.as_deref() == Some(id))
        {
            call.pending = None;
            let seconds = (at - call.at).num_milliseconds() as f64 / 1000.;
            call.text = format!("[{seconds:.1}s] {}", call.text);
        }
    }
}

fn describe_call(p: &Value, args: &Value) -> (&'static str, String) {
    let name = p["name"].as_str().unwrap_or("web_search");
    let target = call_target(args).unwrap_or_default();
    match name {
        "wait_agent" | "wait" => ("待機", format!("{name} {target}")),
        "close_agent" | "interrupt_agent" | "resume_agent" => ("操作", format!("{name} {target}")),
        "exec_command" | "shell_command" | "shell" => (
            "実行",
            format!(
                "$ {}",
                args["cmd"]
                    .as_str()
                    .or_else(|| args["command"].as_str())
                    .unwrap_or(name)
            ),
        ),
        "exec" => {
            let input = string(&p["input"]);
            // Codex may wrap a command in a JavaScript tool call.
            if let Some((_, rest)) = input.split_once("cmd:") {
                let rest = rest.trim_start();
                if let Some(quote @ ('\'' | '"' | '\x60')) = rest.chars().next() {
                    return (
                        "実行",
                        format!("$ {}", rest[1..].split(quote).next().unwrap_or("")),
                    );
                }
            }
            ("ツール", format!("exec  {input}"))
        }
        "apply_patch" => (
            "編集",
            format!(
                "apply_patch  {}",
                string(&p["input"]).lines().nth(1).unwrap_or("")
            ),
        ),
        _ => ("ツール", format!("{name} {}", string(&args["title"]))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{Meta, Status};
    use chrono::{Duration, Local};
    use serde_json::json;

    #[test]
    fn concurrent_calls_finish_by_id_and_never_show_output() {
        let now = Local::now();
        let meta = json!({"type":"session_meta","payload":{"id":"main","cwd":"."}});
        let mut agent = Agent::new(Meta::parse(&meta, now).unwrap());
        agent.consume(&json!({"type":"event_msg","payload":{"type":"task_started"}}));
        agent.start_call(now, &json!({"call_id":"one","name":"wait_agent"}));
        agent.start_call(
            now,
            &json!({"call_id":"two","name":"shell","arguments":{"cmd":"pwd"}}),
        );
        agent.finish_call(
            now + Duration::seconds(2),
            &json!({"call_id":"two","output":"hidden"}),
        );
        assert_eq!(agent.status(now), Status::Waiting);
        assert_eq!(agent.events[2].text, "[2.0s] $ pwd");
        agent.finish_call(
            now + Duration::seconds(3),
            &json!({"call_id":"one","output":"private"}),
        );
        assert_eq!(agent.events[1].text, "[3.0s] wait_agent");
        assert_eq!(agent.status(now), Status::Running);
    }
}
