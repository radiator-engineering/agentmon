//! Application state and the input reducer. `App` owns every piece of UI
//! state — the selected tab, the list/table selection cursors, the metric
//! history ring buffers, and the last-known agentsview data. Constructed once;
//! mutated only by key/tick/data events, never rebuilt in the render fn.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::{ListState, TableState};

use crate::agentsview::{AgentData, CostSummary, Message, Project, Session};
use crate::sys::SysView;
use crate::util::ConnStatus;

/// Samples kept in the CPU/memory sparkline ring buffers.
pub const HISTORY: usize = 60;
/// How far a page scroll moves the message tail.
const PAGE: usize = 6;
/// Data older than this without a fresh success reads as "degraded".
const STALE_AFTER: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    System,
    Agents,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Overview, Tab::System, Tab::Agents];

    pub fn index(self) -> usize {
        match self {
            Tab::Overview => 0,
            Tab::System => 1,
            Tab::Agents => 2,
        }
    }

    pub fn next(self) -> Tab {
        Tab::ALL[(self.index() + 1) % Tab::ALL.len()]
    }

    pub fn prev(self) -> Tab {
        Tab::ALL[(self.index() + Tab::ALL.len() - 1) % Tab::ALL.len()]
    }
}

/// Process-table sort key, cycled with `p`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcSort {
    Cpu,
    Mem,
    Name,
}

impl ProcSort {
    pub fn next(self) -> ProcSort {
        match self {
            ProcSort::Cpu => ProcSort::Mem,
            ProcSort::Mem => ProcSort::Name,
            ProcSort::Name => ProcSort::Cpu,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ProcSort::Cpu => "cpu",
            ProcSort::Mem => "mem",
            ProcSort::Name => "name",
        }
    }
}

pub struct App {
    pub tab: Tab,
    pub should_quit: bool,
    pub paused: bool,
    pub tick: u64,
    pub show_help: bool,
    /// Process table: show only recognized agent processes.
    pub filter_agents: bool,
    pub proc_sort: ProcSort,

    // System metrics.
    pub sys: SysView,
    pub cpu_hist: VecDeque<u64>,
    pub mem_hist: VecDeque<u64>,
    pub host: String,

    // agentsview data (kept across offline periods).
    pub sessions: Vec<Session>,
    pub total_sessions: u64,
    pub sessions_state: ListState,
    pub projects: Vec<Project>,
    pub cost: Option<CostSummary>,
    pub cost_unavailable: bool,

    pub proc_state: TableState,

    // Message tail for the selected session.
    pub msg_tail: Vec<Message>,
    pub msg_tail_for: Option<String>,
    pub msg_state: ListState,
    pub msg_follow: bool,

    // Connection health.
    pub offline: bool,
    pub last_ok: Option<Instant>,
}

impl App {
    pub fn new(host: String) -> Self {
        Self {
            tab: Tab::Overview,
            should_quit: false,
            paused: false,
            tick: 0,
            show_help: false,
            filter_agents: false,
            proc_sort: ProcSort::Cpu,
            sys: SysView::default(),
            cpu_hist: VecDeque::with_capacity(HISTORY),
            mem_hist: VecDeque::with_capacity(HISTORY),
            host,
            sessions: Vec::new(),
            total_sessions: 0,
            sessions_state: ListState::default(),
            projects: Vec::new(),
            cost: None,
            cost_unavailable: false,
            proc_state: TableState::default(),
            msg_tail: Vec::new(),
            msg_tail_for: None,
            msg_state: ListState::default(),
            msg_follow: true,
            offline: false,
            last_ok: None,
        }
    }

    /// The agentsview status shown in the footer: offline when the last fetch
    /// failed, degraded when data has gone stale, connected otherwise.
    pub fn status(&self) -> ConnStatus {
        if self.offline {
            return ConnStatus::Offline;
        }
        match self.last_ok {
            Some(t) if t.elapsed() > STALE_AFTER => ConnStatus::Degraded,
            Some(_) => ConnStatus::Connected,
            None => ConnStatus::Offline,
        }
    }

    pub fn selected_session(&self) -> Option<&Session> {
        self.sessions_state
            .selected()
            .and_then(|i| self.sessions.get(i))
    }

    /// The session id whose message tail the poller should follow.
    pub fn selected_session_id(&self) -> Option<String> {
        self.selected_session().map(|s| s.id.clone())
    }

