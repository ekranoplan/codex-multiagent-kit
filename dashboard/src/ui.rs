mod activity;
mod graph;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Style, Stylize},
    text::Line,
    widgets::{Block, BorderType, Clear, Paragraph, Wrap},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{
    agent::{Activity, Agent, Status, Time},
    app::{App, Picker, Team},
    paths::display_path,
    store::{Row, Store, age},
};

const AQUA: Color = Color::Indexed(80);
const GREEN: Color = Color::Indexed(114);
const GOLD: Color = Color::Indexed(221);
const RED: Color = Color::Indexed(210);
const BLUE: Color = Color::Indexed(111);
const MUTED: Color = Color::Indexed(246);
const INK: Color = Color::Indexed(234);
const BAR: Color = Color::Indexed(236);
const MARK: Color = Color::Indexed(24);
const WHITE: Color = Color::Indexed(255);

fn color(status: Status) -> Color {
    match status {
        Status::Running => GREEN,
        Status::Waiting => GOLD,
        Status::Done => AQUA,
        Status::Error | Status::Aborted => RED,
        _ => MUTED,
    }
}

fn clip(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.into();
    }
    if width == 0 {
        return String::new();
    }
    let mut left = width - 1;
    let mut result: String = text
        .chars()
        .take_while(|c| {
            let size = c.width().unwrap_or(0);
            if size > left {
                return false;
            }
            left -= size;
            true
        })
        .collect();
    result.push('…');
    result
}

fn panel(f: &mut Frame, area: Rect, title: String, focus: bool) -> Rect {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(if focus { AQUA } else { Color::Indexed(240) })
        .title(
            Line::from(format!(" {title} "))
                .bold()
                .fg(if focus { AQUA } else { WHITE }),
        );
    let inner = block.inner(area);
    f.render_widget(block, area);
    inner
}

fn show(f: &mut Frame, area: Rect, y: u16, line: Line, selected: bool) {
    if y >= area.height {
        return;
    }
    let style = if selected {
        Style::new().bg(MARK).fg(WHITE)
    } else {
        Style::default()
    };
    f.render_widget(
        Paragraph::new(line).style(style),
        Rect::new(area.x, area.y + y, area.width, 1),
    );
}

// Keep the selected row near the middle without leaving empty space at either end.
fn window_start(index: usize, count: usize, len: usize) -> usize {
    index
        .saturating_sub(count / 2)
        .min(len.saturating_sub(count))
}

