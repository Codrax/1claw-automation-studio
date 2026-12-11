// Step-level diff between two spec versions.
//
// Steps are matched by name (or type when unnamed) with an LCS, so inserting a
// step shows as one "added" row and not as every later step "changed". A step
// that was removed in one place and added somewhere else is reported as moved.

use crate::spec::{self, Spec, Step};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Same,
    Changed,
    Added,
    Removed,
    Moved,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldChange {
    pub field: String,
    pub old: Option<Value>,
    pub new: Option<Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: Kind,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub label: String,
    pub step_type: String,
    pub changes: Vec<FieldChange>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diff {
    pub rows: Vec<Row>,
    /// changes to keys next to "steps" (budget...) and to the shape itself
    pub settings: Vec<FieldChange>,
}

impl Diff {
    pub fn count(&self, k: Kind) -> usize {
        self.rows.iter().filter(|r| r.kind == k).count()
    }

    pub fn is_empty(&self) -> bool {
        self.settings.is_empty() && self.rows.iter().all(|r| r.kind == Kind::Same)
    }

    pub fn summary(&self) -> String {
        let mut parts = vec![];
        for (k, w) in [(Kind::Added, "added"), (Kind::Removed, "removed"), (Kind::Changed, "changed"), (Kind::Moved, "moved")] {
            let n = self.count(k);
            if n > 0 {
                parts.push(format!("{n} {w}"));
            }
        }
        if !self.settings.is_empty() {
            parts.push("settings changed".into());
        }
        if parts.is_empty() { "no changes".into() } else { parts.join(", ") }
    }
}

fn key(s: &Step) -> String {
    match spec::step_name(s) {
        Some(n) => format!("n:{n}"),
        None => format!("t:{}", spec::step_type(s)),
    }
}

pub fn field_changes(a: &serde_json::Map<String, Value>, b: &serde_json::Map<String, Value>) -> Vec<FieldChange> {
    let mut out = vec![];
    for (k, v) in a {
        match b.get(k) {
            Some(w) if w == v => {}
            other => out.push(FieldChange { field: k.clone(), old: Some(v.clone()), new: other.cloned() }),
        }
    }
    for (k, w) in b {
        if !a.contains_key(k) {
            out.push(FieldChange { field: k.clone(), old: None, new: Some(w.clone()) });
        }
    }
    out
}

pub fn diff(old: &Spec, new: &Spec) -> Diff {
    let (a, b) = (&old.steps, &new.steps);
    let ka: Vec<String> = a.iter().map(key).collect();
    let kb: Vec<String> = b.iter().map(key).collect();
    // classic LCS table
    let (n, m) = (a.len(), b.len());
    let mut t = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if ka[i] == kb[j] { t[i + 1][j + 1] + 1 } else { t[i + 1][j].max(t[i][j + 1]) };
        }
    }
    let mut rows = vec![];
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && ka[i] == kb[j] {
            let ch = field_changes(&a[i], &b[j]);
            rows.push(row(if ch.is_empty() { Kind::Same } else { Kind::Changed }, Some(i), Some(j), &b[j], ch));
            i += 1;
            j += 1;
        } else if j < m && (i == n || t[i][j + 1] >= t[i + 1][j]) {
            rows.push(row(Kind::Added, None, Some(j), &b[j], vec![]));
            j += 1;
        } else {
            rows.push(row(Kind::Removed, Some(i), None, &a[i], vec![]));
            i += 1;
        }
    }
    // removed + added with the same (named) key = moved
    let mut k = 0;
    while k < rows.len() {
        if rows[k].kind == Kind::Removed {
            let oi = rows[k].old.unwrap();
            let named = spec::step_name(&a[oi]).is_some();
            if let Some(p) = rows.iter().position(|r| r.kind == Kind::Added && named && key(&b[r.new.unwrap()]) == ka[oi]) {
                let nj = rows[p].new.unwrap();
                rows[p] = row(Kind::Moved, Some(oi), Some(nj), &b[nj], field_changes(&a[oi], &b[nj]));
                rows.remove(k);
                continue;
            }
        }
        k += 1;
    }
    let settings = match (&old.wrapper, &new.wrapper) {
        (Some(x), Some(y)) => field_changes(x, y),
        (None, None) => vec![],
        _ => vec![FieldChange {
            field: "(shape)".into(),
            old: Some(Value::String(if old.wrapper.is_some() { "object" } else { "array" }.into())),
            new: Some(Value::String(if new.wrapper.is_some() { "object" } else { "array" }.into())),
        }],
    };
    Diff { rows, settings }
}

