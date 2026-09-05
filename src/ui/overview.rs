//! Tab 1 — Overview: a curated, calm split of a system hero (left) and an
//! agents digest (right). Collapses to a single vertical stack when narrow.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table};

use crate::app::App;
use crate::ui::{theme, widgets};
use crate::util::{self, Breakpoints};

pub fn render(f: &mut Frame, app: &mut App, area: Rect, bp: Breakpoints) {
    if bp.w_narrow {
        render_stacked(f, app, area, bp);
    } else {
        let cols = Layout::horizontal([Constraint::Percentage(60), Constraint::Percentage(40)])
            .split(area);
        render_hero(f, app, cols[0], bp);
        render_digest(f, app, cols[1], bp);
    }
}

/// Wide layout: system hero column.
fn render_hero(f: &mut Frame, app: &mut App, area: Rect, bp: Breakpoints) {
    let rows = Layout::vertical([
        Constraint::Length(6),
        Constraint::Length(4),
        Constraint::Length(4),
        Constraint::Min(0),
    ])
    .split(area);
    cpu_panel(f, app, rows[0], bp);
    mem_panel(f, app, rows[1], bp);
    load_panel(f, app, rows[2]);
    top_procs_panel(f, app, rows[3]);
}

/// Wide layout: agents digest column.
fn render_digest(f: &mut Frame, app: &mut App, area: Rect, bp: Breakpoints) {
    let show_projects = !bp.h_short && !bp.w_very_narrow;
    let constraints = if show_projects {
        vec![
            Constraint::Length(7),
            Constraint::Min(0),
            Constraint::Length(7),
        ]
    } else {
        vec![Constraint::Length(7), Constraint::Min(0)]
    };
    let rows = Layout::vertical(constraints).split(area);
    widgets::spend_block(f, app, rows[0], bp);
    widgets::sessions_list(f, app, rows[1], false, bp);
    if show_projects && rows.len() > 2 {
        widgets::projects_table(f, app, rows[2]);
    }
}

/// Narrow layout: everything in one vertical column. Drops the spend block
/// when the terminal is short so the sessions list always keeps room.
fn render_stacked(f: &mut Frame, app: &mut App, area: Rect, bp: Breakpoints) {
    let show_spend = !bp.h_short;
    let constraints = if show_spend {
        vec![
            Constraint::Length(6),
            Constraint::Length(4),
            Constraint::Length(7),
            Constraint::Min(0),
        ]
    } else {
        vec![
            Constraint::Length(6),
            Constraint::Length(4),
            Constraint::Min(0),
        ]
    };
    let rows = Layout::vertical(constraints).split(area);
    cpu_panel(f, app, rows[0], bp);
    mem_panel(f, app, rows[1], bp);
    if show_spend {
        widgets::spend_block(f, app, rows[2], bp);
        widgets::sessions_list(f, app, rows[3], false, bp);
    } else {
        widgets::sessions_list(f, app, rows[2], false, bp);
    }
}

fn cpu_panel(f: &mut Frame, app: &App, area: Rect, bp: Breakpoints) {
    if area.height < 2 {
        return;
    }
    let block = widgets::panel("cpu", false);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 {
        return;
    }
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).split(inner);
    let cpu = f64::from(app.sys.global_cpu);
    widgets::ramp_gauge(f, rows[0], cpu, &format!("{cpu:.0}%"), bp);
    if rows[1].height > 0 {
        let hist = widgets::hist_vec(&app.cpu_hist);
        widgets::cpu_sparkline(f, rows[1], &hist);
    }
}

fn mem_panel(f: &mut Frame, app: &App, area: Rect, bp: Breakpoints) {
    if area.height < 2 {
        return;
    }
    let block = widgets::panel("memory", false);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 {
        return;
    }
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).split(inner);
    let pct = mem_pct(app);
    let label = format!(
        "{} / {}",
        util::humanize_bytes(app.sys.mem_used),
        util::humanize_bytes(app.sys.mem_total)
    );
    widgets::ramp_line_gauge(f, rows[0], pct, label, bp);
    if rows.len() > 1 && rows[1].height > 0 && app.sys.swap_total > 0 {
        let spct = (app.sys.swap_used as f64 / app.sys.swap_total as f64) * 100.0;
        let slabel = format!(
            "swap {} / {}",
            util::humanize_bytes(app.sys.swap_used),
            util::humanize_bytes(app.sys.swap_total)
        );
        widgets::ramp_line_gauge(f, rows[1], spct, slabel, bp);
    }
}

fn load_panel(f: &mut Frame, app: &App, area: Rect) {
    if area.height < 2 {
        return;
    }
    let block = widgets::panel("load · uptime", false);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 {
        return;
    }
    let (one, five, fifteen) = app.sys.load;
    let lines = vec![
        Line::from(vec![
            Span::styled("load ", Style::default().fg(theme::FG_DIM)),
            Span::styled(
                format!("{one:.2}  {five:.2}  {fifteen:.2}"),
                Style::default().fg(theme::FG_BRIGHT),
            ),
        ]),
        widgets::kv_line("up ", util::humanize_uptime(app.sys.uptime), theme::FG),
    ];
    f.render_widget(Paragraph::new(lines), inner);
}

fn top_procs_panel(f: &mut Frame, app: &App, area: Rect) {
    if area.height < 2 {
        return;
    }
    let block = widgets::panel("top processes", false);
    let inner = block.inner(area);
    let visible = inner.height as usize;
    f.render_widget(block, area);
    if visible == 0 {
        return;
    }
    let rows: Vec<Row> = app
        .sys
        .procs
        .iter()
        .take(visible.min(6))
        .map(|p| {
            let name_color = if p.agent.is_agent() {
                theme::agent_color(p.agent)
            } else {
                theme::FG
            };
            let name = if p.agent.is_agent() {
                format!("● {}", p.name)
            } else {
                p.name.clone()
            };
            Row::new(vec![
                Cell::from(Line::from(format!("{:.1}", p.cpu)).right_aligned())
                    .style(Style::default().fg(theme::ramp_color(f64::from(p.cpu)))),
                Cell::from(name).style(Style::default().fg(name_color)),
            ])
        })
        .collect();
    let table = Table::new(rows, [Constraint::Length(6), Constraint::Fill(1)]).column_spacing(1);
    f.render_widget(table, inner);
}

fn mem_pct(app: &App) -> f64 {
    if app.sys.mem_total > 0 {
        (app.sys.mem_used as f64 / app.sys.mem_total as f64) * 100.0
    } else {
        0.0
    }
}
