mod base;
mod classic;
mod timeline;
use super::*;
use crate::{
    agent::Usage,
    traffic::{Flow, flows},
};
use ratatui::{layout::Alignment, text::Span};

fn amount(n: u64) -> String {
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.2}M", n as f64 / 1e6),
    }
}

fn status_symbol(state: Status, now: Time) -> &'static str {
    match state {
        Status::Running => ["◐", "◓", "◑", "◒"][now.timestamp() as usize % 4],
        Status::Waiting => "◷",
        Status::Done => "✓",
        Status::Error | Status::Aborted => "!",
        _ => "○",
    }
}

fn status(agent: &Agent, now: Time) -> Span<'static> {
    let state = agent.status(now);
    format!("{} {}", status_symbol(state, now), state.label()).fg(color(state))
}

fn centered(f: &mut Frame, rect: Rect, y: u16, line: Line) {
    show(f, rect, y, line.alignment(Alignment::Center), false);
}

// Keep the variant (e.g. "-astra") visible when a model ID spans two lines.
fn model_lines(model: &str, width: usize) -> (&str, &str) {
    if model.width() <= width {
        return (model, "");
    }
    let mut used = 0;
    let mut split = 0;
    for (i, c) in model.char_indices() {
        used += c.width().unwrap_or(0);
        if used > width {
            break;
        }
        split = i + c.len_utf8();
    }
    if let Some((prefix, suffix)) = model[..split].rsplit_once('-') {
        let boundary = split - suffix.len();
        if !prefix.is_empty() && model[boundary..].width() <= width {
            split = boundary;
        }
    }
    model.split_at(split)
}

fn usage(f: &mut Frame, area: Rect, team: &[Row], selected: Option<usize>) {
    let mut u = Usage::default();
    for (i, row) in team.iter().enumerate() {
        if selected.is_some_and(|n| n != i) {
            continue;
        }
        let v = row.agent.usage;
        u.total += v.total;
        u.input += v.input;
        u.cached += v.cached;
        u.output += v.output;
    }
    let name = selected.map_or("チーム計", |i| team[i].agent.meta.name.as_str());
    let metric = |n| {
        if area.width < 80 {
            amount(n)
        } else {
            n.to_string()
        }
    };
    let mut parts = vec![
        format!(" {} ", clip(name, 10)).bg(MARK).fg(WHITE).bold(),
        format!(" {} tok ", u.total).fg(AQUA).bold(),
        format!("入力 {} ", metric(u.input)).fg(WHITE),
        format!("出力 {} ", metric(u.output)).fg(WHITE),
    ];
    if area.width >= 70 {
        parts.push(format!("入力内キャッシュ {}", metric(u.cached)).fg(MUTED));
    }
    let line = Line::from(parts).bg(BAR);
    show(f, area, 0, line, false);
}

fn separate_names(team: &[Row]) -> bool {
    team.iter().skip(1).any(|r| {
        let meta = &r.agent.meta;
        meta.role_or_name() != meta.name
    })
}

const MIN_CARD_WIDTH: usize = 12;
const MAX_CARD_WIDTH: usize = 30;

fn latest_action(f: &mut Frame, right: Rect, group: &Team, now: Time) {
    let chosen = if let Some(id) = group.selected {
        group.rows[id].agent
    } else {
        group
            .rows
            .iter()
            .map(|r| r.agent)
            .max_by_key(|a| (a.status(now) == Status::Running, a.last))
            .unwrap_or(group.rows[0].agent)
    };
    show(
        f,
        right,
        0,
        Line::from(format!("{}  {}", chosen.meta.label(), chosen.meta.nickname))
            .bold()
            .fg(GOLD),
        false,
    );
    show(
        f,
        right,
        1,
        Line::from(format!(
            "{}  {}",
            chosen.last.format("%T"),
            age(now, chosen.last)
        ))
        .fg(MUTED),
        false,
    );
    if let Some(e) = chosen.events.back() {
        show(
            f,
            right,
            2,
            Line::from(clip(
                &format!("{} {}", e.kind, e.text),
                right.width as usize,
            ))
            .fg(activity_color(e.kind)),
            false,
        );
    }
}

