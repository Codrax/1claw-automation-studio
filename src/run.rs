// Reading runs: step_results has no published schema, so it's parsed
// leniently (array, or object keyed by step index, or {steps: [...]}),
// and turned into one state per step for the canvas to light up.

use crate::api::Run;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepState {
    Pending,
    Running,
    Done,
    Failed,
    Skipped,
    Parked,
    Cancelled,
}

impl StepState {
    pub fn label(self) -> &'static str {
        match self {
            StepState::Pending => "pending",
            StepState::Running => "running",
            StepState::Done => "done",
            StepState::Failed => "failed",
            StepState::Skipped => "skipped",
            StepState::Parked => "waiting",
            StepState::Cancelled => "cancelled",
        }
    }

    pub fn from_status(s: &str) -> StepState {
        match s.to_ascii_lowercase().as_str() {
            "success" | "succeeded" | "ok" | "done" | "completed" | "complete" | "approved" => StepState::Done,
            "failed" | "error" | "errored" | "rejected" | "timed_out" => StepState::Failed,
            "skipped" | "skip" | "condition_false" => StepState::Skipped,
            "running" | "in_progress" | "started" => StepState::Running,
            "awaiting_approval" | "waiting" | "awaiting_callback" | "parked" | "paused" => StepState::Parked,
            "cancelled" | "canceled" => StepState::Cancelled,
            _ => StepState::Pending,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepResult {
    pub index: usize,
    pub name: Option<String>,
    pub kind: String,
    pub status: String,
    pub output: Value,
    pub error: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub duration_ms: Option<i64>,
    pub attempts: Option<i64>,
    pub logs: Vec<String>,
}

fn one(i: usize, v: &Value) -> Option<StepResult> {
    let o = v.as_object()?;
    let s = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_string);
    let logs = match o.get("logs").or_else(|| o.get("log")) {
        Some(Value::Array(a)) => a.iter().map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string())).collect(),
        Some(Value::String(t)) => t.lines().map(str::to_string).collect(),
        _ => vec![],
    };
    Some(StepResult {
        index: o.get("index").or_else(|| o.get("step")).and_then(Value::as_u64).map(|x| x as usize).unwrap_or(i),
        name: s("name"),
        kind: s("type").unwrap_or_default(),
        status: s("status").unwrap_or_else(|| if o.contains_key("error") { "failed".into() } else { "success".into() }),
        output: o.get("output").or_else(|| o.get("result")).cloned().unwrap_or(Value::Null),
        error: s("error"),
        started_at: s("started_at"),
        finished_at: s("finished_at"),
        duration_ms: o.get("duration_ms").and_then(Value::as_i64),
        attempts: o.get("attempts").and_then(Value::as_i64),
        logs,
    })
}

pub fn parse_steps(v: &Value) -> Vec<StepResult> {
    let mut out: Vec<StepResult> = match v {
        Value::Array(a) => a.iter().enumerate().filter_map(|(i, x)| one(i, x)).collect(),
        Value::Object(o) => match o.get("steps") {
            Some(Value::Array(a)) => a.iter().enumerate().filter_map(|(i, x)| one(i, x)).collect(),
            _ => o.iter().filter_map(|(k, x)| k.parse::<usize>().ok().and_then(|i| one(i, x))).collect(),
        },
        _ => vec![],
    };
    out.sort_by_key(|r| r.index);
    out
}

pub fn is_parked(status: &str) -> bool {
    matches!(status, "awaiting_approval" | "waiting" | "awaiting_callback")
}

pub fn is_live(status: &str) -> bool {
    status == "running" || is_parked(status)
}

pub fn is_finished(status: &str) -> bool {
    !is_live(status)
}

/// One state per step of an n-step spec.
pub fn step_states(run: &Run, n: usize) -> Vec<StepState> {
    let results = parse_steps(&run.step_results);
    let mut st = vec![StepState::Pending; n];
    for r in &results {
        if r.index < n {
            st[r.index] = StepState::from_status(&r.status);
        }
    }
    if is_parked(&run.status) {
        if let Some(p) = run.paused_at_step.filter(|p| *p >= 0).map(|p| p as usize).filter(|p| *p < n) {
            st[p] = StepState::Parked;
        }
    } else if run.status == "running" {
        // the first step without a result is the one running now
        if let Some(i) = st.iter().position(|s| *s == StepState::Pending) {
            if !st.contains(&StepState::Running) {
                st[i] = StepState::Running;
            }
        }
    } else if run.status == "cancelled" {
        for s in st.iter_mut().filter(|s| matches!(**s, StepState::Running | StepState::Parked)) {
            *s = StepState::Cancelled;
        }
    }
    st
}

