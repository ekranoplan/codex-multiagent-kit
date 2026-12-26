//! Parent links define visibility independently of where each session was started.
use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::agent::{Agent, Meta, Status, Time};

pub struct Row<'a> {
    pub agent: &'a Agent,
    pub branch: String,
}

pub(super) fn visible_ids<'a>(
    metadata: impl Iterator<Item = &'a Meta>,
    cwd: &Path,
) -> HashSet<String> {
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut stack = Vec::new();
    for meta in metadata {
        if meta.cwd == cwd {
            stack.push(meta.id.as_str());
        }
        if let Some(parent) = &meta.parent {
            children.entry(parent).or_default().push(&meta.id);
        }
    }
    let mut visible = HashSet::new();
    while let Some(id) = stack.pop() {
        if !visible.contains(id) {
            visible.insert(id.to_owned());
            if let Some(group) = children.remove(id) {
                stack.extend(group);
            }
        }
    }
    visible
}

fn retain_active_lineage(candidates: &mut Vec<&Agent>, now: Time) {
    let by_id: HashMap<_, _> = candidates.iter().map(|a| (&a.meta.id, *a)).collect();
    let mut keep = HashSet::new();
    for &agent in candidates.iter() {
        if !matches!(agent.status(now), Status::Running | Status::Waiting) {
            continue;
        }
        let mut current = Some(agent);
        while let Some(a) = current {
            if !keep.insert(&a.meta.id) {
                break;
            }
            current = a.meta.parent.as_ref().and_then(|id| by_id.get(id).copied());
        }
    }
    candidates.retain(|a| keep.contains(&a.meta.id));
}

pub(super) fn rows(mut candidates: Vec<&Agent>, active_at: Option<Time>) -> Vec<Row<'_>> {
    if let Some(now) = active_at {
        retain_active_lineage(&mut candidates, now);
    }
    let mut children: HashMap<&str, Vec<&Agent>> = HashMap::new();
    for &a in &candidates {
        if let Some(parent) = &a.meta.parent {
            children.entry(parent).or_default().push(a);
        }
    }
    for group in children.values_mut() {
        group.sort_by_key(|a| (a.meta.start, &a.meta.id));
    }
    let ids: HashSet<_> = candidates.iter().map(|a| a.meta.id.as_str()).collect();
    // Most recent root first. A matching orphan remains visible without its parent.
    candidates.sort_by_key(|a| {
        (
            a.meta.parent.as_deref().is_some_and(|p| ids.contains(p)),
            std::cmp::Reverse(a.last),
            &a.meta.id,
        )
    });
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    for root in candidates {
        if seen.contains(&root.meta.id) {
            continue;
        }
        let mut stack = vec![(root, String::new(), String::new())];
        while let Some((agent, branch, indent)) = stack.pop() {
            if !seen.insert(&agent.meta.id) {
                continue;
            }
            rows.push(Row { agent, branch });
            if let Some(group) = children.get(agent.meta.id.as_str()) {
                for (i, child) in group.iter().enumerate().rev() {
                    let (edge, pad) = if i + 1 == group.len() {
                        ("└─", "  ")
                    } else {
                        ("├─", "│ ")
                    };
                    stack.push((child, format!("{indent}{edge}"), format!("{indent}{pad}")));
                }
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Local;
    use serde_json::json;

    #[test]
    fn a_parent_cycle_does_not_repeat_nodes_or_include_unrelated_sessions() {
        let now = Local::now();
        let agent = |id, parent, cwd| {
            let meta = json!({"type":"session_meta", "payload":{"id":id,"parent_thread_id":parent,"cwd":cwd}});
            Agent::new(Meta::parse(&meta, now).unwrap())
        };
        let agents = [
            agent("a", "b", "."),
            agent("b", "a", ".."),
            agent("c", "b", ".."),
            agent("d", "missing", ".."),
        ];
        let ids = visible_ids(agents.iter().map(|a| &a.meta), &agents[0].meta.cwd);
        assert_eq!(
            ids,
            HashSet::from(["a".to_owned(), "b".to_owned(), "c".to_owned()])
        );
        let tree = rows(
            agents.iter().filter(|a| ids.contains(&a.meta.id)).collect(),
            None,
        );
        assert_eq!(
            tree.iter()
                .map(|r| r.agent.meta.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
    }
}
