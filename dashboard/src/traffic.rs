//! Communication records are kept separately from the (much busier) tool feed.
use crate::{
    agent::{Meta, Time, clean, preview_text},
    store::Row,
};
use serde_json::Value;

pub const HIDDEN: &str = "（本文非表示）";

#[derive(Debug)]
pub struct Message {
    pub(crate) id: u64,
    pub at: Time,
    pub peer: String,
    pub kind: &'static str,
    pub body: String,
    incoming: bool,
}

fn preview(s: &str) -> String {
    if s.trim().is_empty() || s.trim_start().starts_with("gAAAAA") {
        return HIDDEN.into();
    }
    preview_text(s)
}

pub(crate) fn call_target(args: &Value) -> Option<&str> {
    ["task_name", "target", "id"]
        .into_iter()
        .find_map(|k| args[k].as_str())
}

impl Message {
    pub fn incoming(meta: &Meta, at: Time, p: &Value, text: &str) -> Option<Self> {
        let recipient = p["recipient"].as_str().unwrap_or("");
        // A guardian's context may contain copies of messages addressed to the parent.
        if recipient.starts_with('/')
            && recipient != meta.path
            && (!meta.path.is_empty() || recipient.rsplit('/').next() != Some(&meta.name))
        {
            return None;
        }
        let kind = match text.lines().next().unwrap_or("").trim() {
            "Message Type: FINAL_ANSWER" => "報告",
            "Message Type: NEW_TASK" => "依頼",
            _ => "連絡",
        };
        let body = if text.starts_with("Message Type:") {
            text.split_once("Payload:").map_or("", |(_, v)| v)
        } else {
            text
        };
        Some(Self {
            id: crate::agent::next_event_id(),
            at,
            peer: clean(p["author"].as_str()?),
            kind,
            body: preview(body),
            incoming: true,
        })
    }

    pub fn outgoing(at: Time, name: &str, args: &Value) -> Option<Self> {
        let kind = match name {
            "spawn_agent" => "起動",
            "followup_task" => "依頼",
            "send_message" | "send_input" => "連絡",
            _ => return None,
        };
        let peer = call_target(args).unwrap_or("不明");
        Some(Self {
            id: crate::agent::next_event_id(),
            at,
            peer: clean(peer),
            kind,
            body: preview(args["message"].as_str().unwrap_or_default()),
            incoming: false,
        })
    }
}

pub struct Flow<'a> {
    pub from: Option<usize>,
    pub to: Option<usize>,
    pub msg: &'a Message,
    pub received: Option<Time>,
    pub body: &'a str,
}

impl Flow<'_> {
    fn matches_receipt(&self, from: usize, to: usize, receipt: &Message) -> bool {
        self.received.is_none()
            && self.from == Some(from)
            && self.to == Some(to)
            && (self.msg.kind == receipt.kind
                || (self.msg.kind == "起動" && receipt.kind == "依頼"))
            && (self.body == HIDDEN || receipt.body == HIDDEN || self.body == receipt.body)
    }
}

fn resolve(rows: &[Row], owner: usize, peer: &str) -> Option<usize> {
    let current = &rows[owner].agent.meta;
    let relative = format!("{}/{peer}", current.path);
    let mut exact = rows.iter().enumerate().filter(|(_, r)| {
        let m = &r.agent.meta;
        m.id == peer || (!m.path.is_empty() && (m.path == peer || m.path == relative))
    });
    if let Some((i, _)) = exact.next() {
        return exact.next().is_none().then_some(i);
    }
    // A known path mismatch stays unresolved even if filtering leaves one namesake.
    let path_known = peer.starts_with('/') || !current.path.is_empty();
    let short = peer.rsplit('/').next()?;
    let mut matches = rows.iter().enumerate().filter(|(_, r)| {
        let m = &r.agent.meta;
        (m.path.is_empty() || !path_known) && (m.name == short || m.nickname == short)
    });
    let (i, _) = matches.next()?;
    matches.next().is_none().then_some(i)
}

