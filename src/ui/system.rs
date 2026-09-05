//! Tab 2 — System: an htop-style view. A CPU history strip over per-core
//! gauges on the left; memory/swap, load, and the full scrollable process
//! table on the right. Collapses to a single stack when narrow.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::App;
use crate::ui::{theme, widgets};
use crate::util::{self, Breakpoints};

pub fn render(f: &mut Frame, app: &mut App, area: Rect, bp: Breakpoints) {
    if bp.w_narrow {
        render_stacked(f, app, area, bp);
        return;
    }
    let cols =
        Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).split(area);
    render_left(f, app, cols[0], bp);
    render_right(f, app, cols[1], bp);
}

fn render_left(f: &mut Frame, app: &App, area: Rect, bp: Breakpoints) {
    let rows = Layout::vertical([Constraint::Length(4), Constraint::Min(0)]).split(area);
    cpu_strip(f, app, rows[0]);
    cores_panel(f, app, rows[1], bp);
}

fn render_right(f: &mut Frame, app: &mut App, area: Rect, bp: Breakpoints) {
    let rows = Layout::vertical([
        Constraint::Length(7),
        Constraint::Length(4),
        Constraint::Min(0),
    ])
    .split(area);
    mem_swap_panel(f, app, rows[0], bp);
    load_panel(f, app, rows[1]);
    widgets::process_table(f, app, rows[2], true, bp);
}

fn render_stacked(f: &mut Frame, app: &mut App, area: Rect, bp: Breakpoints) {
    let rows = Layout::vertical([
        Constraint::Length(4),
        Constraint::Length(7),
        Constraint::Min(0),
    ])
    .split(area);
    cpu_strip(f, app, rows[0]);
    mem_swap_panel(f, app, rows[1], bp);
    widgets::process_table(f, app, rows[2], true, bp);
}

fn cpu_strip(f: &mut Frame, app: &App, area: Rect) {
    if area.height < 2 {
        return;
    }
    let cpu = f64::from(app.sys.global_cpu);
    let block = widgets::panel(&format!("cpu {cpu:.0}%"), false);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height > 0 {
        let hist = widgets::hist_vec(&app.cpu_hist);
        widgets::cpu_sparkline(f, inner, &hist);
    }
}

/// The very-short-height fallback: just the per-core CPU gauges — the single
/// most important System panel.
pub fn compact(f: &mut Frame, app: &App, area: Rect, bp: Breakpoints) {
    cores_panel(f, app, area, bp);
}

fn cores_panel(f: &mut Frame, app: &App, area: Rect, bp: Breakpoints) {
    if area.height < 2 {
        return;
    }
    let block = widgets::panel("cores", false);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let n = app.sys.cores.len();
    if n == 0 || inner.height == 0 {
        return;
    }
    // More than 8 cores wraps into a 2-column grid.
    let ncols = if n > 8 { 2 } else { 1 };
    let col_areas = Layout::horizontal(vec![Constraint::Fill(1); ncols]).split(inner);
    let per_col = n.div_ceil(ncols);

    for (col_idx, col_area) in col_areas.iter().enumerate() {
        let row_areas = Layout::vertical(vec![Constraint::Length(1); per_col]).split(*col_area);
        for (row, cell) in row_areas.iter().enumerate() {
            let core_idx = col_idx * per_col + row;
            let Some(pct) = app.sys.cores.get(core_idx).copied() else {
                break;
            };
            let label = format!("core {core_idx:>2} {pct:>3.0}%");
            widgets::ramp_line_gauge(f, *cell, f64::from(pct), label, bp);
        }
    }
}

fn mem_swap_panel(f: &mut Frame, app: &App, area: Rect, bp: Breakpoints) {
    if area.height < 2 {
        return;
    }
    let block = widgets::panel("memory · swap", false);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 {
        return;
    }
    // Two gauge rows over a memory-history sparkline that fills the remainder.
    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .split(inner);

    let mem_pct = pct(app.sys.mem_used, app.sys.mem_total);
    widgets::ramp_line_gauge(
        f,
        rows[0],
        mem_pct,
        format!(
            "ram  {} / {}",
            util::humanize_bytes(app.sys.mem_used),
            util::humanize_bytes(app.sys.mem_total)
        ),
        bp,
    );
    let swap_pct = pct(app.sys.swap_used, app.sys.swap_total);
    widgets::ramp_line_gauge(
        f,
        rows[1],
        swap_pct,
        format!(
            "swap {} / {}",
            util::humanize_bytes(app.sys.swap_used),
            util::humanize_bytes(app.sys.swap_total)
        ),
        bp,
    );
    if rows[2].height > 0 {
        let hist = widgets::hist_vec(&app.mem_hist);
        widgets::mem_sparkline(f, rows[2], &hist);
    }
}

fn load_panel(f: &mut Frame, app: &App, area: Rect) {
    if area.height < 2 {
        return;
    }
    let block = widgets::panel(&format!("load · uptime · {}", app.host), false);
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

fn pct(used: u64, total: u64) -> f64 {
    if total > 0 {
        (used as f64 / total as f64) * 100.0
    } else {
        0.0
    }
}