/// "1.2 s", "3 m 04 s" ...
pub fn duration(started: &str, finished: Option<&str>) -> Option<String> {
    let a = chrono::DateTime::parse_from_rfc3339(started).ok()?;
    let b = match finished {
        Some(f) => chrono::DateTime::parse_from_rfc3339(f).ok()?,
        None => chrono::Utc::now().into(),
    };
    let ms = (b - a).num_milliseconds().max(0);
    Some(fmt_ms(ms))
}

pub fn fmt_ms(ms: i64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.1} s", ms as f64 / 1000.0)
    } else if ms < 3_600_000 {
        format!("{} m {:02} s", ms / 60_000, (ms / 1000) % 60)
    } else {
        format!("{} h {:02} m", ms / 3_600_000, (ms / 60_000) % 60)
    }
}

pub fn ago(ts: &str) -> String {
    let Ok(t) = chrono::DateTime::parse_from_rfc3339(ts) else { return ts.to_string() };
    let s = (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_seconds();
    if s < 0 {
        let s = -s;
        return if s < 3600 { format!("in {} min", s / 60 + 1) } else if s < 86400 { format!("in {} h", s / 3600) } else { format!("in {} d", s / 86400) };
    }
    if s < 60 {
        "just now".into()
    } else if s < 3600 {
        format!("{} min ago", s / 60)
    } else if s < 86400 {
        format!("{} h ago", s / 3600)
    } else {
        format!("{} d ago", s / 86400)
    }
}

pub fn local_time(ts: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(ts)
        .map(|t| t.with_timezone(&chrono::Local).format("%b %d %H:%M:%S").to_string())
        .unwrap_or_else(|_| ts.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(status: &str, steps: Value) -> Run {
        Run { status: status.into(), step_results: steps, ..Default::default() }
    }

    #[test]
    fn parses_shapes() {
        let a = parse_steps(&json!([{"status": "success", "output": {"x": 1}}, {"error": "boom"}]));
        assert_eq!(a.len(), 2);
        assert_eq!(a[1].index, 1);
        assert_eq!(a[1].status, "failed");
        let b = parse_steps(&json!({"1": {"status": "skipped"}, "0": {"status": "success", "logs": "a\nb"}}));
        assert_eq!(b[0].index, 0);
        assert_eq!(b[0].logs, vec!["a", "b"]);
        let c = parse_steps(&json!({"steps": [{"step": 3, "status": "ok"}]}));
        assert_eq!(c[0].index, 3);
        assert!(parse_steps(&json!(null)).is_empty());
    }

    #[test]
    fn running_lights_next_step() {
        let r = run("running", json!([{"status": "success"}]));
        assert_eq!(step_states(&r, 3), vec![StepState::Done, StepState::Running, StepState::Pending]);
    }

    #[test]
    fn parked_and_cancelled() {
        let mut r = run("awaiting_approval", json!([{"status": "success"}, {"status": "success"}]));
        r.paused_at_step = Some(2);
        assert_eq!(step_states(&r, 4)[2], StepState::Parked);
        r.status = "cancelled".into();
        r.step_results = json!([{"status": "success"}, {"status": "running"}]);
        assert_eq!(step_states(&r, 3), vec![StepState::Done, StepState::Cancelled, StepState::Pending]);
    }

    #[test]
    fn failed_run_leaves_rest_pending() {
        let r = run("failed", json!([{"status": "success"}, {"status": "failed", "error": "403"}]));
        assert_eq!(step_states(&r, 3), vec![StepState::Done, StepState::Failed, StepState::Pending]);
    }

    #[test]
    fn statuses() {
        assert!(is_live("awaiting_callback"));
        assert!(is_finished("completed_with_skips"));
        assert_eq!(StepState::from_status("condition_false"), StepState::Skipped);
        assert_eq!(fmt_ms(61_000), "1 m 01 s");
        assert_eq!(duration("2026-01-01T00:00:00Z", Some("2026-01-01T00:00:01.500Z")).unwrap(), "1.5 s");
    }
}
