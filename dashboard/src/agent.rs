mod meta;
mod tools;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Local};
use serde_json::Value;

use crate::traffic::Message;
pub use meta::Meta;

pub type Time = DateTime<Local>;
pub const HISTORY: usize = 200;

pub(crate) fn next_event_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Source {
    Event,
    Response,
}

fn push_recent<T>(history: &mut VecDeque<T>, item: T) {
    if history.len() >= HISTORY {
        history.pop_front();
    }
    history.push_back(item);
}

pub(crate) fn preview_text(s: &str) -> String {
    clean(s).chars().take(2000).collect()
}

pub fn timestamp(value: &Value) -> Option<Time> {
    DateTime::parse_from_rfc3339(value.as_str()?)
        .ok()
        .map(Into::into)
}

fn string(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

pub fn clean(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .collect()
}

fn content(value: &Value) -> &str {
    value
        .as_str()
        .or_else(|| value.as_array()?.iter().find_map(|v| v["text"].as_str()))
        .unwrap_or_default()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Running,
    Waiting,
    Stale,
    Done,
    Aborted,
    Error,
}
impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "未開始",
            Self::Running => "実行中",
            Self::Waiting => "待機中",
            Self::Stale => "更新なし",
            Self::Done => "完了",
            Self::Aborted => "中断",
            Self::Error => "エラー",
        }
    }
}

#[derive(Debug)]
pub struct Activity {
    pub(crate) id: u64,
    source: Option<Source>,
    pub at: Time,
    pub kind: &'static str,
    pub text: String,
    pending: Option<String>,
}

