// Headless commands. No args opens the app.
//
//   automation-studio list
//   automation-studio run <id> [--follow]
//   automation-studio dry-run spec.json
//   automation-studio export <id> > spec.json
//   automation-studio apply spec.json
//   automation-studio approve <id> <run>

use crate::api::{Automation, Client, Credentials, KeyKind, Run};
use crate::config::Settings;
use crate::run::{self, StepState};
use crate::spec::{self, Spec};
use crate::diff;
use serde_json::{Value, json};
use std::time::Duration;

const HELP: &str = "automation-studio: edit, run and watch 1Claw automations

usage:
  automation-studio                         open the app
  automation-studio list                    automations, trigger and last result
  automation-studio run <id> [options]      trigger a run now
      --follow        watch it step by step until it ends
      --input JSON    trigger payload, seen by steps as {{trigger.*}}
  automation-studio runs <id>               recent runs
  automation-studio dry-run <spec.json>     check a spec locally, then preview it on 1Claw
      --input JSON    simulated trigger payload
  automation-studio export <id>             print the automation as json (spec + trigger)
  automation-studio apply <spec.json>       create it, or update the one with that id / name
      --agent ID      agent for a new automation (default: the only agent)
      --note TEXT     note on the new spec version
      --force         apply even if local validation finds errors
  automation-studio approve <id> <run>      approve a run parked on an approval step
      --payload JSON  passed to later steps as {{resume.*}}
  automation-studio cancel <id> <run>       cancel a running or parked run

<id> is an automation id, the start of one, or its exact name.
Uses ONECLAW_API_KEY, or the key saved with 'remember me' in the app.";

// println! panics on a closed pipe (`list | head`), this doesn't
macro_rules! out {
    ($($t:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stdout(), $($t)*);
    }};
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn positional(args: &[String]) -> Vec<&String> {
    let mut out = vec![];
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
            continue;
        }
        if a.starts_with("--") {
            skip = !matches!(a.as_str(), "--follow" | "--force");
            continue;
        }
        out.push(a);
    }
    out
}

fn fail(e: &str) -> i32 {
    eprintln!("automation-studio: {e}");
    1
}

fn client(s: &Settings) -> Result<Client, String> {
    let key = std::env::var("ONECLAW_API_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
        .or_else(|| (!s.api_key.is_empty()).then(|| s.api_key.clone()))
        .ok_or("no api key: set ONECLAW_API_KEY or use 'remember me' in the app")?;
    let kind = if key.trim().starts_with("ocv_") { KeyKind::Agent } else { KeyKind::User };
    let mut c = Client::new(Credentials { base_url: s.base_url(), kind, api_key: key.trim().to_string() });
    c.login()?;
    Ok(c)
}

fn json_flag(args: &[String], name: &str) -> Result<Option<Value>, String> {
    match flag(args, name) {
        None => Ok(None),
        Some(t) => serde_json::from_str(&t).map(Some).map_err(|e| format!("{name}: not valid JSON: {e}")),
    }
}

pub fn run(args: &[String]) -> Option<i32> {
    let cmd = args.get(1)?.as_str();
    let rest = &args[2..];
    let s = Settings::load();
    let r = match cmd {
        "-h" | "--help" | "help" => {
            out!("{HELP}");
            return Some(0);
        }
        "list" | "ls" => list(&s),
        "run" | "trigger" => trigger(&s, rest),
        "runs" => runs(&s, rest),
        "dry-run" => dry_run(&s, rest),
        "export" => export(&s, rest),
        "apply" => apply(&s, rest),
        "approve" => approve(&s, rest),
        "cancel" => cancel(&s, rest),
        _ => Err(format!("unknown command \"{cmd}\", see --help")),
    };
    Some(match r {
        Ok(code) => code,
        Err(e) => fail(&e),
    })
}

fn pad(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w { format!("{} ", s.chars().take(w.saturating_sub(1)).collect::<String>()) } else { format!("{s}{}", " ".repeat(w - n)) }
}

fn trigger_desc(a: &Automation) -> String {
    match a.trigger_type.as_str() {
        "cron" => format!("cron {}", a.cron_expr.as_deref().unwrap_or("?")),
        t => t.to_string(),
    }
}

fn list(s: &Settings) -> Result<i32, String> {
    let mut c = client(s)?;
    let all = c.automations()?;
    if all.is_empty() {
        out!("no automations yet");
        return Ok(0);
    }
    out!("{}{}{}{}{}", pad("ID", 10), pad("NAME", 30), pad("TRIGGER", 18), pad("LAST RUN", 28), "OK %");
    for a in &all {
        let last = match (&a.last_run_status, &a.last_run_at) {
            (Some(st), Some(at)) => format!("{} {}", st.replace("awaiting_approval", "needs approval"), run::ago(at)),
            (Some(st), None) => st.clone(),
            _ => "-".into(),
        };
        let name = if a.is_active { a.name.clone() } else { format!("{} (off)", a.name) };
        let rate = a.success_rate.map(|r| format!("{r:.0}")).unwrap_or_else(|| "-".into());
        out!("{}{}{}{}{}", pad(&a.id[..a.id.len().min(8)], 10), pad(&name, 30), pad(&trigger_desc(a), 18), pad(&last, 28), rate);
    }
    Ok(0)
}

fn mark(st: StepState) -> &'static str {
    match st {
        StepState::Done => "✔",
        StepState::Failed => "✖",
        StepState::Skipped => "-",
        StepState::Running => "▶",
        StepState::Parked => "✋",
        StepState::Cancelled => "⛔",
        StepState::Pending => " ",
    }
}