fn header(f: &mut Frame, area: Rect, app: &App, rows: &[Row], arcade_team: Option<&Team>) {
    let now = app.now;
    let (mode, col) = if !app.live() {
        ("Ⅱ PAUSE", GOLD)
    } else {
        ("● LIVE", GREEN)
    };
    let width = area.width as usize;
    let clock = now.format("  %T ").to_string();
    let path = display_path(&app.cwd);
    let brand = if arcade_team.is_some() {
        " ▟▛ AGENT BASE "
    } else {
        " CODEX "
    };
    let space = width.saturating_sub(brand.width() + clock.width() + mode.width() + 4);
    let path = clip(&path, space);
    let pad = " ".repeat(space.saturating_sub(path.width()));
    let line = Line::from(vec![
        brand.fg(INK).bg(AQUA).bold(),
        format!("  {path}{pad}  ").fg(WHITE).bold(),
        mode.fg(col).bold(),
        clock.fg(WHITE),
    ])
    .bg(BAR);
    show(f, area, 0, line, false);
    let mut stats = vec![if app.active_only {
        format!(" 稼働中と親 {}  ", rows.len()).fg(GOLD).bold()
    } else {
        format!(" 全 {}  ", rows.len()).bold()
    }];
    for s in [
        Status::Running,
        Status::Waiting,
        Status::Done,
        Status::Aborted,
        Status::Error,
        Status::Stale,
        Status::Idle,
    ] {
        let count = rows.iter().filter(|r| r.agent.status(now) == s).count();
        if count > 0 || matches!(s, Status::Running | Status::Done) {
            stats.push(format!("{} {}  ", s.label(), count).fg(color(s)));
        }
    }
    let mut line = Line::from(stats);
    if let Some(group) = arcade_team
        && app.selected.is_none()
        && width >= line.width() + 34
    {
        let team = group.rows;
        let mut bins = [0usize; 15];
        for event in team.iter().flat_map(|row| row.agent.events.iter().rev()) {
            let seconds = (now - event.at).num_seconds();
            if (0..60).contains(&seconds) {
                bins[14 - seconds as usize / 4] += 1;
            }
        }
        let max = bins.iter().copied().max().unwrap_or(0).max(1);
        let glyphs = ['·', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
        let spark: String = bins.iter().map(|n| glyphs[(8 * n).div_ceil(max)]).collect();
        let label = "チーム活動 60秒 ";
        line.push_span(" ".repeat(width - line.width() - label.width() - bins.len() - 1));
        line.push_span(label.fg(MUTED));
        line.push_span(spark.fg(AQUA));
    } else if let Some(i) = app.selection(rows) {
        let model = format!("モデル {} ", rows[i].agent.model());
        let room = width.saturating_sub(line.width());
        if room >= model.width() {
            line.push_span(" ".repeat(room - model.width()));
            line.push_span(model.fg(BLUE).bold());
        }
    }
    show(f, area, 1, line, false);
}

fn activity_color(kind: &str) -> Color {
    match kind {
        "起動" | "送信" | "受信" => GOLD,
        "依頼" | "開始" => GREEN,
        "中断" | "エラー" => RED,
        "回答" | "進捗" | "完了" => AQUA,
        _ => BLUE,
    }
}

fn directory_picker(f: &mut Frame, picker: &Picker, store: &Store) {
    let screen = f.area();
    let width = screen.width.saturating_sub(4).min(90);
    let height = screen.height.saturating_sub(2).min(22);
    let popup = Rect::new(
        (screen.width - width) / 2,
        (screen.height - height) / 2,
        width,
        height,
    );
    f.render_widget(Clear, popup);
    f.render_widget(Block::new().bg(INK), popup);
    let area = panel(f, popup, "作業ディレクトリを選択".into(), true);
    let query = if picker.query.is_empty() {
        "検索 または パスを入力".fg(MUTED)
    } else {
        picker.query.as_str().fg(WHITE)
    };
    show(
        f,
        area,
        0,
        Line::from(vec![" / ".fg(AQUA), query, "▏".fg(AQUA)]),
        false,
    );
    let count = area.height.saturating_sub(3) as usize;
    let choices = picker.choices(store);
    let top = window_start(picker.index, count, choices.len());
    if choices.is_empty() {
        show(f, area, 2, "  該当なし".into(), false);
    }
    for (i, path) in choices.iter().enumerate().skip(top).take(count) {
        let selected = picker.index == i;
        let marker = if selected { "▸ " } else { "  " };
        let name = display_path(path);
        show(
            f,
            area,
            2 + (i - top) as u16,
            Line::from(format!("{marker}{name}")),
            selected,
        );
    }
    show(
        f,
        area,
        area.height - 1,
        Line::from(" ↑↓ 選択   Enter 決定   Esc 戻る   Ctrl+U クリア").fg(AQUA),
        false,
    );
}

pub fn draw(f: &mut Frame, app: &mut App, store: &Store, rows: &[Row]) {
    let screen = f.area();
    if screen.width < 52 || screen.height < 12 {
        f.render_widget(
            Paragraph::new("端末を 52×12 以上にしてください (q 終了)"),
            screen,
        );
        return;
    }
    let [top, body, footer] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(screen);
    let team = if app.graphical(rows) {
        app.team(rows)
    } else {
        None
    };
    let graph = team.is_some();
    let arcade = team.as_ref().filter(|_| app.arcade_at(screen.height));
    if arcade.is_some() {
        f.render_widget(Block::new().bg(Color::Rgb(13, 18, 33)).fg(WHITE), screen);
    }
    header(f, top, app, rows, arcade);
    if let Some(group) = team {
        graph::draw(f, body, app, &group);
    } else {
        activity::draw(f, body, app, rows);
    }
    footer_help(f, footer, graph, store);
    if let Some(picker) = &app.picker {
        directory_picker(f, picker, store);
    }
}

fn footer_help(f: &mut Frame, area: Rect, graph: bool, store: &Store) {
    let line = if let Some(warning) = &store.warning {
        Line::from(format!(" {warning}")).fg(RED)
    } else if store.errors > 0 {
        Line::from(format!(
            " 読取エラー {} 件  │  d 監視先   r 更新   q 終了",
            store.errors
        ))
        .fg(GOLD)
    } else {
        Line::from(key_guide(graph, usize::from(area.width))).fg(WHITE)
    };
    show(f, area, 0, line.bg(BAR), false);
}

fn key_guide(graph: bool, width: usize) -> &'static str {
    let guides: &[&str] = if graph {
        &[
            " ←→ 選択  ↑↓ 通信  Enter 本文  [] セッション  v 表示  g 活動  a 全体  d 監視先  f 絞込  q 終了",
            " ←→ 選択 ↑↓ 通信 Enter 本文 [] セッション v 表示 g 活動 a 全体 d 監視先 f 絞込 q 終了",
            " ←→選択 ↑↓通信 Enter本文 [] セッション v表示 g 活動 a 全体 d監視先 f絞込 q 終了",
            " ←→ 選択 ↑↓ 通信 Enter 本文 v 表示 g 活動 a 全体 d 監視先 q 終了",
            " ←→選択 ↑↓通信 v 表示 g 活動 a 全体 d 監視先 q 終了",
        ]
    } else {
        &[
            " ↑↓ 選択  Tab 詳細  g 関係図  a 全体  d 監視先  f 絞込  Space 停止  q 終了",
            " ↑↓ 選択 Tab 切替 g 関係図 a 全体 d 監視先 q 終了",
        ]
    };
    guides
        .iter()
        .copied()
        .find(|s| s.width() <= width)
        .unwrap_or(" a 全体 q 終了")
}
