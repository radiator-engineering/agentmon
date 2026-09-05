//! The agentsview edge: serde models for the REST/CLI JSON, plus the
//! background poll task. All network and subprocess work happens here in a
//! spawned tokio task; results reach the UI over an `mpsc` channel. A hung or
//! absent daemon can never block the event loop — the reqwest client carries a
//! short timeout and every error degrades to `AgentData::Offline`.
//!
//! REST is snake_case; the `usage daily` CLI is camelCase (rename only the
//! cost structs). Optional fields absent on cursor rows are guarded with
//! `Option` + `#[serde(default)]`.

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use tokio::sync::{Notify, mpsc, watch};

use crate::util::ConnStatus;

/// Deserialize a JSON array element-by-element, dropping any element that fails
/// to parse instead of failing the whole array. One malformed session/message
/// row from the daemon therefore never blanks the entire feed.
fn lenient_vec<'de, D, T>(de: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let raw: Vec<serde_json::Value> = Vec::deserialize(de)?;
    Ok(raw
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

/// One coding-agent session row from `/api/v1/sessions`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Session {
    pub id: String,
    #[serde(default)]
    pub agent: String,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub first_message: Option<String>,
    #[serde(default)]
    pub started_at: String,
    /// Absent/null on a still-running session; falls back to `started_at`.
    #[serde(default)]
    pub ended_at: Option<String>,
    #[serde(default)]
    pub message_count: u32,
    #[serde(default)]
    pub total_output_tokens: u64,
    #[serde(default)]
    pub peak_context_tokens: u64,
    #[serde(default)]
    pub tool_failure_signal_count: u32,
    #[serde(default)]
    pub outcome: String,
    #[serde(default)]
    pub health_score: u32,
    #[serde(default)]
    pub health_grade: String,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub git_branch: Option<String>,
    #[serde(default)]
    pub termination_status: Option<String>,
    #[serde(default)]
    pub signals_pending_since: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct SessionsResponse {
    #[serde(default, deserialize_with = "lenient_vec")]
    sessions: Vec<Session>,
    #[serde(default)]
    total: u64,
}

/// One message from `/api/v1/sessions/{id}/messages`. Ordinals are sparse.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Message {
    #[serde(default)]
    pub ordinal: i64,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub timestamp: String,
    #[serde(default)]
    pub model: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct MessagesResponse {
    #[serde(default, deserialize_with = "lenient_vec")]
    messages: Vec<Message>,
}

/// Per-project session count from `/api/v1/projects`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Project {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub session_count: u32,
}

/// The projects route returns a wrapped object on the live daemon
/// (`{"projects": [...]}`) but the reference doc describes a bare array. Accept
/// either so a daemon on either shape parses.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum ProjectsResponse {
    Wrapped { projects: Vec<Project> },
    Bare(Vec<Project>),
}

impl ProjectsResponse {
    fn into_vec(self) -> Vec<Project> {
        match self {
            ProjectsResponse::Wrapped { projects } => projects,
            ProjectsResponse::Bare(v) => v,
        }
    }
}

// --- Cost (CLI `agentsview usage daily --json`, camelCase, microdollars) ---

