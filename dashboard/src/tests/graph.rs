use super::*;

#[test]
fn role_graph_navigation_and_usage() {
    let f = Fixture::new();
    let cwd = normalize(&f.0);
    f.meta("main", &cwd);
    f.log(
        "dev",
        "session_meta",
        json!({"id":"dev","cwd":cwd,"agent_path":"/root/developer","parent_thread_id":"main"}),
    );
    f.event("dev", "task_started");
    f.log("dev","token_usage_record",json!({"thread_token_usage":{"total_tokens":321,"input_tokens":290,"cached_input_tokens":88,"output_tokens":31}}));
    f.log(
        "dev",
        "event_msg",
        json!({"type":"token_count","info":{"total_token_usage":{"total_tokens":201}}}),
    );
    f.log("main","response_item",json!({"type":"function_call","name":"spawn_agent","arguments":{"task_name":"developer","message":"work"}}));
    f.log("main","response_item",json!({"type":"agent_message","author":"/root/developer","recipient":"/root","content":format!("Message Type: FINAL_ANSWER\nPayload: {}","長いメッセージ".repeat(120))}));
    let store = f.store();
    let rows = store.tree(None);
    let mut app = App::new(cwd);
    let key =
        |app: &mut App, code| app.handle(KeyEvent::new(code, KeyModifiers::NONE), &store, &rows);
    let view = |app: &mut App, w, h| render(app, &store, &rows, w, h);
    let screen = view(&mut app, 80, 24);
    for label in [
        "主従関係",
        "developer",
        "実行中",
        "321 tok",
        "入力 290",
        "出力 31",
        "キャッシュ 88",
        "●┄",
        "◀━",
    ] {
        assert!(screen.contains(label), "{label}");
    }
    app.now += chrono::Duration::seconds(1);
    assert_ne!(screen, view(&mut app, 80, 24));
    key(&mut app, KeyCode::Left);
    assert_eq!(app.selected.as_deref(), Some("dev"));
    key(&mut app, KeyCode::Up);
    assert!(view(&mut app, 80, 24).contains("root → developer"));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::PageDown);
    for (w, h) in [(52, 12), (76, 21), (100, 25), (160, 45)] {
        assert!(view(&mut app, w, h).contains("長い"));
    }
    key(&mut app, KeyCode::Char('g'));
    assert!(view(&mut app, 80, 24).contains("Activity"));
}

#[test]
fn models_visible_in_graph_and_activity() {
    let f = Fixture::new();
    let cwd = normalize(&f.0);
    f.meta("main", &cwd);
    f.log("main", "turn_context", json!({"model":"gpt-6.3-astra"}));
    for i in 0..6 {
        let id = format!("role{i}");
        let model = if i == 0 {
            "codex-auto-review"
        } else {
            "gpt-6.3-astra"
        };
        f.log(&id,"session_meta",json!({"id":id,"cwd":cwd,"agent_path":format!("/root/{id}"),"parent_thread_id":"main","model":model}));
    }
    let store = f.store();
    let rows = store.tree(None);
    let mut app = App::new(cwd);
    let small = render(&mut app, &store, &rows, 80, 24);
    assert_eq!(small.matches("astra").count(), 6);
    assert!(small.contains("codex-auto-") && small.contains("review"));
    let wide = render(&mut app, &store, &rows, 120, 28);
    assert_eq!(wide.matches("gpt-6.3-astra").count(), 6);
    assert!(wide.contains("codex-auto-review"));
    app.selected = Some("role0".into());
    assert!(render(&mut app, &store, &rows, 52, 12).contains("codex-auto-review"));
    app.graph = Some(false);
    let activity = render(&mut app, &store, &rows, 80, 24);
    assert!(activity.contains("codex-auto-review"));
    assert_eq!(activity.matches("gpt-6.3-astra").count(), 6);
}

