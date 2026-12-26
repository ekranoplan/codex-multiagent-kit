use super::*;

#[test]
fn omitted_paths_leave_room_for_configuration_and_picker_includes_cwd() {
    let opts = Options::parse_from([env!("CARGO_PKG_NAME")]);
    assert!(opts.directory.is_none());
    assert!(opts.sessions.is_none());
    let store = Fixture::new().store();
    let choices = crate::app::Picker::default().choices(&store);
    assert!(choices.contains(&normalize(".")));
}

#[test]
fn keyboard_picker_and_terminal_sizes() {
    let f = Fixture::new();
    let cwd = normalize(&f.0);
    f.meta("one", &cwd);
    f.event("one", "task_started");
    f.log("one","response_item",json!({"type":"custom_tool_call","name":"exec","input":"tools.exec_command({cmd:'cargo test'})"}));
    let store = f.store();
    let rows = store.tree(None);
    let mut app = App::new(cwd.clone());
    let key =
        |app: &mut App, code| app.handle(KeyEvent::new(code, KeyModifiers::NONE), &store, &rows);
    key(&mut app, KeyCode::Down);
    assert_eq!(app.selected.as_deref(), Some("one"));
    key(&mut app, KeyCode::Tab);
    for (w, h) in [(20, 5), (52, 12), (75, 18), (80, 24), (160, 48)] {
        let text = render(&mut app, &store, &rows, w, h);
        if w >= 52 {
            assert!(text.contains("cargo test"));
        }
        if w >= 76 {
            assert!(text.contains("root"));
        }
    }
    key(&mut app, KeyCode::Char('d'));
    for c in "~/別の作業".chars() {
        key(&mut app, KeyCode::Char(c));
    }
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.cwd, normalize("~/別の作業"));
    assert!(app.selected.is_none() && app.refresh);
    assert!(!key(&mut app, KeyCode::Char('q')));
}

#[test]
fn route_sibling_messages_within_the_selected_tree() {
    let f = Fixture::new();
    let cwd = normalize(&f.0);
    for root in ["one", "two"] {
        f.meta(root, &cwd);
        for role in ["a", "b"] {
            let id = format!("{root}-{role}");
            f.log(&id,"session_meta",json!({"id":id,"cwd":cwd,"agent_path":format!("/root/{role}"),"parent_thread_id":root}));
        }
        f.log(&format!("{root}-a"),"response_item",json!({"type":"function_call","name":"send_message","arguments":{"target":"/root/b","message":root}}));
    }
    let store = f.store();
    let rows = store.tree(None);
    let mut app = App::new(cwd);
    for i in 0..2 {
        let current = app.team(&rows).unwrap();
        assert_eq!(i, current.index);
        assert_eq!(2, current.count);
        let team = current.rows;
        let flows = traffic::flows(team, None);
        assert_eq!(flows.len(), 1);
        assert_eq!(flows[0].body, team[0].agent.meta.id);
        assert_eq!(team[flows[0].to.unwrap()].agent.meta.name, "b");
        assert!(traffic::flows(team, Some(0)).is_empty());
        app.handle(
            KeyEvent::new(KeyCode::Char(']'), KeyModifiers::NONE),
            &store,
            &rows,
        );
    }
}

#[test]
fn empty_tree_stays_safe_in_graph_and_picker_modes() {
    let f = Fixture::new();
    let store = f.store();
    let rows = store.tree(None);
    let mut app = App::new(normalize(&f.0));
    let key =
        |app: &mut App, code| app.handle(KeyEvent::new(code, KeyModifiers::NONE), &store, &rows);
    assert!(app.team(&rows).is_none());
    key(&mut app, KeyCode::Char('g'));
    key(&mut app, KeyCode::Char(']'));
    assert!(!app.animating(&rows, 24));
    assert!(render(&mut app, &store, &rows, 80, 24).contains("Activity"));
    key(&mut app, KeyCode::Char('d'));
    assert!(!app.live());
    key(&mut app, KeyCode::Esc);
    assert!(app.live());
    assert_eq!(app.cursor(&rows), 0);
}

