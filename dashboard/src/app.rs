use std::path::{Path, PathBuf};

use chrono::Local;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::{
    agent::Time,
    paths::{DEFAULT_DIR, display_path, normalize},
    store::{Row, Store},
};

#[derive(Default)]
pub(crate) struct Picker {
    pub(crate) query: String,
    pub(crate) index: usize,
}

impl Picker {
    pub(crate) fn choices(&self, store: &Store) -> Vec<PathBuf> {
        let query = self.query.to_lowercase();
        let mut dirs = store.directories();
        let default = normalize(DEFAULT_DIR);
        if !dirs.contains(&default) {
            dirs.push(default);
        }
        dirs.retain(|path| {
            display_path(path).to_lowercase().contains(&query)
                || path.to_string_lossy().to_lowercase().contains(&query)
        });
        if self.query.starts_with(['~', '/', '.']) || Path::new(&self.query).is_dir() {
            let path = normalize(&self.query);
            dirs.retain(|d| *d != path);
            dirs.insert(0, path);
        }
        dirs
    }
}

/// One thread tree in display order. Both the graph and navigation use local indices.
pub(crate) struct Team<'r, 'a> {
    pub(crate) rows: &'r [Row<'a>],
    pub(crate) index: usize,
    pub(crate) count: usize,
    pub(crate) selected: Option<usize>,
    previous_id: &'a str,
    next_id: &'a str,
}

pub(crate) struct App {
    pub(crate) graph: Option<bool>,
    pub(crate) arcade: bool,
    pub(crate) tick: u64,
    team_id: Option<String>,
    pub(crate) expanded: bool,
    pub(crate) body_scroll: usize,
    pub(crate) cwd: PathBuf,
    pub(crate) selected: Option<String>,
    pub(crate) feed_focus: bool,
    pub(crate) position: usize,
    history_ids: Vec<u64>,
    pub(crate) paused: bool,
    pub(crate) active_only: bool,
    pub(crate) now: Time,
    pub(crate) picker: Option<Picker>,
    pub(crate) refresh: bool,
}

impl App {
    pub(crate) fn new(cwd: PathBuf) -> Self {
        Self {
            graph: None,
            arcade: true,
            tick: 0,
            team_id: None,
            expanded: false,
            body_scroll: 0,
            cwd,
            selected: None,
            feed_focus: false,
            position: 0,
            history_ids: Vec::new(),
            paused: false,
            active_only: false,
            now: Local::now(),
            picker: None,
            refresh: true,
        }
    }

    pub(crate) fn live(&self) -> bool {
        !self.paused && self.picker.is_none()
    }

    pub(crate) fn arcade_at(&self, screen_height: u16) -> bool {
        self.arcade && screen_height >= 24
    }

    pub(crate) fn animating(&self, rows: &[Row], screen_height: u16) -> bool {
        self.live()
            && self.arcade_at(screen_height)
            && !self.expanded
            && !rows.is_empty()
            && self.graphical(rows)
    }

    pub(crate) fn graphical(&self, rows: &[Row]) -> bool {
        self.graph
            .unwrap_or_else(|| rows.iter().any(|r| !r.branch.is_empty()))
    }

    pub(crate) fn selection(&self, rows: &[Row]) -> Option<usize> {
        let id = self.selected.as_ref()?;
        rows.iter().position(|row| row.agent.meta.id == *id)
    }

    /// Navigation includes a leading “all agents” entry, unlike the row slice.
    pub(crate) fn cursor(&self, rows: &[Row]) -> usize {
        self.selection(rows).map_or(0, |i| i + 1)
    }

    pub(crate) fn reconcile_selection(&mut self, rows: &[Row]) {
        if self.selected.is_some() && self.selection(rows).is_none() {
            self.select(rows, 0);
        }
    }

