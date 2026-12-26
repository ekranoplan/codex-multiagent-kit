use serde_json::Value;
use std::path::PathBuf;

use super::{Time, clean, timestamp};
use crate::paths::normalize;

#[derive(Debug)]
pub struct Meta {
    pub id: String,
    pub parent: Option<String>,
    pub cwd: PathBuf,
    pub name: String,
    pub path: String,
    pub role: String,
    pub model: String,
    pub guardian: bool,
    pub nickname: String,
    pub start: Time,
    pub skip_to: u64,
}

impl Meta {
    pub fn parse(record: &Value, fallback: Time) -> Option<Self> {
        if record["type"] != "session_meta" {
            return None;
        }
        let p = &record["payload"];
        let sub = &p["source"]["subagent"];
        let spawn = &sub["thread_spawn"];
        let field = |key: &str| {
            [p, spawn]
                .into_iter()
                .filter_map(|source| source[key].as_str())
                .find(|s| !s.trim().is_empty())
        };
        let id = p["id"].as_str().or_else(|| p["session_id"].as_str())?;
        let parent = field("parent_thread_id").filter(|s| *s != id);
        let nickname = field("agent_nickname").unwrap_or_default();
        let name = field("agent_path")
            .and_then(|s| s.rsplit('/').next())
            .or_else(|| sub["other"].as_str())
            .or_else(|| sub.as_str())
            .or_else(|| field("agent_role"))
            .unwrap_or(if !nickname.is_empty() {
                nickname
            } else if parent.is_some() || !sub.is_null() {
                "subagent"
            } else {
                "root"
            });
        Some(Self {
            id: clean(id),
            parent: parent.map(clean),
            cwd: normalize(p["cwd"].as_str()?),
            name: clean(name),
            path: clean(field("agent_path").unwrap_or(if parent.is_none() { "/root" } else { "" })),
            role: clean(field("agent_role").unwrap_or_default()),
            model: clean(field("model").unwrap_or_default()),
            guardian: p["thread_source"] == "guardian_review" || sub["other"] == "guardian",
            nickname: clean(nickname),
            start: timestamp(&p["timestamp"])
                .or_else(|| timestamp(&record["timestamp"]))
                .unwrap_or(fallback),
            skip_to: p["subagent_history_start_ordinal"].as_u64().unwrap_or(1),
        })
    }

    pub fn short_id(&self) -> &str {
        self.id
            .get(self.id.len().saturating_sub(8)..)
            .unwrap_or(&self.id)
    }

    pub fn role_or_name(&self) -> &str {
        if self.role.is_empty() {
            &self.name
        } else {
            &self.role
        }
    }

    pub fn label(&self) -> String {
        if self.role_or_name() == self.name {
            self.name.clone()
        } else {
            format!("{}({})", self.role, self.name)
        }
    }
}
