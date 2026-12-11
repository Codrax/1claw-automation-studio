use crate::api::{Agent, Automation, Client, Created, Credentials, DryRun, KeyKind, Preset, Run, Versions};
use crate::canvas::Hit;
use crate::config::Settings;
use crate::spec::{self, Issue, Spec, StepType};
use crate::theme::{self, Role, chip, dialog, field_label};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Canvas,
    Raw,
    Runs,
    Versions,
}

pub enum Msg {
    Connected(Result<(Client, Vec<Automation>), String>),
    Automations(Vec<Automation>),
    Catalog(Vec<StepType>),
    Presets(Vec<Preset>),
    Agents(Vec<Agent>),
    Saved(Automation, String),
    Created(Created),
    Deleted(String),
    Runs(String, Vec<Run>),
    RunDetail(String, Run),
    RunStarted(String, Run, String),
    Dry(Result<DryRun, String>),
    Versions(String, Versions),
    Rotated(String, String),
    Info(String),
    Error(String),
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

pub struct Account {
    pub open: bool,
    pub key: String,
    pub error: Option<String>,
    pub busy: bool,
}

/// the spec being edited, plus the trigger fields that can be patched with it
pub struct Editor {
    pub spec: Spec,
    pub base: Spec,
    pub name: String,
    pub cron: String,
    pub timezone: String,
    pub base_meta: (String, String, String),
    pub selected: Option<Hit>,
    pub issues: Vec<Issue>,
    /// text buffers for non-string fields being edited, keyed "step/field"
    pub bufs: HashMap<String, String>,
    pub raw_edit: bool,
    pub raw_text: String,
    pub raw_error: Option<String>,
    pub raw_issues: Vec<Issue>,
    pub note: String,
}

impl Editor {
    pub fn empty() -> Self {
        Self {
            spec: Spec::default(),
            base: Spec::default(),
            name: String::new(),
            cron: String::new(),
            timezone: String::new(),
            base_meta: Default::default(),
            selected: None,
            issues: vec![],
            bufs: HashMap::new(),
            raw_edit: false,
            raw_text: String::new(),
            raw_error: None,
            raw_issues: vec![],
            note: String::new(),
        }
    }

    pub fn dirty(&self) -> bool {
        self.spec != self.base || (self.name.clone(), self.cron.clone(), self.timezone.clone()) != self.base_meta
    }
}

#[derive(Clone, Copy)]
pub struct Cam {
    pub offset: egui::Vec2,
    pub zoom: f32,
    pub fit: bool,
    /// the user panned or zoomed, so don't refit when the canvas resizes
    pub user: bool,
    pub last: egui::Vec2,
}

impl Default for Cam {
    fn default() -> Self {
        Self { offset: egui::Vec2::ZERO, zoom: 1.0, fit: true, user: false, last: egui::Vec2::ZERO }
    }
}

pub struct NewDlg {
    pub preset: Option<usize>,
    pub name: String,
    pub agent: String,
    pub trigger: String,
    pub cron: String,
}

pub struct App {
    pub settings: Settings,
    pub client: Option<Arc<Mutex<Client>>>,
    pub account: Account,
    pub tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub ctx: egui::Context,
    pub busy: usize,

    pub automations: Vec<Automation>,
    pub selected: Option<String>,
    pub pending_select: Option<String>,
    pub catalog: Vec<StepType>,
    pub presets: Vec<Preset>,
    pub agents: Vec<Agent>,

    pub tab: Tab,
    pub editor: Editor,
    pub cam: Cam,
    pub run_cam: Cam,

    pub dry: Option<DryRun>,
    pub dry_input: String,
    pub dry_busy: bool,

    pub runs: Vec<Run>,
    pub run_sel: Option<String>,
    pub run: Option<Run>,
    pub run_step: Option<usize>,
    last_poll: Option<Instant>,
    pub flash: HashMap<String, Instant>,

    pub versions: Option<Versions>,
    pub diff_pick: (i64, i64),

    pub webhook_url: Option<(String, String)>,
    pub webhook_reveal: bool,