#[test]
fn shared_role_keeps_task_names_and_independent_selection() {
    let f = Fixture::new();
    let cwd = normalize(&f.0);
    f.meta("main", &cwd);
    for name in ["site", "weekly", "reviewer", "legacy", "a", "b"] {
        let mut meta = json!({
            "id":format!("thread-{name}"), "cwd":cwd, "parent_thread_id":"main",
            "agent_path":format!("/root/{name}"), "model":"gpt-6.3-astra"
        });
        match name {
            "site" => meta["agent_role"] = json!("developer"),
            "weekly" => {
                meta["agent_role"] = json!(" ");
                meta["source"] = json!({"subagent":{"thread_spawn":{"agent_role":"developer"}}});
            }
            "reviewer" => meta["agent_role"] = json!(name),
            _ => {}
        }
        f.log(name, "session_meta", meta);
    }
    for name in ["site", "weekly"] {
        f.log(
            "main",
            "response_item",
            json!({
                "type":"function_call", "name":"send_message",
                "arguments":{"target":name,"message":format!("job-{name}")}
            }),
        );
    }
    let store = f.store();
    let rows = store.tree(None);
    let mut app = App::new(cwd);
    for (w, h) in [(80, 24), (120, 30)] {
        let view = render(&mut app, &store, &rows, w, h);
        assert!(
            view.contains("(site)") && view.contains("(weekly)"),
            "{view}"
        );
        assert!(
            view.lines()
                .any(|line| line.matches("developer").count() == 2),
            "{view}"
        );
        assert_eq!(view.matches("astra").count(), 6, "{view}");
        assert!(!view.contains("(reviewer)"));
        assert!(view.contains("legacy"));
    }
    for name in ["site", "weekly"] {
        app.selected = Some(format!("thread-{name}"));
        let label = format!("developer({name})");
        for (w, h) in [(52, 12), (80, 24)] {
            let view = render(&mut app, &store, &rows, w, h);
            assert!(
                view.contains(&label) && view.contains(&format!("job-{name}")),
                "{view}"
            );
            assert!(view.contains("1/1"), "{view}");
        }
    }
    app.graph = Some(false);
    app.selected = None;
    let view = render(&mut app, &store, &rows, 80, 24);
    assert!(
        view.contains("developer(site)") && view.contains("developer(weekly)"),
        "{view}"
    );
    assert!(!view.contains("reviewer(reviewer)"));
}

#[test]
fn arcade_tracks_arbitrary_threads_and_switches_without_losing_focus() {
    let f = Fixture::new();
    let cwd = normalize(&f.0);
    f.meta("root", &cwd);
    for id in ["violet", "amber"] {
        f.log(
            id,
            "session_meta",
            json!({"id":id,"parent_thread_id":"root","cwd":cwd,
            "agent_role":"翻訳者","agent_path":format!("/root/{id}")}),
        );
        f.event(id, "task_started");
    }
    f.log(
        "violet",
        "response_item",
        json!({"type":"function_call","name":"send_message",
        "arguments":{"target":"/root/amber","message":"review draft"}}),
    );
    let store = f.store();
    let rows = store.tree(None);
    let mut app = App::new(cwd);
    let key = |app: &mut App, c| {
        app.handle(
            KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
            &store,
            &rows,
        )
    };
    let compact = render(&mut app, &store, &rows, 80, 23);
    assert!(!compact.contains("AGENT BASE"));
    for (w, h) in [(52, 24), (80, 25), (80, 26), (120, 29)] {
        let view = render(&mut app, &store, &rows, w, h);
        assert!(view.contains("AGENT BASE") && view.contains("▀▀"), "{view}");
        assert!(
            view.contains("(violet)") && view.contains("(amber)"),
            "{view}"
        );
        assert!(view.contains("review draft"));
        if w >= 80 {
            assert!(view.contains("チーム活動 60秒"));
        }
    }
    app.selected = Some("amber".into());
    app.tick = 4;
    let first = render(&mut app, &store, &rows, 80, 24);
    app.tick = 10;
    let next = render(&mut app, &store, &rows, 80, 24);
    assert_ne!(first.find('◆').unwrap(), next.find('◆').unwrap());
    key(&mut app, 'v');
    let classic = render(&mut app, &store, &rows, 80, 24);
    assert!(!classic.contains("AGENT BASE"));
    assert!(classic.contains("review draft"));
    key(&mut app, 'v');
    assert_eq!(app.selected.as_deref(), Some("amber"));
    assert_eq!(render(&mut app, &store, &rows, 80, 24), next);
    app.selected = Some("root".into());
    assert!(render(&mut app, &store, &rows, 80, 24).contains("直近の活動"));
}