#[test]
fn team_choice_follows_thread_ids_across_reordering_and_filtering() {
    let f = Fixture::new();
    f.meta("parent", &f.0);
    f.child("busy", "parent");
    f.child("idle", "parent");
    f.event("busy", "task_started");
    f.meta("solo", &f.0);
    let mut store = f.store();
    let mut app = App::new(normalize(&f.0));
    let rows = store.tree(None);
    let initial = app.team(&rows).unwrap();
    assert_eq!(initial.rows[0].agent.meta.id, "parent");
    assert_eq!(initial.count, 2);
    let key =
        |app: &mut App, code| app.handle(KeyEvent::new(code, KeyModifiers::NONE), &store, &rows);
    key(&mut app, KeyCode::Char('['));
    assert_eq!(app.team(&rows).unwrap().rows[0].agent.meta.id, "solo");
    key(&mut app, KeyCode::Right);
    assert_eq!(app.selected.as_deref(), Some("solo"));
    // Force the other root to the top but keep the same selected thread.
    f.write("parent",r#"{"timestamp":"2099-01-01T00:00:00Z","type":"event_msg","payload":{"type":"task_complete"}}
"#);
    store.refresh(&app.cwd);
    let rows = store.tree(None);
    app.reconcile_selection(&rows);
    let solo = app.team(&rows).unwrap();
    assert_eq!((solo.index, solo.selected), (1, Some(0)));
    // A selection from the activity tree takes precedence over the last browsed team.
    app.selected = Some("idle".into());
    let parent = app.team(&rows).unwrap();
    assert_eq!(parent.rows[parent.selected.unwrap()].agent.meta.id, "idle");
    app.handle(
        KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE),
        &store,
        &rows,
    );
    let active = store.tree(app.active_only.then_some(app.now));
    app.reconcile_selection(&active);
    assert_eq!(app.cursor(&active), 0);
    let filtered = app.team(&active).unwrap();
    assert_eq!(filtered.count, 1);
    assert_eq!(filtered.rows[1].agent.meta.id, "busy");
    assert_eq!(filtered.selected, None);
}

#[test]
fn graph_animation_stops_while_paused_expanded_or_browsing() {
    let f = Fixture::new();
    f.meta("parent", &f.0);
    f.child("worker", "parent");
    let store = f.store();
    let rows = store.tree(None);
    let mut app = App::new(normalize(&f.0));
    let key =
        |app: &mut App, code| app.handle(KeyEvent::new(code, KeyModifiers::NONE), &store, &rows);
    assert!(!app.animating(&rows, 23));
    for (open, close) in [
        (KeyCode::Char(' '), KeyCode::Char(' ')),
        (KeyCode::Enter, KeyCode::Esc),
        (KeyCode::Char('d'), KeyCode::Esc),
        (KeyCode::Char('g'), KeyCode::Char('g')),
        (KeyCode::Char('v'), KeyCode::Char('v')),
    ] {
        assert!(app.animating(&rows, 24));
        key(&mut app, open);
        assert!(!app.animating(&rows, 24));
        key(&mut app, close);
        assert!(app.animating(&rows, 24));
    }
}

#[test]
fn paths_with_spaces_do_not_enable_snapshot() {
    let opts = Options::try_parse_from([
        env!("CARGO_PKG_NAME"),
        "~/project name",
        "--sessions",
        "~/session logs",
    ])
    .unwrap();
    assert!(!opts.once);
    assert_eq!(opts.directory.as_deref(), Some(Path::new("~/project name")));
    assert_eq!(opts.sessions.as_deref(), Some(Path::new("~/session logs")));
}

#[test]
fn terminal_requires_at_least_52_columns_and_12_rows() {
    let f = Fixture::new();
    let store = f.store();
    let mut app = App::new(normalize(&f.0));
    for (width, height) in [(51, 12), (52, 11)] {
        assert!(render(&mut app, &store, &[], width, height).contains("52×12"));
    }
    for focus in [true, false] {
        app.feed_focus = focus;
        let view = render(&mut app, &store, &[], 52, 12);
        assert!(view.contains(if focus { "Activity" } else { "Agents" }));
    }
    app.picker = Some(crate::app::Picker::default());
    assert!(render(&mut app, &store, &[], 52, 12).contains("作業ディレクトリを選択"));
}

#[test]
fn footer_prioritizes_warnings_over_read_errors() {
    let f = Fixture::new();
    let mut store = f.store();
    let mut app = App::new(normalize(&f.0));
    store.errors = 1;
    let view = render(&mut app, &store, &[], 52, 12);
    let footer = view.lines().last().unwrap();
    assert!(
        footer.contains("読取エラー 1 件") && footer.contains("q 終了"),
        "{footer}"
    );

    store.warning = Some("ログを読めません".into());
    let view = render(&mut app, &store, &[], 52, 12);
    assert_eq!(view.lines().last().unwrap().trim(), "ログを読めません");
}

#[test]
fn normal_footers_always_show_all_and_quit() {
    let f = Fixture::new();
    f.meta("main", &f.0);
    f.child("worker", "main");
    let store = f.store();
    let rows = store.tree(None);
    let mut app = App::new(normalize(&f.0));
    for graph in [true, false] {
        app.graph = Some(graph);
        for w in [52, 53, 75, 76, 80, 90, 100, 120] {
            let view = render(&mut app, &store, &rows, w, 12);
            let footer = view.lines().last().unwrap();
            assert!(
                footer.contains("a 全体") && footer.contains("q 終了"),
                "{footer}"
            );
            assert!(
                footer.contains(if graph { "g 活動" } else { "g 関係図" }),
                "{footer}"
            );
            if graph && w >= 80 {
                assert!(footer.contains("[] セッション"), "{footer}");
            }
        }
    }
}