fn spec_of(c: &mut Client, a: &Automation, version: Option<i64>) -> Spec {
    // the run may have executed an older version
    if let Some(v) = version.filter(|v| Some(*v) != a.spec_version) {
        if let Ok(vs) = c.versions(&a.id) {
            if let Some(x) = vs.versions.iter().find(|x| x.version == v) {
                if let Ok(sp) = Spec::from_value(&x.workflow_spec) {
                    return sp;
                }
            }
        }
    }
    Spec::from_value(&a.workflow_spec).unwrap_or_default()
}

fn exit_for(status: &str) -> i32 {
    match status {
        "success" | "completed_with_skips" => 0,
        s if run::is_parked(s) => 3,
        _ => 1,
    }
}

fn follow(c: &mut Client, a: &Automation, mut r: Run) -> Result<i32, String> {
    let sp = spec_of(c, a, r.spec_version);
    let n = sp.steps.len();
    let mut shown = vec![StepState::Pending; n];
    let mut parked_note = false;
    loop {
        let states = run::step_states(&r, n);
        let results = run::parse_steps(&r.step_results);
        for i in 0..n {
            if states[i] != shown[i] && states[i] != StepState::Pending {
                // print "running" only once, final states always
                let res = results.iter().find(|x| x.index == i);
                let extra = match states[i] {
                    StepState::Done => res.and_then(|x| x.duration_ms).map(run::fmt_ms).unwrap_or_default(),
                    StepState::Failed => res.and_then(|x| x.error.clone()).unwrap_or_default(),
                    StepState::Parked => r.paused_reason.clone().unwrap_or_default(),
                    _ => String::new(),
                };
                if !(states[i] == StepState::Running && shown[i] != StepState::Pending) {
                    out!("  {} {:>2}  {}{}{}", mark(states[i]), i, pad(&spec::label(&sp.steps[i], i), 26), pad(spec::step_type(&sp.steps[i]), 18), extra);
                }
                shown[i] = states[i];
            }
        }
        if run::is_parked(&r.status) && !parked_note {
            parked_note = true;
            eprintln!("  parked ({}). approve with: automation-studio approve {} {}", r.status, &a.id, r.id);
        }
        if run::is_finished(&r.status) {
            let took = run::duration(&r.started_at, r.finished_at.as_deref()).unwrap_or_default();
            out!("{} in {took}{}", r.status, r.error.as_deref().map(|e| format!(": {e}")).unwrap_or_default());
            return Ok(exit_for(&r.status));
        }
        std::thread::sleep(Duration::from_millis(1000));
        r = c.run(&a.id, &r.id)?;
    }
}

fn trigger(s: &Settings, rest: &[String]) -> Result<i32, String> {
    let Some(q) = positional(rest).first().cloned() else { return Err("run needs an automation id".into()) };
    let input = json_flag(rest, "--input")?;
    let mut c = client(s)?;
    let a = c.resolve(q)?;
    let r = c.trigger(&a.id, input)?;
    out!("started run {} of {}", r.id, a.name);
    if rest.iter().any(|x| x == "--follow" || x == "-f") {
        return follow(&mut c, &a, r);
    }
    Ok(0)
}

