// Small blocking client for the 1Claw automations API.
// Same shape as the other 1claw-* apps: token login, retry once on 401,
// lenient parsing (#[serde(default)] everywhere).
#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub const DEFAULT_BASE_URL: &str = "https://api.1claw.co";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum KeyKind {
    User,
    Agent,
}

#[derive(Clone, Debug)]
pub struct Credentials {
    pub base_url: String,
    pub kind: KeyKind,
    pub api_key: String,
}

#[derive(Deserialize, Debug, Clone)]
struct TokenResponse {
    access_token: String,
    expires_in: Option<u64>,
}

#[derive(Deserialize, Serialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Automation {
    pub id: String,
    pub agent_id: String,
    pub name: String,
    pub trigger_type: String,
    pub cron_expr: Option<String>,
    pub timezone: String,
    pub event_filter: Option<Value>,
    pub workflow_spec: Value,
    pub is_active: bool,
    pub last_run_at: Option<String>,
    pub next_run_at: Option<String>,
    pub last_run_status: Option<String>,
    pub total_runs: Option<i64>,
    pub success_rate: Option<f64>,
    pub agent_name: Option<String>,
    pub created_by_type: String,
    pub created_at: String,
    pub updated_at: String,
    pub spec_version: Option<i64>,
    pub webhook_signature_scheme: Option<String>,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Created {
    #[serde(flatten)]
    pub automation: Automation,
    pub webhook_url: Option<String>,
    pub webhook_token: Option<String>,
}