    pub new_dlg: Option<NewDlg>,
    pub confirm_rollback: Option<i64>,
    pub rollback_note: String,
    pub confirm_delete: bool,
    pub confirm_rotate: bool,
    pub approve_dlg: Option<String>,
    pub approve_payload: String,
    pub toast: Option<Toast>,
    sized: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        let settings = Settings::load();
        theme::apply(&cc.egui_ctx, settings.seed, settings.dark);
        let (tx, rx) = channel();
        let mut app = Self {
            settings,
            client: None,
            account: Account { open: false, key: String::new(), error: None, busy: false },
            tx,
            rx,
            ctx: cc.egui_ctx.clone(),
            busy: 0,
            automations: vec![],
            selected: None,
            pending_select: None,
            catalog: spec::builtin_catalog(),
            presets: vec![],
            agents: vec![],
            tab: Tab::Canvas,
            editor: Editor::empty(),
            cam: Cam::default(),
            run_cam: Cam::default(),
            dry: None,
            dry_input: "{}".into(),
            dry_busy: false,
            runs: vec![],
            run_sel: None,
            run: None,
            run_step: None,
            last_poll: None,
            flash: HashMap::new(),
            versions: None,
            diff_pick: (0, 0),
            webhook_url: None,
            webhook_reveal: false,
            new_dlg: None,
            confirm_rollback: None,
            rollback_note: String::new(),
            confirm_delete: false,
            confirm_rotate: false,
            approve_dlg: None,
            approve_payload: String::new(),
            toast: None,
            sized: false,
        };
        let env_key = std::env::var("ONECLAW_API_KEY").ok().filter(|k| !k.trim().is_empty());
        match env_key.or_else(|| (app.settings.remember && !app.settings.api_key.is_empty()).then(|| app.settings.api_key.clone())) {
            Some(k) => app.connect(k, false),
            None => app.account.open = true,
        }
        app
    }

    pub fn info(&mut self, t: impl Into<String>) {
        self.toast = Some(Toast { text: t.into(), error: false, at: Instant::now() });
    }

    pub fn error(&mut self, t: impl Into<String>) {
        self.toast = Some(Toast { text: t.into(), error: true, at: Instant::now() });
    }

    pub fn current(&self) -> Option<&Automation> {
        let id = self.selected.as_ref()?;
        self.automations.iter().find(|a| &a.id == id)
    }

