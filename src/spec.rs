// The workflow spec as the editor sees it, plus local validation.
//
// 1Claw takes either a bare array of steps or `{ "steps": [...] }` (the
// dashboard / preset shape). We keep whichever shape came in, and any other
// top-level keys (budget etc), so a round trip doesn't rewrite the user's file.
//
// A step is an object with a `type`, an optional `name`, the type's own fields
// and an optional `on_error` ({action, max_attempts, backoff_secs}).
// A `condition` step continues to the next step when its expression holds.
// When it doesn't, `else` decides: "stop" (default), "continue", a step
// index, a step name, {"goto": n} or {"skip": n}.

use serde_json::{Map, Value, json};

pub type Step = Map<String, Value>;

#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub steps: Vec<Step>,
    /// None = bare array, Some(other keys) = object form
    pub wrapper: Option<Map<String, Value>>,
}

impl Default for Spec {
    fn default() -> Self {
        Self { steps: vec![], wrapper: Some(Map::new()) }
    }
}

impl Spec {
    pub fn from_value(v: &Value) -> Result<Spec, String> {
        let (arr, wrapper) = match v {
            Value::Array(a) => (a.clone(), None),
            Value::Object(o) => {
                let mut rest = o.clone();
                let steps = match rest.remove("steps") {
                    Some(Value::Array(a)) => a,
                    Some(_) => return Err("\"steps\" must be an array".into()),
                    None => return Err("spec object has no \"steps\" array".into()),
                };
                (steps, Some(rest))
            }
            _ => return Err("spec must be an array of steps or {\"steps\": [...]}".into()),
        };
        let mut steps = vec![];
        for (i, s) in arr.into_iter().enumerate() {
            match s {
                Value::Object(m) => steps.push(m),
                _ => return Err(format!("step {i} is not an object")),
            }
        }
        Ok(Spec { steps, wrapper })
    }

    pub fn parse(text: &str) -> Result<Spec, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
        Spec::from_value(&v)
    }

    pub fn to_value(&self) -> Value {
        let steps = Value::Array(self.steps.iter().cloned().map(Value::Object).collect());
        match &self.wrapper {
            None => steps,
            Some(rest) => {
                let mut o = Map::new();
                o.insert("steps".into(), steps);
                for (k, v) in rest {
                    o.insert(k.clone(), v.clone());
                }
                Value::Object(o)
            }
        }
    }

    pub fn pretty(&self) -> String {
        serde_json::to_string_pretty(&self.to_value()).unwrap_or_default()
    }

    /// Move a step and fix up numeric references in conditions and templates.
    pub fn move_step(&mut self, from: usize, to: usize) {
        if from >= self.steps.len() || to >= self.steps.len() || from == to {
            return;
        }
        let n = self.steps.len();
        let mut order: Vec<usize> = (0..n).collect();
        let s = order.remove(from);
        order.insert(to, s);
        self.reindex(&order);
    }

    pub fn remove_step(&mut self, i: usize) {
        if i >= self.steps.len() {
            return;
        }
        let order: Vec<usize> = (0..self.steps.len()).filter(|&j| j != i).collect();
        self.reindex(&order);
    }

    pub fn insert_step(&mut self, at: usize, step: Step) {
        let at = at.min(self.steps.len());
        // shift references >= at up by one
        let map = |old: usize| if old >= at { old + 1 } else { old };
        for s in self.steps.iter_mut() {
            remap_step(s, &map);
        }
        self.steps.insert(at, step);
    }

    /// new order: order[new_index] = old_index (missing old indexes are dropped)
    fn reindex(&mut self, order: &[usize]) {
        let old_n = self.steps.len();
        let mut new_of = vec![None; old_n];
        for (new, &old) in order.iter().enumerate() {
            new_of[old] = Some(new);
        }
        let new_len = order.len();
        let map = |old: usize| new_of.get(old).copied().flatten().unwrap_or(new_len);
        let mut out = vec![];
        for &old in order {
            let mut s = self.steps[old].clone();
            remap_step(&mut s, &map);
            out.push(s);
        }
        self.steps = out;
    }
}

