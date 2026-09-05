//! Reusable render pieces shared across tabs: bordered panels, ramp gauges,
//! sparklines, the health pill and agent dot, the sessions list, the spend
//! block, the projects table, and the message tail. Each function draws into a
//! `Rect` and reads (or, for stateful widgets, mutably borrows only the
//! relevant `ListState`/`TableState`) from `App`.

use std::collections::VecDeque;

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Cell, Gauge, LineGauge, List, ListItem, Paragraph, Row, Sparkline, Table,
};

use crate::agentsview::Session;
use crate::app::App;
use crate::sys::ProcInfo;
use crate::ui::{now_unix, theme};
use crate::util::{self, AgentKind, Breakpoints};

/// A rounded, bordered panel. The border glows accent when focused, else dim.
/// The title is copied into an owned span, so the block borrows nothing.
pub fn panel(title: &str, focused: bool) -> Block<'static> {
    let border = if focused {
        theme::ACCENT
    } else {
        theme::BORDER
    };
    let title_style = if focused {
        Style::default()
            .fg(theme::ACCENT)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(theme::FG_DIM)
    };
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border))
        .title(Span::styled(format!(" {title} "), title_style))
}

/// A centered, dim, single-line message — used for empty/offline/floor states.
pub fn centered_message(f: &mut Frame, area: Rect, text: &str) {
    let p = Paragraph::new(Line::from(Span::styled(
        text,
        Style::default().fg(theme::FG_DIM),
    )))
    .alignment(Alignment::Center);
    // Vertically center by padding with blank rows above.
    let pad = area.height.saturating_sub(1) / 2;
    let rows = Layout::vertical([
        Constraint::Length(pad),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .split(area);
    f.render_widget(p, rows[1]);
}

/// The reversed-color filled health pill, e.g. ` A `.
pub fn health_pill(grade: &str) -> Span<'static> {
    let g = if grade.is_empty() { "?" } else { grade };
    Span::styled(
        format!(" {g} "),
        Style::default()
            .fg(theme::health_color(grade))
            .add_modifier(Modifier::REVERSED | Modifier::BOLD),
    )
}

/// The per-agent color dot.
pub fn agent_dot(kind: AgentKind) -> Span<'static> {
    Span::styled("●", Style::default().fg(theme::agent_color(kind)))
}

/// Copy a history ring buffer into a contiguous slice for `Sparkline::data`.
pub fn hist_vec(buf: &VecDeque<u64>) -> Vec<u64> {
    buf.iter().copied().collect()
}

/// A full CPU/percent gauge with a ramp color and (unless very narrow) label.
pub fn ramp_gauge(f: &mut Frame, area: Rect, pct: f64, label: &str, bp: Breakpoints) {
    let pct = pct.clamp(0.0, 100.0);
    let mut g = Gauge::default()
        .ratio(pct / 100.0)
        .use_unicode(true)
        .gauge_style(Style::default().fg(theme::ramp_color(pct)))
        .style(Style::default().fg(theme::FG_DIM));
    if !bp.w_very_narrow {
        g = g.label(Span::styled(
            label.to_string(),
            Style::default()
                .fg(theme::FG_BRIGHT)
                .add_modifier(Modifier::BOLD),
        ));
    }
    f.render_widget(g, area);
}

/// A single-row `LineGauge`, ramp-colored, with an optional label.
pub fn ramp_line_gauge(f: &mut Frame, area: Rect, pct: f64, label: String, bp: Breakpoints) {
    let pct = pct.clamp(0.0, 100.0);
    let mut lg = LineGauge::default()
        .ratio(pct / 100.0)
        .filled_style(Style::default().fg(theme::ramp_color(pct)))
        .unfilled_style(Style::default().fg(theme::BORDER));
    if !bp.w_very_narrow {
        lg = lg.label(Span::styled(label, Style::default().fg(theme::FG)));
    }
    f.render_widget(lg, area);
}

/// A percent-history sparkline scaled to 100%, in the given color.
fn pct_sparkline(f: &mut Frame, area: Rect, hist: &[u64], color: Color) {
    let spark = Sparkline::default()
        .data(hist)
        .max(100)
        .style(Style::default().fg(color));
    f.render_widget(spark, area);
}