fn runs(s: &Settings, rest: &[String]) -> Result<i32, String> {
    let Some(q) = positional(rest).first().cloned() else { return Err("runs needs an automation id".into()) };
    let mut c = client(s)?;
    let a = c.resolve(q)?;
    for r in c.runs(&a.id, 20)? {
        let took = run::duration(&r.started_at, r.finished_at.as_deref()).unwrap_or_default();
        out!("{}{}{}{}v{}", pad(&r.id, 38), pad(&r.status, 22), pad(&run::ago(&r.started_at), 14), pad(&took, 12), r.spec_version.unwrap_or(0));
    }
    Ok(0)
}

/// a file from `export` ({workflow_spec, name, ...}) or a bare spec
fn read_doc(path: &str) -> Result<(Value, Spec), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("{path}: not valid JSON: {e}"))?;
    let spec_v = v.get("workflow_spec").cloned().unwrap_or_else(|| v.clone());
    let sp = Spec::from_value(&spec_v).map_err(|e| format!("{path}: {e}"))?;
    let doc = if v.get("workflow_spec").is_some() { v } else { json!({}) };
    Ok((doc, sp))
}

fn print_issues(sp: &Spec, issues: &[spec::Issue]) {
    for i in issues {
        let at = i.step.map(|k| format!("step {k} ({}): ", spec::label(&sp.steps[k], k))).unwrap_or_default();
        eprintln!("  {} {at}{}", if i.error { "error" } else { "warn " }, i.msg);
    }
}

fn catalog(c: &mut Client) -> Vec<spec::StepType> {
    c.step_types().map(|v| spec::parse_catalog(&v)).unwrap_or_else(|_| spec::builtin_catalog())
}

fn dry_run(s: &Settings, rest: &[String]) -> Result<i32, String> {
    let Some(path) = positional(rest).first().cloned() else { return Err("dry-run needs a spec file".into()) };
    let (_, sp) = read_doc(path)?;
    let input = json_flag(rest, "--input")?;
    let mut c = client(s)?;
    let cat = catalog(&mut c);
    let issues = spec::validate(&sp, &cat);
    print_issues(&sp, &issues);
    if spec::errors(&issues) > 0 {
        return Err(format!("{} error(s) in the spec, not sent", spec::errors(&issues)));
    }
    let d = c.dry_run(&sp.to_value(), input)?;
    for st in &d.steps {
        let path = if st.skipped_by.is_some() { "-" } else { "✔" };
        let label = st.name.clone().unwrap_or_else(|| st.kind.clone());
        let mut notes = vec![st.effect.clone()];
        if let Some(sb) = &st.skipped_by {
            notes.push(format!("skipped by {sb}"));
        }
        if !st.unresolved_templates.is_empty() {
            notes.push(format!("unresolved {}", st.unresolved_templates.join(", ")));
        }
        if let Some(b) = &st.budget_exceeded {
            notes.push(format!("budget: {b}"));
        }
        out!("  {path} {:>2}  {}{}{}", st.index, pad(&label, 26), pad(&st.kind, 18), notes.join(" · "));
    }
    for w in &d.warnings {
        eprintln!("  warn  {w}");
    }
    if let Some(e) = &d.error {
        eprintln!("  error {e}");
    }
    let ran = d.steps.iter().filter(|x| x.skipped_by.is_none()).count();
    out!("{ran} of {} steps would run, {} park(s), {}", sp.steps.len(), d.parks, if d.ok { "ok" } else { "has warnings" });
    Ok(if d.ok && d.error.is_none() { 0 } else { 2 })
}

pub fn export_doc(a: &Automation) -> Value {
    json!({
        "id": a.id,
        "name": a.name,
        "agent_id": a.agent_id,
        "trigger_type": a.trigger_type,
        "cron_expr": a.cron_expr,
        "timezone": a.timezone,
        "event_filter": a.event_filter,
        "is_active": a.is_active,
        "workflow_spec": a.workflow_spec,
    })
}

fn export(s: &Settings, rest: &[String]) -> Result<i32, String> {
    let Some(q) = positional(rest).first().cloned() else { return Err("export needs an automation id".into()) };
    let mut c = client(s)?;
    let a = c.resolve(q)?;
    out!("{}", serde_json::to_string_pretty(&export_doc(&a)).unwrap_or_default());
    Ok(0)
}

