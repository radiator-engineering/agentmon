//! The "Aurora" palette and the small color-mapping functions that turn a
//! value (agent kind, health grade, gauge percentage, connection status) into
//! a ratatui `Color`. Colors are truecolor `Rgb` per the spec; keep the base
//! transparent (`Reset`) so we never fight the terminal background.

use ratatui::style::Color;

use crate::util::{AgentKind, ConnStatus};

// Surfaces and chrome.
pub const SURFACE: Color = Color::Rgb(22, 27, 34);
pub const SURFACE_ALT: Color = Color::Rgb(31, 38, 48);
pub const BORDER: Color = Color::Rgb(42, 49, 60);

// Text.
pub const FG: Color = Color::Rgb(201, 209, 217);
pub const FG_BRIGHT: Color = Color::Rgb(240, 246, 252);
pub const FG_DIM: Color = Color::Rgb(110, 118, 129);

// The teal accent: focus borders, active tab, sparklines, the selection bar.
pub const ACCENT: Color = Color::Rgb(45, 212, 191);

// Gauge ramp.
pub const GAUGE_LOW: Color = Color::Rgb(63, 185, 80);
pub const GAUGE_MID: Color = Color::Rgb(210, 153, 34);
pub const GAUGE_HIGH: Color = Color::Rgb(248, 81, 73);

/// One color per agent.
pub fn agent_color(kind: AgentKind) -> Color {
    match kind {
        AgentKind::Claude => Color::Rgb(217, 119, 87),
        AgentKind::Codex => Color::Rgb(16, 163, 127),
        AgentKind::Cursor => Color::Rgb(88, 166, 255),
        AgentKind::Gemini => Color::Rgb(163, 113, 247),
        AgentKind::Other => Color::Rgb(227, 179, 65),
    }
}

/// Health grade (A-F) to color. Unknown grades read dim.
pub fn health_color(grade: &str) -> Color {
    match grade.trim().to_ascii_uppercase().as_str() {
        "A" => Color::Rgb(63, 185, 80),
        "B" => Color::Rgb(86, 211, 100),
        "C" => Color::Rgb(210, 153, 34),
        "D" => Color::Rgb(240, 136, 62),
        "F" => Color::Rgb(248, 81, 73),
        _ => FG_DIM,
    }
}

/// Gauge ramp: green under 50%, amber 50-80%, red above 80%.
pub fn ramp_color(pct: f64) -> Color {
    if pct >= 80.0 {
        GAUGE_HIGH
    } else if pct >= 50.0 {
        GAUGE_MID
    } else {
        GAUGE_LOW
    }
}

/// Footer status dot color.
pub fn status_color(status: ConnStatus) -> Color {
    match status {
        ConnStatus::Connected => GAUGE_LOW,
        ConnStatus::Degraded => GAUGE_MID,
        ConnStatus::Offline => GAUGE_HIGH,
    }
}

/// Message role color: user is bright, assistant is teal, everything else dim.
pub fn role_color(role: &str) -> Color {
    match role {
        "user" => FG_BRIGHT,
        "assistant" => ACCENT,
        _ => FG_DIM,
    }
}