fn press(app: &mut App, store: &Store, code: KeyCode) {
    app.handle(
        KeyEvent::new(code, KeyModifiers::NONE),
        store,
        &store.tree(app.active_only.then_some(app.now)),
    );
}

fn send(f: &Fixture, body: &str) {
    // All messages have the same time, sender, target and kind.
    let record = json!({
        "timestamp": "2026-12-26T00:00:00Z",
        "type": "response_item",
        "payload": {"type":"function_call", "name":"send_message",
                    "arguments":{"target":"worker", "message":body}}
    });
    f.write("parent", &format!("{record}\n"));
}

#[test]
fn live_history_keeps_the_selected_event_in_both_views() {
    use KeyCode::*;
    for graph in [true, false] {
        let f = Fixture::new();
        f.meta("parent", &f.0);
        f.child("worker", "parent");
        send(&f, "first-body");
        send(&f, "second-body");
        let mut store = f.store();
        let mut app = App::new(normalize(&f.0));
        app.graph = Some(graph);
        let view = |app: &mut App, store: &Store| render(app, store, &store.tree(None), 80, 24);
        assert!(view(&mut app, &store).contains("second-body"));
        if graph {
            press(&mut app, &store, Up);
            press(&mut app, &store, Enter);
        } else {
            press(&mut app, &store, Tab);
            press(&mut app, &store, Down);
        }
        // Refresh between input and drawing, then again while reading.
        for (position, body) in [(2, "third-body"), (3, "fourth-body")] {
            send(&f, body);
            store.refresh(&app.cwd);
            let screen = view(&mut app, &store);
            assert!(
                screen.contains("first-body") && !screen.contains("second-body"),
                "{screen}"
            );
            assert_eq!(app.position, position);
        }
        if graph {
            press(&mut app, &store, Esc);
            send(&f, "after-collapse");
            store.refresh(&app.cwd);
            assert!(view(&mut app, &store).contains("first-body"));
            assert_eq!(app.position, 4);
        }
        press(&mut app, &store, if graph { End } else { Home });
        assert!(view(&mut app, &store).contains(if graph {
            "after-collapse"
        } else {
            "fourth-body"
        }));
        send(&f, "fifth-body");
        store.refresh(&app.cwd);
        assert!(view(&mut app, &store).contains("fifth-body"));
        assert_eq!(app.position, 0);
        press(&mut app, &store, if graph { Up } else { Down });
        press(&mut app, &store, Char('a'));
        assert!(view(&mut app, &store).contains("fifth-body"));
        assert_eq!(app.position, 0);
    }
}

#[test]
fn expanded_latest_keeps_its_body_and_scroll_until_selection_changes() {
    use KeyCode::*;
    let f = Fixture::new();
    f.meta("parent", &f.0);
    f.child("worker", "parent");
    send(&f, &"long-body ".repeat(150));
    let mut store = f.store();
    let mut app = App::new(normalize(&f.0));
    let view = |app: &mut App, store: &Store| render(app, store, &store.tree(None), 52, 12);
    press(&mut app, &store, Enter);
    assert!(view(&mut app, &store).contains("long-body"));
    send(&f, "newer");
    store.refresh(&app.cwd);
    assert!(view(&mut app, &store).contains("long-body"));
    press(&mut app, &store, PageDown);
    send(&f, "newest");
    store.refresh(&app.cwd);
    assert!(view(&mut app, &store).contains("long-body"));
    assert_eq!((app.position, app.body_scroll), (2, 3));
    press(&mut app, &store, Right);
    assert!(view(&mut app, &store).contains("newest"));
    assert_eq!((app.position, app.body_scroll), (0, 0));
}

#[test]
fn history_eviction_and_filter_changes_clear_the_scroll() {
    let mut app = App::new(PathBuf::new());
    app.expanded = true;
    app.update_history([3, 2, 1].into_iter());
    app.position = 2;
    app.body_scroll = 6;
    app.update_history([4, 3, 2].into_iter());
    assert_eq!((app.position, app.body_scroll), (0, 0));

    app.position = 1;
    app.body_scroll = 3;
    app.handle(
        KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE),
        &Fixture::new().store(),
        &[],
    );
    app.update_history([5, 4, 3].into_iter());
    assert_eq!((app.position, app.body_scroll), (0, 0));
}