#[test]
fn timeline_groups_by_parent_turn_without_changing_message_navigation() {
    let f = Fixture::new();
    let cwd = normalize(&f.0);
    f.meta("main", &cwd);
    f.log(
        "worker",
        "session_meta",
        json!({"id":"worker","cwd":cwd,"parent_thread_id":"main","agent_path":"/root/worker"}),
    );
    let log = |id: &str, sec: u8, ty: &str, p: Value| {
        let timestamp = format!("2026-12-26T10:05:{sec:02}+09:00");
        f.write(
            id,
            &format!("{}\n", json!({"timestamp":timestamp,"type":ty,"payload":p})),
        );
    };
    let send = |sec, body| {
        log(
            "worker",
            sec,
            "response_item",
            json!({
                "type":"function_call","name":"send_message","arguments":{"target":"/root","message":body}
            }),
        )
    };
    log(
        "main",
        1,
        "event_msg",
        json!({"type":"task_started","turn_id":"a"}),
    );
    log("main", 2, "turn_context", json!({"turn_id":"a"}));
    send(3, "first");
    log(
        "worker",
        4,
        "event_msg",
        json!({"type":"task_started","turn_id":"b"}),
    );
    send(5, "second");
    log(
        "main",
        6,
        "event_msg",
        json!({"type":"turn_started","turn_id":"c"}),
    );
    log("main", 7, "turn_context", json!({"turn_id":"d"}));
    send(8, "third");
    let store = f.store();
    let rows = store.tree(None);
    let mut app = App::new(cwd);
    let screen = render(&mut app, &store, &rows, 110, 35);
    assert!(screen.contains("通信  ·  Turn 3"), "{screen}");
    assert_eq!(screen.matches("── Turn 1 ").count(), 1);
    assert!(!screen.contains("Turn 2"));
    assert!(screen.find("── Turn 1 ").unwrap() < screen.find("── Turn 3 ").unwrap());
    assert!(screen.contains("3/3") && screen.contains("third"));
    app.selected = Some("worker".to_string());
    let press =
        |app: &mut App, code| app.handle(KeyEvent::new(code, KeyModifiers::NONE), &store, &rows);
    press(&mut app, KeyCode::Up);
    for (w, h) in [(52, 12), (80, 24), (120, 33)] {
        let screen = render(&mut app, &store, &rows, w, h);
        assert!(
            screen.contains("通信  ·  Turn 1")
                && screen.contains("2/3")
                && screen.contains("second"),
            "{screen}"
        );
    }
    press(&mut app, KeyCode::Enter);
    let screen = render(&mut app, &store, &rows, 80, 24);
    assert!(screen.contains("Turn 1") && screen.contains("second"));
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char('v'));
    let screen = render(&mut app, &store, &rows, 80, 24);
    assert!(screen.contains("通信  ·  Turn 3") && screen.contains("third"));
}

#[test]
fn activity_fallback_keeps_turn_numbers_after_history_rolls_over() {
    let f = Fixture::new();
    let cwd = normalize(&f.0);
    f.meta("main", &cwd);
    f.event("main", "task_started");
    for _ in 0..HISTORY {
        f.event("main", "task_complete");
    }
    let mut store = Store::new(f.0.clone());
    store.refresh(&cwd);
    let mut app = App::new(cwd.clone());
    app.graph = Some(true);
    let screen = render(&mut app, &store, &store.tree(None), 80, 24);
    assert!(screen.contains("── Turn 1 "), "{screen}");
    f.event("main", "turn_started");
    store.refresh(&cwd);
    let screen = render(&mut app, &store, &store.tree(None), 80, 24);
    assert!(screen.contains("── Turn 2 "), "{screen}");
}