fn apply(s: &Settings, rest: &[String]) -> Result<i32, String> {
    let Some(path) = positional(rest).first().cloned() else { return Err("apply needs a spec file".into()) };
    let (doc, sp) = read_doc(path)?;
    let mut c = client(s)?;
    let cat = catalog(&mut c);
    let issues = spec::validate(&sp, &cat);
    print_issues(&sp, &issues);
    if spec::errors(&issues) > 0 && !rest.iter().any(|x| x == "--force") {
        return Err(format!("{} error(s) in the spec, fix them or use --force", spec::errors(&issues)));
    }
    let str_of = |k: &str| doc.get(k).and_then(Value::as_str).map(str::to_string);
    let name = str_of("name").or_else(|| flag(rest, "--name"));
    let all = c.automations()?;
    let existing = str_of("id")
        .and_then(|id| all.iter().find(|a| a.id == id))
        .or_else(|| name.as_ref().and_then(|n| all.iter().find(|a| &a.name == n)))
        .cloned();
    match existing {
        Some(a) => {
            let old = Spec::from_value(&a.workflow_spec).unwrap_or_default();
            let d = diff::diff(&old, &sp);
            let mut body = json!({});
            if !d.is_empty() {
                body["workflow_spec"] = sp.to_value();
            }
            for k in ["name", "cron_expr", "timezone", "event_filter", "is_active"] {
                if let Some(v) = doc.get(k) {
                    let cur = serde_json::to_value(&a).ok().and_then(|x| x.get(k).cloned()).unwrap_or(Value::Null);
                    if *v != cur {
                        body[k] = v.clone();
                    }
                }
            }
            if body.as_object().is_some_and(|o| o.is_empty()) {
                out!("{} is already up to date", a.name);
                return Ok(0);
            }
            if let Some(n) = flag(rest, "--note") {
                body["version_note"] = json!(n);
            }
            let u = c.update(&a.id, &body)?;
            out!("updated {} ({}), spec v{}", u.name, d.summary(), u.spec_version.unwrap_or(0));
        }
        None => {
            let Some(name) = name else { return Err("new automation needs a name (\"name\" in the file or --name)".into()) };
            let agent = match flag(rest, "--agent").or_else(|| str_of("agent_id")).filter(|a| !a.is_empty()) {
                Some(a) => a,
                None => {
                    let agents = c.agents()?;
                    match agents.as_slice() {
                        [one] => one.id.clone(),
                        [] => return Err("no agents in this org; create one first".into()),
                        _ => return Err(format!("{} agents, pick one with --agent", agents.len())),
                    }
                }
            };
            let mut body = json!({
                "name": name,
                "agent_id": agent,
                "trigger_type": str_of("trigger_type").unwrap_or_else(|| "manual".into()),
                "timezone": str_of("timezone").unwrap_or_else(|| "UTC".into()),
                "workflow_spec": sp.to_value(),
            });
            if let Some(cron) = str_of("cron_expr") {
                body["cron_expr"] = json!(cron);
            }
            if let Some(ef) = doc.get("event_filter").filter(|v| !v.is_null()) {
                body["event_filter"] = ef.clone();
            }
            let cr = c.create(&body)?;
            out!("created {} ({})", cr.automation.name, cr.automation.id);
            if let Some(u) = cr.webhook_url {
                out!("webhook url (shown once, keep it somewhere safe):\n  {u}");
            }
        }
    }
    Ok(0)
}

fn approve(s: &Settings, rest: &[String]) -> Result<i32, String> {
    let p = positional(rest);
    let (Some(q), Some(run_id)) = (p.first(), p.get(1)) else { return Err("approve needs <id> <run>".into()) };
    let payload = json_flag(rest, "--payload")?;
    let mut c = client(s)?;
    let a = c.resolve(q)?;
    let before = c.run(&a.id, run_id)?;
    if !run::is_parked(&before.status) {
        out!("run is {}, nothing to approve", before.status);
        return Ok(0);
    }
    let r = c.resume(&a.id, run_id, payload)?;
    out!("approved, run is {}", r.status);
    Ok(0)
}

fn cancel(s: &Settings, rest: &[String]) -> Result<i32, String> {
    let p = positional(rest);
    let (Some(q), Some(run_id)) = (p.first(), p.get(1)) else { return Err("cancel needs <id> <run>".into()) };
    let mut c = client(s)?;
    let a = c.resolve(q)?;
    let r = c.cancel(&a.id, run_id)?;
    out!("run is {}", r.status);
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positional_skips_flag_values() {
        let a: Vec<String> = ["x", "--input", "{}", "--follow", "y"].iter().map(|s| s.to_string()).collect();
        assert_eq!(positional(&a), vec!["x", "y"]);
    }

    #[test]
    fn exit_codes() {
        assert_eq!(exit_for("success"), 0);
        assert_eq!(exit_for("awaiting_approval"), 3);
        assert_eq!(exit_for("failed"), 1);
    }
}
