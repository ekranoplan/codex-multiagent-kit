use super::*;

fn route(team: &[Row], flow: &Flow, limit: usize) -> String {
    let name = |i: Option<usize>| {
        clip(
            i.map_or(&flow.msg.peer, |i| &team[i].agent.meta.name),
            limit,
        )
    };
    format!("{} → {}", name(flow.from), name(flow.to))
}

enum TimelineRow {
    Divider(usize, Time),
    Item(usize),
}

// Group the visible entries using the team's clock, even for a filtered child.
fn timeline_rows(root: &Agent, times: impl Iterator<Item = (usize, Time)>) -> Vec<TimelineRow> {
    let mut rows = Vec::new();
    let mut previous = None;
    for (index, time) in times {
        let turn = root.turn_at(time);
        if turn != previous
            && let Some((number, start)) = turn
        {
            rows.push(TimelineRow::Divider(number, start));
        }
        rows.push(TimelineRow::Item(index));
        previous = turn;
    }
    rows
}

fn divider(f: &mut Frame, area: Rect, y: u16, number: usize, start: Time) {
    let label = format!(" Turn {number}  {} ", start.format("%H:%M:%S"));
    let rule = "─".repeat((area.width as usize).saturating_sub(label.width() + 2));
    show(
        f,
        area,
        y,
        Line::from(vec![
            "──".fg(AQUA),
            label.fg(INK).bg(AQUA).bold(),
            rule.fg(AQUA),
        ]),
        false,
    );
}

fn recent(f: &mut Frame, area: Rect, team: &[Row], selected: Option<usize>) {
    let root = team[0].agent;
    let inner = panel(f, area, "直近の活動  ·  通信なし".into(), false);
    let events = activity::recent(team, selected, inner.height as usize);
    if events.is_empty() {
        show(f, inner, 0, "  イベント待ち".fg(MUTED).into(), false);
    }
    let rows = timeline_rows(root, events.iter().map(|(_, e)| e.at).enumerate());
    for (y, row) in rows.into_iter().take(inner.height as usize).enumerate() {
        let (agent, e) = match row {
            TimelineRow::Divider(n, start) => {
                if y + 1 < inner.height as usize {
                    divider(f, inner, y as u16, n, start);
                }
                continue;
            }
            TimelineRow::Item(i) => events[i],
        };
        let mut line = Line::from(vec![
            format!(" {}  ", e.at.format("%T")).fg(MUTED),
            e.kind.fg(activity_color(e.kind)),
            format!("  {}  ", clip(&agent.meta.name, 12))
                .fg(AQUA)
                .bold(),
        ]);
        line.push_span(
            clip(
                &e.text,
                (inner.width as usize).saturating_sub(line.width() + 1),
            )
            .fg(WHITE),
        );
        show(f, inner, y as u16, line, false);
    }
}

fn wrap_body(body: &str, width: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut len = 0;
    for c in body.chars() {
        let w = c.width().unwrap_or(0);
        if len + w > width {
            lines.push(Line::from(std::mem::take(&mut line)));
            len = 0;
        }
        line.push(c);
        len += w;
    }
    lines.push(Line::from(line));
    lines
}

fn detail(f: &mut Frame, inner: Rect, team: &[Row], app: &mut App, current: &Flow) {
    let y = inner.y;
    let h = inner.height;

    let state = match current.received {
        Some(at) if inner.width >= 74 && at != current.msg.at => {
            format!("受信 {}", at.format("%T"))
        }
        Some(_) => "受信済".into(),
        None => "送信のみ".into(),
    };
    let title = format!(
        " {}  {}  {}  {state}",
        current
            .msg
            .at
            .format(if inner.width >= 65 { "%m/%d %T" } else { "%T" }),
        current.msg.kind,
        route(
            team,
            current,
            ((inner.width as usize).saturating_sub(40) / 2).max(10)
        )
    );
    f.render_widget(
        Paragraph::new(title).fg(WHITE).bg(MARK).bold(),
        Rect::new(inner.x, y, inner.width, 1),
    );
    let lines = wrap_body(current.body, usize::from(inner.width - 2));
    app.body_scroll = if app.expanded {
        app.body_scroll
            .min(lines.len().saturating_sub(usize::from(h - 1)))
    } else {
        0
    };
    f.render_widget(
        Paragraph::new(lines)
            .scroll((app.body_scroll as u16, 0))
            .fg(WHITE),
        Rect::new(inner.x + 1, y + 1, inner.width - 2, h - 1),
    );
}

// Width occupied by the cursor, time and message kind.
const PREFIX: usize = 15;

struct Lanes {
    actors: Vec<usize>,
    available: usize,
    visible: bool,
}

impl Lanes {
    fn new(inner: Rect, messages: &[Flow]) -> Self {
        let mut actors: Vec<_> = messages
            .iter()
            .flat_map(|m| [m.from, m.to])
            .flatten()
            .collect();
        actors.sort_unstable();
        actors.dedup();
        let available = inner.width as usize - PREFIX;
        let visible = actors.len() >= 2 && available / actors.len() >= 7 && inner.height >= 5;
        Self {
            actors,
            available,
            visible,
        }
    }