#[derive(Deserialize, Serialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Run {
    pub id: String,
    pub automation_id: String,
    pub agent_id: String,
    pub status: String,
    pub paused_reason: Option<String>,
    pub paused_at_step: Option<i64>,
    pub paused_approval_id: Option<String>,
    pub paused_until: Option<String>,
    pub paused_expires_at: Option<String>,
    pub spec_version: Option<i64>,
    pub idempotency_key: Option<String>,
    pub parent_run_id: Option<String>,
    pub step_results: Value,
    pub error: Option<String>,
    pub trigger_source: Option<String>,
    pub context: Option<Value>,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub tokens_used: i64,
    pub cost_cents: i64,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Version {
    pub version: i64,
    pub spec_hash: String,
    pub workflow_spec: Value,
    pub created_by_type: String,
    pub note: Option<String>,
    pub created_at: String,
    pub current: bool,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Versions {
    pub current_version: i64,
    pub versions: Vec<Version>,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub trigger_type: String,
    pub cron_expr: Option<String>,
    pub workflow_spec: Value,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct DryStep {
    pub index: usize,
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    pub known: bool,
    pub resolved: Value,
    pub skipped_by: Option<String>,
    pub effect: String,
    pub on_error: Value,
    pub unresolved_templates: Vec<String>,
    pub budget_exceeded: Option<String>,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct DryRun {
    pub ok: bool,
    pub error: Option<String>,
    pub warnings: Vec<String>,
    pub parks: i64,
    pub budget: Value,
    pub steps: Vec<DryStep>,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub is_active: bool,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Rotated {
    pub webhook_url: String,
    pub webhook_token: String,
}

pub struct Client {
    http: reqwest::blocking::Client,
    creds: Credentials,
    token: Option<(String, Instant)>,
}

fn http() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("automation-studio/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("http client")
}

impl Client {
    pub fn new(creds: Credentials) -> Self {
        Self { http: http(), creds, token: None }
    }

    pub fn base_url(&self) -> &str {
        &self.creds.base_url
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.creds.base_url.trim_end_matches('/'), path)
    }

    pub fn login(&mut self) -> Result<(), String> {
        let endpoint = match self.creds.kind {
            KeyKind::User => "/v1/auth/api-key-token",
            KeyKind::Agent => "/v1/auth/agent-token",
        };
        let resp = self
            .http
            .post(self.url(endpoint))
            .json(&json!({ "api_key": self.creds.api_key }))
            .send()
            .map_err(|e| format!("network error: {e}"))?;
        let tok: TokenResponse = read_json(resp)?;
        let ttl = tok.expires_in.unwrap_or(900).saturating_sub(30).max(30);
        self.token = Some((tok.access_token, Instant::now() + Duration::from_secs(ttl)));
        Ok(())
    }

    fn bearer(&mut self) -> Result<String, String> {
        match &self.token {
            Some((t, exp)) if Instant::now() < *exp => Ok(t.clone()),
            _ => {
                self.login()?;
                Ok(self.token.as_ref().unwrap().0.clone())
            }
        }
    }

    fn send(&mut self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<reqwest::blocking::Response, String> {
        for attempt in 0..2 {
            let token = self.bearer()?;
            let mut req = self.http.request(method.clone(), self.url(path)).bearer_auth(token);
            if let Some(b) = body {
                req = req.json(b);
            }
            let resp = req.send().map_err(|e| format!("network error: {e}"))?;
            if resp.status() == reqwest::StatusCode::UNAUTHORIZED && attempt == 0 {
                self.token = None;
                continue;
            }
            return Ok(resp);
        }
        unreachable!()
    }

    fn get<T: for<'de> Deserialize<'de>>(&mut self, path: &str) -> Result<T, String> {
        let r = self.send(reqwest::Method::GET, path, None)?;
        read_json(r)
    }

    fn post<T: for<'de> Deserialize<'de>>(&mut self, path: &str, body: &Value) -> Result<T, String> {
        let r = self.send(reqwest::Method::POST, path, Some(body))?;
        read_json(r)
    }

    // --- automations ---

    pub fn automations(&mut self) -> Result<Vec<Automation>, String> {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            automations: Vec<Automation>,
        }
        Ok(self.get::<R>("/v1/automations")?.automations)
    }

    pub fn automation(&mut self, id: &str) -> Result<Automation, String> {
        self.get(&format!("/v1/automations/{}", enc(id)))
    }

    pub fn create(&mut self, body: &Value) -> Result<Created, String> {
        self.post("/v1/automations", body)
    }

    pub fn update(&mut self, id: &str, body: &Value) -> Result<Automation, String> {
        let r = self.send(reqwest::Method::PATCH, &format!("/v1/automations/{}", enc(id)), Some(body))?;
        read_json(r)
    }

    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        let r = self.send(reqwest::Method::DELETE, &format!("/v1/automations/{}", enc(id)), None)?;
        check(r).map(|_| ())
    }

    pub fn trigger(&mut self, id: &str, input: Option<Value>) -> Result<Run, String> {
        let mut body = json!({});
        if let Some(i) = input {
            body["input"] = i;
        }
        self.post(&format!("/v1/automations/{}/trigger", enc(id)), &body)
    }

    pub fn rotate_webhook(&mut self, id: &str) -> Result<Rotated, String> {
        self.post(&format!("/v1/automations/{}/rotate-webhook-token", enc(id)), &json!({}))
    }

    // --- runs ---

    pub fn runs(&mut self, id: &str, limit: usize) -> Result<Vec<Run>, String> {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            runs: Vec<Run>,
        }
        Ok(self.get::<R>(&format!("/v1/automations/{}/runs?limit={limit}", enc(id)))?.runs)
    }

    pub fn run(&mut self, id: &str, run: &str) -> Result<Run, String> {
        self.get(&format!("/v1/automations/{}/runs/{}", enc(id), enc(run)))
    }

    pub fn cancel(&mut self, id: &str, run: &str) -> Result<Run, String> {
        self.post(&format!("/v1/automations/{}/runs/{}/cancel", enc(id), enc(run)), &json!({}))
    }

    pub fn resume(&mut self, id: &str, run: &str, payload: Option<Value>) -> Result<Run, String> {
        let body = match payload {
            Some(p) => json!({ "payload": p }),
            None => json!({}),
        };
        self.post(&format!("/v1/automations/{}/runs/{}/resume", enc(id), enc(run)), &body)
    }

    pub fn rerun(&mut self, id: &str, run: &str, from_step: usize) -> Result<Run, String> {
        self.post(&format!("/v1/automations/{}/runs/{}/rerun", enc(id), enc(run)), &json!({ "from_step": from_step }))
    }

    // --- previews and versions ---

    pub fn dry_run(&mut self, spec: &Value, input: Option<Value>) -> Result<DryRun, String> {
        let mut body = json!({ "workflow_spec": spec });
        if let Some(i) = input {
            body["input"] = i;
        }
        self.post("/v1/automations/dry-run", &body)
    }

    pub fn versions(&mut self, id: &str) -> Result<Versions, String> {
        self.get(&format!("/v1/automations/{}/versions", enc(id)))
    }

    pub fn rollback(&mut self, id: &str, version: i64, note: &str) -> Result<Automation, String> {
        let body = if note.trim().is_empty() { json!({}) } else { json!({ "note": note.trim() }) };
        self.post(&format!("/v1/automations/{}/versions/{version}/rollback", enc(id)), &body)
    }

    // --- catalogs ---

    pub fn presets(&mut self) -> Result<Vec<Preset>, String> {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            presets: Vec<Preset>,
        }
        Ok(self.get::<R>("/v1/automations/presets")?.presets)
    }

    pub fn step_types(&mut self) -> Result<Value, String> {
        self.get("/v1/automations/step-types")
    }

    pub fn agents(&mut self) -> Result<Vec<Agent>, String> {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            agents: Vec<Agent>,
        }
        Ok(self.get::<R>("/v1/agents")?.agents)
    }

    /// id, exact name, id prefix or a unique part of the name
    pub fn resolve(&mut self, q: &str) -> Result<Automation, String> {
        let all = self.automations()?;
        let hits: Vec<&Automation> = all.iter().filter(|a| a.id == q || a.name == q).collect();
        let hits = if hits.is_empty() { all.iter().filter(|a| a.id.starts_with(q)).collect() } else { hits };
        let hits = if hits.is_empty() { all.iter().filter(|a| a.name.contains(q)).collect() } else { hits };
        match hits.as_slice() {
            [a] => Ok((*a).clone()),
            [] => Err(format!("no automation matches \"{q}\"")),
            _ => Err(format!("\"{q}\" matches {} automations, use more of the id", hits.len())),
        }
    }
}

