//! The render entry point and shared chrome. `render` is the single function
//! `terminal.draw` calls each frame: it recomputes the layout from
//! `frame.area()`, draws the header/footer chrome, and dispatches to the active
//! tab. Everything reflows from the current size — panels drop rather than
//! render squished, down to a hard 40x10 floor.

pub mod agents;
pub mod overview;
pub mod system;
pub mod theme;
pub mod widgets;

use std::time::{SystemTime, UNIX_EPOCH};

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Tabs};

use crate::app::{App, Tab};
use crate::util::Breakpoints;

/// Current wall-clock seconds since the Unix epoch (UTC), or 0 on failure.
pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Draw the whole UI for the current frame.
pub fn render(f: &mut Frame, app: &mut App) {
    let area = f.area();
    let bp = Breakpoints::new(area.width, area.height);

    if bp.floor {
        widgets::centered_message(f, area, "terminal too small — need ≥ 40×10");
        return;
    }

    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .split(area);
    let (header, body, footer) = (rows[0], rows[1], rows[2]);

    render_header(f, app, header, bp);

    if bp.h_very_short {
        render_single_panel(f, app, body, bp);
    } else {
        match app.tab {
            Tab::Overview => overview::render(f, app, body, bp),
            Tab::System => system::render(f, app, body, bp),
            Tab::Agents => agents::render(f, app, body, bp),
        }
    }

    render_footer(f, app, footer, bp);

    if app.show_help {
        render_help(f, area);
    }
}

/// The very-short height fallback: only the active tab's most important panel.
fn render_single_panel(f: &mut Frame, app: &mut App, area: Rect, bp: Breakpoints) {
    match app.tab {
        Tab::Overview => widgets::compact_strip(f, app, area),
        Tab::System => system::compact(f, app, area, bp),
        Tab::Agents => widgets::message_tail(f, app, area, true),
    }
}

fn render_header(f: &mut Frame, app: &App, area: Rect, bp: Breakpoints) {
    let (logo_w, right_w) = if bp.w_very_narrow { (2, 11) } else { (12, 24) };
    let cols = Layout::horizontal([
        Constraint::Length(logo_w),
        Constraint::Min(0),
        Constraint::Length(right_w),
    ])
    .split(area);

    // Logo.
    let logo = if bp.w_very_narrow {
        Line::from(Span::styled(
            "◆",
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        ))
    } else {
        Line::from(vec![
            Span::styled(
                "◆ ",
                Style::default()
                    .fg(theme::ACCENT)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "agentmon",
                Style::default()
                    .fg(theme::FG_BRIGHT)
                    .add_modifier(Modifier::BOLD),
            ),
        ])
    };
    f.render_widget(Paragraph::new(logo), cols[0]);

    // Center tabs.
    let titles: Vec<Line> = if bp.w_narrow {
        vec!["OVR".into(), "SYS".into(), "AGT".into()]
    } else {
        vec!["Overview".into(), "System".into(), "Agents".into()]
    };
    let tabs = Tabs::new(titles)
        .select(app.tab.index())
        .style(Style::default().fg(theme::FG_DIM))
        .highlight_style(
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        )
        .divider(Span::styled(" · ", Style::default().fg(theme::BORDER)));
    f.render_widget(tabs, cols[1]);

    // Right: clock, uptime, live indicator.
    let (h, m, s) = crate::util::hms_utc(now_unix());
    let mut spans = vec![Span::styled(
        format!("{h:02}:{m:02}:{s:02}"),
        Style::default().fg(theme::FG),
    )];
    if !bp.w_very_narrow {
        spans.push(Span::styled(
            format!(" up {}", crate::util::humanize_uptime(app.sys.uptime)),
            Style::default().fg(theme::FG_DIM),
        ));
    }
    spans.push(Span::raw(" "));
    spans.push(live_indicator(app));
    f.render_widget(
        Paragraph::new(Line::from(spans)).alignment(Alignment::Right),
        cols[2],
    );
}