/// A CPU-history sparkline (accent).
pub fn cpu_sparkline(f: &mut Frame, area: Rect, hist: &[u64]) {
    pct_sparkline(f, area, hist, theme::ACCENT);
}

/// A memory-history sparkline (dim, to sit under the memory gauges).
pub fn mem_sparkline(f: &mut Frame, area: Rect, hist: &[u64]) {
    pct_sparkline(f, area, hist, theme::FG_DIM);
}

/// The sessions list (selectable). `show_msgs` appends the message count.
/// Borrows `app.sessions` to build owned items, then `app.sessions_state` to
/// render — the two borrows never overlap.
pub fn sessions_list(f: &mut Frame, app: &mut App, area: Rect, focused: bool, bp: Breakpoints) {
    if area.height < 2 {
        return;
    }
    let block = panel("sessions", focused);
    if app.sessions.is_empty() {
        let inner = block.inner(area);
        f.render_widget(block, area);
        let msg = if app.status() == crate::util::ConnStatus::Offline {
            "agentsview offline · r to reconnect"
        } else {
            "no sessions yet"
        };
        centered_message(f, inner, msg);
        return;
    }
    let now = now_unix();
    let items: Vec<ListItem> = app
        .sessions
        .iter()
        .map(|s| session_item(s, now, bp))
        .collect();
    let list = List::new(items)
        .block(block)
        .highlight_style(
            Style::default()
                .bg(theme::SURFACE_ALT)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▎ ");
    f.render_stateful_widget(list, area, &mut app.sessions_state);
}

fn session_item(s: &Session, now: i64, bp: Breakpoints) -> ListItem<'static> {
    let kind = AgentKind::from_name(&s.agent);
    let age = session_age(s, now);
    let mut spans = vec![
        agent_dot(kind),
        Span::raw(" "),
        Span::styled(
            s.agent.clone(),
            Style::default().fg(theme::agent_color(kind)),
        ),
        Span::raw(" "),
        health_pill(&s.health_grade),
        Span::raw(" "),
        Span::styled(s.project.clone(), Style::default().fg(theme::FG)),
    ];
    // A session still computing signals is live.
    if s.signals_pending_since.is_some() {
        spans.push(Span::styled(" live", Style::default().fg(theme::GAUGE_LOW)));
    }
    // Tool-failure marker.
    if s.tool_failure_signal_count > 0 {
        spans.push(Span::styled(
            format!(" !{}", s.tool_failure_signal_count),
            Style::default().fg(theme::GAUGE_HIGH),
        ));
    }
    if !bp.w_very_narrow {
        spans.push(Span::styled(
            format!("  {age}"),
            Style::default().fg(theme::FG_DIM),
        ));
        spans.push(Span::styled(
            format!("  {}m", util::humanize_count(u64::from(s.message_count))),
            Style::default().fg(theme::FG_DIM),
        ));
    }
    ListItem::new(Line::from(spans))
}

/// Relative age of a session from `ended_at` (falling back to `started_at`).
fn session_age(s: &Session, now: i64) -> String {
    let stamp = match s.ended_at.as_deref() {
        Some(e) if !e.is_empty() => e,
        _ => &s.started_at,
    };
    match util::parse_rfc3339_to_unix(stamp) {
        Some(t) => util::humanize_age(now - t),
        None => "?".to_string(),
    }
}