#[derive(Debug, Clone, Copy, Default, Deserialize)]
struct Micro {
    #[serde(default)]
    microdollars: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DailyCost {
    #[serde(default)]
    date: String,
    #[serde(default)]
    total_cost: Micro,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CostTotals {
    #[serde(default)]
    total_cost: Micro,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct CostResponse {
    #[serde(default)]
    daily: Vec<DailyCost>,
    #[serde(default)]
    totals: CostTotals,
}

/// The distilled cost figures the UI renders.
#[derive(Debug, Clone, Default)]
pub struct CostSummary {
    pub today_micro: i64,
    pub week_micro: i64,
    pub total_micro: i64,
    /// Up to the last 7 days, oldest first: (date, microdollars).
    pub last7: Vec<(String, i64)>,
}

/// Reduce the raw daily series (ascending by date) to `CostSummary`.
fn summarize_cost(resp: CostResponse) -> CostSummary {
    let n = resp.daily.len();
    let start = n.saturating_sub(7);
    let last7: Vec<(String, i64)> = resp.daily[start..]
        .iter()
        .map(|d| (d.date.clone(), d.total_cost.microdollars))
        .collect();
    let today_micro = resp.daily.last().map_or(0, |d| d.total_cost.microdollars);
    let week_micro = last7.iter().map(|(_, m)| *m).sum();
    CostSummary {
        today_micro,
        week_micro,
        total_micro: resp.totals.total_cost.microdollars,
        last7,
    }
}

/// A message the poller sends to the UI. Each variant carries one fetch's
/// worth of already-parsed data.
#[derive(Debug, Clone)]
pub enum AgentData {
    Sessions {
        sessions: Vec<Session>,
        total: u64,
    },
    Messages {
        session_id: String,
        messages: Vec<Message>,
    },
    /// `Some` on success; `None` when the CLI is missing or errored.
    Cost(Option<CostSummary>),
    Projects(Vec<Project>),
    /// A fetch failed — the UI keeps last data and shows an offline status.
    Status(ConnStatus),
}

/// Poller configuration, built from CLI args in `main`.
#[derive(Debug, Clone)]
pub struct PollConfig {
    pub base_url: String,
    pub fast: Duration,
    pub slow: Duration,
    pub use_cli_cost: bool,
    /// When set, drop sessions that started before this Unix-seconds cutoff.
    pub since_unix: Option<i64>,
}

/// The background poll loop. Owns the reqwest client and runs two cadences
/// (fast: sessions + selected-session tail; slow: cost + projects) plus an
/// on-demand refresh via `Notify`. Never returns while the channel is open.
pub async fn poll_task(
    cfg: PollConfig,
    tx: mpsc::Sender<AgentData>,
    selected: watch::Receiver<Option<String>>,
    refresh: Arc<Notify>,
) {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .build()
    {
        Ok(c) => c,
        Err(_) => {
            let _ = tx.send(AgentData::Status(ConnStatus::Offline)).await;
            return;
        }
    };

    // Delay (not the default Burst) so a slow fetch cannot make the interval
    // fire a flurry of catch-up ticks back-to-back when it recovers.
    let mut fast = tokio::time::interval(cfg.fast);
    fast.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut slow = tokio::time::interval(cfg.slow);
    slow.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = fast.tick() => {
                poll_fast(&client, &cfg, &tx, &selected).await;
            }
            _ = slow.tick() => {
                poll_slow(&client, &cfg, &tx).await;
            }
            _ = refresh.notified() => {
                poll_fast(&client, &cfg, &tx, &selected).await;
                poll_slow(&client, &cfg, &tx).await;
            }
        }
        // If the UI dropped the receiver, there is nothing left to feed.
        if tx.is_closed() {
            return;
        }
    }
}

async fn poll_fast(
    client: &reqwest::Client,
    cfg: &PollConfig,
    tx: &mpsc::Sender<AgentData>,
    selected: &watch::Receiver<Option<String>>,
) {
    match fetch_sessions(client, &cfg.base_url).await {
        Ok((sessions, total)) => {
            // Apply the `--since` cutoff before anything downstream sees the
            // list, so selection and the message tail stay consistent with it.
            let sessions = filter_since(sessions, cfg.since_unix);
            let total = if cfg.since_unix.is_some() {
                sessions.len() as u64
            } else {
                total
            };
            // Tail the selected session, or the most recent one if none.
            let target = selected
                .borrow()
                .clone()
                .or_else(|| sessions.first().map(|s| s.id.clone()));
            let _ = tx.send(AgentData::Sessions { sessions, total }).await;
            if let Some(id) = target
                && let Ok(messages) = fetch_messages(client, &cfg.base_url, &id).await
            {
                let _ = tx
                    .send(AgentData::Messages {
                        session_id: id,
                        messages,
                    })
                    .await;
            }
        }
        Err(_) => {
            let _ = tx.send(AgentData::Status(ConnStatus::Offline)).await;
        }
    }
}

/// Keep only sessions that started at or after `since` (Unix seconds). A session
/// whose `started_at` cannot be parsed is dropped when a cutoff is set, so a
/// fresh view never shows an undated row. With `None`, the list is unchanged.
fn filter_since(mut sessions: Vec<Session>, since: Option<i64>) -> Vec<Session> {
    if let Some(cut) = since {
        sessions.retain(|s| {
            crate::util::parse_rfc3339_to_unix(&s.started_at)
                .map(|t| t >= cut)
                .unwrap_or(false)
        });
    }
    sessions
}

async fn poll_slow(client: &reqwest::Client, cfg: &PollConfig, tx: &mpsc::Sender<AgentData>) {
    if cfg.use_cli_cost {
        let cost = fetch_cost_cli().await;
        let _ = tx.send(AgentData::Cost(cost)).await;
    }
    if let Ok(projects) = fetch_projects(client, &cfg.base_url).await {
        let _ = tx.send(AgentData::Projects(projects)).await;
    }
}

async fn fetch_sessions(
    client: &reqwest::Client,
    base: &str,
) -> reqwest::Result<(Vec<Session>, u64)> {
    let url = format!("{base}/api/v1/sessions?limit=25&include_children=false");
    let resp: SessionsResponse = client
        .get(&url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok((resp.sessions, resp.total))
}

async fn fetch_messages(
    client: &reqwest::Client,
    base: &str,
    id: &str,
) -> reqwest::Result<Vec<Message>> {
    // direction=desc with no `from` returns the NEWEST page (the live tail);
    // app.rs re-sorts ascending by ordinal for chronological display.
    let url = format!(
        "{base}/api/v1/sessions/{id}/messages?limit=30&direction=desc&roles=user,assistant"
    );
    let resp: MessagesResponse = client
        .get(&url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(resp.messages)
}

async fn fetch_projects(client: &reqwest::Client, base: &str) -> reqwest::Result<Vec<Project>> {
    let url = format!("{base}/api/v1/projects");
    let resp: ProjectsResponse = client
        .get(&url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(resp.into_vec())
}

/// Cost is CLI-only (no REST daily route). Missing binary or non-zero exit
/// degrades to `None`, and the UI hides the cost panels.
async fn fetch_cost_cli() -> Option<CostSummary> {
    // Bound the subprocess: without a timeout a hung CLI (e.g. blocked dialing a
    // down daemon) would freeze the whole poller. kill_on_drop reaps the child
    // when the timeout future is dropped; a timeout degrades to None.
    let output = tokio::time::timeout(
        Duration::from_secs(4),
        tokio::process::Command::new("agentsview")
            .args(["usage", "daily", "--json"])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let resp: CostResponse = serde_json::from_slice(&output.stdout).ok()?;
    Some(summarize_cost(resp))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Trimmed but real fixtures captured from the live daemon / CLI. The
    // second session row deliberately omits cwd/git_branch/first_message/
    // entrypoint (as cursor rows do) to prove the Option/default guards hold.
    const SESSIONS_JSON: &str = r#"
    {"sessions":[
      {"id":"2e10f42e-5624-4966-9047-e516eb58f48d","project":"tribe_exercise_3","machine":"Jacobs-MacBook-Air-2.local","agent":"claude","entrypoint":"cli","first_message":"would be cool if it had color coding","started_at":"2026-09-05T16:40:45.311Z","ended_at":"2026-09-05T17:08:43.546Z","message_count":46,"total_output_tokens":53470,"peak_context_tokens":168464,"tool_failure_signal_count":0,"outcome":"unknown","health_score":98,"health_grade":"A","cwd":"/Users/jjmartin/Desktop/tribe-exercise-3","git_branch":"HEAD","termination_status":"clean","signals_pending_since":"2026-09-05T17:08:46Z"},
      {"id":"cursor:164af335-8863-4753-b43e-19581cf5d796","project":"j_j_m","agent":"cursor","started_at":"2026-09-05T16:10:08.122Z","ended_at":"2026-09-05T16:43:06.382Z","message_count":42,"total_output_tokens":0,"peak_context_tokens":0,"tool_failure_signal_count":1,"outcome":"completed","health_score":78,"health_grade":"B"}
    ],"total":189,"next_cursor":"eyJlIjoiMjAyNi0wOS0wNCJ9"}
    "#;

    const MESSAGES_JSON: &str = r#"
    {"count":2,"first_ordinal":0,"last_ordinal":2,"messages":[
      {"id":285703,"session_id":"2e10f42e-5624-4966-9047-e516eb58f48d","ordinal":0,"role":"user","content":"/herdr can you create me a workspace for monitoring my computer","timestamp":"2026-09-05T16:42:13.057Z","model":""},
      {"id":290460,"ordinal":2,"role":"assistant","content":"I'll verify I'm inside Herdr...","timestamp":"2026-09-05T16:42:20.503Z","model":"claude-fable-5-1"}
    ]}
    "#;

    const COST_JSON: &str = r#"
    {"schema_version":6,"daily":[
      {"date":"2026-09-04","inputTokens":1640,"outputTokens":389639,"totalCost":{"microdollars":59032652},"modelsUsed":["claude-opus-4-8","claude-fable-5-1"]},
      {"date":"2026-09-05","inputTokens":5439,"outputTokens":387536,"totalCost":{"microdollars":52908526},"modelsUsed":["claude-fable-5-1","claude-sonnet-5"]}
    ],"totals":{"totalCost":{"microdollars":11242125518}}}
    "#;

    #[test]
    fn sessions_deserialize() {
        let resp: SessionsResponse = serde_json::from_str(SESSIONS_JSON).unwrap();
        assert_eq!(resp.total, 189);
        assert_eq!(resp.sessions.len(), 2);

        let first = &resp.sessions[0];
        assert_eq!(first.agent, "claude");
        assert_eq!(first.health_grade, "A");
        assert_eq!(first.message_count, 46);
        assert_eq!(first.total_output_tokens, 53470);
        assert_eq!(
            first.cwd.as_deref(),
            Some("/Users/jjmartin/Desktop/tribe-exercise-3")
        );
        assert_eq!(first.git_branch.as_deref(), Some("HEAD"));

        // Cursor-style row: absent optionals must default to None/empty.
        let second = &resp.sessions[1];
        assert_eq!(second.agent, "cursor");
        assert!(second.id.starts_with("cursor:"));
        assert_eq!(second.first_message, None);
        assert_eq!(second.cwd, None);
        assert_eq!(second.git_branch, None);
        assert_eq!(second.total_output_tokens, 0);
        assert_eq!(second.tool_failure_signal_count, 1);
    }

    #[test]
    fn messages_deserialize_sparse_ordinals() {
        let resp: MessagesResponse = serde_json::from_str(MESSAGES_JSON).unwrap();
        assert_eq!(resp.messages.len(), 2);
        assert_eq!(resp.messages[0].ordinal, 0);
        // Ordinals are sparse: 0 then 2, not contiguous.
        assert_eq!(resp.messages[1].ordinal, 2);
        assert_eq!(resp.messages[0].role, "user");
        assert_eq!(resp.messages[1].model, "claude-fable-5-1");
    }

    #[test]
    fn cost_deserialize_camelcase_microdollars() {
        let resp: CostResponse = serde_json::from_str(COST_JSON).unwrap();
        let summary = summarize_cost(resp);
        // "today" is the last (newest) daily entry.
        assert_eq!(summary.today_micro, 52_908_526);
        assert_eq!(summary.total_micro, 11_242_125_518);
        assert_eq!(summary.last7.len(), 2);
        assert_eq!(summary.week_micro, 59_032_652 + 52_908_526);
        assert_eq!(summary.last7[0].0, "2026-09-04");
    }

    #[test]
    fn projects_accepts_both_shapes() {
        // Live daemon: wrapped object.
        let wrapped = r#"{"projects":[{"name":"Continuum","session_count":17},{"name":"Timebox","session_count":2}]}"#;
        let v = serde_json::from_str::<ProjectsResponse>(wrapped)
            .unwrap()
            .into_vec();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].name, "Continuum");
        assert_eq!(v[0].session_count, 17);

        // Reference doc: bare array.
        let bare = r#"[{"name":"ConduitShaderLab","session_count":4}]"#;
        let v = serde_json::from_str::<ProjectsResponse>(bare)
            .unwrap()
            .into_vec();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "ConduitShaderLab");
    }

    #[test]
    fn sessions_parse_is_row_isolated() {
        // Row 1: a still-running session with ended_at:null (must be KEPT).
        // Row 2: malformed — a non-Option field is null (must be DROPPED).
        // Row 3: fine (must be KEPT). One bad row never blanks the feed.
        let json = r#"
        {"sessions":[
          {"id":"live-1","agent":"claude","project":"p","started_at":"2026-09-05T16:00:00Z","ended_at":null,"health_grade":"A"},
          {"id":"bad-1","agent":null,"project":"p","started_at":"2026-09-05T16:00:00Z"},
          {"id":"ok-2","agent":"codex","project":"q","started_at":"2026-09-05T16:00:00Z","ended_at":"2026-09-05T16:05:00Z","health_grade":"B"}
        ],"total":3}
        "#;
        let resp: SessionsResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.total, 3);
        assert_eq!(
            resp.sessions.len(),
            2,
            "the malformed row should be dropped"
        );
        assert_eq!(resp.sessions[0].id, "live-1");
        assert_eq!(resp.sessions[0].ended_at, None);
        assert_eq!(resp.sessions[1].id, "ok-2");
    }

    #[test]
    fn filter_since_keeps_only_newer_and_drops_undated() {
        let row = |id: &str, started: &str| Session {
            id: id.to_string(),
            started_at: started.to_string(),
            ..Default::default()
        };
        let sessions = vec![
            row("old", "2026-09-05T17:00:00Z"),
            row("new", "2026-09-05T19:00:00Z"),
            row("exact", "2026-09-05T18:00:00Z"),
            row("undated", ""),
        ];
        // Cutoff at 18:00 UTC.
        let cut = crate::util::parse_rfc3339_to_unix("2026-09-05T18:00:00Z");
        let kept = filter_since(sessions.clone(), cut);
        let ids: Vec<&str> = kept.iter().map(|s| s.id.as_str()).collect();
        // At-or-after the cutoff is kept; the undated row is dropped.
        assert_eq!(ids, vec!["new", "exact"]);

        // With no cutoff, the list passes through unchanged, undated row and all.
        let all = filter_since(sessions, None);
        assert_eq!(all.len(), 4);
    }
}
