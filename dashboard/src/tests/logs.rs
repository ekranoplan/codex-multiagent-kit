use super::*;

#[test]
fn tree_follows_thread_links_across_directories_and_excludes_inherited_events() {
    let f = Fixture::new();
    let other = f.0.join("2026");
    f.meta("root", &f.0);
    f.meta("unrelated", &other);
    f.log("child","session_meta",json!({
        "id":"child","session_id":"root","cwd":other,"subagent_history_start_ordinal":4,
        "source":{"subagent":{"thread_spawn":{"parent_thread_id":"root","agent_path":"/root/check","agent_nickname":"Noether"}}}
    }));
    f.meta("child", &f.0);
    f.log(
        "child",
        "response_item",
        json!({"type":"function_call","name":"inherited"}),
    );
    f.event("child", "turn_aborted");
    f.event("child", "task_started");
    f.log("grand","session_meta",json!({"id":"grand","cwd":f.0,"parent_thread_id":"child","source":{"subagent":{"other":"guardian"}}}));
    let mut store = Store::new(f.0.clone());
    store.refresh(&normalize(&f.0));
    let rows = store.tree(None);
    assert_eq!(
        rows.iter()
            .map(|r| r.agent.meta.name.as_str())
            .collect::<Vec<_>>(),
        ["root", "check", "guardian"]
    );
    assert_eq!(rows[2].branch, "  └─");
    let child = rows[1].agent;
    assert_eq!(child.meta.nickname, "Noether");
    assert_eq!(child.events.len(), 1);
    assert_eq!(child.calls, 0);
    assert_eq!(child.status(Local::now()), Status::Running);
    store.refresh(&normalize(&other));
    assert_eq!(store.tree(None).len(), 3);
    assert!(store.tree(None).iter().all(|r| r.agent.meta.id != "root"));
}

#[test]
fn append_partial_lines_truncate_remove_and_new_session() {
    let f = Fixture::new();
    let mut store = Store::new(f.0.clone());
    let cwd = normalize(&f.0);
    store.refresh(&cwd);
    assert!(store.tree(None).is_empty());
    f.meta("main", &cwd);
    f.event("main", "task_started");
    f.write(
        "main",
        "{bad line}\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_com",
    );
    for _ in 0..2 {
        store.refresh(&cwd);
        assert_eq!(store.errors, 1);
        let a = store.tree(None)[0].agent;
        assert_eq!(a.events.len(), 1);
        assert_eq!(
            a.status(a.last + chrono::Duration::minutes(5)),
            Status::Stale
        );
    }
    let first_id = store.tree(None)[0].agent.events[0].id;
    f.write("main", "plete\"}}\n");
    store.refresh(&cwd);
    assert_eq!(store.tree(None)[0].agent.status(Local::now()), Status::Done);
    let events = &store.tree(None)[0].agent.events;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].id, first_id);
    assert_ne!(events[1].id, first_id);
    fs::write(f.file("main"), "").unwrap();
    f.meta("main", &cwd);
    f.event("main", "turn_aborted");
    store.refresh(&cwd);
    assert_eq!(
        store.tree(None)[0].agent.status(Local::now()),
        Status::Aborted
    );
    assert_eq!(store.errors, 0);
    fs::remove_file(f.file("main")).unwrap();
    store.refresh(&cwd);
    assert!(store.tree(None).is_empty());
}

#[test]
fn tool_lifecycle_and_bounded_activity() {
    let f = Fixture::new();
    f.meta("agent", &f.0);
    f.event("agent", "task_started");
    f.log("agent","response_item",json!({"type":"function_call","name":"spawn_agent","arguments":"{\"task_name\":\"test\",\"message\":\"gAAAAABxxx\"}"}));
    f.log(
        "agent",
        "response_item",
        json!({"type":"function_call","call_id":"wait1","name":"wait_agent"}),
    );
    let mut store = Store::new(f.0.clone());
    let cwd = normalize(&f.0);
    store.refresh(&cwd);
    let a = store.tree(None)[0].agent;
    assert_eq!(a.calls, 2);
    assert_eq!(a.status(Local::now()), Status::Waiting);
    assert_eq!(a.events[1].text, "→ test （本文非表示）");
    f.log(
        "agent",
        "response_item",
        json!({"type":"function_call_output","call_id":"wait1","output":"private"}),
    );
    f.log(
        "agent",
        "response_item",
        json!({"type":"reasoning","content":"private"}),
    );
    store.refresh(&cwd);
    let a = store.tree(None)[0].agent;
    assert_eq!(a.status(Local::now()), Status::Running);
    assert_eq!(a.events.len(), 3);
    assert!(!a.events[2].text.contains("private"));
    for _ in 0..HISTORY {
        f.event("agent", "task_started");
    }
    f.event("agent", "error");
    store.refresh(&cwd);
    let a = store.tree(None)[0].agent;
    assert_eq!(a.events.len(), HISTORY);
    assert_eq!(a.status(Local::now()), Status::Error);
}