    /// The processes currently visible in the table (after the agents filter),
    /// re-sorted by the active sort key. Bounded, allocates a small Vec of
    /// clones each call — only used at render time and for selection bounds.
    pub fn visible_procs(&self) -> Vec<crate::sys::ProcInfo> {
        let mut v: Vec<crate::sys::ProcInfo> = self
            .sys
            .procs
            .iter()
            .filter(|p| !self.filter_agents || p.agent.is_agent())
            .cloned()
            .collect();
        match self.proc_sort {
            ProcSort::Cpu => {
                v.sort_by(|a, b| {
                    b.cpu
                        .partial_cmp(&a.cpu)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
            ProcSort::Mem => v.sort_by_key(|p| std::cmp::Reverse(p.mem)),
            ProcSort::Name => v.sort_by_key(|p| p.name.to_lowercase()),
        }
        v
    }

    // --- event application ---------------------------------------------------

    /// Advance one metric tick: store the snapshot and push history samples.
    pub fn on_tick(&mut self, view: SysView) {
        let cpu = view.global_cpu.clamp(0.0, 100.0).round() as u64;
        let mem_pct = if view.mem_total > 0 {
            ((view.mem_used as f64 / view.mem_total as f64) * 100.0).round() as u64
        } else {
            0
        };
        push_capped(&mut self.cpu_hist, cpu);
        push_capped(&mut self.mem_hist, mem_pct);
        self.sys = view;
        self.clamp_proc_selection();
    }

    /// Fold one poller message into state. Successful fetches refresh the
    /// health clock; an offline status keeps the last data.
    pub fn apply(&mut self, data: AgentData) {
        match data {
            AgentData::Sessions { sessions, total } => {
                self.mark_ok();
                // Keep the highlight on the SAME session across a refresh, even
                // when the daemon reorders rows by activity. Fall back to the
                // clamped old index only if that session is gone.
                let prev_id = self.selected_session_id();
                self.sessions = sessions;
                self.total_sessions = total;
                if self.sessions.is_empty() {
                    self.sessions_state.select(None);
                } else {
                    let max = self.sessions.len() - 1;
                    let idx = prev_id
                        .and_then(|id| self.sessions.iter().position(|s| s.id == id))
                        .unwrap_or_else(|| self.sessions_state.selected().unwrap_or(0).min(max));
                    self.sessions_state.select(Some(idx));
                }
            }
            AgentData::Messages {
                session_id,
                mut messages,
            } => {
                self.mark_ok();
                let changed = self.msg_tail_for.as_deref() != Some(session_id.as_str());
                // Ordinals are sparse but monotonic; sort defensively so the
                // tail is chronological regardless of response ordering.
                messages.sort_by_key(|m| m.ordinal);
                self.msg_tail = messages;
                self.msg_tail_for = Some(session_id);
                if self.msg_follow || changed {
                    self.msg_follow = true;
                    self.select_last_message();
                } else {
                    self.clamp_msg_selection();
                }
            }
            AgentData::Cost(Some(summary)) => {
                self.mark_ok();
                self.cost = Some(summary);
                self.cost_unavailable = false;
            }
            AgentData::Cost(None) => {
                self.cost_unavailable = true;
            }
            AgentData::Projects(projects) => {
                self.mark_ok();
                self.projects = projects;
            }
            AgentData::Status(ConnStatus::Offline) => {
                self.offline = true;
            }
            AgentData::Status(_) => {
                self.mark_ok();
            }
        }
    }

    fn mark_ok(&mut self) {
        self.offline = false;
        self.last_ok = Some(Instant::now());
    }

    // --- input reducer -------------------------------------------------------

    /// Translate a keystroke into a state change. Returns nothing — all
    /// effects are in-place. Release events are ignored (Windows double-fire).
    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        // Global quit.
        if matches!(key.code, KeyCode::Char('c')) && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return;
        }
        // While the help overlay is open, only quit / close respond.
        if self.show_help {
            match key.code {
                KeyCode::Char('q') => self.should_quit = true,
                KeyCode::Esc | KeyCode::Char('?') => self.show_help = false,
                _ => {}
            }
            return;
        }

        match key.code {
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Char('?') => self.show_help = true,
            KeyCode::Esc => {
                if self.filter_agents {
                    self.filter_agents = false;
                    self.clamp_proc_selection();
                }
            }
            KeyCode::Tab => self.tab = self.tab.next(),
            KeyCode::BackTab => self.tab = self.tab.prev(),
            KeyCode::Char('1') => self.tab = Tab::Overview,
            KeyCode::Char('2') => self.tab = Tab::System,
            KeyCode::Char('3') => self.tab = Tab::Agents,
            KeyCode::Char(' ') => self.paused = !self.paused,
            KeyCode::Char('f') => {
                if self.tab == Tab::System {
                    self.filter_agents = !self.filter_agents;
                    self.clamp_proc_selection();
                }
            }
            KeyCode::Char('p') => {
                if self.tab == Tab::System {
                    self.proc_sort = self.proc_sort.next();
                    self.clamp_proc_selection();
                }
            }
            KeyCode::Char('j') | KeyCode::Down => self.move_selection(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_selection(-1),
            KeyCode::Enter => {
                if self.tab == Tab::Agents {
                    // Re-attach the tail to the selected session and follow.
                    self.msg_follow = true;
                    self.select_last_message();
                }
            }
            KeyCode::PageUp => self.scroll_tail(-(PAGE as i64)),
            KeyCode::PageDown => self.scroll_tail(PAGE as i64),
            KeyCode::Char('g') => {
                if self.tab == Tab::Agents {
                    self.msg_follow = false;
                    if !self.msg_tail.is_empty() {
                        self.msg_state.select(Some(0));
                    }
                }
            }
            KeyCode::Char('G') if self.tab == Tab::Agents => {
                self.msg_follow = true;
                self.select_last_message();
            }
            _ => {}
        }
    }

    fn move_selection(&mut self, delta: i64) {
        match self.tab {
            Tab::Agents => {
                let len = self.sessions.len();
                if len == 0 {
                    return;
                }
                let cur = self.sessions_state.selected().unwrap_or(0) as i64;
                let next = (cur + delta).clamp(0, len as i64 - 1) as usize;
                // Only re-follow when the selection actually moves to a
                // different session; a no-op boundary move must not yank a
                // scrolled-up tail back to the newest message.
                if next as i64 != cur {
                    self.sessions_state.select(Some(next));
                    self.msg_follow = true;
                }
            }
            Tab::System => {
                let len = self.visible_procs().len();
                if len == 0 {
                    return;
                }
                let cur = self.proc_state.selected().unwrap_or(0) as i64;
                let next = (cur + delta).clamp(0, len as i64 - 1) as usize;
                self.proc_state.select(Some(next));
            }
            Tab::Overview => {}
        }
    }

    fn scroll_tail(&mut self, delta: i64) {
        if self.tab != Tab::Agents || self.msg_tail.is_empty() {
            return;
        }
        let last = self.msg_tail.len() - 1;
        let cur = self.msg_state.selected().unwrap_or(last) as i64;
        let next = (cur + delta).clamp(0, last as i64) as usize;
        self.msg_state.select(Some(next));
        // Follow only while pinned to the newest message.
        self.msg_follow = next == last;
    }

    fn select_last_message(&mut self) {
        if self.msg_tail.is_empty() {
            self.msg_state.select(None);
        } else {
            self.msg_state.select(Some(self.msg_tail.len() - 1));
        }
    }

    fn clamp_msg_selection(&mut self) {
        if self.msg_tail.is_empty() {
            self.msg_state.select(None);
        } else if let Some(i) = self.msg_state.selected() {
            self.msg_state.select(Some(i.min(self.msg_tail.len() - 1)));
        }
    }

    fn clamp_proc_selection(&mut self) {
        let len = self.visible_procs().len();
        match self.proc_state.selected() {
            _ if len == 0 => self.proc_state.select(None),
            Some(i) if i >= len => self.proc_state.select(Some(len - 1)),
            _ => {}
        }
    }
}

/// Push a sample, dropping the oldest when the ring buffer is full.
fn push_capped(buf: &mut VecDeque<u64>, value: u64) {
    if buf.len() >= HISTORY {
        buf.pop_front();
    }
    buf.push_back(value);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::{ProcInfo, SysView};
    use crate::util::AgentKind;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn app_with_procs(n: usize) -> App {
        let mut app = App::new("test".to_string());
        let procs = (0..n)
            .map(|i| ProcInfo {
                pid: i as u32,
                cpu: (n - i) as f32,
                mem: (i as u64) * 10,
                mem_pct: 0.0,
                name: format!("proc{i}"),
                agent: if i == 0 {
                    AgentKind::Claude
                } else {
                    AgentKind::Other
                },
            })
            .collect();
        let view = SysView {
            mem_total: 100,
            mem_used: 40,
            procs,
            ..Default::default()
        };
        app.on_tick(view);
        app
    }

    #[test]
    fn tab_cycling() {
        assert_eq!(Tab::Overview.next(), Tab::System);
        assert_eq!(Tab::Agents.next(), Tab::Overview);
        assert_eq!(Tab::Overview.prev(), Tab::Agents);
    }

    #[test]
    fn tick_pushes_history_capped() {
        let mut app = App::new("h".to_string());
        for _ in 0..(HISTORY + 10) {
            let v = SysView {
                global_cpu: 50.0,
                mem_total: 10,
                mem_used: 5,
                ..Default::default()
            };
            app.on_tick(v);
        }
        assert_eq!(app.cpu_hist.len(), HISTORY);
        assert_eq!(app.mem_hist.len(), HISTORY);
        assert_eq!(*app.cpu_hist.back().unwrap(), 50);
        assert_eq!(*app.mem_hist.back().unwrap(), 50);
    }

    #[test]
    fn status_transitions() {
        let mut app = App::new("s".to_string());
        assert_eq!(app.status(), ConnStatus::Offline); // no data yet
        app.apply(AgentData::Projects(vec![]));
        assert_eq!(app.status(), ConnStatus::Connected);
        app.apply(AgentData::Status(ConnStatus::Offline));
        assert_eq!(app.status(), ConnStatus::Offline);
    }

    #[test]
    fn process_selection_clamps_on_filter() {
        let mut app = app_with_procs(5);
        app.tab = Tab::System;
        // Select the last row.
        for _ in 0..10 {
            app.handle_key(key(KeyCode::Char('j')));
        }
        assert_eq!(app.proc_state.selected(), Some(4));
        // Turning on the agents-only filter leaves one row; selection clamps.
        app.handle_key(key(KeyCode::Char('f')));
        assert!(app.filter_agents);
        assert_eq!(app.visible_procs().len(), 1);
        assert_eq!(app.proc_state.selected(), Some(0));
    }

    #[test]
    fn proc_sort_cycles() {
        let mut app = app_with_procs(3);
        app.tab = Tab::System;
        assert_eq!(app.proc_sort, ProcSort::Cpu);
        app.handle_key(key(KeyCode::Char('p')));
        assert_eq!(app.proc_sort, ProcSort::Mem);
        // Mem sort: largest memory first (proc2 has mem 20).
        assert_eq!(app.visible_procs()[0].name, "proc2");
    }

    #[test]
    fn message_tail_follow_and_scroll() {
        let mut app = App::new("m".to_string());
        app.tab = Tab::Agents;
        let messages: Vec<Message> = (0..5)
            .map(|i| Message {
                ordinal: i,
                role: "user".to_string(),
                content: format!("m{i}"),
                ..Default::default()
            })
            .collect();
        app.apply(AgentData::Messages {
            session_id: "abc".to_string(),
            messages,
        });
        // Follow mode pins the newest (last) message.
        assert!(app.msg_follow);
        assert_eq!(app.msg_state.selected(), Some(4));
        // PageUp detaches and scrolls up.
        app.handle_key(key(KeyCode::PageUp));
        assert!(!app.msg_follow);
        assert_eq!(app.msg_state.selected(), Some(0));
        // G re-attaches to the bottom.
        app.handle_key(KeyEvent::new(KeyCode::Char('G'), KeyModifiers::NONE));
        assert!(app.msg_follow);
        assert_eq!(app.msg_state.selected(), Some(4));
    }

    #[test]
    fn quit_keys() {
        let mut app = App::new("q".to_string());
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(app.should_quit);
        let mut app = App::new("q".to_string());
        app.handle_key(key(KeyCode::Char('q')));
        assert!(app.should_quit);
    }

    #[test]
    fn release_events_ignored() {
        let mut app = App::new("r".to_string());
        let mut ev = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        ev.kind = KeyEventKind::Release;
        app.handle_key(ev);
        assert!(!app.should_quit);
    }
}