fn row(kind: Kind, old: Option<usize>, new: Option<usize>, s: &Step, changes: Vec<FieldChange>) -> Row {
    Row {
        kind,
        old,
        new,
        label: spec::label(s, new.or(old).unwrap_or(0)),
        step_type: spec::step_type(s).to_string(),
        changes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spec(v: Value) -> Spec {
        Spec::from_value(&v).unwrap()
    }

    #[test]
    fn identical() {
        let s = spec(json!({"steps": [{"name": "a", "type": "notify", "message": "x"}]}));
        let d = diff(&s, &s);
        assert!(d.is_empty());
        assert_eq!(d.summary(), "no changes");
    }

    #[test]
    fn insert_is_one_row() {
        let a = spec(json!([{"name": "a", "type": "notify", "message": "1"}, {"name": "b", "type": "notify", "message": "2"}]));
        let b = spec(json!([{"name": "a", "type": "notify", "message": "1"}, {"name": "new", "type": "log", "message": "x"}, {"name": "b", "type": "notify", "message": "2"}]));
        let d = diff(&a, &b);
        let kinds: Vec<Kind> = d.rows.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, vec![Kind::Same, Kind::Added, Kind::Same]);
        assert_eq!(d.rows[1].new, Some(1));
        assert_eq!(d.summary(), "1 added");
    }

    #[test]
    fn field_level_changes() {
        let a = spec(json!([{"name": "r", "type": "rotate_secret", "path": "p", "on_error": {"action": "fail"}}]));
        let b = spec(json!([{"name": "r", "type": "rotate_secret", "path": "q", "vault_id": "v"}]));
        let d = diff(&a, &b);
        assert_eq!(d.rows[0].kind, Kind::Changed);
        let f: Vec<&str> = d.rows[0].changes.iter().map(|c| c.field.as_str()).collect();
        assert_eq!(f, vec!["path", "on_error", "vault_id"]);
        assert_eq!(d.rows[0].changes[1].new, None);
        assert_eq!(d.rows[0].changes[2].old, None);
    }

    #[test]
    fn removed_and_moved() {
        let a = spec(json!([
            {"name": "a", "type": "notify", "message": "1"},
            {"name": "b", "type": "notify", "message": "2"},
            {"name": "c", "type": "notify", "message": "3"},
            {"name": "gone", "type": "log", "message": "4"}
        ]));
        let b = spec(json!([
            {"name": "c", "type": "notify", "message": "3!"},
            {"name": "a", "type": "notify", "message": "1"},
            {"name": "b", "type": "notify", "message": "2"}
        ]));
        let d = diff(&a, &b);
        assert_eq!(d.count(Kind::Removed), 1);
        assert_eq!(d.count(Kind::Moved), 1);
        assert_eq!(d.count(Kind::Same), 2);
        let mv = d.rows.iter().find(|r| r.kind == Kind::Moved).unwrap();
        assert_eq!((mv.old, mv.new), (Some(2), Some(0)));
        assert_eq!(mv.changes.len(), 1);
        assert!(d.summary().contains("1 removed") && d.summary().contains("1 moved"));
    }

    #[test]
    fn unnamed_steps_match_by_type() {
        let a = spec(json!([{"type": "get_secret", "path": "x"}, {"type": "notify", "message": "m"}]));
        let b = spec(json!([{"type": "get_secret", "path": "y"}, {"type": "notify", "message": "m"}]));
        let d = diff(&a, &b);
        assert_eq!(d.rows.iter().map(|r| r.kind).collect::<Vec<_>>(), vec![Kind::Changed, Kind::Same]);
    }

    #[test]
    fn settings_and_shape() {
        let a = spec(json!({"steps": [], "budget": {"max_cost_cents": 10}}));
        let b = spec(json!({"steps": [], "budget": {"max_cost_cents": 50}}));
        assert_eq!(diff(&a, &b).settings[0].field, "budget");
        let c = spec(json!([]));
        assert_eq!(diff(&a, &c).settings[0].field, "(shape)");
    }
}