/// The spend block: today's figure big and bold, a 7-day sparkline, and the
/// week/total line. Hides gracefully when cost is unavailable or still loading.
pub fn spend_block(f: &mut Frame, app: &App, area: Rect, bp: Breakpoints) {
    if area.height < 2 {
        return;
    }
    let block = panel("spend", false);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let Some(cost) = app.cost.as_ref() else {
        let msg = if app.cost_unavailable {
            "cost n/a"
        } else {
            "cost …"
        };
        centered_message(f, inner, msg);
        return;
    };

    let rows = Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).split(inner);

    let mut lines = vec![Line::from(vec![
        Span::styled("today ", Style::default().fg(theme::FG_DIM)),
        Span::styled(
            util::format_dollars(cost.today_micro),
            Style::default()
                .fg(theme::FG_BRIGHT)
                .add_modifier(Modifier::BOLD),
        ),
    ])];
    if !bp.w_very_narrow {
        lines.push(Line::from(Span::styled(
            format!(
                "7d {} · total {}",
                util::format_dollars(cost.week_micro),
                util::format_dollars(cost.total_micro)
            ),
            Style::default().fg(theme::FG_DIM),
        )));
    }
    f.render_widget(Paragraph::new(lines), rows[0]);

    if rows[1].height > 0 && !cost.last7.is_empty() {
        let data: Vec<u64> = cost.last7.iter().map(|(_, m)| (*m).max(0) as u64).collect();
        let spark = Sparkline::default()
            .data(data.as_slice())
            .style(Style::default().fg(theme::ACCENT));
        f.render_widget(spark, rows[1]);
    }
}

/// The projects table, top by session count.
pub fn projects_table(f: &mut Frame, app: &App, area: Rect) {
    if area.height < 2 {
        return;
    }
    let block = panel("projects", false);
    if app.projects.is_empty() {
        let inner = block.inner(area);
        f.render_widget(block, area);
        centered_message(f, inner, "no projects");
        return;
    }
    let mut projects = app.projects.clone();
    projects.sort_by_key(|p| std::cmp::Reverse(p.session_count));
    let visible = area.height.saturating_sub(2) as usize;
    let rows: Vec<Row> = projects
        .iter()
        .take(visible.max(1))
        .map(|p| {
            Row::new(vec![
                Cell::from(p.name.clone()).style(Style::default().fg(theme::FG)),
                Cell::from(Line::from(p.session_count.to_string()).right_aligned())
                    .style(Style::default().fg(theme::FG_DIM)),
            ])
        })
        .collect();
    let table = Table::new(rows, [Constraint::Fill(1), Constraint::Length(5)])
        .block(block)
        .column_spacing(1);
    f.render_widget(table, area);
}

/// The full, scrollable process table (System tab). Builds owned rows from the
/// filtered/sorted process view, then renders with `app.proc_state`.
pub fn process_table(f: &mut Frame, app: &mut App, area: Rect, focused: bool, bp: Breakpoints) {
    if area.height < 2 {
        return;
    }
    let title = format!("processes · sort {}", app.proc_sort.label());
    let title = if app.filter_agents {
        format!("{title} · agents")
    } else {
        title
    };
    let block = panel(&title, focused);
    let procs = app.visible_procs();

    let header = Row::new(vec!["pid", "cpu%", "mem%", "command"])
        .style(
            Style::default()
                .fg(theme::FG_DIM)
                .add_modifier(Modifier::BOLD),
        )
        .bottom_margin(0);

    let rows: Vec<Row> = procs.iter().map(|p| process_row(p, bp)).collect();

    let widths = if bp.w_very_narrow {
        vec![
            Constraint::Length(6),
            Constraint::Length(5),
            Constraint::Fill(1),
        ]
    } else {
        vec![
            Constraint::Length(7),
            Constraint::Length(6),
            Constraint::Length(6),
            Constraint::Fill(1),
        ]
    };
    let table = Table::new(rows, widths)
        .header(header)
        .block(block)
        .column_spacing(1)
        .row_highlight_style(
            Style::default()
                .bg(theme::SURFACE_ALT)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▎");
    f.render_stateful_widget(table, area, &mut app.proc_state);
}

fn process_row(p: &ProcInfo, bp: Breakpoints) -> Row<'static> {
    let name_color = if p.agent.is_agent() {
        theme::agent_color(p.agent)
    } else {
        theme::FG
    };
    let cpu_color = theme::ramp_color(f64::from(p.cpu));
    let name = if p.agent.is_agent() {
        format!("● {}", p.name)
    } else {
        p.name.clone()
    };
    let mut cells = vec![
        Cell::from(p.pid.to_string()).style(Style::default().fg(theme::FG_DIM)),
        Cell::from(Line::from(format!("{:.1}", p.cpu)).right_aligned())
            .style(Style::default().fg(cpu_color)),
    ];
    if !bp.w_very_narrow {
        cells.push(
            Cell::from(Line::from(format!("{:.1}", p.mem_pct)).right_aligned())
                .style(Style::default().fg(theme::FG_DIM)),
        );
    }
    cells.push(Cell::from(name).style(Style::default().fg(name_color)));
    Row::new(cells)
}

