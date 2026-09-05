//! Pure, dependency-free logic: number/time formatting, RFC3339 parsing,
//! agent classification, connection status, and the layout breakpoints.
//! Everything here is deterministic and unit-tested — no I/O, no ratatui.

/// Which coding agent a process or session belongs to. Drives the per-agent
/// color dot everywhere in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentKind {
    Claude,
    Codex,
    Cursor,
    Gemini,
    Other,
}

impl AgentKind {
    /// Classify by a case-insensitive substring match on a process or agent
    /// name. Anything unrecognized is `Other`.
    pub fn from_name(name: &str) -> Self {
        let n = name.to_ascii_lowercase();
        if n.contains("claude") {
            AgentKind::Claude
        } else if n.contains("codex") {
            AgentKind::Codex
        } else if n.contains("cursor") {
            AgentKind::Cursor
        } else if n.contains("gemini") {
            AgentKind::Gemini
        } else {
            AgentKind::Other
        }
    }

    /// True when this is a recognized agent (used to tint process rows).
    pub fn is_agent(self) -> bool {
        !matches!(self, AgentKind::Other)
    }
}

/// The agentsview connection state shown in the footer status dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnStatus {
    Connected,
    Degraded,
    Offline,
}

/// Resolution-dependent layout decisions, computed once per frame from the
/// terminal size. All thresholds live here so they are testable in isolation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Breakpoints {
    /// Below the usable floor (40x10): draw only the "too small" message.
    pub floor: bool,
    /// Width < 80: collapse each tab to a single vertical stack.
    pub w_narrow: bool,
    /// Width < 56: gauges drop numeric labels; the Projects panel hides.
    pub w_very_narrow: bool,
    /// Height < 24: footer hints hide (status dot stays); Projects drops.
    pub h_short: bool,
    /// Height < 16: render only the active tab's single most important panel.
    pub h_very_short: bool,
}

impl Breakpoints {
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            floor: width < 40 || height < 10,
            w_narrow: width < 80,
            w_very_narrow: width < 56,
            h_short: height < 24,
            h_very_short: height < 16,
        }
    }
}

