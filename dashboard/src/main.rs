mod agent;
mod app;
mod config;
mod paths;
mod store;
mod traffic;
mod ui;

use std::{
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use app::App;
use chrono::Local;
use clap::Parser;
use crossterm::event::{self, Event, KeyEventKind};
use paths::{DEFAULT_DIR, display_path, normalize};
use store::Store;

const REFRESH_INTERVAL: Duration = Duration::from_secs(1);
const FRAME_INTERVAL: Duration = Duration::from_millis(160);

#[derive(Parser)]
#[command(version, about = "Codex の親・サブエージェントの活動を監視します")]
struct Options {
    /// 監視対象の作業ディレクトリ（既定は起動時のディレクトリ）
    directory: Option<PathBuf>,
    /// セッションログの保存先（既定は ~/.codex/sessions）
    #[arg(long)]
    sessions: Option<PathBuf>,
    /// 指定時のみ読み込む JSON 設定ファイル（コマンドラインの指定を優先）
    #[arg(long, value_name = "PATH")]
    config: Option<PathBuf>,
    /// 現在の状態を標準出力に表示して終了
    #[arg(long)]
    once: bool,
}

fn snapshot(store: &Store, cwd: &Path) -> io::Result<()> {
    if let Some(error) = &store.warning {
        return Err(io::Error::other(error.clone()));
    }
    let rows = store.tree(None);
    let now = Local::now();
    println!("{}  ·  {} agents", display_path(cwd), rows.len());
    for row in rows {
        let a = row.agent;
        println!(
            "{}{}  {}  {}  {}  {}  role={}  model={}  tools={}  tokens={}  {}",
            row.branch,
            a.meta.name,
            a.meta.nickname,
            a.meta.short_id(),
            a.status(now).label(),
            a.last.format("%F %T"),
            if a.meta.role.is_empty() {
                "未記録"
            } else {
                &a.meta.role
            },
            a.model(),
            a.calls,
            a.usage.total,
            a.events.back().map_or("", |e| &e.text)
        );
    }
    if store.errors > 0 {
        eprintln!("読み取りエラー {} 件", store.errors);
    }
    Ok(())
}

fn run(terminal: &mut ratatui::DefaultTerminal, mut store: Store, mut app: App) -> io::Result<()> {
    let mut next_refresh = Instant::now();
    let mut next_frame = next_refresh;
    loop {
        if app.refresh || Instant::now() >= next_refresh {
            if app.refresh || app.live() {
                store.refresh(&app.cwd);
                app.now = Local::now();
            }
            app.refresh = false;
            next_refresh = Instant::now() + REFRESH_INTERVAL;
        }
        let rows = store.tree(app.active_only.then_some(app.now));
        app.reconcile_selection(&rows);
        let mut wake = next_refresh;
        if app.animating(&rows, terminal.size()?.height) {
            let now = Instant::now();
            if now >= next_frame {
                app.tick = app.tick.wrapping_add(1);
                next_frame = now + FRAME_INTERVAL;
            }
            wake = wake.min(next_frame);
        }
        terminal.draw(|frame| ui::draw(frame, &mut app, &store, &rows))?;
        if event::poll(wake.saturating_duration_since(Instant::now()))?
            && let Event::Key(key) = event::read()?
            && key.kind != KeyEventKind::Release
            && !app.handle(key, &store, &rows)
        {
            return Ok(());
        }
    }
}

fn main() -> io::Result<()> {
    let opts = Options::parse();
    let config = opts
        .config
        .as_deref()
        .map(config::load)
        .transpose()?
        .unwrap_or_default();
    let cwd = normalize(
        opts.directory
            .or(config.directory)
            .unwrap_or_else(|| DEFAULT_DIR.into()),
    );
    let sessions = opts
        .sessions
        .or(config.sessions)
        .unwrap_or_else(|| "~/.codex/sessions".into());
    let mut store = Store::new(normalize(sessions));
    if opts.once {
        store.refresh(&cwd);
        return snapshot(&store, &cwd);
    }
    if !io::stdout().is_terminal() || !io::stdin().is_terminal() {
        return Err(io::Error::other(
            "端末で実行するか --once を指定してください",
        ));
    }
    let mut terminal = ratatui::init();
    let result = run(&mut terminal, store, App::new(cwd));
    ratatui::restore();
    result
}

#[cfg(test)]
mod tests;