// Only resolve paths inside one tree: different root sessions reuse the same paths.
pub fn flows<'a>(team: &[Row<'a>], filter: Option<usize>) -> Vec<Flow<'a>> {
    let mut entries: Vec<_> = team
        .iter()
        .enumerate()
        .flat_map(|(i, r)| r.agent.messages.iter().map(move |msg| (i, msg)))
        .collect();
    entries.sort_by_key(|(_, m)| (m.at, m.incoming));
    let mut out: Vec<Flow> = Vec::new();
    // Entries are chronological, so older sends need never be checked again.
    let mut window = 0;
    for (owner, msg) in entries {
        let peer = resolve(team, owner, &msg.peer);
        let (from, to) = if msg.incoming {
            (peer, Some(owner))
        } else {
            (Some(owner), peer)
        };
        if let Some(index) = filter
            && ![from, to].contains(&Some(index))
        {
            continue;
        }
        // Delivery can be delayed until the receiver's next turn. Match FIFO, never
        // collapse two sends or treat an automatic final answer as a send receipt.
        if msg.incoming
            && msg.kind != "報告"
            && let Some(sender) = peer
        {
            while window < out.len() && (msg.at - out[window].msg.at).num_seconds() > 300 {
                window += 1;
            }
            if let Some(sent) = out[window..]
                .iter_mut()
                .find(|s| s.matches_receipt(sender, owner, msg))
            {
                sent.received = Some(msg.at);
                if sent.body == HIDDEN {
                    sent.body = &msg.body;
                }
                continue;
            }
        }
        out.push(Flow {
            from,
            to,
            msg,
            received: msg.incoming.then_some(msg.at),
            body: &msg.body,
        });
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Agent;
    use chrono::{Duration, Local};
    use serde_json::json;

    fn agent(mut payload: Value) -> Agent {
        payload["cwd"] = json!(".");
        let meta = json!({"type":"session_meta", "payload":payload});
        Agent::new(Meta::parse(&meta, Local::now()).unwrap())
    }

    fn row(agent: &Agent) -> Row<'_> {
        Row {
            agent,
            branch: String::new(),
        }
    }

    #[test]
    fn hiding_a_direct_child_does_not_redirect_its_messages_to_a_namesake() {
        let now = Local::now();
        let mut root = agent(json!({"id":"main"}));
        let args = json!({"target":"dev", "message":"direct only"});
        root.messages
            .push_back(Message::outgoing(now, "send_message", &args).unwrap());
        let team = [
            root,
            agent(json!({"id":"sub","parent_thread_id":"main","agent_path":"/root/sub"})),
            agent(json!({"id":"nested","parent_thread_id":"sub","agent_path":"/root/sub/dev"})),
            agent(json!({"id":"direct","parent_thread_id":"main","agent_path":"/root/dev"})),
        ];
        let rows = team.each_ref().map(row);
        assert_eq!(flows(&rows, None)[0].to, Some(3));
        let active = &rows[..3];
        assert_eq!(flows(active, None)[0].to, None);
        assert!(flows(active, Some(2)).is_empty());
        assert_eq!(resolve(active, 0, "/root/dev"), None);
        assert_eq!(resolve(active, 0, "sub/dev"), Some(2));
        assert_eq!(resolve(active, 1, "dev"), Some(2));
        assert_eq!(resolve(active, 0, "nested"), Some(2));
    }

    #[test]
    fn missing_paths_allow_unique_name_lookup() {
        let team = [
            json!({"id":"main"}),
            json!({"id":"legacy","parent_thread_id":"main","agent_nickname":"dev"}),
            json!({"id":"other","parent_thread_id":"main","agent_path":"/root/check"}),
        ]
        .map(agent);
        let rows = team.each_ref().map(row);
        assert_eq!(resolve(&rows, 0, "dev"), Some(1));
        assert_eq!(resolve(&rows, 0, "/root/dev"), Some(1));
        assert_eq!(resolve(&rows, 1, "check"), Some(2));
        assert_eq!(resolve(&rows, 1, "/root/sub/check"), None);
    }

    #[test]
    fn receipts_match_the_oldest_unexpired_send_only_once() {
        let now = Local::now();
        let mut sender = agent(json!({"id":"sender"}));
        let mut receiver = agent(json!({"id":"receiver"}));
        let args = json!({"target":"receiver", "message":"same"});
        for second in [0, 1, 2] {
            let at = now + Duration::seconds(second);
            sender
                .messages
                .push_back(Message::outgoing(at, "send_message", &args).unwrap());
        }
        let receipt = now + Duration::seconds(301);
        receiver.messages.push_back(
            Message::incoming(&receiver.meta, receipt, &json!({"author":"sender"}), "same")
                .unwrap(),
        );
        let team = [sender, receiver];
        let rows = team.each_ref().map(row);
        let messages = flows(&rows, None);
        assert_eq!(messages.len(), 3);
        assert_ne!(messages[0].msg.id, messages[1].msg.id);
        assert_eq!(messages[1].msg.id, team[0].messages[1].id);
        assert_eq!(messages[0].received, None);
        assert_eq!(messages[1].received, Some(receipt));
        assert_eq!(messages[2].received, None);
    }
}
