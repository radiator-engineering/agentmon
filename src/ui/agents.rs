//! Tab 3 — Agents: master/detail. A selectable sessions list (plus spend and
//! projects) on the left; the selected session's header and live message tail
//! on the right. Collapses to stacked master-over-detail when narrow.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::agentsview::Session;
use crate::app::App;
use crate::ui::{theme, widgets};
use crate::util::{self, AgentKind, Breakpoints};

pub fn render(f: &mut Frame, app: &mut App, area: Rect, bp: Breakpoints) {
    if bp.w_narrow {
        render_stacked(f, app, area, bp);
        return;
    }
    let cols =
        Layout::horizontal([Constraint::Percentage(38), Constraint::Percentage(62)]).split(area);
    render_master(f, app, cols[0], bp);
    render_detail(f, app, cols[1], bp);
}

fn render_master(f: &mut Frame, app: &mut App, area: Rect, bp: Breakpoints) {
    let show_projects = !bp.h_short && !bp.w_very_narrow;
    let constraints = if show_projects {
        vec![
            Constraint::Min(0),
            Constraint::Length(7),
            Constraint::Length(7),
        ]
    } else {
        vec![Constraint::Min(0), Constraint::Length(7)]
    };
    let rows = Layout::vertical(constraints).split(area);
    widgets::sessions_list(f, app, rows[0], true, bp);
    widgets::spend_block(f, app, rows[1], bp);
    if show_projects && rows.len() > 2 {
        widgets::projects_table(f, app, rows[2]);
    }
}

fn render_detail(f: &mut Frame, app: &mut App, area: Rect, bp: Breakpoints) {
    let rows = Layout::vertical([Constraint::Length(5), Constraint::Min(0)]).split(area);
    session_header(f, app, rows[0], bp);
    widgets::message_tail(f, app, rows[1], false);
}

fn render_stacked(f: &mut Frame, app: &mut App, area: Rect, bp: Breakpoints) {
    let rows = Layout::vertical([
        Constraint::Length(8),
        Constraint::Length(5),
        Constraint::Min(0),
    ])
    .split(area);
    widgets::sessions_list(f, app, rows[0], true, bp);
    session_header(f, app, rows[1], bp);
    widgets::message_tail(f, app, rows[2], false);
}

fn session_header(f: &mut Frame, app: &App, area: Rect, bp: Breakpoints) {
    if area.height < 2 {
        return;
    }
    let block = widgets::panel("session", false);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 {
        return;
    }
    let Some(s) = app.selected_session() else {
        widgets::centered_message(f, inner, "select a session ↑↓");
        return;
    };

    let kind = AgentKind::from_name(&s.agent);

    // Line 1: identity — agent, health pill + score, project, branch,
    // termination status, and a live marker while signals are still pending.
    let mut title = vec![
        widgets::agent_dot(kind),
        Span::raw(" "),
        Span::styled(
            s.agent.clone(),
            Style::default()
                .fg(theme::agent_color(kind))
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        widgets::health_pill(&s.health_grade),
        Span::styled(
            format!(" {}", s.health_score),
            Style::default().fg(theme::health_color(&s.health_grade)),
        ),
        Span::styled("  ·  ", Style::default().fg(theme::FG_DIM)),
        Span::styled(s.project.clone(), Style::default().fg(theme::FG_BRIGHT)),
    ];
    if let Some(branch) = s.git_branch.as_deref()
        && !bp.w_very_narrow
    {
        title.push(Span::styled(
            format!("  ⌥ {branch}"),
            Style::default().fg(theme::FG_DIM),
        ));
    }
    if let Some(term) = s.termination_status.as_deref()
        && !term.is_empty()
    {
        title.push(Span::styled(
            format!("  {term}"),
            Style::default().fg(theme::FG_DIM),
        ));
    }
    if s.signals_pending_since.is_some() {
        title.push(Span::styled(
            "  live",
            Style::default()
                .fg(theme::GAUGE_LOW)
                .add_modifier(Modifier::BOLD),
        ));
    }

    // Line 2: counts, tokens, and a failure marker when present.
    let mut second = vec![
        Span::styled("msgs ", Style::default().fg(theme::FG_DIM)),
        Span::styled(s.message_count.to_string(), Style::default().fg(theme::FG)),
        Span::styled("  ·  out ", Style::default().fg(theme::FG_DIM)),
        Span::styled(
            format!("{} tok", util::humanize_count(s.total_output_tokens)),
            Style::default().fg(theme::FG),
        ),
        Span::styled("  ·  peak ", Style::default().fg(theme::FG_DIM)),
        Span::styled(
            format!("{} ctx", util::humanize_count(s.peak_context_tokens)),
            Style::default().fg(theme::FG),
        ),
        Span::styled("  ·  ", Style::default().fg(theme::FG_DIM)),
        Span::styled(
            if s.outcome.is_empty() {
                "unknown".to_string()
            } else {
                s.outcome.clone()
            },
            Style::default().fg(theme::FG_DIM),
        ),
    ];
    if s.tool_failure_signal_count > 0 {
        second.push(Span::styled(
            format!("  ·  {} fails", s.tool_failure_signal_count),
            Style::default().fg(theme::GAUGE_HIGH),
        ));
    }

    // Line 3: model plus the working dir (or the first message as context).
    let mut third = Vec::new();
    if let Some(model) = latest_model(app, s) {
        third.push(Span::styled(model, Style::default().fg(theme::ACCENT)));
        third.push(Span::styled("  ·  ", Style::default().fg(theme::FG_DIM)));
    }
    let context = s
        .cwd
        .as_deref()
        .filter(|c| !c.is_empty())
        .or(s.first_message.as_deref())
        .unwrap_or("");
    third.push(Span::styled(
        context.to_string(),
        Style::default().fg(theme::FG_DIM),
    ));

    let lines = vec![Line::from(title), Line::from(second), Line::from(third)];
    f.render_widget(Paragraph::new(lines), inner);
}

/// The most recent non-empty model name in the tail of the selected session.
fn latest_model(app: &App, s: &Session) -> Option<String> {
    if app.msg_tail_for.as_deref() != Some(s.id.as_str()) {
        return None;
    }
    app.msg_tail
        .iter()
        .rev()
        .find(|m| !m.model.is_empty())
        .map(|m| m.model.clone())
}