/// Binary-unit byte formatter (KiB/MiB/GiB). sysinfo 0.39 reports bytes.
pub fn humanize_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    if bytes == 0 {
        return "0 B".to_string();
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// Compact count formatter: 1.2k, 3.4M, 5.0B. Values under 1000 print whole.
pub fn humanize_count(n: u64) -> String {
    // Band edges pulled in to 999_950 so a value that would round to "1000.0k"
    // promotes to "1.0M" (and likewise M -> B) instead of a nonsensical unit.
    if n < 1_000 {
        n.to_string()
    } else if n < 999_950 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else if n < 999_950_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else {
        format!("{:.1}B", n as f64 / 1_000_000_000.0)
    }
}

/// Microdollars to a dollar string, e.g. 205_465_222 -> "$205.47".
/// agentsview reports every dollar figure in integer microdollars.
pub fn format_dollars(microdollars: i64) -> String {
    let dollars = microdollars as f64 / 1_000_000.0;
    format!("${dollars:.2}")
}

/// Uptime seconds to a coarse "3d 4h" / "4h 2m" / "5m" string.
pub fn humanize_uptime(secs: u64) -> String {
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3_600;
    let m = (secs % 3_600) / 60;
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

/// Relative age from a difference in seconds: "12s", "5m", "3h", "2d".
/// Negative (clock skew) reads as "now".
pub fn humanize_age(secs: i64) -> String {
    if secs < 60 {
        return "now".to_string();
    }
    let s = secs as u64;
    if s < 3_600 {
        format!("{}m", s / 60)
    } else if s < 86_400 {
        format!("{}h", s / 3_600)
    } else {
        format!("{}d", s / 86_400)
    }
}

/// Greedy word-wrap `text` to `width` columns, capped at `max_lines` (the last
/// kept line is suffixed with an ellipsis when content was dropped). A single
/// word longer than `width` is hard-split. Width of 0 yields no lines.
/// Approximates display width by character count — fine for the message tail.
pub fn wrap_words(text: &str, width: usize, max_lines: usize) -> Vec<String> {
    if width == 0 || max_lines == 0 {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut truncated = false;

    'outer: for raw_line in text.split('\n') {
        if raw_line.is_empty() {
            if !push_wrapped(&mut lines, std::mem::take(&mut current), max_lines) {
                truncated = true;
                break 'outer;
            }
            continue;
        }
        for word in raw_line.split_whitespace() {
            let chunks = hard_split(word, width);
            for chunk in chunks {
                let need = if current.is_empty() {
                    chunk.chars().count()
                } else {
                    current.chars().count() + 1 + chunk.chars().count()
                };
                if need > width
                    && !current.is_empty()
                    && !push_wrapped(&mut lines, std::mem::take(&mut current), max_lines)
                {
                    truncated = true;
                    break 'outer;
                }
                if current.is_empty() {
                    current.push_str(&chunk);
                } else {
                    current.push(' ');
                    current.push_str(&chunk);
                }
            }
        }
        if !push_wrapped(&mut lines, std::mem::take(&mut current), max_lines) {
            truncated = true;
            break 'outer;
        }
    }
    if !current.is_empty() && lines.len() < max_lines {
        lines.push(current);
    }
    if truncated && let Some(last) = lines.last_mut() {
        let mut t: String = last.chars().take(width.saturating_sub(1)).collect();
        t.push('…');
        *last = t;
    }
    lines
}

/// Push a finished line if there is room; returns false when the cap is hit.
fn push_wrapped(lines: &mut Vec<String>, line: String, max_lines: usize) -> bool {
    if lines.len() >= max_lines {
        return false;
    }
    lines.push(line);
    lines.len() < max_lines
}

/// Break a word longer than `width` into `width`-sized character chunks.
fn hard_split(word: &str, width: usize) -> Vec<String> {
    if word.chars().count() <= width {
        return vec![word.to_string()];
    }
    let mut chunks = Vec::new();
    let mut buf = String::new();
    for c in word.chars() {
        if buf.chars().count() == width {
            chunks.push(std::mem::take(&mut buf));
        }
        buf.push(c);
    }
    if !buf.is_empty() {
        chunks.push(buf);
    }
    chunks
}

/// Split a UTC Unix timestamp into (hours, minutes, seconds) of its day.
pub fn hms_utc(unix: i64) -> (u32, u32, u32) {
    let secs = unix.rem_euclid(86_400);
    (
        (secs / 3_600) as u32,
        ((secs % 3_600) / 60) as u32,
        (secs % 60) as u32,
    )
}

/// Parse the fixed prefix of an RFC3339 timestamp
/// ("YYYY-MM-DDTHH:MM:SS...") into a UTC Unix-epoch second count. Fractional
/// seconds and the trailing zone marker are ignored (agentsview stamps UTC
/// with a `Z`). Returns `None` on any malformed field — never panics.
pub fn parse_rfc3339_to_unix(s: &str) -> Option<i64> {
    if s.len() < 19 {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: i64 = s.get(5..7)?.parse().ok()?;
    let day: i64 = s.get(8..10)?.parse().ok()?;
    let hour: i64 = s.get(11..13)?.parse().ok()?;
    let minute: i64 = s.get(14..16)?.parse().ok()?;
    let second: i64 = s.get(17..19)?.parse().ok()?;
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) || !(0..=60).contains(&second) {
        return None;
    }
    let days = days_from_civil(year, month, day)?;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// Resolve a `--since` argument to a Unix-seconds cutoff.
///
/// `"launch"` or `"now"` (any case) resolves to `now`. Otherwise the value is
/// parsed as a full RFC 3339 timestamp, or as a bare `YYYY-MM-DD` date read as
/// 00:00:00 UTC. Returns `None` when the value is not recognized, so the caller
/// can reject it rather than silently show everything.
pub fn parse_since_arg(value: &str, now: i64) -> Option<i64> {
    let v = value.trim();
    if v.eq_ignore_ascii_case("launch") || v.eq_ignore_ascii_case("now") {
        return Some(now);
    }
    if let Some(t) = parse_rfc3339_to_unix(v) {
        return Some(t);
    }
    // A bare date has no time part; read it as midnight UTC.
    let b = v.as_bytes();
    if v.len() == 10 && b[4] == b'-' && b[7] == b'-' {
        return parse_rfc3339_to_unix(&format!("{v}T00:00:00Z"));
    }
    None
}

/// Days from the Unix epoch (1970-01-01) to `y-m-d`, using Howard Hinnant's
/// `days_from_civil` algorithm. Valid for the proleptic Gregorian calendar.
fn days_from_civil(y: i64, m: i64, d: i64) -> Option<i64> {
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_classification() {
        assert_eq!(AgentKind::from_name("claude"), AgentKind::Claude);
        assert_eq!(AgentKind::from_name("Cursor Helper"), AgentKind::Cursor);
        assert_eq!(AgentKind::from_name("codex-cli"), AgentKind::Codex);
        assert_eq!(AgentKind::from_name("gemini"), AgentKind::Gemini);
        assert_eq!(AgentKind::from_name("kernel_task"), AgentKind::Other);
        assert!(AgentKind::from_name("claude").is_agent());
        assert!(!AgentKind::from_name("Finder").is_agent());
    }

    #[test]
    fn bytes_formatting() {
        assert_eq!(humanize_bytes(0), "0 B");
        assert_eq!(humanize_bytes(512), "512 B");
        assert_eq!(humanize_bytes(1024), "1.0 KiB");
        assert_eq!(humanize_bytes(1536), "1.5 KiB");
        assert_eq!(humanize_bytes(1024 * 1024), "1.0 MiB");
        assert_eq!(humanize_bytes(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }

    #[test]
    fn count_formatting() {
        assert_eq!(humanize_count(0), "0");
        assert_eq!(humanize_count(999), "999");
        assert_eq!(humanize_count(1200), "1.2k");
        assert_eq!(humanize_count(3_400_000), "3.4M");
        // Band-boundary rounding must promote, not print "1000.0k"/"1000.0M".
        assert_eq!(humanize_count(999_999), "1.0M");
        assert_eq!(humanize_count(999_999_999), "1.0B");
        assert_eq!(humanize_count(999_949), "999.9k");
    }

    #[test]
    fn dollars_from_microdollars() {
        // Values verified against live `agentsview usage daily --json`.
        assert_eq!(format_dollars(205_465_222), "$205.47");
        assert_eq!(format_dollars(59_032_652), "$59.03");
        assert_eq!(format_dollars(0), "$0.00");
        assert_eq!(format_dollars(11_242_125_518), "$11242.13");
    }

    #[test]
    fn uptime_and_age() {
        assert_eq!(humanize_uptime(30), "0m");
        assert_eq!(humanize_uptime(90), "1m");
        assert_eq!(humanize_uptime(3 * 3600 + 15 * 60), "3h 15m");
        assert_eq!(humanize_uptime(3 * 86_400 + 4 * 3600), "3d 4h");
        assert_eq!(humanize_age(5), "now");
        assert_eq!(humanize_age(120), "2m");
        assert_eq!(humanize_age(7_200), "2h");
        assert_eq!(humanize_age(2 * 86_400), "2d");
    }

    #[test]
    fn rfc3339_parsing() {
        let a = parse_rfc3339_to_unix("2026-09-05T17:08:43.546Z").unwrap();
        let b = parse_rfc3339_to_unix("2026-09-05T18:08:43.546Z").unwrap();
        assert_eq!(b - a, 3_600, "one hour apart");
        // 1970-01-01T00:00:00Z is the epoch itself.
        assert_eq!(parse_rfc3339_to_unix("1970-01-01T00:00:00Z"), Some(0));
        // A full day.
        assert_eq!(parse_rfc3339_to_unix("1970-01-02T00:00:00Z"), Some(86_400));
        assert_eq!(parse_rfc3339_to_unix("not-a-date"), None);
        assert_eq!(parse_rfc3339_to_unix(""), None);
    }

    #[test]
    fn since_argument_parsing() {
        let now = 1_757_090_923;
        // "launch"/"now" resolve to the passed-in clock, case-insensitively.
        assert_eq!(parse_since_arg("launch", now), Some(now));
        assert_eq!(parse_since_arg("LAUNCH", now), Some(now));
        assert_eq!(parse_since_arg("now", now), Some(now));
        // A full RFC 3339 timestamp parses to its own instant, not `now`.
        assert_eq!(
            parse_since_arg("2026-09-05T17:08:43.546Z", now),
            parse_rfc3339_to_unix("2026-09-05T17:08:43.546Z")
        );
        // A bare date reads as midnight UTC.
        assert_eq!(
            parse_since_arg("2026-09-05", now),
            parse_rfc3339_to_unix("2026-09-05T00:00:00Z")
        );
        // Unrecognized values are rejected, not silently treated as `now`.
        assert_eq!(parse_since_arg("yesterday", now), None);
        assert_eq!(parse_since_arg("2026-09", now), None);
        assert_eq!(parse_since_arg("", now), None);
    }

    #[test]
    fn word_wrapping() {
        let out = wrap_words("the quick brown fox", 9, 10);
        assert_eq!(out, vec!["the quick", "brown fox"]);
        // Cap with ellipsis on the last kept line.
        let out = wrap_words("aaa bbb ccc ddd eee", 3, 2);
        assert_eq!(out.len(), 2);
        assert!(out[1].ends_with('…'));
        // A single over-long word is hard-split.
        let out = wrap_words("abcdefgh", 3, 10);
        assert_eq!(out, vec!["abc", "def", "gh"]);
        // Degenerate widths yield nothing.
        assert!(wrap_words("hi", 0, 5).is_empty());
        assert!(wrap_words("hi", 5, 0).is_empty());
    }

    #[test]
    fn clock_split() {
        // 1970-01-01T01:02:03Z -> 3723 seconds.
        assert_eq!(hms_utc(3_723), (1, 2, 3));
        assert_eq!(hms_utc(0), (0, 0, 0));
        assert_eq!(hms_utc(86_400 + 5), (0, 0, 5));
    }

    #[test]
    fn breakpoint_selection() {
        // Comfortable size: no breakpoint tripped.
        let full = Breakpoints::new(120, 40);
        assert!(!full.floor && !full.w_narrow && !full.h_short);

        // Below the floor on either axis.
        assert!(Breakpoints::new(39, 30).floor);
        assert!(Breakpoints::new(100, 9).floor);
        assert!(!Breakpoints::new(40, 10).floor);

        // Width bands.
        let narrow = Breakpoints::new(70, 40);
        assert!(narrow.w_narrow && !narrow.w_very_narrow);
        let very = Breakpoints::new(50, 40);
        assert!(very.w_narrow && very.w_very_narrow);

        // Height bands.
        let short = Breakpoints::new(120, 20);
        assert!(short.h_short && !short.h_very_short);
        let vshort = Breakpoints::new(120, 14);
        assert!(vshort.h_short && vshort.h_very_short);
    }
}