/// The pulsing LIVE dot — bright/dim alternating each tick, steady "PAUSED"
/// when updates are frozen.
fn live_indicator(app: &App) -> Span<'static> {
    if app.paused {
        return Span::styled(
            "PAUSED",
            Style::default()
                .fg(theme::GAUGE_MID)
                .add_modifier(Modifier::BOLD),
        );
    }
    let color = if app.tick.is_multiple_of(2) {
        theme::ACCENT
    } else {
        theme::BORDER
    };
    Span::styled("●", Style::default().fg(color))
}

fn render_footer(f: &mut Frame, app: &App, area: Rect, bp: Breakpoints) {
    let cols = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .split(area);

    // Left: contextual key hints (hidden when the terminal is short).
    if !bp.h_short {
        let hints = match app.tab {
            Tab::Overview => "tab/1·2·3 switch · space pause · r refresh · ? help · q quit",
            Tab::System => "j/k move · p sort · f agents · space pause · ? help · q quit",
            Tab::Agents => "j/k select · enter pin · PgUp/Dn scroll · g/G ends · ? help · q",
        };
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                hints,
                Style::default().fg(theme::FG_DIM),
            ))),
            cols[0],
        );
    }

    // Center: status dot.
    let status = app.status();
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "●",
            Style::default().fg(theme::status_color(status)),
        )))
        .alignment(Alignment::Center),
        cols[1],
    );

    // Right: cost summary.
    let cost_line = cost_footer(app);
    f.render_widget(
        Paragraph::new(cost_line).alignment(Alignment::Right),
        cols[2],
    );
}

fn cost_footer(app: &App) -> Line<'static> {
    match app.cost.as_ref() {
        Some(cost) => Line::from(vec![
            Span::styled("today ", Style::default().fg(theme::FG_DIM)),
            Span::styled(
                crate::util::format_dollars(cost.today_micro),
                Style::default().fg(theme::FG_BRIGHT),
            ),
            Span::styled(" · 7d ", Style::default().fg(theme::FG_DIM)),
            Span::styled(
                crate::util::format_dollars(cost.week_micro),
                Style::default().fg(theme::FG),
            ),
        ]),
        None => {
            let text = if app.cost_unavailable { "cost n/a" } else { "" };
            Line::from(Span::styled(text, Style::default().fg(theme::FG_DIM)))
        }
    }
}

fn render_help(f: &mut Frame, area: Rect) {
    let popup = centered_rect(58, 17, area);
    f.render_widget(Clear, popup);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme::ACCENT))
        .style(Style::default().bg(theme::SURFACE))
        .title(Span::styled(
            " keybindings ",
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    let rows = [
        ("q / Ctrl-C", "quit"),
        ("Tab / Shift-Tab", "next / previous tab"),
        ("1 / 2 / 3", "jump to Overview / System / Agents"),
        ("j / k  or  ↓ / ↑", "move selection"),
        ("Enter", "pin the selected session's tail"),
        ("PgUp / PgDn", "scroll the message tail"),
        ("g / G", "top / bottom of the tail"),
        ("Space", "pause / resume live updates"),
        ("r", "force refresh / reconnect"),
        ("f", "agents-only filter (process table)"),
        ("p", "cycle process sort (cpu→mem→name)"),
        ("? / Esc", "toggle this help / clear filter"),
    ];
    let lines: Vec<Line> = rows
        .iter()
        .map(|(k, v)| {
            Line::from(vec![
                Span::styled(
                    format!("{k:<18}"),
                    Style::default()
                        .fg(theme::ACCENT)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled((*v).to_string(), Style::default().fg(theme::FG)),
            ])
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

/// A `width`x`height` rectangle centered in `area`, clamped to fit.
fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let w = width.min(area.width);
    let h = height.min(area.height);
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    Rect::new(x, y, w, h)
}