/// The webhook URL with the token blanked out, for showing on screen.
pub fn masked_webhook(base: &str, id: &str) -> String {
    format!("{}/v1/automations/webhook/{id}/whk_••••••••••••", base.trim_end_matches('/'))
}

pub fn mask_token(url: &str) -> String {
    match url.rfind("/whk_") {
        Some(p) => {
            let tok = &url[p + 5..];
            let keep: String = tok.chars().take(4).collect();
            format!("{}/whk_{keep}••••••••", &url[..p])
        }
        None => url.to_string(),
    }
}

fn enc(s: &str) -> String {
    urlencoding::encode(s).into_owned()
}

fn check(resp: reqwest::blocking::Response) -> Result<reqwest::blocking::Response, String> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let text = resp.text().unwrap_or_default();
    let msg = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| {
            ["detail", "title", "error", "message"]
                .iter()
                .find_map(|k| v.get(*k).and_then(|m| m.as_str().map(str::to_string)))
        })
        .unwrap_or_else(|| text.chars().take(200).collect());
    Err(format!("{} {}", status.as_u16(), msg).trim().to_string())
}

fn read_json<T: for<'de> Deserialize<'de>>(resp: reqwest::blocking::Response) -> Result<T, String> {
    check(resp)?.json::<T>().map_err(|e| format!("bad response: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks() {
        let u = "https://api.1claw.co/v1/automations/webhook/abc/whk_9f8e7d6c5b4a";
        assert_eq!(mask_token(u), "https://api.1claw.co/v1/automations/webhook/abc/whk_9f8e••••••••");
        assert!(masked_webhook("https://x/", "abc").starts_with("https://x/v1/automations/webhook/abc/whk_"));
    }

    #[test]
    fn parses_lenient_run() {
        let r: Run = serde_json::from_value(json!({"id": "r", "status": "running", "step_results": [{"index": 0}]})).unwrap();
        assert_eq!(r.status, "running");
        assert_eq!(r.tokens_used, 0);
    }
}