struct Stage<'a> {
    team: &'a [Row<'a>],
    leader: usize,
    cards: Vec<Card<'a>>,
    highlight: [Option<usize>; 2],
    names: bool,
    relation: String,
    total: usize,
    offset: usize,
}

struct Card<'a> {
    id: usize,
    agent: &'a Agent,
    rect: Rect,
    reports: usize,
}

impl<'a> Stage<'a> {
    // Show the selected supervisor's direct reports, or the leaf and its siblings.
    fn new(
        area: Rect,
        team: &'a [Row<'a>],
        focus: usize,
        highlight: [Option<usize>; 2],
        names: bool,
    ) -> Self {
        let chosen = team[focus].agent;
        let parent = |a: &Agent| {
            team.iter()
                .position(|r| Some(&r.agent.meta.id) == a.meta.parent.as_ref())
        };
        let mut direct = std::collections::HashMap::new();
        for parent_id in team
            .iter()
            .filter_map(|row| row.agent.meta.parent.as_deref())
        {
            *direct.entry(parent_id).or_insert(0) += 1;
        }
        let leader = if direct.contains_key(chosen.meta.id.as_str()) {
            focus
        } else {
            parent(chosen).unwrap_or(0)
        };
        let boss = team[leader].agent;
        let children: Vec<_> = team
            .iter()
            .enumerate()
            .filter(|(_, r)| r.agent.meta.parent.as_ref() == Some(&boss.meta.id))
            .collect();
        let width = area.width as usize;
        let count = children.len().min(width / MIN_CARD_WIDTH);
        let idx = children
            .iter()
            .position(|(i, _)| *i == focus)
            .or_else(|| {
                children
                    .iter()
                    .position(|(i, _)| highlight.contains(&Some(*i)))
            })
            .unwrap_or(0);
        let offset = window_start(idx, count, children.len());
        let relation = parent(boss)
            .map(|i| format!("{} → ", team[i].agent.meta.name))
            .unwrap_or_default();

        let cards = children[offset..offset + count]
            .iter()
            .enumerate()
            .map(|(i, &(id, row))| Card {
                id,
                agent: row.agent,
                rect: card_rect(area, count, i),
                reports: direct.get(row.agent.meta.id.as_str()).copied().unwrap_or(0),
            })
            .collect();
        Self {
            team,
            leader,
            cards,
            highlight,
            names,
            relation,
            total: children.len(),
            offset,
        }
    }

    fn compact(&self, f: &mut Frame, area: Rect, focus: usize, now: Time) {
        let chosen = self.team[focus].agent;
        let boss = self.team[self.leader].agent;
        let child = if focus == self.leader {
            format!(" ──▶ 直属 {} 名", self.total)
        } else {
            format!(" ──▶ 従 {}", chosen.meta.label())
        };
        show(
            f,
            area,
            0,
            Line::from(format!(" {}主 {}{child}", self.relation, boss.meta.label()))
                .fg(AQUA)
                .bold(),
            false,
        );
        show(
            f,
            area,
            1,
            Line::from(vec![
                format!(" {}  ", clip(&chosen.meta.name, 12)).fg(GOLD),
                status(chosen, now),
                format!("  {}  ", chosen.model()).fg(BLUE),
                age(now, chosen.last).fg(MUTED),
            ]),
            false,
        );
    }

    fn draw(&self, f: &mut Frame, area: Rect, group: &Team, app: &App) {
        if area.height == 2 {
            self.compact(f, area, group.selected.unwrap_or(0), app.now);
            return;
        }
        let title = if group.count > 1 {
            format!("主従 {}/{} []", group.index + 1, group.count)
        } else {
            "主従関係".into()
        };
        let count = self.cards.len();
        let offset = self.offset;
        let arcade = app.arcade_at(f.area().height);
        let w = if arcade { 36 } else { 32 }.min(area.width / 2);
        let node = Rect::new(area.x + (area.width - w) / 2, area.y, w, 3);
        let left = Rect::new(area.x, area.y, node.x - area.x, 3);
        let right = Rect::new(node.right() + 1, area.y, area.right() - node.right() - 1, 3);
        show(
            f,
            left,
            0,
            Line::from(format!(" {title}")).bold().fg(AQUA),
            false,
        );
        show(
            f,
            left,
            1,
            Line::from(format!(" #{}", self.team[0].agent.meta.short_id())).fg(MUTED),
            false,
        );
        let sub = if self.total > count {
            format!(" {}–{} / {} 名", offset + 1, offset + count, self.total)
        } else {
            format!(" 直属 {} 名", self.total)
        };
        show(f, left, 2, Line::from(sub).fg(MUTED), false);

        latest_action(f, right, group, app.now);
        if arcade {
            self.arcade(f, area, app, node);
        } else {
            self.classic(f, area, app, node);
        }
    }
}

