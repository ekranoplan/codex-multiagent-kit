use super::*;

fn node_color(app: &App, agent: &Agent, focus: bool) -> Color {
    if app.selected.as_ref() == Some(&agent.meta.id) {
        GOLD
    } else if focus {
        AQUA
    } else if agent.status(app.now) == Status::Running {
        GREEN
    } else {
        Color::Indexed(244)
    }
}

impl Stage<'_> {
    pub(super) fn classic(&self, f: &mut Frame, area: Rect, app: &App, node: Rect) {
        let relation = &self.relation;
        let boss = self.team[self.leader].agent;
        let w = node.width;
        let width = area.width as usize;
        let tint = node_color(app, boss, self.highlight.contains(&Some(self.leader)));
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(tint)
            .title(Line::from(vec![
                format!(
                    " {}主 ",
                    clip(
                        relation,
                        (w as usize).saturating_sub(boss.model().width() + 8)
                    )
                )
                .into(),
                format!("{} ", clip(boss.model(), w as usize - 7)).fg(BLUE),
            ]))
            .title_alignment(Alignment::Center);
        let inner = block.inner(node);
        f.render_widget(block, node);
        centered(
            f,
            inner,
            0,
            Line::from(vec![
                clip(boss.meta.role_or_name(), (w as usize).saturating_sub(22))
                    .fg(WHITE)
                    .bold(),
                " ".into(),
                status(boss, app.now),
                format!(" {} tok", amount(boss.usage.total)).fg(AQUA),
            ]),
        );
        let (Some(first), Some(last)) = (self.cards.first(), self.cards.last()) else {
            return;
        };
        let x0 = area.width / 2;
        let mut bus = vec![' '; width];
        let a = (first.center() - area.x).min(x0);
        let b = (last.center() - area.x).max(x0);
        bus[a as usize..=b as usize].fill('─');
        for card in &self.cards {
            let m = card.center() - area.x;
            bus[m as usize] = if m == a {
                '┌'
            } else if m == b {
                '┐'
            } else {
                '┬'
            };
            let rect = card.rect;
            let agent = card.agent;
            let selected = app.selected.as_ref() == Some(&agent.meta.id);
            let tint = node_color(app, agent, self.highlight.contains(&Some(card.id)));
            let mut block = Block::bordered()
                .border_type(BorderType::Rounded)
                .title_bottom(format!(
                    " {} ",
                    clip(&age(app.now, agent.last), rect.width as usize - 4)
                ))
                .title_alignment(Alignment::Center)
                .border_style(tint);
            if selected {
                block = block.bg(MARK);
            }
            let inner = block.inner(rect);
            f.render_widget(block, rect);
            let children_count = card.reports;
            let label = if agent.meta.guardian {
                "監査".to_string()
            } else if children_count > 0 {
                format!("従 +{children_count}")
            } else {
                "従".into()
            };
            f.render_widget(
                Line::from(label).fg(tint),
                Rect::new(rect.x + 1, rect.y, rect.width / 2 - 1, 1),
            );
            f.render_widget("┴".fg(tint), Rect::new(area.x + m, rect.y, 1, 1));
            card.identity(f, inner, self.names, [WHITE, GOLD, BLUE]);
            centered(
                f,
                inner,
                inner.height - 2,
                Line::from(status(agent, app.now)),
            );
            centered(
                f,
                inner,
                inner.height - 1,
                Line::from(format!("{} tok", amount(agent.usage.total))).fg(AQUA),
            );
        }
        bus[x0 as usize] = match bus[x0 as usize] {
            '─' => '┴',
            '┬' => '┼',
            _ => '│',
        };
        f.render_widget("┬".fg(tint), Rect::new(area.x + x0, area.y + 2, 1, 1));
        show(
            f,
            area,
            3,
            Line::from(bus.into_iter().collect::<String>()).fg(BLUE),
            false,
        );
    }
}