#[test]
fn arcade_packs_each_agents_status_age_and_tokens_into_one_row() {
    let f = Fixture::new();
    f.meta("root", &f.0);
    let at = Local::now();
    for i in 0..6 {
        let id = format!("agent{i}");
        for (kind, payload) in [
            (
                "session_meta",
                json!({
                    "id": id, "parent_thread_id":"root", "cwd":f.0,
                    "agent_path":format!("/root/{id}"), "agent_role":"worker", "model":"long-model-name"
                }),
            ),
            (
                "token_usage_record",
                json!({"thread_token_usage":{"total_tokens":1200}}),
            ),
            ("event_msg", json!({"type":"task_complete"})),
        ] {
            let record = json!({"timestamp":at.to_rfc3339(),"type":kind,"payload":payload});
            f.write(&id, &format!("{record}\n"));
        }
    }
    f.log(
        "root",
        "response_item",
        json!({"type":"function_call","name":"send_message",
        "arguments":{"target":"agent0","message":"check"}}),
    );
    let store = f.store();
    let rows = store.tree(None);
    let mut app = App::new(normalize(&f.0));
    app.now = at + chrono::Duration::seconds(5);
    for (width, visible, expected) in [
        (52, 4, "✓ 5s 1.2k"),
        (72, 6, "✓ 5s 1.2k"),
        (96, 6, "✓ 完了 5s 1.2k"),
        (120, 6, "✓ 完了 5s 1.2k tok"),
        (180, 6, "✓ 完了 5秒前 1.2k tok"),
    ] {
        for height in [24, 25, 26, 28, 29, 40] {
            let screen = render(&mut app, &store, &rows, width, height);
            let lines: Vec<_> = screen.lines().collect();
            let total = lines
                .iter()
                .position(|line| line.contains("チーム計"))
                .unwrap();
            let sprite_rows = if height < 26 { 3 } else { 4 };
            let model_rows = if width < 120 { 2 } else { 1 };
            // Header, supervisor, wire, sprite, role, name, model, one metadata row.
            assert_eq!(
                total,
                2 + 3 + 1 + sprite_rows + 2 + model_rows + 1,
                "{screen}"
            );
            assert_eq!(
                lines[total - 1].matches(expected).count(),
                visible,
                "{screen}"
            );
            assert_eq!(
                lines[total - 2].matches("name").count(),
                visible,
                "{screen}"
            );
            assert!(lines[total].contains("7200 tok"), "{screen}");
            assert!(lines[total + 1].contains("通信"), "{screen}");
        }
    }

    app.arcade = false;
    let classic = render(&mut app, &store, &rows, 180, 40);
    assert!(
        classic
            .lines()
            .any(|line| line.matches("✓ 完了").count() == 6 && !line.contains("tok"))
    );
    assert!(
        classic
            .lines()
            .any(|line| line.matches("1.2k tok").count() == 6 && !line.contains("完了"))
    );
}

#[test]
fn crowded_arcade_distinguishes_all_statuses_without_text() {
    let f = Fixture::new();
    f.meta("main", &f.0);
    for (id, event) in [
        ("stale", "task_started"),
        ("idle", ""),
        ("stopped", "turn_aborted"),
        ("failed", "error"),
    ] {
        f.child(id, "main");
        if !event.is_empty() {
            f.event(id, event);
        }
        f.log(
            id,
            "token_usage_record",
            json!({"thread_token_usage":{"total_tokens":1_200_000}}),
        );
    }
    let store = f.store();
    let rows = store.tree(None);
    let mut app = App::new(normalize(&f.0));
    app.now += chrono::Duration::minutes(10);
    let view = render(&mut app, &store, &rows, 52, 24);
    let line = view
        .lines()
        .find(|line| line.matches("10m").count() == 4)
        .unwrap();
    for symbol in ["◌", "○", "×", "!"] {
        assert!(line.contains(&format!("{symbol} 10m 1.20M")), "{view}");
    }
}