impl Activity {
    pub fn in_progress(&self) -> bool {
        self.pending.is_some()
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Usage {
    pub input: u64,
    pub cached: u64,
    pub output: u64,
    pub total: u64,
}

impl Usage {
    fn read(&mut self, v: &Value) {
        // Both record types report cumulative thread counters and can arrive out of order.
        if let Some(total) = v["total_tokens"].as_u64()
            && total >= self.total
        {
            self.total = total;
            self.input = v["input_tokens"].as_u64().unwrap_or(self.input);
            self.cached = v["cached_input_tokens"].as_u64().unwrap_or(self.cached);
            self.output = v["output_tokens"].as_u64().unwrap_or(self.output);
        }
    }
}

#[derive(Debug)]
pub struct Agent {
    pub meta: Meta,
    pub last: Time,
    pub events: VecDeque<Activity>,
    pub usage: Usage,
    pub messages: VecDeque<Message>,
    pub calls: usize,
    pub malformed: usize,
    state: Status,
    started: Option<Time>,
    // Communication history can span many more turns than the activity feed.
    turn_starts: Vec<Time>,
    last_turn_id: Option<String>,
}

impl Agent {
    pub fn new(meta: Meta) -> Self {
        Self {
            last: meta.start,
            meta,
            events: VecDeque::new(),
            usage: Usage::default(),
            messages: VecDeque::new(),
            calls: 0,
            malformed: 0,
            state: Status::Idle,
            started: None,
            turn_starts: Vec::new(),
            last_turn_id: None,
        }
    }

    pub fn model(&self) -> &str {
        if self.meta.model.is_empty() {
            "未記録"
        } else {
            &self.meta.model
        }
    }

    fn update_model(&mut self, value: &Value) {
        let model = clean(string(value));
        if !model.is_empty() {
            self.meta.model = model;
        }
    }

    fn record_turn(&mut self, at: Time, payload: &Value, explicit: bool) {
        let id = payload["turn_id"].as_str().filter(|s| !s.is_empty());
        if id.is_some() && id == self.last_turn_id.as_deref() {
            return;
        }
        if !explicit {
            // A context usually repeats the start event. Older logs may only have contexts.
            if id.is_none() {
                return;
            }
            if !self.turn_starts.is_empty() && self.last_turn_id.is_none() {
                self.last_turn_id = id.map(String::from);
                return;
            }
        }
        self.last_turn_id = id.map(String::from);
        let index = self.turn_starts.partition_point(|&t| t <= at);
        self.turn_starts.insert(index, at);
    }

    pub fn turn_at(&self, at: Time) -> Option<(usize, Time)> {
        let number = self.turn_starts.partition_point(|&t| t <= at);
        Some((number, self.turn_starts[number.checked_sub(1)?]))
    }

    pub fn status(&self, now: Time) -> Status {
        if self.state == Status::Running {
            if (now - self.last).num_seconds() >= 300 {
                return Status::Stale;
            }
            if self
                .events
                .iter()
                .any(|e| e.pending.is_some() && e.kind == "待機")
            {
                return Status::Waiting;
            }
        }
        self.state
    }

    fn add(&mut self, at: Time, kind: &'static str, text: &str) {
        let text = preview_text(text);
        if text.is_empty() {
            return;
        }
        self.push_activity(at, kind, text, None);
    }

    fn push_activity(
        &mut self,
        at: Time,
        kind: &'static str,
        text: String,
        source: Option<Source>,
    ) {
        push_recent(
            &mut self.events,
            Activity {
                id: next_event_id(),
                source,
                at,
                kind,
                text,
                pending: None,
            },
        );
    }

    fn message(&mut self, at: Time, source: Source, kind: &'static str, msg: &str) {
        if msg.trim_start().starts_with("<environment_context>") {
            return;
        }
        let text = preview_text(msg);
        if text.is_empty() {
            return;
        }
        // Older rollouts record one message in both formats, in either order.
        if let Some(last) = self.events.back_mut()
            && last.source.is_some_and(|previous| previous != source)
            && (last.kind == "依頼") == (kind == "依頼")
            && last.text == text
        {
            last.source = None;
            if kind == "回答" || (source == Source::Response && last.kind != "回答") {
                last.kind = kind;
                last.at = at;
            }
            return;
        }
        self.push_activity(at, kind, text, Some(source));
    }

    pub fn consume(&mut self, record: &Value) {
        let p = &record["payload"];
        let at = timestamp(&record["timestamp"]).unwrap_or(self.last);
        self.last = self.last.max(at);
        match string(&record["type"]) {
            "turn_context" => {
                self.record_turn(at, p, false);
                self.update_model(&p["model"]);
                if self.state == Status::Idle {
                    self.state = Status::Running;
                }
            }
            "token_usage_record" => {
                self.update_model(&p["model"]);
                self.usage.read(&p["thread_token_usage"]);
            }
            "event_msg" => self.consume_event(at, p),
            "response_item" => self.consume_response(at, p),
            _ => {}
        }
    }

    fn consume_event(&mut self, at: Time, p: &Value) {
        match string(&p["type"]) {
            "thread_settings_applied" => self.update_model(&p["thread_settings"]["model"]),
            "token_count" => self.usage.read(&p["info"]["total_token_usage"]),
            "task_started" | "turn_started" => {
                self.record_turn(at, p, true);
                for event in &mut self.events {
                    event.pending = None;
                }
                self.state = Status::Running;
                self.started = Some(at);
                self.add(at, "開始", "ターン開始");
            }
            "task_complete" | "turn_completed" => {
                self.state = Status::Done;
                let duration = p["duration_ms"]
                    .as_i64()
                    .or_else(|| self.started.map(|t| (at - t).num_milliseconds()));
                let desc = duration
                    .map(|ms| format!("ターン完了  ·  {:.1}秒", ms as f64 / 1000.))
                    .unwrap_or_else(|| "ターン完了".into());
                self.add(at, "完了", &desc);
            }
            "turn_aborted" | "task_aborted" => {
                self.state = Status::Aborted;
                self.add(at, "中断", p["reason"].as_str().unwrap_or("ターン中断"));
            }
            "error" | "turn_failed" => {
                self.state = Status::Error;
                self.add(at, "エラー", p["message"].as_str().unwrap_or("エラー発生"));
            }
            "user_message" => self.message(at, Source::Event, "依頼", string(&p["message"])),
            "agent_message" => self.message(
                at,
                Source::Event,
                if p["phase"] == "final_answer" {
                    "回答"
                } else {
                    "発言"
                },
                string(&p["message"]),
            ),
            _ => {}
        }
    }

    fn consume_response(&mut self, at: Time, p: &Value) {
        match string(&p["type"]) {
            "message" => {
                let msg = content(&p["content"]);
                match string(&p["role"]) {
                    "user" => self.message(at, Source::Response, "依頼", msg),
                    "assistant" if p["phase"] == "final_answer" => {
                        self.message(at, Source::Response, "回答", msg)
                    }
                    "assistant" => self.message(at, Source::Response, "進捗", msg),
                    _ => {}
                }
            }
            "agent_message" => {
                let s = content(&p["content"]);
                if let Some(msg) = Message::incoming(&self.meta, at, p, s) {
                    self.add(at, "受信", &format!("← {}  {}", msg.peer, msg.body));
                    push_recent(&mut self.messages, msg);
                }
            }
            "function_call" | "custom_tool_call" | "web_search_call" => self.start_call(at, p),
            "function_call_output" | "custom_tool_call_output" => self.finish_call(at, p),
            _ => {}
        }
    }
}
