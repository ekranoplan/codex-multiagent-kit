//! Activity tree and reverse-chronological event feed.
use super::*;

pub(super) fn draw(f: &mut Frame, body: Rect, app: &mut App, rows: &[Row]) {
    let now = app.now;
    if body.width >= 76 {
        let [left, right] = Layout::horizontal([
            Constraint::Length((body.width / 3).clamp(32, 42)),
            Constraint::Min(1),
        ])
        .areas(body);
        tree(f, left, app, rows, now);
        feed(f, right, app, rows, now);
    } else if app.feed_focus {
        feed(f, body, app, rows, now);
    } else {
        tree(f, body, app, rows, now);
    }
}

pub(super) fn recent<'a>(
    rows: &[Row<'a>],
    selected: Option<usize>,
    per_agent: usize,
) -> Vec<(&'a Agent, &'a Activity)> {
    let mut items: Vec<_> = rows
        .iter()
        .enumerate()
        .filter(|(i, _)| selected.is_none_or(|id| id == *i))
        .flat_map(|(_, row)| {
            row.agent
                .events
                .iter()
                .rev()
                .take(per_agent)
                .map(move |e| (row.agent, e))
        })
        .collect();
    items.sort_by_key(|(_, e)| std::cmp::Reverse(e.at));
    items
}

fn tree(f: &mut Frame, area: Rect, app: &App, rows: &[Row], now: Time) {
    let index = app.cursor(rows);
    let area = panel(
        f,
        area,
        if index == 0 {
            format!("Agents  ·  {}", rows.len())
        } else {
            format!("Agents  {index}/{}", rows.len())
        },
        !app.feed_focus,
    );
    let width = usize::from(area.width);
    let available = area.height as usize;
    let height = if available >= (rows.len() + 1) * 2 || available >= 14 {
        2
    } else {
        1
    };
    let count = available / height;
    let offset = window_start(index, count, rows.len() + 1);
    for i in offset..(offset + count).min(rows.len() + 1) {
        let y = ((i - offset) * height) as u16;
        let selected = i == index;
        let marker = if selected { "▸ " } else { "  " };
        if i == 0 {
            show(
                f,
                area,
                y,
                Line::from(format!("{marker}すべての活動")).fg(AQUA).bold(),
                selected,
            );
            continue;
        }
        let row = &rows[i - 1];
        let a = row.agent;
        let s = a.status(now);
        let name = clip(
            &format!("{}{}", row.branch, a.meta.label()),
            width.saturating_sub(3 + s.label().width()),
        );
        let pad = " ".repeat(width.saturating_sub(3 + name.width() + s.label().width()));
        show(
            f,
            area,
            y,
            Line::from(vec![
                marker.into(),
                name.bold(),
                pad.into(),
                s.label().fg(color(s)),
            ]),
            selected,
        );
        if height == 2 {
            let id = if a.meta.nickname.is_empty() || a.meta.name == a.meta.nickname {
                a.meta.short_id()
            } else {
                &a.meta.nickname
            };
            let elapsed = age(now, a.last);
            let model = clip(a.model(), width.saturating_sub(elapsed.width() + 4));
            let space = width.saturating_sub(model.width() + elapsed.width() + 3);
            let id = if id.width() + 2 <= space { id } else { "" };
            let pad = " ".repeat(space.saturating_sub(id.width() + 1));
            show(
                f,
                area,
                y + 1,
                Line::from(vec![
                    format!("  {model} ").fg(if selected { WHITE } else { BLUE }),
                    format!("{id}{pad}{elapsed}").fg(if selected { WHITE } else { MUTED }),
                ]),
                selected,
            );
        }
    }
}

fn feed(f: &mut Frame, area: Rect, app: &mut App, rows: &[Row], now: Time) {
    let index = app.selection(rows);
    let selected = index.map(|i| rows[i].agent);
    let items = recent(rows, index, usize::MAX);
    app.update_history(items.iter().map(|(_, event)| event.id));
    let name = selected.map_or_else(|| "全体".into(), |a| a.meta.label());
    let title = format!(
        "Activity  ·  {}  {}/{}",
        clip(&name, 18),
        (app.position + 1).min(items.len()),
        items.len()
    );
    let mut area = panel(f, area, title, app.feed_focus);
    if rows.is_empty() {
        let message = if app.active_only {
            "\n  稼働中のエージェントはいません。\n\n  f  完了したエージェントも表示"
        } else {
            "\n  このディレクトリの記録はまだありません。\n  新着ログを待っています。\n\n  d  監視先を変更"
        };
        f.render_widget(
            Paragraph::new(message).wrap(Wrap { trim: false }).fg(MUTED),
            area,
        );
        return;
    }
    if let Some(a) = selected {
        let details = format!(
            " {}  ·  {}  ·  {} calls  ·  {} tok",
            a.meta.short_id(),
            a.model(),
            a.calls,
            a.usage.total
        );
        show(f, area, 0, Line::from(details).fg(AQUA), false);
        area.y += 1;
        area.height = area.height.saturating_sub(1);
    }
    if items.is_empty() {
        show(f, area, 0, "  イベント待ち".fg(MUTED).into(), false);
        return;
    }
    let mut y = 0;
    let width = area.width as usize;
    for (i, (a, e)) in items.iter().skip(app.position).enumerate() {
        let expanded = i == 0 && app.feed_focus;
        let body_width = width.saturating_sub(2).max(1);
        let h = if expanded {
            let lines = e.text.width().div_ceil(body_width);
            (1 + lines + usize::from(lines > 1))
                .clamp(2, 7)
                .min(area.height as usize) as u16
        } else {
            2
        };
        if y + h > area.height {
            break;
        }
        let rect = Rect::new(area.x, area.y + y, area.width, h);
        event(f, rect, a, e, now, selected.is_some(), expanded);
        y += h;
    }
}

fn event(
    f: &mut Frame,
    area: Rect,
    a: &Agent,
    e: &Activity,
    now: Time,
    filtered: bool,
    expanded: bool,
) {
    let stamp = if e.at.date_naive() == now.date_naive() {
        e.at.format("%T")
    } else {
        e.at.format("%m/%d %H:%M")
    };
    let who = if filtered {
        String::new()
    } else if a.meta.name == "root" {
        format!("root · {}", a.meta.short_id())
    } else {
        a.meta.label()
    };
    let progress = if e.in_progress() && matches!(a.status(now), Status::Running | Status::Waiting)
    {
        format!("  … {}s", (now - e.at).num_seconds().max(0))
    } else {
        String::new()
    };
    let label = Line::from(vec![
        format!(" {stamp}  ").fg(MUTED),
        e.kind.fg(activity_color(e.kind)).bold(),
        format!("  {who}").bold(),
        progress.fg(GOLD),
    ]);
    show(f, area, 0, label, expanded);
    if expanded {
        f.render_widget(
            Paragraph::new(e.text.as_str())
                .wrap(Wrap { trim: true })
                .fg(WHITE)
                .bg(BAR),
            Rect::new(
                area.x + 1,
                area.y + 1,
                area.width.saturating_sub(2),
                area.height - 1,
            ),
        );
    } else {
        show(
            f,
            area,
            1,
            Line::from(format!(
                "   {}",
                clip(&e.text, (area.width as usize).saturating_sub(4))
            )),
            false,
        );
    }
}
