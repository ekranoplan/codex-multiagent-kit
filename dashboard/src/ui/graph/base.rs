//! Pixel-art team view. All positions and communication endpoints are thread indices.
use super::*;

const DECK: Color = Color::Rgb(25, 34, 55);
const FOCUS: Color = Color::Rgb(43, 53, 78);
const WIRE: Color = Color::Rgb(78, 96, 132);
const MINT: Color = Color::Rgb(101, 240, 200);
const SUN: Color = Color::Rgb(255, 207, 107);
const ICE: Color = Color::Rgb(172, 198, 235);
const PALETTE: [Color; 8] = [
    MINT,
    Color::Rgb(176, 145, 255),
    Color::Rgb(255, 146, 177),
    Color::Rgb(104, 192, 255),
    Color::Rgb(248, 155, 100),
    Color::Rgb(191, 225, 120),
    Color::Rgb(112, 218, 245),
    Color::Rgb(242, 151, 245),
];

// A cell holds two vertically stacked pixels. The short form fits an 80×24 screen.
fn robot(f: &mut Frame, rect: Rect, agent: &Agent, app: &App, bg: Color) -> Color {
    let hash = |s: &str| {
        s.bytes()
            .fold(0u64, |v, b| v.wrapping_mul(31).wrapping_add(u64::from(b)))
    };
    let role = hash(agent.meta.role_or_name());
    let phase = app.tick.wrapping_add(hash(&agent.meta.id) % 29);
    let state = agent.status(app.now);
    let active = state == Status::Running;
    let step = active && phase / 2 % 2 == 1;
    let captain = agent.meta.parent.is_none();
    let hue = if captain {
        SUN
    } else {
        PALETTE[role as usize % PALETTE.len()]
    };
    let Color::Rgb(r, g, b) = hue else {
        unreachable!()
    };
    let shadow = Color::Rgb(r / 2, g / 2, b / 2);
    let cap = if captain {
        [b".H..HH..H.", b".BBBBBBBB."]
    } else if agent.meta.guardian {
        [b"....HH....", b"..HBBBBH.."]
    } else {
        match (role / 8) % 5 {
            0 => [b"...HH.....", b"....S....."],
            1 => [b".B......B.", b".BB....BB."],
            2 => [b"...HHHH...", b"..BBBBBB.."],
            3 => [b".....HHH..", b"....BB...."],
            _ => [b"..H....H..", b"..S....S.."],
        }
    };
    let face = match state {
        Status::Error | Status::Aborted => b"BBDXDDXDSB",
        Status::Done => b"BBHDDDDHSB",
        Status::Waiting if (phase / 6).is_multiple_of(2) => b"BBEDDEDDSB",
        Status::Idle | Status::Stale => b"BBDDDDDDSB",
        _ if phase.is_multiple_of(29) => b"BBDDDDDDSB",
        _ => b"BBDEDDEDSB",
    };
    let feet = if step { b".BB....BS." } else { b"..BB..BS.." };
    let shell = if step { b"HBBBBBBBBS" } else { b".HBBBBBBS." };
    let mut pixels = [cap[0], cap[1], shell, face, b".SBBBBBBS.", feet, feet, feet];
    if rect.height == 4 {
        pixels[4] = if matches!(state, Status::Done) {
            b"BBDHHHHDSB"
        } else {
            b"BBDDDDDDSB"
        };
        pixels[5] = b".SBBBBBBS.";
        pixels[6] = if step { b"BHSSHHSS.." } else { b"..SSHHSSHB" };
    }
    let paint = |pixel| match pixel {
        b'H' => WHITE,
        b'B' => hue,
        b'S' => shadow,
        b'D' => INK,
        b'E' => MINT,
        b'X' => RED,
        _ => bg,
    };
    let x = rect.x + (rect.width - 10) / 2;
    for y in 0..rect.height {
        let row = usize::from(y * 2);
        for (i, (&a, &b)) in pixels[row].iter().zip(pixels[row + 1]).enumerate() {
            let upper = paint(a);
            let lower = paint(b);
            f.buffer_mut()[(x + i as u16, rect.y + y)]
                .set_symbol("▀")
                .set_fg(upper)
                .set_bg(lower);
        }
    }
    hue
}