fn card_rect(area: Rect, count: usize, i: usize) -> Rect {
    let width = area.width as usize;
    let span = width.min(MAX_CARD_WIDTH * count);
    let slot = |i: usize| area.x + ((width - span) / 2 + i * span / count) as u16;
    Rect::new(
        slot(i),
        area.y + 4,
        slot(i + 1) - slot(i),
        area.height.saturating_sub(4),
    )
}

impl Card<'_> {
    fn center(&self) -> u16 {
        self.rect.x + self.rect.width / 2
    }

    fn identity(&self, f: &mut Frame, area: Rect, names: bool, [role, name, model]: [Color; 3]) {
        let w = area.width as usize;
        let agent = self.agent;
        centered(
            f,
            area,
            0,
            Line::from(clip(agent.meta.role_or_name(), w))
                .fg(role)
                .bold(),
        );
        if agent.meta.role_or_name() != agent.meta.name {
            centered(
                f,
                area,
                1,
                Line::from(format!("({})", clip(&agent.meta.name, w - 2))).fg(name),
            );
        }
        let y = 1 + u16::from(names);
        let (first, second) = model_lines(agent.model(), w);
        centered(f, area, y, Line::from(first).fg(model));
        if !second.is_empty() {
            centered(f, area, y + 1, Line::from(clip(second, w)).fg(model));
        }
    }
}

pub(super) fn draw(f: &mut Frame, body: Rect, app: &mut App, group: &Team) {
    let team = group.rows;
    let selected = group.selected;
    let messages = flows(team, selected);
    app.update_history(messages.iter().map(|flow| flow.msg.id));
    let links = messages
        .get(app.position)
        .map_or([None, None], |m| [m.from, m.to]);
    let names = separate_names(team);
    let arcade = app.arcade_at(f.area().height) && !app.expanded;
    let h = if arcade && team.len() == 1 {
        3
    } else if body.height >= 18 && !app.expanded && team.len() > 1 {
        let min_width = usize::from(body.width)
            / (team.len() - 1).min(usize::from(body.width) / MIN_CARD_WIDTH);
        let wrap_model = team
            .iter()
            .skip(1)
            .any(|r| r.agent.model().width() > min_width.min(MAX_CARD_WIDTH) - 2);
        // Arcade has a sprite and one summary row. Classic has two borders and two metrics.
        let card_rows = if arcade {
            base::sprite_height(f.area().height) + 1
        } else {
            4
        };
        4 + card_rows + 2 + u16::from(wrap_model) + u16::from(names)
    } else {
        2
    };
    let [org, stats, timeline] = Layout::vertical([
        Constraint::Length(h),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .areas(body);
    Stage::new(org, team, selected.unwrap_or(0), links, names).draw(f, org, group, app);
    usage(f, stats, team, selected);
    timeline::draw(f, timeline, app, group, &messages);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_fit_odd_widths_and_center_small_teams() {
        let area = Rect::new(3, 7, 79, 13);
        let slots = (0..6).map(|i| card_rect(area, 6, i)).collect::<Vec<_>>();
        assert_eq!(slots[0].left(), area.left());
        assert_eq!(slots[5].right(), area.right());
        assert!(
            slots
                .windows(2)
                .all(|pair| pair[0].right() == pair[1].left())
        );
        assert_eq!(card_rect(area, 1, 0), Rect::new(27, 11, 30, 9));
    }

    #[test]
    fn model_breaks_at_a_hyphen_or_full_cell_boundary() {
        assert_eq!(model_lines("test-model", 7), ("test-", "model"));
        assert_eq!(model_lines("モデルト", 5), ("モデ", "ルト"));
        assert_eq!(model_lines("モデルト", 8), ("モデルト", ""));
    }
}
