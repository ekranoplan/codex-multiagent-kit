mod graph;
mod logs;
mod navigation;

use crate::{
    Options,
    agent::{HISTORY, Status},
    app::App,
    paths::normalize,
    store::{Row, Store},
    traffic, ui,
};
use chrono::Local;
use clap::Parser;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = env::temp_dir().join(format!(
            "{}-{}-{}",
            env!("CARGO_PKG_NAME"),
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::create_dir_all(dir.join("2026/12/26")).unwrap();
        Self(dir)
    }
    fn store(&self) -> Store {
        let mut store = Store::new(self.0.clone());
        store.refresh(&normalize(&self.0));
        store
    }

    fn file(&self, id: &str) -> PathBuf {
        self.0.join(format!("2026/12/26/rollout-{id}.jsonl"))
    }
    fn write(&self, id: &str, data: &str) {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.file(id))
            .unwrap()
            .write_all(data.as_bytes())
            .unwrap();
    }
    fn log(&self, id: &str, typ: &str, payload: Value) {
        let record = json!({"type":typ,"timestamp":Local::now().to_rfc3339(),"payload":payload});
        self.write(id, &format!("{record}\n"));
    }
    fn child(&self, id: &str, parent: &str) {
        self.log(
            id,
            "session_meta",
            json!({
                "id":id, "parent_thread_id":parent, "cwd":self.0,
                "agent_path":format!("/root/{id}")
            }),
        );
    }

    fn meta(&self, id: &str, cwd: &Path) {
        self.log(id, "session_meta", json!({"id":id,"cwd":cwd}));
    }
    fn event(&self, id: &str, kind: &str) {
        self.log(id, "event_msg", json!({"type":kind}));
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn render(app: &mut App, store: &Store, rows: &[Row], w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|frame| ui::draw(frame, app, store, rows))
        .unwrap();
    let mut text = String::new();
    for y in 0..h {
        let mut x = 0;
        while x < w {
            let symbol = term.backend().buffer()[(x, y)].symbol();
            text.push_str(symbol);
            x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
        }
        text.push('\n');
    }
    text
}