pub(super) fn sprite_height(screen_height: u16) -> u16 {
    if screen_height < 26 { 3 } else { 4 }
}

// The narrowest card has ten columns: icon, two spaces, age (3) and tokens (4).
fn short_age(seconds: i64) -> String {
    match seconds {
        0..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m", seconds / 60),
        3600..=86399 => format!("{}h", seconds / 3600),
        _ => match seconds / 86400 {
            days @ 0..=99 => format!("{days}d"),
            100..=364 => format!("{}w", seconds / 604800),
            days => format!("{}y", (days / 365).min(99)),
        },
    }
}

fn short_tokens(tokens: u64) -> String {
    if tokens < 1000 {
        return tokens.to_string();
    }
    let mut n = tokens as f64;
    for unit in ["k", "M", "G", "T", "P", "E"] {
        n /= 1000.;
        if n < 9.95 {
            return format!("{n:.1}{unit}");
        }
        if n < 999.5 {
            return format!("{n:.0}{unit}");
        }
    }
    unreachable!("u64::MAX is less than 19E")
}

fn summary(agent: &Agent, now: Time, width: usize) -> Line<'static> {
    let state = agent.status(now);
    // Preserve the distinction between states even where the text label won't fit.
    let symbol = match state {
        Status::Stale => "◌",
        Status::Aborted => "×",
        _ => status_symbol(state, now),
    };
    let label = format!("{symbol} {}", state.label());
    let long_age = age(now, agent.last);
    let short_age = short_age((now - agent.last).num_seconds().max(0));
    let tokens = amount(agent.usage.total);
    let short = short_tokens(agent.usage.total);
    let (status, elapsed, tokens, unit) = [
        (label.as_str(), long_age.as_str(), tokens.as_str(), " tok"),
        (&label, &short_age, &tokens, " tok"),
        (&label, &short_age, &tokens, ""),
        (&label, &short_age, &short, ""),
        (symbol, &short_age, &tokens, " tok"),
        (symbol, &short_age, &tokens, ""),
    ]
    .into_iter()
    .find(|(s, t, n, u)| s.width() + t.width() + n.width() + u.width() + 2 <= width)
    .unwrap_or((symbol, &short_age, &short, ""));
    Line::from(vec![
        status.to_owned().fg(color(state)),
        format!(" {elapsed} ").fg(ICE),
        format!("{tokens}{unit}").fg(AQUA),
    ])
}