    pub(crate) fn team<'r, 'a>(&self, rows: &'r [Row<'a>]) -> Option<Team<'r, 'a>> {
        let groups: Vec<_> = rows.chunk_by(|_, next| !next.branch.is_empty()).collect();
        let count = groups.len();
        // The selected thread outranks the last browsed team. Initially prefer a parent with children.
        let selection = groups
            .iter()
            .enumerate()
            .find_map(|(n, group)| self.selection(group).map(|i| (n, i)));
        let index = selection
            .map(|(n, _)| n)
            .or_else(|| {
                groups
                    .iter()
                    .position(|g| Some(&g[0].agent.meta.id) == self.team_id.as_ref())
            })
            .or_else(|| groups.iter().position(|g| g.len() > 1))
            .unwrap_or(0);
        let rows = *groups.get(index)?;
        Some(Team {
            rows,
            index,
            count,
            selected: selection.map(|(_, i)| i),
            previous_id: &groups[(index + count - 1) % count][0].agent.meta.id,
            next_id: &groups[(index + 1) % count][0].agent.meta.id,
        })
    }

    fn reset_history(&mut self) {
        self.position = 0;
        self.body_scroll = 0;
        self.history_ids.clear();
    }

    pub(crate) fn update_history(&mut self, ids: impl Iterator<Item = u64>) {
        // A key moves within the last displayed list. A refresh may run before
        // the next draw, so look up that selection before replacing the list.
        let anchor = if self.position > 0 || self.expanded {
            self.history_ids.get(self.position).copied()
        } else {
            None
        };
        self.history_ids.clear();
        self.history_ids.extend(ids);
        if let Some(id) = anchor {
            if let Some(index) = self.history_ids.iter().position(|&item| item == id) {
                self.position = index;
            } else {
                self.position = 0;
                self.body_scroll = 0;
            }
        } else {
            self.position = self.position.min(self.history_ids.len().saturating_sub(1));
        }
    }

    fn select(&mut self, rows: &[Row], cursor: usize) {
        self.selected = cursor.checked_sub(1).map(|i| rows[i].agent.meta.id.clone());
        self.reset_history();
    }

    fn graph_key(&mut self, code: KeyCode, rows: &[Row]) -> bool {
        use KeyCode::*;
        let Some(team) = self.team(rows) else {
            return false;
        };
        self.team_id = Some(team.rows[0].agent.meta.id.clone());
        match code {
            PageUp | PageDown if self.expanded => {
                self.body_scroll =
                    self.body_scroll
                        .saturating_add_signed(if code == PageUp { -3 } else { 3 });
                return true;
            }
            Char('v') => {
                self.arcade = !self.arcade;
                return true;
            }
            Char('[' | ']') => {
                let id = if code == Char(']') {
                    team.next_id
                } else {
                    team.previous_id
                };
                self.team_id = Some(id.to_owned());
                self.select(team.rows, 0);
            }
            Left | Right | Char('h' | 'l') | Tab => {
                let count = team.rows.len() + 1;
                let current = team.selected.map_or(0, |i| i + 1);
                let step = if matches!(code, Left | Char('h')) {
                    count - 1
                } else {
                    1
                };
                self.select(team.rows, (current + step) % count);
            }
            Enter => self.expanded = !self.expanded,
            Esc if self.expanded => self.expanded = false,
            Esc | Char('a') => {
                self.select(team.rows, 0);
                self.expanded = false;
            }
            _ => return false,
        }
        self.body_scroll = 0;
        true
    }

    fn picker_key(&mut self, key: KeyEvent, store: &Store) {
        use KeyCode::*;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let Some(picker) = &mut self.picker else {
            return;
        };
        match key.code {
            Esc => self.picker = None,
            Enter => {
                if let Some(path) = picker.choices(store).get(picker.index) {
                    *self = Self {
                        arcade: self.arcade,
                        ..Self::new(path.clone())
                    };
                }
            }
            Up => picker.index = picker.index.saturating_sub(1),
            Down => {
                picker.index = (picker.index + 1).min(picker.choices(store).len().saturating_sub(1))
            }
            Backspace => {
                picker.query.pop();
                picker.index = 0;
            }
            Char('u') if ctrl => {
                picker.query.clear();
                picker.index = 0;
            }
            Char(c) if !ctrl => {
                picker.query.push(c);
                picker.index = 0;
            }
            _ => {}
        }
    }

    fn navigate(&mut self, code: KeyCode, graph: bool, rows: &[Row]) {
        use KeyCode::*;
        let step: isize = match code {
            Home => isize::MIN,
            End => isize::MAX,
            Up | Char('k') => -1,
            Down | Char('j') => 1,
            PageUp => -8,
            PageDown => 8,
            _ => return,
        };
        if graph || self.feed_focus {
            let step = if graph { step.saturating_neg() } else { step };
            self.position = self.position.saturating_add_signed(step);
            if !self.history_ids.is_empty() {
                self.position = self.position.min(self.history_ids.len() - 1);
            }
            self.body_scroll = 0;
        } else {
            self.select(
                rows,
                self.cursor(rows)
                    .saturating_add_signed(step)
                    .min(rows.len()),
            );
        }
    }

    pub(crate) fn handle(&mut self, key: KeyEvent, store: &Store, rows: &[Row]) -> bool {
        use KeyCode::*;
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == Char('c') {
            return false;
        }
        if self.picker.is_some() {
            self.picker_key(key, store);
            return true;
        }
        let graph = self.graphical(rows);
        if graph && self.graph_key(key.code, rows) {
            return true;
        }

        match key.code {
            Char('q') => return false,
            Char('g') => {
                self.graph = Some(!graph);
                self.reset_history();
                self.feed_focus = false;
                self.expanded = false;
            }
            Char('d') => self.picker = Some(Picker::default()),
            Char('r') => self.refresh = true,
            Char('f') => {
                self.active_only = !self.active_only;
                self.reset_history();
            }
            Char(' ') => {
                self.paused = !self.paused;
                self.refresh = !self.paused;
            }
            Tab => self.feed_focus = !self.feed_focus,
            Right | Enter => self.feed_focus = true,
            Left | Esc => self.feed_focus = false,
            Char('a') => {
                self.select(rows, 0);
                self.feed_focus = false;
            }
            code => self.navigate(code, graph, rows),
        }
        true
    }
}