#[test]
fn activity_filter_keeps_parents_and_hides_inactive_siblings() {
    let f = Fixture::new();
    f.meta("main", &f.0);
    f.event("main", "task_complete");
    for id in ["idle", "worker"] {
        f.log(
            id,
            "session_meta",
            json!({"id":id,"parent_thread_id":"main","cwd":f.0}),
        );
    }
    f.event("worker", "task_started");
    let store = f.store();
    let active = store.tree(Some(Local::now()));
    assert_eq!(active.len(), 2);
    assert_eq!(active[0].agent.meta.id, "main");
    assert_eq!(active[1].agent.meta.id, "worker");
    assert_eq!(active[1].branch, "└─");
    assert!(
        store
            .tree(Some(Local::now() + chrono::Duration::minutes(6)))
            .is_empty()
    );
}

#[test]
fn match_messages_without_counting_guardian_copies_or_losing_reports() {
    let f = Fixture::new();
    f.meta("main", &f.0);
    f.log(
        "dev",
        "session_meta",
        json!({"id":"dev","cwd":f.0,"agent_path":"/root/dev","parent_thread_id":"main"}),
    );
    f.log("audit","session_meta",json!({"id":"audit","cwd":f.0,"parent_thread_id":"main","source":{"subagent":{"other":"guardian"}}}));
    f.log("main","response_item",json!({"type":"function_call","name":"spawn_agent","arguments":{"task_name":"dev","message":"gAAAAABhidden"}}));
    f.log("dev","response_item",json!({"type":"agent_message","author":"/root","recipient":"/root/dev","content":[{"text":"Message Type: NEW_TASK\nPayload: first job"}]}));
    f.log("dev","response_item",json!({"type":"function_call","name":"send_message","arguments":{"target":"/root","message":"progress"}}));
    let incoming = json!({"type":"agent_message","author":"/root/dev","recipient":"/root","content":"Message Type: MESSAGE\nPayload: progress"});
    f.log("main", "response_item", incoming.clone());
    f.log("audit", "response_item", incoming);
    f.log("main","response_item",json!({"type":"agent_message","author":"/root/dev","recipient":"/root","content":"Message Type: FINAL_ANSWER\nPayload: complete"}));
    f.log("main","response_item",json!({"type":"function_call","name":"followup_task","arguments":{"target":"dev","message":"next job"}}));
    let store = f.store();
    let team = store.tree(None);
    let dev = team.iter().position(|r| r.agent.meta.id == "dev").unwrap();
    let guardian = team.iter().position(|r| r.agent.meta.guardian).unwrap();
    assert!(traffic::flows(&team, Some(guardian)).is_empty());
    let messages = traffic::flows(&team, None);
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[3].body, "first job");
    assert_eq!(messages[3].msg.kind, "起動");
    assert_eq!((messages[3].from, messages[3].to), (Some(0), Some(dev)));
    assert!(messages[2].received.is_some());
    assert_eq!((messages[2].from, messages[2].to), (Some(dev), Some(0)));
    assert_eq!(messages[1].msg.kind, "報告");
    assert!(messages[0].received.is_none());
}

#[test]
fn model_is_thread_local_and_tracks_nonempty_changes() {
    let f = Fixture::new();
    let cwd = normalize(&f.0);
    f.log(
        "main",
        "session_meta",
        json!({"id":"main","cwd":cwd,"model":"original"}),
    );
    f.log("child","session_meta",json!({"id":"child","cwd":cwd,"parent_thread_id":"main","subagent_history_start_ordinal":2}));
    f.log("child", "turn_context", json!({"model":"inherited"}));
    let mut store = Store::new(f.0.clone());
    store.refresh(&cwd);
    let rows = store.tree(None);
    assert_eq!(rows[0].agent.model(), "original");
    assert_eq!(rows[1].agent.model(), "未記録");
    f.log(
        "child",
        "event_msg",
        json!({"type":"thread_settings_applied","thread_settings":{"model":"configured"}}),
    );
    f.log("main", "turn_context", json!({"model":"updated"}));
    store.refresh(&cwd);
    let rows = store.tree(None);
    assert_eq!(rows[0].agent.model(), "updated");
    assert_eq!(rows[1].agent.model(), "configured");
    f.log("child", "token_usage_record", json!({"model":"actual"}));
    f.log("child", "turn_context", json!({"model":"  "}));
    store.refresh(&cwd);
    assert_eq!(store.tree(None)[1].agent.model(), "actual");
}