impl Stage<'_> {
    fn deck(&self, f: &mut Frame, area: Rect, app: &App, id: usize) -> Color {
        let selected = app.selected.as_ref() == Some(&self.team[id].agent.meta.id);
        let (bg, edge) = if selected {
            (FOCUS, SUN)
        } else if self.highlight.contains(&Some(id)) {
            (Color::Rgb(24, 48, 66), MINT)
        } else {
            (DECK, WIRE)
        };
        f.render_widget(Block::new().bg(bg), area);
        for (x, symbol) in [(area.left(), "▏"), (area.right() - 1, "▕")] {
            for y in area.top()..area.bottom() {
                f.buffer_mut()[(x, y)].set_symbol(symbol).set_fg(edge);
            }
        }
        bg
    }

    pub(super) fn arcade(&self, f: &mut Frame, area: Rect, app: &App, node: Rect) {
        let relation = &self.relation;
        let boss = self.team[self.leader].agent;
        let bg = self.deck(f, node, app, self.leader);
        robot(f, Rect::new(node.x + 1, node.y, 10, 3), boss, app, bg);
        let info = Rect::new(node.x + 12, node.y, node.width - 13, 3);
        let width = info.width as usize;
        let label = boss.meta.label();
        let name = if relation.width() + label.width() + 3 <= width {
            format!("{relation}主 {label}")
        } else {
            format!("主 {label}")
        };
        show(
            f,
            info,
            0,
            Line::from(clip(&name, width)).fg(SUN).bold(),
            false,
        );
        show(
            f,
            info,
            1,
            Line::from(clip(boss.model(), width)).fg(ICE),
            false,
        );
        show(f, info, 2, summary(boss, app.now, width), false);
        if self.cards.is_empty() {
            return;
        }

        let mut ports = vec![(self.leader, area.x + area.width / 2)];
        let height = sprite_height(f.area().height);
        for card in &self.cards {
            let rect = card.rect;
            let id = card.id;
            ports.push((id, card.center()));
            let bg = self.deck(f, rect, app, id);
            let a = card.agent;
            let hue = robot(f, Rect::new(rect.x, rect.y, rect.width, height), a, app, bg);
            let inner = Rect::new(rect.x + 1, rect.y, rect.width - 2, rect.height);
            let w = inner.width as usize;
            let sub = card.reports;
            let title = if a.meta.guardian {
                "監査".to_string()
            } else if sub > 0 {
                format!("+{sub}")
            } else {
                String::new()
            };
            if !title.is_empty() && w >= 10 + 2 * title.width() {
                show(f, inner, 0, Line::from(title).fg(ICE), false);
            }
            let identity = Rect::new(
                inner.x,
                inner.y + height,
                inner.width,
                inner.height - height - 1,
            );
            card.identity(f, identity, self.names, [hue, WHITE, ICE]);
            centered(f, inner, inner.height - 1, summary(a, app.now, w));
        }
        self.wires(f, area.y + 3, &ports, app.tick);
    }

    fn wires(&self, f: &mut Frame, y: u16, ports: &[(usize, u16)], tick: u64) {
        let root = ports[0].1;
        let left = ports[1].1.min(root);
        let right = ports.last().unwrap().1.max(root);
        for x in left..=right {
            let ch = if x == root { "┴" } else { "─" };
            f.buffer_mut()[(x, y)].set_symbol(ch).set_fg(WIRE);
        }
        for &(_, x) in &ports[1..] {
            let ch = if left == right {
                "│"
            } else if x == root {
                "┼"
            } else if x == left {
                "╭"
            } else if x == right {
                "╮"
            } else {
                "┬"
            };
            f.buffer_mut()[(x, y)].set_symbol(ch).set_fg(WIRE);
        }
        let port = |id| ports.iter().find(|(i, _)| Some(*i) == id).map(|p| p.1);
        let [Some(src), Some(dst)] = self.highlight.map(port) else {
            return;
        };
        let distance = src.abs_diff(dst);
        if distance == 0 {
            let ch = if self.highlight[0] == Some(self.leader) {
                "▼"
            } else {
                "▲"
            };
            f.buffer_mut()[(src, y)].set_symbol(ch).set_fg(MINT);
            return;
        }
        let head = ((tick % 16) * u64::from(distance) / 15) as u16;
        for i in 0..=distance {
            let x = if src < dst { src + i } else { src - i };
            let cell = &mut f.buffer_mut()[(x, y)];
            cell.set_fg(AQUA);
            if i == 0 {
                cell.set_symbol("●").set_fg(SUN);
            } else if i == distance {
                cell.set_symbol(if src < dst { "▶" } else { "◀" })
                    .set_fg(MINT);
            } else if i == head {
                cell.set_symbol("◆").set_fg(WHITE);
            } else if i < head && head - i <= 3 {
                cell.set_symbol("━").set_fg(MINT);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_metrics_fit_the_smallest_card() {
        for (seconds, expected) in [
            (59, "59s"),
            (60, "1m"),
            (3599, "59m"),
            (3600, "1h"),
            (86399, "23h"),
            (86400, "1d"),
            (100 * 86400, "14w"),
            (365 * 86400, "1y"),
        ] {
            assert_eq!(short_age(seconds), expected);
        }
        for n in [
            0,
            999,
            1000,
            9949,
            9950,
            999499,
            999500,
            1_200_000,
            999_999_999,
            u64::MAX,
        ] {
            assert!(short_tokens(n).width() <= 4, "{n}");
        }
    }
}