fn remap_step(s: &mut Step, map: &dyn Fn(usize) -> usize) {
    for (k, v) in s.iter_mut() {
        if k == "else" {
            match v {
                Value::Number(n) => {
                    if let Some(i) = n.as_u64() {
                        *v = json!(map(i as usize));
                    }
                }
                Value::Object(o) => {
                    if let Some(i) = o.get("goto").and_then(Value::as_u64) {
                        o.insert("goto".into(), json!(map(i as usize)));
                    }
                }
                _ => {}
            }
        } else {
            remap_templates(v, map);
        }
    }
}

fn remap_templates(v: &mut Value, map: &dyn Fn(usize) -> usize) {
    match v {
        Value::String(s) if s.contains("steps.") => {
            let mut out = String::new();
            let mut rest = s.as_str();
            while let Some(p) = rest.find("steps.") {
                out.push_str(&rest[..p + 6]);
                rest = &rest[p + 6..];
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if digits.is_empty() {
                    continue;
                }
                let n: usize = digits.parse().unwrap_or(0);
                out.push_str(&map(n).to_string());
                rest = &rest[digits.len()..];
            }
            out.push_str(rest);
            *s = out;
        }
        Value::Array(a) => a.iter_mut().for_each(|x| remap_templates(x, map)),
        Value::Object(o) => o.values_mut().for_each(|x| remap_templates(x, map)),
        _ => {}
    }
}

// --- step accessors ---

pub fn step_type(s: &Step) -> &str {
    s.get("type").and_then(Value::as_str).unwrap_or("")
}

pub fn step_name(s: &Step) -> Option<&str> {
    s.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty())
}

pub fn label(s: &Step, i: usize) -> String {
    match step_name(s) {
        Some(n) => n.to_string(),
        None if !step_type(s).is_empty() => step_type(s).replace('_', " "),
        None => format!("step {i}"),
    }
}

pub fn condition_expr(s: &Step) -> Option<&str> {
    ["if", "expression", "condition", "when"].iter().find_map(|k| s.get(*k).and_then(Value::as_str))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Step(usize),
    End,
}

/// Where a condition goes when false. Err = the `else` value can't be understood.
pub fn else_target(spec: &Spec, i: usize) -> Result<Target, String> {
    let n = spec.steps.len();
    let s = &spec.steps[i];
    let next = |j: usize| if j < n { Target::Step(j) } else { Target::End };
    let Some(e) = s.get("else") else { return Ok(Target::End) };
    match e {
        Value::Null => Ok(Target::End),
        Value::String(t) if t == "stop" || t == "end" || t.is_empty() => Ok(Target::End),
        Value::String(t) if t == "continue" => Ok(next(i + 1)),
        Value::String(t) => spec
            .steps
            .iter()
            .position(|x| step_name(x) == Some(t.as_str()))
            .map(Target::Step)
            .ok_or_else(|| format!("else points at \"{t}\" but no step has that name")),
        Value::Number(num) => match num.as_u64() {
            Some(j) if (j as usize) < n => Ok(Target::Step(j as usize)),
            Some(j) if j as usize == n => Ok(Target::End),
            _ => Err(format!("else points at step {num}, there are only {n}")),
        },
        Value::Object(o) => {
            if let Some(j) = o.get("goto").and_then(Value::as_u64) {
                return if (j as usize) <= n { Ok(next(j as usize)) } else { Err(format!("goto {j} is past the last step")) };
            }
            if let Some(k) = o.get("skip").and_then(Value::as_u64) {
                return Ok(next(i + 1 + k as usize));
            }
            Err("else object needs \"goto\" or \"skip\"".into())
        }
        _ => Err("else must be \"stop\", \"continue\", a step index or name".into()),
    }
}