/// The message tail for the selected session, role-tinted, newest at the
/// bottom. Follows the bottom unless the user has scrolled up.
pub fn message_tail(f: &mut Frame, app: &mut App, area: Rect, focused: bool) {
    if area.height < 2 {
        return;
    }
    let title = "messages · live";
    let block = panel(title, focused);

    let selected_id = app.selected_session_id();
    let ready =
        selected_id.is_some() && app.msg_tail_for == selected_id && !app.msg_tail.is_empty();
    if !ready {
        let inner = block.inner(area);
        f.render_widget(block, area);
        let msg = if app.selected_session().is_none() {
            "select a session ↑↓"
        } else if app.status() == crate::util::ConnStatus::Offline {
            "agentsview offline · r to reconnect"
        } else {
            "loading tail …"
        };
        centered_message(f, inner, msg);
        return;
    }

    let wrap_width = block.inner(area).width.saturating_sub(1) as usize;
    let items: Vec<ListItem> = app
        .msg_tail
        .iter()
        .map(|m| message_item(m, wrap_width))
        .collect();
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default());
    f.render_stateful_widget(list, area, &mut app.msg_state);
}

fn message_item(m: &crate::agentsview::Message, width: usize) -> ListItem<'static> {
    let color = theme::role_color(&m.role);
    let time = util::parse_rfc3339_to_unix(&m.timestamp)
        .map(|t| {
            let (h, mi, s) = util::hms_utc(t);
            format!("{h:02}:{mi:02}:{s:02}")
        })
        .unwrap_or_else(|| "--:--:--".to_string());

    let mut header = vec![
        Span::styled(time, Style::default().fg(theme::FG_DIM)),
        Span::raw(" "),
        Span::styled(
            m.role.clone(),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
    ];
    if !m.model.is_empty() {
        header.push(Span::styled(
            format!("  {}", m.model),
            Style::default().fg(theme::FG_DIM),
        ));
    }

    let mut lines = vec![Line::from(header)];
    for wrapped in util::wrap_words(&m.content, width.max(8), 8) {
        lines.push(Line::from(Span::styled(
            wrapped,
            Style::default().fg(color),
        )));
    }
    ListItem::new(Text::from(lines))
}

/// A compact "CPU x% · MEM y% · today $z" strip for the very-short height.
pub fn compact_strip(f: &mut Frame, app: &App, area: Rect) {
    let cpu = app.sys.global_cpu.clamp(0.0, 100.0);
    let mem = if app.sys.mem_total > 0 {
        (app.sys.mem_used as f64 / app.sys.mem_total as f64) * 100.0
    } else {
        0.0
    };
    let mut spans = vec![
        Span::styled("CPU ", Style::default().fg(theme::FG_DIM)),
        Span::styled(
            format!("{cpu:.0}%"),
            Style::default().fg(theme::ramp_color(f64::from(app.sys.global_cpu))),
        ),
        Span::styled("  MEM ", Style::default().fg(theme::FG_DIM)),
        Span::styled(
            format!("{mem:.0}%"),
            Style::default().fg(theme::ramp_color(mem)),
        ),
    ];
    if let Some(cost) = app.cost.as_ref() {
        spans.push(Span::styled("  today ", Style::default().fg(theme::FG_DIM)));
        spans.push(Span::styled(
            util::format_dollars(cost.today_micro),
            Style::default().fg(theme::FG_BRIGHT),
        ));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// A label/value line helper used by several fixed-height panels.
pub fn kv_line<'a>(label: &'a str, value: String, value_color: Color) -> Line<'a> {
    Line::from(vec![
        Span::styled(label, Style::default().fg(theme::FG_DIM)),
        Span::styled(
            value,
            Style::default()
                .fg(value_color)
                .add_modifier(Modifier::BOLD),
        ),
    ])
}