#[test]
fn longer_rewrite_moves_session_to_new_directory() {
    let f = Fixture::new();
    let cwd = normalize(&f.0);
    let other = normalize(f.0.join("2026"));
    f.meta("main", &cwd);
    f.event("main", "task_started");
    let mut store = f.store();

    fs::write(f.file("main"), "").unwrap();
    f.meta("main", &other);
    f.event("main", "task_started");
    f.event("main", "task_complete");
    store.refresh(&cwd);
    assert!(store.tree(None).is_empty());
    assert_eq!(store.directories(), std::slice::from_ref(&other));
    store.refresh(&other);
    assert_eq!(store.errors, 0);
    assert_eq!(store.tree(None)[0].agent.events.len(), 2);
}

#[cfg(unix)]
#[test]
fn replacement_with_identical_header_discards_old_body() {
    let f = Fixture::new();
    f.meta("main", &f.0);
    f.event("main", "task_started");
    fs::copy(f.file("main"), f.0.join("replacement")).unwrap();
    let mut store = f.store();
    let old_id = store.tree(None)[0].agent.events[0].id;

    fs::rename(f.0.join("replacement"), f.file("main")).unwrap();
    f.event("main", "task_complete");
    store.refresh(&normalize(&f.0));
    assert_eq!(store.errors, 0);
    let events = &store.tree(None)[0].agent.events;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].kind, "開始");
    assert_ne!(events[0].id, old_id);
}

#[test]
fn identical_requests_and_answers_keep_roles_and_merge_legacy_pairs() {
    let f = Fixture::new();
    f.meta("main", &f.0);
    let request = json!({"type":"user_message","message":"echo"});
    let user = json!({"type":"message","role":"user","content":"echo"});
    let agent = json!({"type":"agent_message","message":"echo"});
    let answer =
        json!({"type":"message","role":"assistant","phase":"final_answer","content":"echo"});
    for reverse in [false, true] {
        for (event, response) in [(&request, &user), (&agent, &answer)] {
            let mut pair = [("event_msg", event), ("response_item", response)];
            if reverse {
                pair.reverse();
            }
            for (kind, payload) in pair {
                f.log("main", kind, payload.clone());
            }
        }
    }
    let store = f.store();
    let events = &store.tree(None)[0].agent.events;
    assert_eq!(
        events.iter().map(|e| e.kind).collect::<Vec<_>>(),
        ["依頼", "回答", "依頼", "回答"]
    );
}

#[test]
fn longer_in_place_rewrite_with_identical_header_rebuilds_history() {
    let f = Fixture::new();
    f.meta("main", &f.0);
    let header = fs::read(f.file("main")).unwrap();
    f.event("main", "error");
    f.write("main", "{unfinished");
    let mut store = f.store();

    fs::write(f.file("main"), header).unwrap();
    f.event("main", "task_started");
    f.event("main", "task_complete");
    store.refresh(&normalize(&f.0));
    assert_eq!(store.errors, 0);
    let events = &store.tree(None)[0].agent.events;
    assert_eq!(
        events.iter().map(|e| e.kind).collect::<Vec<_>>(),
        ["開始", "完了"]
    );
}

#[test]
fn rewrite_before_unchanged_last_record_refreshes_token_usage() {
    let f = Fixture::new();
    f.meta("main", &f.0);
    f.log(
        "main",
        "event_msg",
        json!({"type":"token_count","info":{"total_token_usage":{"total_tokens":100}}}),
    );
    f.event("main", "task_complete");
    let mut store = f.store();
    assert_eq!(store.tree(None)[0].agent.usage.total, 100);

    let path = f.file("main");
    let original = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        original.replace(r#""total_tokens":100"#, r#""total_tokens":200"#),
    )
    .unwrap();
    f.event("main", "task_started");
    store.refresh(&normalize(&f.0));
    assert_eq!(store.errors, 0);
    assert_eq!(store.tree(None)[0].agent.usage.total, 200);
}