/// Step indexes referenced as {{steps.N...}} anywhere in the step.
pub fn step_refs(s: &Step) -> Vec<usize> {
    let mut out = vec![];
    fn walk(v: &Value, out: &mut Vec<usize>) {
        match v {
            Value::String(s) => {
                for t in templates(s) {
                    if let Some(rest) = t.strip_prefix("steps.") {
                        let d: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                        if let Ok(n) = d.parse() {
                            out.push(n);
                        }
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) => o.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    for (k, v) in s {
        if k != "else" {
            walk(v, &mut out);
        }
    }
    out
}

/// The insides of every {{ ... }} in a string, trimmed.
pub fn templates(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = s;
    while let Some(a) = rest.find("{{") {
        let after = &rest[a + 2..];
        let Some(b) = after.find("}}") else { break };
        out.push(after[..b].trim().to_string());
        rest = &after[b + 2..];
    }
    out
}

// --- step catalog ---

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    pub required: bool,
    pub hint: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepType {
    pub kind: String,
    pub description: String,
    /// read / write / network / notify / control / ai / park
    pub effect: String,
    pub fields: Vec<Field>,
}

fn f(name: &str, required: bool, hint: &str) -> Field {
    Field { name: name.into(), required, hint: hint.into() }
}

/// What we know about the step types when /step-types isn't reachable.
/// The list comes from the CreateAutomationRequest docs; fields are our best reading.
pub fn builtin_catalog() -> Vec<StepType> {
    let t = |kind: &str, effect: &str, description: &str, fields: Vec<Field>| StepType {
        kind: kind.into(),
        description: description.into(),
        effect: effect.into(),
        fields,
    };
    vec![
        t("get_secret", "read", "Read a secret from a vault", vec![f("path", true, "prod/stripe/api-key"), f("vault_id", false, "vault uuid")]),
        t("put_secret", "write", "Write a secret", vec![f("path", true, "prod/app/token"), f("value", true, "{{steps.0.output.value}}"), f("vault_id", false, "vault uuid")]),
        t("rotate_secret", "write", "Rotate a secret to a new generated value", vec![f("path", true, "prod/db/password"), f("vault_id", false, "vault uuid")]),
        t("http_request", "network", "Call an HTTP endpoint", vec![f("url", true, "https://api.example.com/hook"), f("method", false, "POST"), f("headers", false, "{}"), f("body", false, "{}")]),
        t("ai_generate", "ai", "Generate text with the agent's model", vec![f("prompt", true, "Summarize {{trigger.body}}"), f("model", false, "")]),
        t("memory_get", "read", "Read a value from agent memory", vec![f("key", true, "last_rotation")]),
        t("memory_put", "write", "Store a value in agent memory", vec![f("key", true, "last_rotation"), f("value", true, "{{run.started_at}}")]),
        t("memory_search", "read", "Semantic search over agent memory", vec![f("query", true, "expiring keys"), f("limit", false, "5")]),
        t("notify", "notify", "Send a message to a channel", vec![f("message", true, "Done: {{steps.0.output}}"), f("channel", false, "slack")]),
        t("notify_human", "notify", "Message a person (email / phone)", vec![f("message", true, ""), f("to", false, "alex@acme.dev")]),
        t("approval_request", "park", "Park the run until a human approves", vec![f("message", true, "Rotate the Stripe key?"), f("approvers", false, "[\"alex@acme.dev\"]")]),
        t("condition", "control", "Continue only if the expression holds", vec![f("if", true, "{{steps.0.output.days_left}} < 14"), f("else", false, "stop")]),
        t("log", "notify", "Write a line to the run log", vec![f("message", true, "checked {{trigger.path}}")]),
        t("wait", "park", "Wait a while (or until a time) before going on", vec![f("seconds", false, "300"), f("until", false, "")]),
        t("execute_binding", "network", "Run a connector / tool binding", vec![f("binding_id", true, "binding uuid"), f("args", false, "{}")]),
    ]
}

/// Lenient parse of GET /v1/automations/step-types. The response schema isn't
/// published, so accept a bare list or {step_types|types|steps: [...]} with
/// strings or objects in it. Fields we don't get from the server are filled in
/// from the built-in catalog.
pub fn parse_catalog(v: &Value) -> Vec<StepType> {
    let builtin = builtin_catalog();
    let list = match v {
        Value::Array(a) => a.clone(),
        Value::Object(o) => ["step_types", "types", "steps", "items"]
            .iter()
            .find_map(|k| o.get(*k).and_then(Value::as_array).cloned())
            .unwrap_or_default(),
        _ => vec![],
    };
    let mut out = vec![];
    for item in list {
        let (kind, obj) = match &item {
            Value::String(s) => (s.clone(), None),
            Value::Object(o) => match ["type", "name", "id"].iter().find_map(|k| o.get(*k).and_then(Value::as_str)) {
                Some(k) => (k.to_string(), Some(o)),
                None => continue,
            },
            _ => continue,
        };
        let base = builtin.iter().find(|b| b.kind == kind);
        let s = |k: &str| obj.and_then(|o| o.get(k)).and_then(Value::as_str).map(str::to_string);
        let mut fields = vec![];
        if let Some(fs) = obj.and_then(|o| o.get("fields").or_else(|| o.get("params"))) {
            match fs {
                Value::Array(a) => {
                    for x in a {
                        match x {
                            Value::String(n) => fields.push(f(n, false, "")),
                            Value::Object(fo) => {
                                if let Some(n) = fo.get("name").and_then(Value::as_str) {
                                    let hint = fo.get("hint").or_else(|| fo.get("example")).or_else(|| fo.get("description"));
                                    fields.push(f(
                                        n,
                                        fo.get("required").and_then(Value::as_bool).unwrap_or(false),
                                        hint.and_then(Value::as_str).unwrap_or(""),
                                    ));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Value::Object(m) => {
                    for (n, d) in m {
                        let req = d.get("required").and_then(Value::as_bool).unwrap_or(false);
                        let hint = d.get("example").or_else(|| d.get("description")).and_then(Value::as_str).unwrap_or("");
                        fields.push(f(n, req, hint));
                    }
                }
                _ => {}
            }
        }
        if let Some(req) = obj.and_then(|o| o.get("required")).and_then(Value::as_array) {
            for r in req.iter().filter_map(Value::as_str) {
                match fields.iter_mut().find(|x| x.name == r) {
                    Some(x) => x.required = true,
                    None => fields.push(f(r, true, "")),
                }
            }
        }
        if fields.is_empty() {
            fields = base.map(|b| b.fields.clone()).unwrap_or_default();
        }
        out.push(StepType {
            description: s("description").or_else(|| base.map(|b| b.description.clone())).unwrap_or_default(),
            effect: s("effect").or_else(|| s("category")).or_else(|| base.map(|b| b.effect.clone())).unwrap_or_else(|| "other".into()),
            kind,
            fields,
        });
    }
    if out.is_empty() { builtin } else { out }
}

/// A fresh step of the given type with its required fields filled with hints.
pub fn new_step(t: &StepType, existing: &[Step]) -> Step {
    let mut s = Map::new();
    s.insert("type".into(), json!(t.kind));
    let base = t.kind.replace('_', " ");
    let mut name = base.clone();
    let mut k = 2;
    while existing.iter().any(|x| step_name(x) == Some(name.as_str())) {
        name = format!("{base} {k}");
        k += 1;
    }
    s.insert("name".into(), json!(name));
    for fl in t.fields.iter().filter(|f| f.required) {
        s.insert(fl.name.clone(), json!(fl.hint));
    }
    s
}

// --- validation ---

#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub step: Option<usize>,
    pub error: bool,
    pub msg: String,
}

const ON_ERROR: &[&str] = &["fail", "continue", "retry", "skip"];

pub fn validate(spec: &Spec, catalog: &[StepType]) -> Vec<Issue> {
    let mut out = vec![];
    let mut err = |step: Option<usize>, msg: String| out.push(Issue { step, error: true, msg });
    let mut warns: Vec<Issue> = vec![];
    let mut warn = |step: Option<usize>, msg: String| warns.push(Issue { step, error: false, msg });

    if spec.steps.is_empty() {
        err(None, "the spec has no steps".into());
    }
    let mut names: Vec<(&str, usize)> = vec![];
    for (i, s) in spec.steps.iter().enumerate() {
        let kind = step_type(s);
        if kind.is_empty() {
            err(Some(i), "missing \"type\"".into());
            continue;
        }
        let known = catalog.iter().find(|t| t.kind == kind);
        match known {
            None => err(Some(i), format!("unknown step type \"{kind}\"")),
            Some(t) => {
                for fl in t.fields.iter().filter(|f| f.required) {
                    let missing = match s.get(&fl.name) {
                        None | Some(Value::Null) => true,
                        Some(Value::String(v)) => v.trim().is_empty(),
                        _ => false,
                    };
                    if missing {
                        err(Some(i), format!("{kind} needs \"{}\"", fl.name));
                    }
                }
            }
        }
        if let Some(n) = step_name(s) {
            if let Some((_, j)) = names.iter().find(|(x, _)| *x == n) {
                err(Some(i), format!("name \"{n}\" is already used by step {j}"));
            }
            names.push((n, i));
        }
        if kind == "condition" {
            if condition_expr(s).is_none_or(|e| e.trim().is_empty()) {
                err(Some(i), "condition has no expression (\"if\")".into());
            }
            match else_target(spec, i) {
                Ok(Target::Step(j)) if j <= i => err(Some(i), format!("else jumps back to step {j}, loops aren't allowed")),
                Ok(_) => {}
                Err(e) => err(Some(i), e),
            }
        }
        for r in step_refs(s) {
            if r >= i {
                err(Some(i), format!("uses steps.{r} which hasn't run yet"));
            }
        }
        for t in templates_in(s) {
            let root = t.split(['.', ' ', '|']).next().unwrap_or("");
            if !["steps", "trigger", "run", "resume", "secrets", "memory", "env", "automation"].contains(&root) {
                warn(Some(i), format!("template {{{{{t}}}}} doesn't start with a known root"));
            }
        }
        if let Some(oe) = s.get("on_error") {
            let action = match oe {
                Value::String(a) => Some(a.as_str()),
                Value::Object(o) => o.get("action").and_then(Value::as_str),
                _ => None,
            };
            match action {
                Some(a) if ON_ERROR.contains(&a) => {
                    if a == "retry" && oe.get("max_attempts").and_then(Value::as_u64).is_some_and(|m| m == 0 || m > 10) {
                        warn(Some(i), "max_attempts should be between 1 and 10".into());
                    }
                }
                Some(a) => err(Some(i), format!("on_error action \"{a}\" isn't one of {}", ON_ERROR.join(", "))),
                None => err(Some(i), "on_error needs an \"action\"".into()),
            }
        }
        if kind == "http_request" {
            if let Some(u) = s.get("url").and_then(Value::as_str) {
                if u.starts_with("http://") {
                    warn(Some(i), "plain http:// url".into());
                }
            }
        }
    }
    // secrets written to a log or notification are worth a second look
    for (i, s) in spec.steps.iter().enumerate() {
        if matches!(step_type(s), "notify" | "notify_human" | "log") {
            for r in step_refs(s) {
                if spec.steps.get(r).is_some_and(|x| step_type(x) == "get_secret") && templates_in(s).iter().any(|t| t.contains(&format!("steps.{r}.output.value"))) {
                    warn(Some(i), format!("sends the secret value from step {r} in a message"));
                }
            }
        }
    }
    out.extend(warns);
    out
}

fn templates_in(s: &Step) -> Vec<String> {
    let mut out = vec![];
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.extend(templates(s)),
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) => o.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    s.values().for_each(|v| walk(v, &mut out));
    out
}

pub fn errors(issues: &[Issue]) -> usize {
    issues.iter().filter(|i| i.error).count()
}

/// Short one-line summary of a JSON value for the canvas / tables.
pub fn short(v: &Value, max: usize) -> String {
    let s = match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let s = s.replace('\n', " ");
    if s.chars().count() > max { format!("{}…", s.chars().take(max.saturating_sub(1)).collect::<String>()) } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(v: Value) -> Spec {
        Spec::from_value(&v).unwrap()
    }

    fn demo() -> Spec {
        spec(json!({"steps": [
            {"name": "read", "type": "get_secret", "path": "prod/stripe"},
            {"name": "old?", "type": "condition", "if": "{{steps.0.output.days_left}} < 14", "else": "stop"},
            {"name": "ok", "type": "approval_request", "message": "rotate?"},
            {"name": "rotate", "type": "rotate_secret", "path": "prod/stripe", "on_error": {"action": "retry", "max_attempts": 3}},
            {"name": "tell", "type": "notify", "message": "rotated {{steps.3.output.version}}"}
        ], "budget": {"max_cost_cents": 50}}))
    }

    #[test]
    fn round_trip_keeps_shape() {
        let s = demo();
        assert!(s.wrapper.as_ref().unwrap().contains_key("budget"));
        let v = s.to_value();
        assert_eq!(Spec::from_value(&v).unwrap(), s);
        let bare = spec(json!([{"type": "notify", "message": "hi"}]));
        assert!(bare.to_value().is_array());
        assert!(Spec::parse("{\"nope\": 1}").is_err());
        assert!(Spec::parse("[1]").is_err());
    }

    #[test]
    fn demo_is_valid() {
        let issues = validate(&demo(), &builtin_catalog());
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn catches_problems() {
        let s = spec(json!([
            {"type": "get_secret"},
            {"type": "teleport"},
            {"name": "x", "type": "notify", "message": "{{steps.2.output}}"},
            {"name": "x", "type": "condition", "if": "true", "else": 1},
            {"type": "notify", "message": "m", "on_error": {"action": "explode"}},
            {"message": "no type"}
        ]));
        let issues = validate(&s, &builtin_catalog());
        let has = |step: usize, needle: &str| issues.iter().any(|i| i.step == Some(step) && i.msg.contains(needle));
        assert!(has(0, "needs \"path\""));
        assert!(has(1, "unknown step type"));
        assert!(has(2, "hasn't run yet"));
        assert!(has(3, "already used"));
        assert!(has(3, "loops"));
        assert!(has(4, "explode"));
        assert!(has(5, "missing \"type\""));
        assert!(validate(&Spec::default(), &builtin_catalog())[0].msg.contains("no steps"));
    }

    #[test]
    fn warns_on_leaked_secret() {
        let s = spec(json!([
            {"type": "get_secret", "path": "a"},
            {"type": "notify", "message": "the key is {{steps.0.output.value}}"}
        ]));
        let issues = validate(&s, &builtin_catalog());
        assert_eq!(errors(&issues), 0);
        assert!(issues.iter().any(|i| !i.error && i.msg.contains("secret value")));
    }

    #[test]
    fn else_targets() {
        let s = spec(json!([
            {"type": "condition", "if": "a", "else": "continue"},
            {"type": "condition", "if": "a", "else": {"skip": 1}},
            {"type": "condition", "if": "a", "else": "tail"},
            {"type": "condition", "if": "a", "else": {"goto": 5}},
            {"type": "condition", "if": "a"},
            {"name": "tail", "type": "notify", "message": "x"}
        ]));
        assert_eq!(else_target(&s, 0), Ok(Target::Step(1)));
        assert_eq!(else_target(&s, 1), Ok(Target::Step(3)));
        assert_eq!(else_target(&s, 2), Ok(Target::Step(5)));
        assert_eq!(else_target(&s, 3), Ok(Target::Step(5)));
        assert_eq!(else_target(&s, 4), Ok(Target::End));
    }

    #[test]
    fn moving_steps_fixes_references() {
        let mut s = demo();
        // move "tell" before "rotate": its reference to steps.3 now points forward
        s.move_step(4, 3);
        assert_eq!(step_name(&s.steps[3]), Some("tell"));
        assert_eq!(s.steps[3]["message"], json!("rotated {{steps.4.output.version}}"));
        assert!(validate(&s, &builtin_catalog()).iter().any(|i| i.step == Some(3) && i.msg.contains("hasn't run")));

        let mut s = demo();
        s.remove_step(0);
        // the removed step was referenced: the reference now dangles and validation says so
        assert_eq!(s.steps[0]["if"], json!("{{steps.4.output.days_left}} < 14"));
        assert!(validate(&s, &builtin_catalog()).iter().any(|i| i.step == Some(0) && i.error));
        let mut s = demo();
        s.remove_step(2);
        assert_eq!(s.steps[3]["message"], json!("rotated {{steps.2.output.version}}"));
        let mut s = demo();
        s.insert_step(0, new_step(&builtin_catalog()[0], &[]));
        assert_eq!(s.steps[2]["if"], json!("{{steps.1.output.days_left}} < 14"));
        assert_eq!(s.steps[5]["message"], json!("rotated {{steps.4.output.version}}"));
    }

    #[test]
    fn catalog_parsing_is_lenient() {
        let c = parse_catalog(&json!({"step_types": ["notify", {"type": "wait", "fields": [{"name": "seconds", "required": true}]}]}));
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].fields[0].name, "message"); // filled from builtin
        assert!(c[1].fields[0].required);
        let c = parse_catalog(&json!([{"name": "log", "params": {"message": {"required": true}}}]));
        assert_eq!(c[0].kind, "log");
        assert!(c[0].fields[0].required);
        assert_eq!(parse_catalog(&json!({})).len(), builtin_catalog().len());
    }

    #[test]
    fn new_step_names_are_unique() {
        let t = &builtin_catalog()[0];
        let a = new_step(t, &[]);
        let b = new_step(t, &[a.clone()]);
        assert_eq!(step_name(&a), Some("get secret"));
        assert_eq!(step_name(&b), Some("get secret 2"));
        assert!(b.contains_key("path"));
    }

    #[test]
    fn template_scan() {
        assert_eq!(templates("a {{ steps.0.output }} b {{trigger.x}}"), vec!["steps.0.output", "trigger.x"]);
        assert_eq!(templates("{{ open"), Vec::<String>::new());
    }
}