    fn x(&self, i: usize) -> usize {
        (i * 2 + 1) * self.available / (2 * self.actors.len())
    }

    fn header(&self, f: &mut Frame, inner: Rect, team: &[Row], current: &Flow) {
        show(f, inner, 0, " 時刻     種別".fg(MUTED).into(), false);
        for (i, &id) in self.actors.iter().enumerate() {
            let width = self.available / self.actors.len();
            let x = PREFIX + self.x(i) - width / 2;
            let rect = Rect::new(inner.x + x as u16, inner.y, width as u16, 1);
            let tint = if current.from == Some(id) {
                GOLD
            } else if current.to == Some(id) {
                AQUA
            } else {
                MUTED
            };
            centered(
                f,
                rect,
                0,
                Line::from(clip(&team[id].agent.meta.name, width.saturating_sub(1)))
                    .fg(tint)
                    .bold(),
            );
        }
    }

    fn message(&self, team: &[Row], m: &Flow, chosen: bool) -> Line<'static> {
        let tint = match m.msg.kind {
            "報告" => AQUA,
            "連絡" => BLUE,
            _ => GOLD,
        };
        let prefix = if chosen { "▸" } else { " " };
        let stamp = m.msg.at.format("%T");
        let mut line = vec![
            format!("{prefix}{stamp} ").fg(if chosen { WHITE } else { MUTED }),
            m.msg.kind.fg(tint),
            " ".into(),
        ];
        let locate = |id: Option<usize>| {
            self.actors
                .iter()
                .position(|v| Some(*v) == id)
                .map(|i| self.x(i))
        };
        if self.visible
            && let (Some(src), Some(dst)) = (locate(m.from), locate(m.to))
            && src != dst
        {
            let mut path = vec![' '; self.available];
            for i in 0..self.actors.len() {
                path[self.x(i)] = '┊';
            }
            let lo = src.min(dst);
            let hi = src.max(dst);
            path[lo + 1..hi].fill(if m.received.is_some() { '━' } else { '┄' });
            path[src] = '●';
            path[dst] = if src < dst { '▶' } else { '◀' };
            line.push(path.into_iter().collect::<String>().fg(tint));
        } else {
            line.push(route(team, m, (self.available - 4) / 2).fg(tint));
        }
        Line::from(line)
    }
}

pub(super) fn draw(f: &mut Frame, area: Rect, app: &mut App, group: &Team, messages: &[Flow]) {
    let team = group.rows;
    let selected = group.selected;
    let root = team[0].agent;
    if messages.is_empty() && app.arcade_at(f.area().height) {
        recent(f, area, team, selected);
        return;
    }
    let filter = selected.map_or("全体", |i| team[i].agent.meta.name.as_str());
    let turn = messages
        .get(app.position)
        .and_then(|m| root.turn_at(m.msg.at))
        .map_or_else(String::new, |(n, _)| format!("  ·  Turn {n}"));
    let title = format!(
        "通信{turn}  ·  {}  {}/{}   ↑ 過去  ↓ 最新",
        clip(filter, 12),
        messages.len() - app.position,
        messages.len()
    );
    let inner = panel(f, area, title, true);
    if messages.is_empty() {
        show(
            f,
            inner,
            0,
            "  該当する通信はありません".fg(MUTED).into(),
            false,
        );
        return;
    }
    let current = &messages[app.position];
    if app.expanded {
        detail(f, inner, team, app, current);
        return;
    }
    let rows = timeline_rows(root, messages.iter().map(|m| m.msg.at).enumerate().rev());
    let lanes = Lanes::new(inner, messages);
    let h = if inner.height >= 8 {
        (inner.height as usize)
            .saturating_sub(rows.len() + usize::from(lanes.visible))
            .max(3) as u16
    } else {
        2
    };
    let body = Rect::new(inner.x, inner.bottom() - h, inner.width, h);
    detail(f, body, team, app, current);
    if lanes.visible {
        lanes.header(f, inner, team, current);
    }
    let count = inner.height.saturating_sub(h + u16::from(lanes.visible)) as usize;
    // The cursor counts messages only. Keep the current message visible as dividers scroll by.
    let cursor = rows
        .iter()
        .position(|row| matches!(row, TimelineRow::Item(i) if *i == app.position))
        .unwrap_or(0);
    let start = window_start(cursor, count, rows.len());
    for (n, row) in rows.into_iter().skip(start).take(count).enumerate() {
        let y = (n + usize::from(lanes.visible)) as u16;
        let index = match row {
            TimelineRow::Divider(number, time) => {
                if n + 1 < count {
                    divider(f, inner, y, number, time);
                }
                continue;
            }
            TimelineRow::Item(i) => i,
        };
        let chosen = index == app.position;
        show(
            f,
            inner,
            y,
            lanes.message(team, &messages[index], chosen),
            chosen,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_body_preserves_wide_characters_at_line_edges() {
        let lines = wrap_body("A日文AB", 3);
        assert_eq!(
            lines,
            [Line::from("A日"), Line::from("文A"), Line::from("B")]
        );
        assert_eq!(wrap_body("ABC", 3), [Line::from("ABC")]);
    }
}