    pub fn connect(&mut self, key: String, from_form: bool) {
        if from_form {
            self.settings.api_key = if self.settings.remember { key.trim().to_string() } else { String::new() };
            self.settings.save();
        }
        self.account.busy = true;
        self.account.error = None;
        let creds = Credentials {
            base_url: self.settings.base_url(),
            kind: if key.trim().starts_with("ocv_") { KeyKind::Agent } else { self.settings.kind },
            api_key: key.trim().to_string(),
        };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut c = Client::new(creds);
            let r = c.login().and_then(|_| c.automations());
            let _ = tx.send(Msg::Connected(r.map(|v| (c, v))));
            ctx.request_repaint();
        });
    }

    pub fn bg(&mut self, f: impl FnOnce(&mut Client) -> Vec<Msg> + Send + 'static) {
        let Some(c) = self.client.clone() else { return };
        self.busy += 1;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let msgs = f(&mut c.lock().unwrap());
            for m in msgs {
                let _ = tx.send(m);
            }
            let _ = tx.send(Msg::Info(String::new()));
            ctx.request_repaint();
        });
    }

    fn err<T>(r: Result<T, String>, ok: impl FnOnce(T) -> Msg) -> Vec<Msg> {
        match r {
            Ok(v) => vec![ok(v)],
            Err(e) => vec![Msg::Error(e)],
        }
    }

    pub fn refresh(&mut self) {
        self.bg(|c| Self::err(c.automations(), Msg::Automations));
    }

    // --- selection / editor ---

    pub fn select(&mut self, id: &str) {
        if self.selected.as_deref() == Some(id) {
            return;
        }
        if self.editor.dirty() {
            self.pending_select = Some(id.to_string());
            return;
        }
        self.force_select(id);
    }

    pub fn force_select(&mut self, id: &str) {
        self.pending_select = None;
        self.selected = Some(id.to_string());
        self.load_editor();
        self.runs.clear();
        self.run = None;
        self.run_sel = None;
        self.run_step = None;
        self.versions = None;
        self.webhook_url = None;
        self.webhook_reveal = false;
        self.load_runs();
        self.load_versions();
    }

    pub fn load_editor(&mut self) {
        let Some(a) = self.current().cloned() else {
            self.editor = Editor::empty();
            return;
        };
        let spec = Spec::from_value(&a.workflow_spec).unwrap_or_default();
        let raw_edit = self.editor.raw_edit;
        self.editor = Editor::empty();
        self.editor.raw_edit = raw_edit;
        self.editor.spec = spec.clone();
        self.editor.base = spec;
        self.editor.name = a.name.clone();
        self.editor.cron = a.cron_expr.clone().unwrap_or_default();
        self.editor.timezone = a.timezone.clone();
        self.editor.base_meta = (self.editor.name.clone(), self.editor.cron.clone(), self.editor.timezone.clone());
        self.dry = None;
        self.cam.fit = true;
        self.edited();
    }

    /// call after any change to editor.spec
    pub fn edited(&mut self) {
        self.editor.issues = spec::validate(&self.editor.spec, &self.catalog);
        if !self.editor.raw_edit {
            self.editor.raw_text = self.editor.spec.pretty();
        }
        if let Some(Hit::Step(s)) = self.editor.selected {
            if s >= self.editor.spec.steps.len() {
                self.editor.selected = None;
            }
        }
        self.dry = None;
    }

    pub fn save(&mut self) {
        let Some(a) = self.current().cloned() else { return };
        let ed = &self.editor;
        let mut body = json!({});
        if ed.spec != ed.base {
            body["workflow_spec"] = ed.spec.to_value();
            if !ed.note.trim().is_empty() {
                body["version_note"] = json!(ed.note.trim());
            }
        }
        if ed.name.trim() != a.name {
            body["name"] = json!(ed.name.trim());
        }
        if a.trigger_type == "cron" && ed.cron.trim() != a.cron_expr.clone().unwrap_or_default() {
            body["cron_expr"] = json!(ed.cron.trim());
        }
        if ed.timezone.trim() != a.timezone && !ed.timezone.trim().is_empty() {
            body["timezone"] = json!(ed.timezone.trim());
        }
        let id = a.id.clone();
        self.bg(move |c| match c.update(&id, &body) {
            Ok(u) => vec![Msg::Saved(u, "Saved".into())],
            Err(e) => vec![Msg::Error(format!("couldn't save: {e}"))],
        });
    }

    pub fn set_active(&mut self, on: bool) {
        let Some(id) = self.selected.clone() else { return };
        self.bg(move |c| match c.update(&id, &json!({ "is_active": on })) {
            Ok(u) => vec![Msg::Saved(u, if on { "Turned on".into() } else { "Turned off, it won't trigger".into() })],
            Err(e) => vec![Msg::Error(e)],
        });
    }

    pub fn dry_run(&mut self) {
        let spec = self.editor.spec.to_value();
        let input = match self.dry_input.trim() {
            "" | "{}" => None,
            t => match serde_json::from_str::<Value>(t) {
                Ok(v) => Some(v),
                Err(e) => {
                    self.error(format!("trigger input isn't valid JSON: {e}"));
                    return;
                }
            },
        };
        self.dry_busy = true;
        self.tab = Tab::Canvas;
        self.bg(move |c| vec![Msg::Dry(c.dry_run(&spec, input))]);
    }

    // --- runs ---

    pub fn load_runs(&mut self) {
        let Some(id) = self.selected.clone() else { return };
        self.last_poll = Some(Instant::now());
        self.bg(move |c| Self::err(c.runs(&id, 50), |r| Msg::Runs(id.clone(), r)));
    }

    pub fn open_run(&mut self, run_id: &str) {
        self.run_sel = Some(run_id.to_string());
        self.run = self.runs.iter().find(|r| r.id == run_id).cloned();
        self.run_step = None;
        self.run_cam.fit = true;
        self.poll_run();
    }

    fn poll_run(&mut self) {
        let (Some(a), Some(r)) = (self.selected.clone(), self.run_sel.clone()) else { return };
        self.last_poll = Some(Instant::now());
        self.bg(move |c| Self::err(c.run(&a, &r), |x| Msg::RunDetail(a.clone(), x)));
    }

    pub fn trigger(&mut self) {
        let Some(id) = self.selected.clone() else { return };
        self.tab = Tab::Runs;
        self.bg(move |c| Self::err(c.trigger(&id, None), |r| Msg::RunStarted(id.clone(), r, "Run started".into())));
    }

    pub fn cancel(&mut self, run: String) {
        let Some(id) = self.selected.clone() else { return };
        self.bg(move |c| Self::err(c.cancel(&id, &run), |r| Msg::RunDetail(id.clone(), r)));
    }

    pub fn approve(&mut self, run: String, payload: Option<Value>) {
        let Some(id) = self.selected.clone() else { return };
        self.bg(move |c| Self::err(c.resume(&id, &run, payload), |r| Msg::RunStarted(id.clone(), r, "Approved, the run continues".into())));
    }

    pub fn rerun(&mut self, run: String, from: usize) {
        let Some(id) = self.selected.clone() else { return };
        self.bg(move |c| Self::err(c.rerun(&id, &run, from), |r| Msg::RunStarted(id.clone(), r, format!("Re-running from step {from}"))));
    }

    // --- versions ---

    pub fn load_versions(&mut self) {
        let Some(id) = self.selected.clone() else { return };
        self.bg(move |c| Self::err(c.versions(&id), |v| Msg::Versions(id.clone(), v)));
    }

    pub fn rollback(&mut self, v: i64, note: String) {
        let Some(id) = self.selected.clone() else { return };
        self.bg(move |c| match c.rollback(&id, v, &note) {
            Ok(a) => {
                let vs = c.versions(&id);
                let mut out = vec![Msg::Saved(a, format!("Rolled back to v{v}"))];
                if let Ok(vs) = vs {
                    out.push(Msg::Versions(id.clone(), vs));
                }
                out
            }
            Err(e) => vec![Msg::Error(format!("rollback failed: {e}"))],
        });
    }

    pub fn version_spec(&self, v: i64) -> Option<Spec> {
        let vs = self.versions.as_ref()?;
        vs.versions.iter().find(|x| x.version == v).and_then(|x| Spec::from_value(&x.workflow_spec).ok())
    }

    /// the spec a run executed (falls back to the current one)
    pub fn run_spec(&self, r: &Run) -> Spec {
        r.spec_version
            .and_then(|v| self.version_spec(v))
            .or_else(|| self.current().and_then(|a| Spec::from_value(&a.workflow_spec).ok()))
            .unwrap_or_default()
    }

    // --- misc actions ---

    pub fn rotate_webhook(&mut self) {
        let Some(id) = self.selected.clone() else { return };
        self.bg(move |c| Self::err(c.rotate_webhook(&id), |r| Msg::Rotated(id.clone(), r.webhook_url)));
    }

    pub fn delete(&mut self) {
        let Some(id) = self.selected.clone() else { return };
        self.bg(move |c| Self::err(c.delete(&id), |_| Msg::Deleted(id.clone())));
    }

    pub fn open_new(&mut self) {
        if self.presets.is_empty() {
            self.bg(|c| Self::err(c.presets(), Msg::Presets));
        }
        if self.agents.is_empty() {
            self.bg(|c| Self::err(c.agents(), Msg::Agents));
        }
        let agent = if self.settings.agent_id.is_empty() { self.agents.first().map(|a| a.id.clone()).unwrap_or_default() } else { self.settings.agent_id.clone() };
        self.new_dlg = Some(NewDlg { preset: None, name: String::new(), agent, trigger: "manual".into(), cron: "0 6 * * 1".into() });
    }

    pub fn create(&mut self) {
        let Some(d) = &self.new_dlg else { return };
        let preset = d.preset.and_then(|i| self.presets.get(i)).cloned();
        let (trigger, cron, spec) = match &preset {
            Some(p) => (p.trigger_type.clone(), p.cron_expr.clone().unwrap_or_default(), p.workflow_spec.clone()),
            None => (d.trigger.clone(), d.cron.clone(), json!({ "steps": [] })),
        };
        let mut body = json!({
            "name": d.name.trim(),
            "agent_id": d.agent,
            "trigger_type": trigger,
            "timezone": "UTC",
            "workflow_spec": spec,
        });
        if trigger == "cron" {
            body["cron_expr"] = json!(cron.trim());
        }
        self.settings.agent_id = d.agent.clone();
        self.settings.save();
        self.bg(move |c| Self::err(c.create(&body), Msg::Created));
    }

    fn handle(&mut self, m: Msg) {
        match m {
            Msg::Connected(Ok((client, autos))) => {
                self.client = Some(Arc::new(Mutex::new(client)));
                self.automations = autos;
                self.account = Account { open: false, key: String::new(), error: None, busy: false };
                self.info(format!("Connected · {} automations", self.automations.len()));
                self.bg(|c| {
                    let mut out = vec![];
                    if let Ok(v) = c.step_types() {
                        out.push(Msg::Catalog(spec::parse_catalog(&v)));
                    }
                    if let Ok(p) = c.presets() {
                        out.push(Msg::Presets(p));
                    }
                    if let Ok(a) = c.agents() {
                        out.push(Msg::Agents(a));
                    }
                    out
                });
                if let Some(first) = self.automations.first().map(|a| a.id.clone()) {
                    self.force_select(&first);
                }
            }
            Msg::Connected(Err(e)) => {
                self.account.busy = false;
                self.account.error = Some(e);
                self.account.open = true;
            }
            Msg::Automations(a) => {
                self.automations = a;
                if self.selected.as_ref().is_some_and(|s| !self.automations.iter().any(|a| &a.id == s)) {
                    self.selected = None;
                    self.editor = Editor::empty();
                }
            }
            Msg::Catalog(c) => {
                self.catalog = c;
                self.edited();
            }
            Msg::Presets(p) => self.presets = p,
            Msg::Agents(a) => {
                if let Some(d) = self.new_dlg.as_mut().filter(|d| d.agent.is_empty()) {
                    d.agent = a.first().map(|x| x.id.clone()).unwrap_or_default();
                }
                self.agents = a;
            }
            Msg::Saved(a, text) => {
                let id = a.id.clone();
                match self.automations.iter_mut().find(|x| x.id == id) {
                    Some(x) => *x = a,
                    None => self.automations.push(a),
                }
                if self.selected.as_deref() == Some(id.as_str()) {
                    let sel = self.editor.selected;
                    self.load_editor();
                    self.editor.selected = sel.filter(|s| !matches!(s, Hit::Step(i) if *i >= self.editor.spec.steps.len()));
                    self.cam.fit = false;
                    self.load_versions();
                }
                self.info(text);
            }
            Msg::Created(c) => {
                let id = c.automation.id.clone();
                self.automations.push(c.automation);
                self.new_dlg = None;
                self.editor = Editor::empty();
                self.force_select(&id);
                if let Some(u) = c.webhook_url {
                    self.webhook_url = Some((id, u));
                    self.webhook_reveal = true;
                }
                self.info("Created");
            }
            Msg::Deleted(id) => {
                self.automations.retain(|a| a.id != id);
                self.selected = None;
                self.editor = Editor::empty();
                self.info("Deleted");
                if let Some(first) = self.automations.first().map(|a| a.id.clone()) {
                    self.force_select(&first);
                }
            }
            Msg::Runs(id, runs) => {
                if self.selected.as_deref() == Some(id.as_str()) {
                    self.runs = runs;
                    if self.run_sel.is_none() {
                        if let Some(r) = self.runs.first().map(|r| r.id.clone()) {
                            self.open_run(&r);
                        }
                    }
                }
            }
            Msg::RunDetail(id, r) => {
                if self.selected.as_deref() != Some(id.as_str()) {
                    return;
                }
                if let Some(old) = &self.run {
                    if old.id == r.id && crate::run::parse_steps(&old.step_results).len() != crate::run::parse_steps(&r.step_results).len() {
                        self.flash.insert(r.id.clone(), Instant::now());
                    }
                }
                if let Some(x) = self.runs.iter_mut().find(|x| x.id == r.id) {
                    *x = r.clone();
                }
                if let Some(a) = self.automations.iter_mut().find(|a| a.id == id) {
                    if self.runs.first().is_some_and(|f| f.id == r.id) {
                        a.last_run_status = Some(r.status.clone());
                    }
                }
                if self.run_sel.as_deref() == Some(r.id.as_str()) {
                    self.run = Some(r);
                }
            }
            Msg::RunStarted(id, r, text) => {
                if self.selected.as_deref() == Some(id.as_str()) {
                    let rid = r.id.clone();
                    self.runs.retain(|x| x.id != rid);
                    self.runs.insert(0, r);
                    self.tab = Tab::Runs;
                    self.open_run(&rid);
                }
                if let Some(a) = self.automations.iter_mut().find(|a| a.id == id) {
                    a.last_run_status = Some("running".into());
                    a.last_run_at = Some(chrono::Utc::now().to_rfc3339());
                }
                self.info(text);
            }
            Msg::Dry(r) => {
                self.dry_busy = false;
                match r {
                    Ok(d) => self.dry = Some(d),
                    Err(e) => self.error(format!("dry run failed: {e}")),
                }
            }
            Msg::Versions(id, v) => {
                if self.selected.as_deref() == Some(id.as_str()) {
                    let cur = v.current_version;
                    let prev = v.versions.iter().map(|x| x.version).filter(|x| *x < cur).max().unwrap_or(cur);
                    self.diff_pick = (prev, cur);
                    self.versions = Some(v);
                }
            }
            Msg::Rotated(id, url) => {
                self.webhook_url = Some((id, url));
                self.webhook_reveal = false;
                self.info("New webhook URL. The old one stopped working.");
            }
            Msg::Info(s) if s.is_empty() => self.busy = self.busy.saturating_sub(1),
            Msg::Info(s) => self.info(s),
            Msg::Error(e) => self.error(e),
        }
    }

    // --- chrome ---

    fn top_bar(&mut self, ctx: &egui::Context) {
        let sc = theme::scheme(ctx);
        egui::TopBottomPanel::top("top")
            .show_separator_line(false)
            .exact_height(60.0)
            .frame(sc.panel(sc.surface_container_low).inner_margin(Margin::symmetric(16, 0)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    theme::icon_tile(ui, &sc, "⚡", 36.0);
                    ui.label(RichText::new("Automation Studio").size(19.0).color(sc.on_surface));
                    ui.label(RichText::new("for 1Claw").color(sc.on_surface_variant));
                    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 40.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button(RichText::new("🎨").size(16.0).color(sc.on_surface_variant), |ui| self.palette_menu(ui, ctx));
                        if self.client.is_some() {
                            let b = egui::Button::new(RichText::new("✔  1Claw connected").color(sc.on_success_container))
                                .fill(sc.success_container)
                                .corner_radius(CornerRadius::same(18))
                                .min_size(egui::vec2(0.0, 34.0));
                            if ui.add(b).clicked() {
                                self.account.open = true;
                            }
                            if ui.add(sc.text_button("⟳", sc.on_surface_variant)).on_hover_text("Reload").clicked() {
                                self.refresh();
                                self.load_runs();
                                self.load_versions();
                            }
                        } else if ui.add(sc.filled("🔑  Connect 1Claw").min_size(egui::vec2(0.0, 36.0))).clicked() {
                            self.account.open = true;
                        }
                        if self.busy > 0 || self.account.busy {
                            ui.add(egui::Spinner::new().color(sc.primary));
                        }
                    });
                });
            });
    }

    fn palette_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let sc = theme::scheme(ctx);
        ui.label(RichText::new("Color").small().color(sc.on_surface_variant));
        ui.horizontal(|ui| {
            let mut seeds: Vec<([u8; 3], &str)> = vec![(crate::config::DEFAULT_SEED, "Magenta")];
            seeds.extend(theme::SEEDS.iter().copied());
            for (seed, name) in seeds {
                let c = Color32::from_rgb(seed[0], seed[1], seed[2]);
                if theme::swatch(ui, c, seed == self.settings.seed, sc.on_surface).on_hover_text(name).clicked() {
                    self.settings.seed = seed;
                    theme::apply(ctx, self.settings.seed, self.settings.dark);
                    self.settings.save();
                }
            }
        });
        ui.horizontal(|ui| {
            for (dark, lab) in [(false, "☀ Light"), (true, "🌙 Dark")] {
                if ui.selectable_label(self.settings.dark == dark, lab).clicked() {
                    self.settings.dark = dark;
                    theme::apply(ctx, self.settings.seed, dark);
                    self.settings.save();
                }
            }
        });
    }

    fn account_dialog(&mut self, ctx: &egui::Context) {
        if !self.account.open {
            return;
        }
        let sc = theme::scheme(ctx);
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut go = None;
        let mut disconnect = false;
        dialog(ctx, "1Claw account", |ui| {
            ui.set_width(430.0);
            if self.client.is_some() {
                ui.horizontal(|ui| {
                    chip(ui, &sc, "connected", Role::Success);
                    ui.label(RichText::new(format!("{} automations", self.automations.len())).color(sc.on_surface_variant));
                });
                ui.add_space(14.0);
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 40.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(sc.filled("Done")).clicked() {
                        close = true;
                    }
                    if ui.add(sc.text_button("Disconnect", sc.error)).clicked() {
                        disconnect = true;
                    }
                });
                return;
            }
            ui.label(RichText::new("Automations live in your 1Claw org. Connect with a user API key (1ck_...).").color(sc.on_surface_variant));
            ui.add_space(10.0);
            field_label(ui, &sc, "API key");
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.account.key)
                    .password(true)
                    .hint_text("1ck_... or ocv_...")
                    .margin(Margin::symmetric(14, 10))
                    .desired_width(f32::INFINITY),
            );
            ui.checkbox(&mut self.settings.remember, "Remember me")
                .on_hover_text("Keeps the key in the settings file (plain text, readable only by you).");
            egui::CollapsingHeader::new(RichText::new("Advanced").color(sc.on_surface_variant)).show(ui, |ui| {
                field_label(ui, &sc, "API base URL");
                ui.add(egui::TextEdit::singleline(&mut self.settings.base_url).margin(Margin::symmetric(14, 10)).desired_width(f32::INFINITY));
            });
            if let Some(e) = &self.account.error {
                ui.add_space(6.0);
                egui::Frame::new().fill(sc.error_container).corner_radius(CornerRadius::same(12)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("⚠ {e}")).color(sc.on_error_container));
                });
            }
            ui.add_space(12.0);
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 40.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ok = !self.account.key.trim().is_empty() && !self.account.busy;
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.add_enabled(ok, sc.filled(if self.account.busy { "Connecting..." } else { "Connect" })).clicked() || enter) && ok {
                    go = Some(self.account.key.clone());
                }
                if ui.add(sc.text_button("Not now", sc.primary)).clicked() {
                    close = true;
                }
            });
        });
        if let Some(k) = go {
            self.connect(k, true);
        }
        if disconnect {
            self.client = None;
            self.automations.clear();
            self.selected = None;
            self.editor = Editor::empty();
            self.settings.api_key.clear();
            self.settings.save();
        }
        if close {
            self.account.open = false;
            self.settings.save();
        }
    }

    fn snackbar(&mut self, ctx: &egui::Context) {
        let Some(t) = &self.toast else { return };
        if t.at.elapsed() >= Duration::from_secs(if t.error { 8 } else { 4 }) {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(250));
        let sc = theme::scheme(ctx);
        let (bg, fg) = if t.error { (sc.error_container, sc.on_error_container) } else { (sc.on_surface, sc.surface) };
        let mut dismiss = false;
        egui::Area::new(egui::Id::new("snackbar"))
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -20.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new().fill(bg).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(16, 12)).shadow(ctx.style().visuals.popup_shadow).show(ui, |ui| {
                    ui.set_max_width(560.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&t.text).color(fg));
                        ui.add_space(12.0);
                        if ui.add(sc.text_button("Dismiss", if t.error { sc.error } else { sc.primary_container })).clicked() {
                            dismiss = true;
                        }
                    });
                });
            });
        if dismiss {
            self.toast = None;
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(m) = self.rx.try_recv() {
            self.handle(m);
        }
        if !self.sized {
            self.sized = true;
            let r = ctx.screen_rect();
            if r.width() < 800.0 || r.height() < 500.0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1240.0, 780.0)));
            }
        }
        // follow the open run while it's live
        let live = self.run.as_ref().is_some_and(|r| crate::run::is_live(&r.status));
        if self.client.is_some() && live {
            let every = Duration::from_millis(self.settings.poll_ms.clamp(400, 10_000));
            if self.last_poll.is_none_or(|t| t.elapsed() >= every) {
                self.poll_run();
                if self.runs.first().is_some_and(|r| crate::run::is_finished(&r.status)) {
                    self.load_runs();
                }
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        self.top_bar(ctx);
        crate::ui::show(self, ctx);
        self.account_dialog(ctx);
        self.snackbar(ctx);
    }
}
