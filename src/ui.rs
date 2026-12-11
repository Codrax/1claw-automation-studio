use crate::api::{Automation, Run};
use crate::app::{App, Tab};
use crate::canvas::{self, Hit, Overlay};
use crate::diff::{self, Kind};
use crate::run::{self, StepState};
use crate::spec::{self, Spec};
use crate::theme::{self, Role, Scheme, chip, dialog, field_label, segmented};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};
use serde_json::{Value, json};
use std::time::Duration;

fn right_row(ui: &mut egui::Ui, h: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), h), egui::Layout::right_to_left(egui::Align::Center), add);
}

fn code_view(ui: &mut egui::Ui, sc: &Scheme, text: &str, rows: usize) {
    egui::Frame::new().fill(sc.surface_container_highest).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(8)).show(ui, |ui| {
        let mut t = text;
        ui.add(egui::TextEdit::multiline(&mut t).font(egui::TextStyle::Monospace).frame(false).desired_rows(rows).desired_width(f32::INFINITY));
    });
}

fn status_color(sc: &Scheme, s: &str) -> Color32 {
    match s {
        "success" => sc.success,
        "completed_with_skips" => theme::mix(sc.success, sc.outline, 0.4),
        "failed" | "timed_out" => sc.error,
        "running" => sc.primary,
        s if run::is_parked(s) => canvas::effect_color(sc, "park"),
        _ => sc.outline,
    }
}

fn status_text(s: &str) -> &str {
    match s {
        "awaiting_approval" => "needs approval",
        "awaiting_callback" => "waiting for callback",
        "completed_with_skips" => "done, with skips",
        other => other,
    }
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let sc = theme::scheme(ctx);
    drawer(app, ctx, &sc);
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(sc.surface_container_low).inner_margin(Margin { left: 0, right: 12, top: 0, bottom: 12 }))
        .show(ctx, |ui| {
            egui::Frame::new().fill(sc.surface).corner_radius(CornerRadius::same(24)).inner_margin(Margin::same(18)).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                if app.client.is_none() {
                    empty(ui, &sc, "🔑", "Connect your 1Claw account", "Automation Studio edits and runs the automations in your 1Claw org.");
                    if ui.add(sc.filled("🔑  Connect 1Claw")).clicked() {
                        app.account.open = true;
                    }
                    return;
                }
                let Some(a) = app.current().cloned() else {
                    empty(ui, &sc, "⚡", "No automation selected", "Pick one on the left, or start a new one from a preset.");
                    if ui.add(sc.filled("+  New automation")).clicked() {
                        app.open_new();
                    }
                    return;
                };
                header(app, ui, &sc, &a);
                ui.add_space(6.0);
                match app.tab {
                    Tab::Canvas => canvas_tab(app, ui, &sc, &a),
                    Tab::Raw => raw_tab(app, ui, &sc),
                    Tab::Runs => runs_tab(app, ui, &sc, &a),
                    Tab::Versions => versions_tab(app, ui, &sc),
                }
            });
        });
    dialogs(app, ctx, &sc);
}

fn empty(ui: &mut egui::Ui, sc: &Scheme, icon: &str, title: &str, sub: &str) {
    ui.add_space(60.0);
    ui.vertical_centered(|ui| {
        theme::icon_tile(ui, sc, icon, 64.0);
        ui.add_space(8.0);
        ui.label(RichText::new(title).size(22.0).color(sc.on_surface));
        ui.label(RichText::new(sub).color(sc.on_surface_variant));
        ui.add_space(10.0);
    });
}

// --- left list ---

fn drawer(app: &mut App, ctx: &egui::Context, sc: &Scheme) {
    egui::SidePanel::left("autos")
        .resizable(true)
        .show_separator_line(false)
        .default_width(272.0)
        .width_range(220.0..=380.0)
        .frame(sc.panel(sc.surface_container_low).inner_margin(Margin::symmetric(12, 12)))
        .show(ctx, |ui| {
            let b = sc.filled("+   New automation").min_size(egui::vec2(ui.available_width(), 48.0)).corner_radius(CornerRadius::same(16));
            if ui.add_enabled(app.client.is_some(), b).clicked() {
                app.open_new();
            }
            ui.add_space(10.0);
            let on = app.automations.iter().filter(|a| a.is_active).count();
            ui.label(RichText::new(format!("AUTOMATIONS · {} · {on} on", app.automations.len())).small().strong().color(sc.on_surface_variant));
            ui.add_space(4.0);
            let mut clicked = None;
            egui::ScrollArea::vertical().show(ui, |ui| {
                for a in &app.automations {
                    let sel = app.selected.as_deref() == Some(a.id.as_str());
                    if item(ui, sc, a, sel).clicked() {
                        clicked = Some(a.id.clone());
                    }
                }
            });
            if let Some(id) = clicked {
                app.select(&id);
            }
        });
}

fn item(ui: &mut egui::Ui, sc: &Scheme, a: &Automation, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 58.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bg = if selected {
            sc.secondary_container
        } else if resp.hovered() {
            theme::mix(sc.surface_container_low, sc.on_surface, 0.08)
        } else {
            sc.surface_container_low
        };
        p.rect_filled(rect, CornerRadius::same(18), bg);
        let ic = egui::pos2(rect.left() + 24.0, rect.center().y);
        let st = a.last_run_status.clone().unwrap_or_default();
        let dot = if a.is_active { status_color(sc, &st) } else { sc.outline_variant };
        p.circle_filled(ic, 15.0, dot.gamma_multiply(0.2));
        p.text(ic, egui::Align2::CENTER_CENTER, canvas::trigger_icon(&a.trigger_type), egui::FontId::proportional(14.0), if a.is_active { dot } else { sc.outline });
        if st == "running" || run::is_parked(&st) {
            let t = ui.input(|i| i.time) as f32;
            p.circle_stroke(ic, 16.0 + 2.0 * (t * 3.0).sin().abs(), Stroke::new(1.5f32, dot.gamma_multiply(0.6)));
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        let fg = if selected { sc.on_secondary_container } else if a.is_active { sc.on_surface } else { sc.on_surface_variant };
        let x = rect.left() + 48.0;
        let last = match (&a.last_run_status, &a.last_run_at) {
            (Some(s), Some(at)) => format!("{} · {}", status_text(s), run::ago(at)),
            _ => "never ran".into(),
        };
        let sub = if a.is_active { last } else { format!("off · {last}") };
        let clip = p.with_clip_rect(rect.shrink(4.0));
        clip.text(egui::pos2(x, rect.center().y - 9.0), egui::Align2::LEFT_CENTER, &a.name, egui::FontId::proportional(14.5), fg);
        clip.text(egui::pos2(x, rect.center().y + 10.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(11.5), sc.on_surface_variant);
    }
    resp
}

// --- header ---

fn header(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, a: &Automation) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(&a.name).size(22.0).color(sc.on_surface));
        let trig = match a.trigger_type.as_str() {
            "cron" => format!("{} cron {}", canvas::trigger_icon("cron"), a.cron_expr.as_deref().unwrap_or("?")),
            t => format!("{} {t}", canvas::trigger_icon(t)),
        };
        chip(ui, sc, &trig, Role::Secondary);
        chip(ui, sc, &format!("v{}", a.spec_version.unwrap_or(1)), Role::Neutral);
        let mut on = a.is_active;
        if ui.checkbox(&mut on, RichText::new("on").color(sc.on_surface_variant)).on_hover_text("When off, cron / webhook / events don't start runs").changed() {
            app.set_active(on);
        }
        right_row(ui, 40.0, |ui| {
            ui.menu_button(RichText::new("⚙").size(16.0), |ui| {
                if ui.button("📋  Copy as JSON (for apply)").clicked() {
                    ui.ctx().copy_text(serde_json::to_string_pretty(&crate::cli::export_doc(a)).unwrap_or_default());
                    app.info("Copied. automation-studio apply reads this format.");
                    ui.close_menu();
                }
                if ui.button(RichText::new("🗑  Delete automation").color(sc.error)).clicked() {
                    app.confirm_delete = true;
                    ui.close_menu();
                }
            });
            let dirty = app.editor.dirty();
            let errs = spec::errors(&app.editor.issues);
            let save = ui.add_enabled(dirty && errs == 0, sc.filled("💾  Save"));
            let save = if errs > 0 && dirty { save.on_disabled_hover_text(format!("{errs} error(s) to fix first")) } else { save };
            if save.clicked() {
                app.save();
            }
            if ui.add_enabled(!app.dry_busy && !app.editor.spec.steps.is_empty(), sc.tonal("🔍  Dry run")).on_hover_text("Preview what the current (unsaved) spec would do. Nothing is executed.").clicked() {
                app.dry_run();
            }
            let run_label = if dirty { "▶  Run saved" } else { "▶  Run now" };
            if ui.add(sc.tonal(run_label)).on_hover_text("POST /trigger: starts a run of the saved spec").clicked() {
                app.trigger();
            }
        });
    });
    if a.trigger_type == "webhook" {
        webhook_row(app, ui, sc, a);
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        segmented(ui, sc, &mut app.tab, &[(Tab::Canvas, "Canvas"), (Tab::Raw, "Spec JSON"), (Tab::Runs, "Runs"), (Tab::Versions, "Versions")]);
        if app.editor.dirty() {
            let errs = spec::errors(&app.editor.issues);
            chip(ui, sc, &if errs > 0 { format!("unsaved · {errs} error(s)") } else { "unsaved changes".into() }, if errs > 0 { Role::Error } else { Role::Tertiary });
            ui.add(egui::TextEdit::singleline(&mut app.editor.note).hint_text("version note").desired_width(150.0).margin(Margin::symmetric(10, 6)));
            if ui.add(sc.text_button("Revert", sc.primary)).clicked() {
                app.load_editor();
            }
        }
    });
}

/// keeps the url readable in one line: the automation id gets shortened
fn short_url(u: &str, id: &str) -> String {
    if id.len() > 12 { u.replace(id, &format!("{}…", &id[..8])) } else { u.to_string() }
}

fn webhook_row(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, a: &Automation) {
    let full = app.webhook_url.as_ref().filter(|(id, _)| *id == a.id).map(|(_, u)| u.clone());
    egui::Frame::new().fill(sc.surface_container).corner_radius(CornerRadius::same(14)).inner_margin(Margin::symmetric(12, 4)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("🔗 POST").small().strong().color(sc.on_surface_variant));
            let shown = match &full {
                Some(u) if app.webhook_reveal => u.clone(),
                Some(u) => crate::api::mask_token(u),
                None => crate::api::masked_webhook(&app.settings.base_url(), &a.id),
            };
            let w = (ui.available_width() - if full.is_some() { 300.0 } else { 120.0 }).max(80.0);
            ui.allocate_ui_with_layout(egui::vec2(w, 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(short_url(&shown, &a.id)).monospace().color(sc.on_surface)).truncate()).on_hover_text("the full URL is copied");
            });
            right_row(ui, 30.0, |ui| {
                if ui.add(sc.text_button("🔄 Rotate", sc.primary)).on_hover_text("New token, the old URL stops working").clicked() {
                    app.confirm_rotate = true;
                }
                if let Some(u) = &full {
                    if ui.add(sc.text_button("⎘ Copy", sc.primary)).clicked() {
                        ui.ctx().copy_text(u.clone());
                        app.info("Webhook URL copied");
                    }
                    let eye = if app.webhook_reveal { "Hide" } else { "Show" };
                    if ui.add(sc.text_button(eye, sc.on_surface_variant)).clicked() {
                        app.webhook_reveal = !app.webhook_reveal;
                    }
                    ui.label(RichText::new("shown once").small().color(sc.tertiary));
                } else if let Some(scheme) = &a.webhook_signature_scheme {
                    chip(ui, sc, &format!("signed · {scheme}"), Role::Success);
                }
            });
        });
        if full.is_none() {
            ui.label(RichText::new("1Claw only shows the token when it's created or rotated").small().color(sc.on_surface_variant));
        }
    });
}

// --- canvas tab ---

fn canvas_tab(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, a: &Automation) {
    egui::SidePanel::right("inspector")
        .resizable(true)
        .show_separator_line(false)
        .default_width(330.0)
        .width_range(260.0..=520.0)
        .frame(egui::Frame::new().inner_margin(Margin { left: 12, right: 0, top: 0, bottom: 0 }))
        .show_inside(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| inspector(app, ui, sc, a));
        });
    egui::CentralPanel::default().frame(egui::Frame::new()).show_inside(ui, |ui| {
        if let Some(d) = app.dry.clone() {
            dry_banner(app, ui, sc, &d);
        }
        let spec = app.editor.spec.clone();
        let issues = app.editor.issues.clone();
        let rect = ui.available_rect_before_wrap();
        let dry = app.dry.clone();
        let click = canvas::show(ui, sc, &spec, Some(a), &mut app.cam, app.editor.selected, Overlay::Edit { issues: &issues, dry: dry.as_ref() });
        if let Some(h) = click {
            if h != app.editor.selected {
                app.editor.bufs.clear();
            }
            app.editor.selected = h;
        }
        canvas_tools(app, ui, sc, rect);
        // keyboard: delete / move the selected step
        if let Some(Hit::Step(i)) = app.editor.selected {
            if !ui.ctx().wants_keyboard_input() {
                let (del, up, down) = ui.input(|k| (k.key_pressed(egui::Key::Delete), k.modifiers.alt && k.key_pressed(egui::Key::ArrowUp), k.modifiers.alt && k.key_pressed(egui::Key::ArrowDown)));
                if del {
                    remove_step(app, i);
                } else if up && i > 0 {
                    move_step(app, i, i - 1);
                } else if down && i + 1 < app.editor.spec.steps.len() {
                    move_step(app, i, i + 1);
                }
            }
        }
    });
}

fn canvas_tools(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, rect: egui::Rect) {
    // add step, top left
    let r = egui::Rect::from_min_size(rect.min + egui::vec2(12.0, 12.0), egui::vec2(150.0, 36.0));
    ui.put(r, |ui: &mut egui::Ui| {
        ui.menu_button(RichText::new("+  Add step").color(sc.on_primary_container), |ui| {
            ui.set_min_width(300.0);
            let after = match app.editor.selected {
                Some(Hit::Step(i)) => format!("inserted after step {i}"),
                Some(Hit::Trigger) => "inserted first".into(),
                _ => "added at the end".into(),
            };
            ui.label(RichText::new(after).small().color(sc.on_surface_variant));
            let catalog = app.catalog.clone();
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for t in &catalog {
                    let c = canvas::effect_color(sc, canvas::effect_of(&t.kind));
                    let b = ui.add(egui::Button::new(RichText::new(format!("{}  {}", canvas::icon(&t.kind), t.kind)).color(c)).frame(false));
                    let b = b.on_hover_text(&t.description);
                    if b.clicked() {
                        let at = match app.editor.selected {
                            Some(Hit::Step(i)) => i + 1,
                            Some(Hit::Trigger) => 0,
                            _ => app.editor.spec.steps.len(),
                        };
                        let s = spec::new_step(t, &app.editor.spec.steps);
                        app.editor.spec.insert_step(at, s);
                        app.editor.selected = Some(Hit::Step(at));
                        app.editor.bufs.clear();
                        app.edited();
                        ui.close_menu();
                    }
                }
            });
        })
        .response
    });
    // zoom controls, bottom right
    let r = egui::Rect::from_min_size(egui::pos2(rect.right() - 150.0, rect.bottom() - 46.0), egui::vec2(140.0, 36.0));
    ui.put(r, |ui: &mut egui::Ui| {
        ui.horizontal(|ui| {
            if ui.add(sc.tonal("−")).clicked() {
                app.cam.zoom = (app.cam.zoom / 1.2).max(0.3);
                app.cam.user = true;
            }
            if ui.add(sc.tonal("+")).clicked() {
                app.cam.zoom = (app.cam.zoom * 1.2).min(2.5);
                app.cam.user = true;
            }
            if ui.add(sc.tonal("Fit")).clicked() {
                app.cam.fit = true;
            }
        })
        .response
    });
}

fn dry_banner(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, d: &crate::api::DryRun) {
    let ran = d.steps.iter().filter(|s| s.skipped_by.is_none()).count();
    let (bg, fg) = if d.ok && d.error.is_none() { (sc.primary_container, sc.on_primary_container) } else { (sc.tertiary_container, sc.on_tertiary_container) };
    egui::Frame::new().fill(bg).corner_radius(CornerRadius::same(14)).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("🔍 Dry run").strong().color(fg));
            right_row(ui, 30.0, |ui| {
                if ui.add(sc.text_button("✖ Clear", fg)).clicked() {
                    app.dry = None;
                }
                if ui.add(sc.text_button("⟳ Again", fg)).clicked() {
                    app.dry_run();
                }
                let w = (ui.available_width() - 8.0).clamp(60.0, 200.0);
                ui.add(egui::TextEdit::singleline(&mut app.dry_input).font(egui::TextStyle::Monospace).desired_width(w).hint_text("trigger input {}"))
                    .on_hover_text("Simulated trigger payload, seen as {{trigger.*}}");
            });
        });
        let mut parts = vec![format!("{ran} of {} steps on the path", d.steps.len())];
        if d.parks > 0 {
            parts.push(format!("{} park{}", d.parks, if d.parks == 1 { "" } else { "s" }));
        }
        if let Some(c) = d.budget.get("estimated_cost_cents").and_then(Value::as_i64) {
            let cap = d.budget.get("max_cost_cents").and_then(Value::as_i64).map(|m| format!(" of a {m}¢ cap")).unwrap_or_default();
            parts.push(format!("~{c}¢{cap}"));
        }
        parts.push(if d.warnings.is_empty() { "no warnings".into() } else { format!("{} warning(s)", d.warnings.len()) });
        ui.add(egui::Label::new(RichText::new(parts.join(" · ")).small().color(fg)).wrap());
        for w in d.warnings.iter().take(3) {
            ui.add(egui::Label::new(RichText::new(format!("⚠ {w}")).small().color(fg)).wrap());
        }
        if let Some(e) = &d.error {
            ui.add(egui::Label::new(RichText::new(format!("✖ {e}")).small().color(fg)).wrap());
        }
    });
    ui.add_space(6.0);
}

fn move_step(app: &mut App, from: usize, to: usize) {
    app.editor.spec.move_step(from, to);
    app.editor.selected = Some(Hit::Step(to));
    app.editor.bufs.clear();
    app.edited();
}

fn remove_step(app: &mut App, i: usize) {
    app.editor.spec.remove_step(i);
    app.editor.selected = None;
    app.editor.bufs.clear();
    app.edited();
}

fn inspector(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, a: &Automation) {
    match app.editor.selected {
        Some(Hit::Step(i)) if i < app.editor.spec.steps.len() => step_editor(app, ui, sc, i),
        Some(Hit::Trigger) => trigger_editor(app, ui, sc, a),
        _ => overview(app, ui, sc, a),
    }
}

fn section(ui: &mut egui::Ui, sc: &Scheme, title: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).small().strong().color(sc.primary));
}

fn issues_box(ui: &mut egui::Ui, sc: &Scheme, issues: &[&spec::Issue]) {
    for i in issues {
        let (bg, fg) = if i.error { (sc.error_container, sc.on_error_container) } else { (sc.tertiary_container, sc.on_tertiary_container) };
        egui::Frame::new().fill(bg).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(10, 5)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let at = i.step.map(|s| format!("step {s}: ")).unwrap_or_default();
            ui.label(RichText::new(format!("{} {at}{}", if i.error { "✖" } else { "⚠" }, i.msg)).small().color(fg));
        });
    }
}

fn overview(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, a: &Automation) {
    ui.label(RichText::new("Workflow").size(18.0).color(sc.on_surface));
    ui.label(RichText::new("Click a node to edit it. Drag to pan, scroll to zoom, double-click to fit.").small().color(sc.on_surface_variant));
    ui.add_space(6.0);
    let n = app.editor.spec.steps.len();
    ui.horizontal_wrapped(|ui| {
        chip(ui, sc, &format!("{n} steps"), Role::Neutral);
        let parks = app.editor.spec.steps.iter().filter(|s| matches!(spec::step_type(s), "approval_request" | "wait")).count();
        if parks > 0 {
            chip(ui, sc, &format!("{parks} park"), Role::Tertiary);
        }
        let net = app.editor.spec.steps.iter().filter(|s| canvas::effect_of(spec::step_type(s)) == "network").count();
        if net > 0 {
            chip(ui, sc, &format!("{net} network"), Role::Secondary);
        }
        if let Some(an) = &a.agent_name {
            chip(ui, sc, &format!("👤 {an}"), Role::Neutral);
        }
    });
    section(ui, sc, "CHECKS");
    let issues: Vec<&spec::Issue> = app.editor.issues.iter().collect();
    if issues.is_empty() {
        ui.label(RichText::new("✔ spec looks fine").color(sc.success));
    } else {
        issues_box(ui, sc, &issues);
    }
    if let Some(sw) = app.editor.spec.wrapper.as_ref().filter(|w| !w.is_empty()) {
        section(ui, sc, "SPEC SETTINGS");
        code_view(ui, sc, &serde_json::to_string_pretty(&Value::Object(sw.clone())).unwrap_or_default(), 2);
    }
    section(ui, sc, "STATS (30 DAYS)");
    ui.label(RichText::new(format!(
        "{} runs · {} ok",
        a.total_runs.map(|x| x.to_string()).unwrap_or_else(|| "-".into()),
        a.success_rate.map(|x| format!("{x:.0}%")).unwrap_or_else(|| "-".into())
    ))
    .color(sc.on_surface_variant));
    if let Some(nx) = &a.next_run_at {
        ui.label(RichText::new(format!("next run {}", run::ago(nx))).color(sc.on_surface_variant));
    }
}

fn trigger_editor(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, a: &Automation) {
    ui.horizontal(|ui| {
        theme::icon_tile(ui, sc, canvas::trigger_icon(&a.trigger_type), 40.0);
        ui.vertical(|ui| {
            ui.label(RichText::new("Trigger").size(18.0).color(sc.on_surface));
            ui.label(RichText::new(&a.trigger_type).color(sc.on_surface_variant));
        });
    });
    section(ui, sc, "NAME");
    ui.add(egui::TextEdit::singleline(&mut app.editor.name).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)));
    if a.trigger_type == "cron" {
        section(ui, sc, "SCHEDULE (CRON)");
        ui.add(egui::TextEdit::singleline(&mut app.editor.cron).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)));
        ui.label(RichText::new(cron_words(&app.editor.cron)).small().color(sc.on_surface_variant));
    }
    section(ui, sc, "TIMEZONE");
    ui.add(egui::TextEdit::singleline(&mut app.editor.timezone).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)));
    if let Some(ef) = &a.event_filter {
        section(ui, sc, "EVENT FILTER");
        code_view(ui, sc, &serde_json::to_string_pretty(ef).unwrap_or_default(), 3);
    }
    section(ui, sc, "TEMPLATES");
    ui.label(RichText::new("{{trigger.*}} is the trigger payload (webhook body, event, or --input). {{run.*}} has id and started_at.").small().color(sc.on_surface_variant));
}

/// a few common cron shapes in words, otherwise nothing fancy
pub fn cron_words(c: &str) -> String {
    let f: Vec<&str> = c.split_whitespace().collect();
    if f.len() != 5 {
        return "5 fields: minute hour day month weekday".into();
    }
    let days = match f[4] {
        "*" => "every day".to_string(),
        "1-5" => "weekdays".into(),
        "1" => "Mondays".into(),
        "0" | "7" => "Sundays".into(),
        d => format!("weekday {d}"),
    };
    match (f[0], f[1], f[2], f[3]) {
        (m, "*", "*", "*") if m.starts_with("*/") => format!("every {} minutes", &m[2..]),
        (m, h, "*", "*") if m.parse::<u32>().is_ok() && h.parse::<u32>().is_ok() => format!("{days} at {h:0>2}:{m:0>2} (timezone below)"),
        (m, h, d, "*") if m.parse::<u32>().is_ok() && h.parse::<u32>().is_ok() && d.parse::<u32>().is_ok() => format!("day {d} of every month at {h:0>2}:{m:0>2}"),
        _ => format!("cron: {c}"),
    }
}

fn step_editor(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, i: usize) {
    let mut st = app.editor.spec.steps[i].clone();
    let kind = spec::step_type(&st).to_string();
    let cat = app.catalog.iter().find(|t| t.kind == kind).cloned();
    let n = app.editor.spec.steps.len();
    let accent = canvas::effect_color(sc, canvas::effect_of(&kind));
    let mut changed = false;
    let mut action: Option<&str> = None;

    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
        ui.painter().rect_filled(r, CornerRadius::same(12), accent.gamma_multiply(0.2));
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, canvas::icon(&kind), egui::FontId::proportional(20.0), accent);
        ui.vertical(|ui| {
            ui.label(RichText::new(format!("Step {i}")).size(18.0).color(sc.on_surface));
            ui.label(RichText::new(&kind).monospace().color(accent));
        });
    });
    if let Some(t) = &cat {
        ui.label(RichText::new(&t.description).small().color(sc.on_surface_variant));
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(i > 0, sc.tonal("⏶")).on_hover_text("Move up (Alt+Up)").clicked() {
            action = Some("up");
        }
        if ui.add_enabled(i + 1 < n, sc.tonal("⏷")).on_hover_text("Move down (Alt+Down)").clicked() {
            action = Some("down");
        }
        if ui.add(sc.tonal("⎘")).on_hover_text("Duplicate").clicked() {
            action = Some("dup");
        }
        if ui.add(sc.text_button("🗑 Delete", sc.error)).on_hover_text("Delete key").clicked() {
            action = Some("del");
        }
    });
    let mine: Vec<&spec::Issue> = app.editor.issues.iter().filter(|x| x.step == Some(i)).collect();
    if !mine.is_empty() {
        ui.add_space(4.0);
        issues_box(ui, sc, &mine);
    }

    section(ui, sc, "NAME");
    let mut name = spec::step_name(&st).unwrap_or("").to_string();
    if ui.add(egui::TextEdit::singleline(&mut name).hint_text(kind.replace('_', " ")).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8))).changed() {
        if name.is_empty() {
            st.remove("name");
        } else {
            st.insert("name".into(), json!(name));
        }
        changed = true;
    }

    // fields: catalog order first, then whatever else the step has
    let mut keys: Vec<String> = cat.as_ref().map(|t| t.fields.iter().map(|f| f.name.clone()).filter(|k| st.contains_key(k)).collect()).unwrap_or_default();
    for k in st.keys() {
        if !["type", "name", "on_error"].contains(&k.as_str()) && !keys.contains(k) {
            keys.push(k.clone());
        }
    }
    for key in keys {
        let field = cat.as_ref().and_then(|t| t.fields.iter().find(|f| f.name == key));
        let required = field.is_some_and(|f| f.required);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}{}", key.to_uppercase(), if required { " *" } else { "" })).small().strong().color(sc.primary));
            if !required {
                right_row(ui, 20.0, |ui| {
                    if ui.add(sc.text_button("✖", sc.on_surface_variant)).on_hover_text("remove field").clicked() {
                        st.remove(&key);
                        changed = true;
                    }
                });
            }
        });
        let Some(v) = st.get(&key).cloned() else { continue };
        if kind == "condition" && key == "else" {
            let cur = match &v {
                Value::String(s) => s.clone(),
                Value::Number(x) => format!("step {x}"),
                other => other.to_string(),
            };
            egui::ComboBox::from_id_salt(("else", i)).selected_text(&cur).width(ui.available_width() - 10.0).show_ui(ui, |ui| {
                for (lab, val) in [("stop", json!("stop")), ("continue", json!("continue"))] {
                    if ui.selectable_label(cur == lab, lab).clicked() {
                        st.insert(key.clone(), val);
                        changed = true;
                    }
                }
                for j in (i + 1)..n {
                    let lab = format!("step {j} · {}", spec::label(&app.editor.spec.steps[j], j));
                    if ui.selectable_label(cur == format!("step {j}"), lab).clicked() {
                        st.insert(key.clone(), json!(j));
                        changed = true;
                    }
                }
            });
            ui.label(RichText::new("where the run goes when the condition is false").small().color(sc.on_surface_variant));
            continue;
        }
        match v {
            Value::String(mut s) => {
                let long = s.len() > 38 || s.contains('\n');
                let hint = field.map(|f| f.hint.clone()).unwrap_or_default();
                let te = if long { egui::TextEdit::multiline(&mut s).desired_rows(2) } else { egui::TextEdit::singleline(&mut s) };
                if ui.add(te.font(egui::TextStyle::Monospace).hint_text(hint).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8))).changed() {
                    st.insert(key.clone(), Value::String(s));
                    changed = true;
                }
            }
            other => {
                let bk = format!("{i}/{key}");
                let buf = app.editor.bufs.entry(bk).or_insert_with(|| serde_json::to_string_pretty(&other).unwrap_or_default());
                let r = ui.add(egui::TextEdit::multiline(buf).font(egui::TextStyle::Monospace).desired_rows(1).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)));
                match serde_json::from_str::<Value>(buf) {
                    Ok(nv) => {
                        if r.changed() && nv != other {
                            st.insert(key.clone(), nv);
                            changed = true;
                        }
                    }
                    Err(_) => {
                        ui.label(RichText::new("not valid JSON yet").small().color(sc.error));
                    }
                }
            }
        }
    }
    // optional fields from the catalog that aren't set
    if let Some(t) = &cat {
        let missing: Vec<_> = t.fields.iter().filter(|f| !st.contains_key(&f.name)).cloned().collect();
        if !missing.is_empty() {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for f in missing {
                    if ui.add(sc.text_button(&format!("+ {}", f.name), sc.primary)).on_hover_text(&f.hint).clicked() {
                        let v = match f.hint.trim() {
                            h if h.starts_with('{') || h.starts_with('[') => serde_json::from_str(h).unwrap_or(json!(h)),
                            h => json!(h),
                        };
                        st.insert(f.name.clone(), v);
                        changed = true;
                    }
                }
            });
        }
    }

    section(ui, sc, "ON ERROR");
    let oe = st.get("on_error").cloned();
    let cur_action = match &oe {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(o)) => o.get("action").and_then(Value::as_str).unwrap_or("fail").to_string(),
        _ => "default".into(),
    };
    let mut pick = cur_action.clone();
    ui.horizontal_wrapped(|ui| {
        for a in ["default", "fail", "continue", "retry", "skip"] {
            if ui.selectable_label(pick == a, a).clicked() {
                pick = a.to_string();
            }
        }
    });
    if pick != cur_action {
        if pick == "default" {
            st.remove("on_error");
        } else if pick == "retry" {
            st.insert("on_error".into(), json!({"action": "retry", "max_attempts": 3, "backoff_secs": 30}));
        } else {
            st.insert("on_error".into(), json!({"action": pick}));
        }
        changed = true;
    }
    if let Some(Value::Object(mut o)) = st.get("on_error").cloned() {
        if o.get("action").and_then(Value::as_str) == Some("retry") {
            let mut att = o.get("max_attempts").and_then(Value::as_i64).unwrap_or(3);
            let mut back = o.get("backoff_secs").and_then(Value::as_i64).unwrap_or(30);
            ui.horizontal(|ui| {
                let a = ui.add(egui::DragValue::new(&mut att).range(1..=10).prefix("attempts "));
                let b = ui.add(egui::DragValue::new(&mut back).range(0..=3600).prefix("backoff ").suffix(" s"));
                if a.changed() || b.changed() {
                    o.insert("max_attempts".into(), json!(att));
                    o.insert("backoff_secs".into(), json!(back));
                    st.insert("on_error".into(), Value::Object(o));
                    changed = true;
                }
            });
        }
    } else if pick == "default" {
        ui.label(RichText::new("the run fails on an error").small().color(sc.on_surface_variant));
    }

    // what the dry run said about this step
    if let Some(ds) = app.dry.as_ref().and_then(|d| d.steps.iter().find(|s| s.index == i)).cloned() {
        section(ui, sc, "DRY RUN");
        ui.horizontal_wrapped(|ui| {
            chip(ui, sc, &ds.effect, Role::Secondary);
            match &ds.skipped_by {
                Some(sb) => chip(ui, sc, &format!("skipped by {sb}"), Role::Neutral),
                None => chip(ui, sc, "on the path", Role::Primary),
            }
            if !ds.known {
                chip(ui, sc, "unknown type", Role::Error);
            }
            if let Some(b) = &ds.budget_exceeded {
                chip(ui, sc, &format!("over budget: {b}"), Role::Error);
            }
        });
        for u in &ds.unresolved_templates {
            ui.label(RichText::new(format!("⚠ {{{{{u}}}}} resolves to nothing")).small().color(sc.tertiary));
        }
        ui.label(RichText::new("resolved").small().color(sc.on_surface_variant));
        code_view(ui, sc, &serde_json::to_string_pretty(&ds.resolved).unwrap_or_default(), 3);
    }

    if changed {
        app.editor.spec.steps[i] = st;
        app.edited();
    }
    match action {
        Some("up") => move_step(app, i, i - 1),
        Some("down") => move_step(app, i, i + 1),
        Some("dup") => {
            let mut s = app.editor.spec.steps[i].clone();
            if let Some(nm) = spec::step_name(&s).map(str::to_string) {
                s.insert("name".into(), json!(format!("{nm} copy")));
            }
            app.editor.spec.insert_step(i + 1, s);
            app.editor.selected = Some(Hit::Step(i + 1));
            app.editor.bufs.clear();
            app.edited();
        }
        Some("del") => remove_step(app, i),
        _ => {}
    }
}

// --- raw json tab ---

fn raw_tab(app: &mut App, ui: &mut egui::Ui, sc: &Scheme) {
    ui.horizontal(|ui| {
        let mut edit = app.editor.raw_edit;
        segmented(ui, sc, &mut edit, &[(false, "Read-only"), (true, "Edit")]);
        if edit != app.editor.raw_edit {
            app.editor.raw_edit = edit;
            app.editor.raw_text = app.editor.spec.pretty();
            app.editor.raw_error = None;
            app.editor.raw_issues.clear();
        }
        right_row(ui, 40.0, |ui| {
            if ui.add(sc.text_button("⎘ Copy", sc.primary)).clicked() {
                ui.ctx().copy_text(app.editor.spec.pretty());
                app.info("Spec copied");
            }
            if app.editor.raw_edit {
                let ok = app.editor.raw_error.is_none() && Spec::parse(&app.editor.raw_text).is_ok_and(|s| s != app.editor.spec);
                if ui.add_enabled(ok, sc.filled("Apply to canvas")).clicked() {
                    if let Ok(s) = Spec::parse(&app.editor.raw_text) {
                        app.editor.spec = s;
                        app.editor.bufs.clear();
                        app.editor.raw_edit = false;
                        app.edited();
                        app.tab = Tab::Canvas;
                        app.cam.fit = true;
                    }
                }
                if ui.add(sc.text_button("Reset text", sc.on_surface_variant)).clicked() {
                    app.editor.raw_text = app.editor.spec.pretty();
                    app.editor.raw_error = None;
                    app.editor.raw_issues.clear();
                }
            }
        });
    });
    ui.add_space(6.0);
    if app.editor.raw_edit {
        let status_h = 26.0 + 26.0 * app.editor.raw_issues.len().min(4) as f32;
        let h = (ui.available_height() - status_h - 10.0).max(120.0);
        egui::Frame::new().fill(sc.surface_container_highest).corner_radius(CornerRadius::same(14)).inner_margin(Margin::same(8)).show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(h).auto_shrink([false, false]).show(ui, |ui| {
                let r = ui.add(egui::TextEdit::multiline(&mut app.editor.raw_text).font(egui::TextStyle::Monospace).frame(false).code_editor().desired_width(f32::INFINITY).desired_rows(20));
                if r.changed() {
                    match Spec::parse(&app.editor.raw_text) {
                        Ok(s) => {
                            app.editor.raw_error = None;
                            app.editor.raw_issues = spec::validate(&s, &app.catalog);
                        }
                        Err(e) => {
                            app.editor.raw_error = Some(e);
                            app.editor.raw_issues.clear();
                        }
                    }
                }
            });
        });
        ui.add_space(4.0);
        match &app.editor.raw_error {
            Some(e) => {
                ui.label(RichText::new(format!("✖ {e}")).color(sc.error));
            }
            None if app.editor.raw_issues.is_empty() => {
                ui.label(RichText::new("✔ valid JSON, spec checks pass").color(sc.success));
            }
            None => {
                let v: Vec<&spec::Issue> = app.editor.raw_issues.iter().take(4).collect();
                issues_box(ui, sc, &v);
            }
        }
    } else {
        let text = app.editor.spec.pretty();
        egui::Frame::new().fill(sc.surface_container_highest).corner_radius(CornerRadius::same(14)).inner_margin(Margin::same(8)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                json_view(ui, sc, &text);
            });
        });
    }
}

/// read-only json with a little colour: keys, strings, templates, numbers
fn json_view(ui: &mut egui::Ui, sc: &Scheme, text: &str) {
    use egui::text::{LayoutJob, TextFormat};
    let font = egui::FontId::monospace(13.5);
    let mut job = LayoutJob::default();
    let tmpl = canvas::effect_color(sc, "park");
    for line in text.lines() {
        let mut rest = line;
        while !rest.is_empty() {
            if let Some(start) = rest.find('"') {
                job.append(&rest[..start], 0.0, TextFormat::simple(font.clone(), sc.on_surface_variant));
                let after = &rest[start + 1..];
                let mut end = 0;
                let mut esc = false;
                for (k, ch) in after.char_indices() {
                    if esc {
                        esc = false;
                    } else if ch == '\\' {
                        esc = true;
                    } else if ch == '"' {
                        end = k;
                        break;
                    }
                    end = k + ch.len_utf8();
                }
                let s = &rest[start..(start + 2 + end).min(rest.len())];
                let tail = &rest[(start + 2 + end).min(rest.len())..];
                let is_key = tail.trim_start().starts_with(':');
                let color = if is_key { sc.primary } else if s.contains("{{") { tmpl } else { sc.success };
                job.append(s, 0.0, TextFormat::simple(font.clone(), color));
                rest = tail;
            } else {
                let c = if rest.trim().chars().next().is_some_and(|c| c.is_ascii_digit() || c == '-' || c == 't' || c == 'f' || c == 'n') { sc.tertiary } else { sc.on_surface_variant };
                job.append(rest, 0.0, TextFormat::simple(font.clone(), c));
                rest = "";
            }
        }
        job.append("\n", 0.0, TextFormat::simple(font.clone(), sc.on_surface));
    }
    ui.add(egui::Label::new(job).selectable(true).wrap_mode(egui::TextWrapMode::Extend));
}

// --- runs tab ---

fn runs_tab(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, a: &Automation) {
    egui::SidePanel::left("runlist")
        .resizable(false)
        .show_separator_line(false)
        .exact_width(250.0)
        .frame(egui::Frame::new().inner_margin(Margin { left: 0, right: 10, top: 0, bottom: 0 }))
        .show_inside(ui, |ui| {
            ui.label(RichText::new(format!("RUNS · {}", app.runs.len())).small().strong().color(sc.on_surface_variant));
            ui.add_space(4.0);
            let mut open = None;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                if app.runs.is_empty() {
                    ui.label(RichText::new("No runs yet. ▶ Run now starts one.").small().color(sc.on_surface_variant));
                }
                for r in &app.runs {
                    let sel = app.run_sel.as_deref() == Some(r.id.as_str());
                    if run_item(ui, sc, r, sel).clicked() {
                        open = Some(r.id.clone());
                    }
                }
            });
            if let Some(id) = open {
                app.open_run(&id);
            }
        });
    let Some(r) = app.run.clone() else {
        empty(ui, sc, "▶", "No run selected", "Pick a run to see each step, its logs and output.");
        return;
    };
    let spec = app.run_spec(&r);
    let states = run::step_states(&r, spec.steps.len());
    egui::SidePanel::right("rundetail")
        .resizable(true)
        .show_separator_line(false)
        .default_width(330.0)
        .width_range(260.0..=520.0)
        .frame(egui::Frame::new().inner_margin(Margin { left: 12, right: 0, top: 0, bottom: 0 }))
        .show_inside(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| run_detail(app, ui, sc, &r, &spec, &states));
        });
    egui::CentralPanel::default().frame(egui::Frame::new()).show_inside(ui, |ui| {
        if run::is_parked(&r.status) {
            parked_banner(app, ui, sc, &r, &spec);
        }
        let sel = app.run_step.map(Hit::Step);
        let click = canvas::show(ui, sc, &spec, Some(a), &mut app.run_cam, sel, Overlay::Run { states: &states });
        if let Some(h) = click {
            app.run_step = match h {
                Some(Hit::Step(i)) => Some(i),
                _ => None,
            };
        }
    });
}

fn run_item(ui: &mut egui::Ui, sc: &Scheme, r: &Run, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 50.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bg = if selected {
            sc.secondary_container
        } else if resp.hovered() {
            theme::mix(sc.surface, sc.on_surface, 0.06)
        } else {
            sc.surface
        };
        p.rect_filled(rect, CornerRadius::same(14), bg);
        let c = status_color(sc, &r.status);
        let dot = egui::pos2(rect.left() + 16.0, rect.center().y);
        if run::is_live(&r.status) {
            let t = ui.input(|i| i.time) as f32;
            p.circle_filled(dot, 6.0 + 3.0 * (t * 3.0).sin().abs(), c.gamma_multiply(0.25));
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        p.circle_filled(dot, 5.0, c);
        let fg = if selected { sc.on_secondary_container } else { sc.on_surface };
        let took = run::duration(&r.started_at, r.finished_at.as_deref()).unwrap_or_default();
        let clip = p.with_clip_rect(rect.shrink(3.0));
        clip.text(egui::pos2(rect.left() + 32.0, rect.center().y - 9.0), egui::Align2::LEFT_CENTER, status_text(&r.status), egui::FontId::proportional(14.0), fg);
        let src = r.trigger_source.clone().unwrap_or_default();
        clip.text(
            egui::pos2(rect.left() + 32.0, rect.center().y + 9.0),
            egui::Align2::LEFT_CENTER,
            format!("{} · {took} · {src}", run::ago(&r.started_at)),
            egui::FontId::proportional(11.5),
            sc.on_surface_variant,
        );
        clip.text(egui::pos2(rect.right() - 10.0, rect.center().y - 9.0), egui::Align2::RIGHT_CENTER, format!("v{}", r.spec_version.unwrap_or(0)), egui::FontId::monospace(11.0), sc.on_surface_variant);
    }
    resp
}

fn parked_banner(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, r: &Run, spec: &Spec) {
    let at = r.paused_at_step.unwrap_or(0).max(0) as usize;
    let label = spec.steps.get(at).map(|s| spec::label(s, at)).unwrap_or_default();
    let fg = sc.on_tertiary_container;
    egui::Frame::new().fill(sc.tertiary_container).corner_radius(CornerRadius::same(14)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let what = match r.paused_reason.as_deref() {
            Some("wait_until") => format!("⏳ Waiting at step {at}, \"{label}\""),
            Some("callback") => format!("🔗 Waiting for a callback at step {at}, \"{label}\""),
            _ => format!("✋ Waiting for approval at step {at}, \"{label}\""),
        };
        ui.add(egui::Label::new(RichText::new(what).strong().color(fg)).wrap());
        if let Some(exp) = &r.paused_expires_at {
            ui.label(RichText::new(format!("the clock is stopped · times out {}", run::ago(exp))).small().color(fg));
        }
        ui.horizontal(|ui| {
            if r.status == "awaiting_approval" && ui.add(sc.filled("✔  Approve & resume")).clicked() {
                app.approve_dlg = Some(r.id.clone());
                app.approve_payload.clear();
            }
            if ui.add(sc.text_button("Cancel run", sc.error)).clicked() {
                app.cancel(r.id.clone());
            }
        });
    });
    ui.add_space(6.0);
}

fn run_detail(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, r: &Run, spec: &Spec, states: &[StepState]) {
    let c = status_color(sc, &r.status);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 6.0, c);
        ui.label(RichText::new(status_text(&r.status)).size(18.0).color(sc.on_surface));
        if run::is_live(&r.status) {
            chip(ui, sc, "live", Role::Primary);
        }
    });
    let took = run::duration(&r.started_at, r.finished_at.as_deref()).unwrap_or_default();
    ui.label(RichText::new(format!("{} · took {took}", run::local_time(&r.started_at))).small().color(sc.on_surface_variant));
    ui.label(
        RichText::new(format!(
            "v{} · {} · {} tokens · {}¢",
            r.spec_version.unwrap_or(0),
            r.trigger_source.as_deref().unwrap_or("-"),
            r.tokens_used,
            r.cost_cents
        ))
        .small()
        .color(sc.on_surface_variant),
    );
    if let Some(p) = &r.parent_run_id {
        ui.label(RichText::new(format!("re-run of {}", &p[..p.len().min(8)])).small().color(sc.on_surface_variant));
    }
    if let Some(e) = &r.error {
        egui::Frame::new().fill(sc.error_container).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(e).small().color(sc.on_error_container));
        });
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if r.status == "running" && ui.add(sc.text_button("⛔ Cancel", sc.error)).clicked() {
            app.cancel(r.id.clone());
        }
        if r.status == "awaiting_approval" && ui.add(sc.filled("✔ Approve")).clicked() {
            app.approve_dlg = Some(r.id.clone());
            app.approve_payload.clear();
        }
        if run::is_finished(&r.status) && ui.add(sc.tonal("🔄 Re-run")).on_hover_text("Start over from step 0 on the same spec version").clicked() {
            app.rerun(r.id.clone(), 0);
        }
    });

    section(ui, sc, "STEPS");
    let results = run::parse_steps(&r.step_results);
    for (i, st) in states.iter().enumerate() {
        let sel = app.run_step == Some(i);
        let res = results.iter().find(|x| x.index == i);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::click());
        let p = ui.painter();
        if sel || resp.hovered() {
            p.rect_filled(rect, CornerRadius::same(10), if sel { sc.secondary_container } else { theme::mix(sc.surface, sc.on_surface, 0.06) });
        }
        let col = canvas::state_color(sc, *st);
        p.circle_filled(egui::pos2(rect.left() + 12.0, rect.center().y), 4.5, col);
        let name = spec.steps.get(i).map(|s| spec::label(s, i)).unwrap_or_default();
        p.with_clip_rect(rect).text(egui::pos2(rect.left() + 24.0, rect.center().y), egui::Align2::LEFT_CENTER, format!("{i}  {name}"), egui::FontId::proportional(13.5), sc.on_surface);
        let right = match (st, res.and_then(|x| x.duration_ms)) {
            (StepState::Done, Some(ms)) => run::fmt_ms(ms),
            (s, _) => s.label().to_string(),
        };
        p.text(egui::pos2(rect.right() - 8.0, rect.center().y), egui::Align2::RIGHT_CENTER, right, egui::FontId::proportional(11.5), col);
        if resp.clicked() {
            app.run_step = Some(i);
        }
    }
    let Some(i) = app.run_step else {
        ui.add_space(6.0);
        ui.label(RichText::new("Click a step for its logs and output.").small().color(sc.on_surface_variant));
        return;
    };
    let res = results.iter().find(|x| x.index == i).cloned();
    section(ui, sc, &format!("STEP {i} · {}", spec.steps.get(i).map(|s| spec::step_type(s).to_string()).unwrap_or_default().to_uppercase()));
    match res {
        None => {
            ui.label(RichText::new(match states.get(i) {
                Some(StepState::Running) => "running now…",
                Some(StepState::Parked) => "parked here",
                _ => "hasn't run",
            })
            .color(sc.on_surface_variant));
        }
        Some(x) => {
            ui.horizontal_wrapped(|ui| {
                chip(ui, sc, &x.status, if x.status == "failed" { Role::Error } else { Role::Success });
                if let Some(a) = x.attempts.filter(|a| *a > 1) {
                    chip(ui, sc, &format!("{a} attempts"), Role::Tertiary);
                }
                if let Some(ms) = x.duration_ms {
                    chip(ui, sc, &run::fmt_ms(ms), Role::Neutral);
                }
            });
            if let Some(e) = &x.error {
                ui.label(RichText::new(format!("✖ {e}")).color(sc.error));
            }
            if !x.logs.is_empty() {
                ui.label(RichText::new("log").small().color(sc.on_surface_variant));
                code_view(ui, sc, &x.logs.join("\n"), 2);
            }
            if !x.output.is_null() {
                ui.label(RichText::new("output").small().color(sc.on_surface_variant));
                code_view(ui, sc, &serde_json::to_string_pretty(&x.output).unwrap_or_default(), 2);
            }
        }
    }
    if run::is_finished(&r.status) && ui.add(sc.tonal(&format!("🔄  Re-run from step {i}"))).on_hover_text("New run, seeded with this run's results before this step").clicked() {
        app.rerun(r.id.clone(), i);
    }
}

// --- versions tab ---

fn versions_tab(app: &mut App, ui: &mut egui::Ui, sc: &Scheme) {
    let Some(vs) = app.versions.clone() else {
        ui.label(RichText::new("loading versions…").color(sc.on_surface_variant));
        return;
    };
    egui::SidePanel::left("verlist")
        .resizable(false)
        .show_separator_line(false)
        .exact_width(270.0)
        .frame(egui::Frame::new().inner_margin(Margin { left: 0, right: 12, top: 0, bottom: 0 }))
        .show_inside(ui, |ui| {
            ui.label(RichText::new(format!("VERSIONS · current v{}", vs.current_version)).small().strong().color(sc.on_surface_variant));
            ui.label(RichText::new("pick A (from) and B (to)").small().color(sc.on_surface_variant));
            ui.add_space(4.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for v in &vs.versions {
                    let (a, b) = app.diff_pick;
                    let picked = v.version == a || v.version == b;
                    egui::Frame::new()
                        .fill(if picked { sc.surface_container_high } else { sc.surface })
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("v{}", v.version)).strong().color(sc.on_surface));
                                if v.current {
                                    chip(ui, sc, "current", Role::Primary);
                                }
                                right_row(ui, 24.0, |ui| {
                                    if ui.selectable_label(b == v.version, "B").clicked() {
                                        app.diff_pick.1 = v.version;
                                    }
                                    if ui.selectable_label(a == v.version, "A").clicked() {
                                        app.diff_pick.0 = v.version;
                                    }
                                });
                            });
                            if let Some(n) = &v.note {
                                ui.label(RichText::new(n).small().color(sc.on_surface));
                            }
                            ui.label(RichText::new(format!("{} · {} · {}", run::ago(&v.created_at), v.created_by_type, &v.spec_hash[..v.spec_hash.len().min(8)])).small().color(sc.on_surface_variant));
                        });
                    ui.add_space(4.0);
                }
            });
        });
    let (va, vb) = app.diff_pick;
    let (Some(sa), Some(sb)) = (app.version_spec(va), app.version_spec(vb)) else {
        ui.label("pick two versions");
        return;
    };
    let d = diff::diff(&sa, &sb);
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("v{va}  ⏵  v{vb}")).size(18.0).color(sc.on_surface));
        ui.label(RichText::new(d.summary()).color(sc.on_surface_variant));
        right_row(ui, 40.0, |ui| {
            if va != vs.current_version && ui.add(sc.filled(&format!("⟲  Roll back to v{va}"))).clicked() {
                app.confirm_rollback = Some(va);
                app.rollback_note = format!("rollback to v{va}");
            }
            if ui.add(sc.tonal(&format!("Open v{va} in editor"))).on_hover_text("Loads it as unsaved changes; save to publish it as a new version").clicked() {
                app.editor.spec = sa.clone();
                app.editor.bufs.clear();
                app.edited();
                app.tab = Tab::Canvas;
                app.cam.fit = true;
            }
        });
    });
    ui.add_space(6.0);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for c in &d.settings {
            diff_row(ui, sc, Kind::Changed, "spec settings", "", "", std::slice::from_ref(c));
        }
        for row in &d.rows {
            let idx = match (row.old, row.new) {
                (Some(a), Some(b)) if a != b => format!("{a} ⏵ {b}"),
                (_, Some(b)) => format!("{b}"),
                (Some(a), None) => format!("{a}"),
                _ => String::new(),
            };
            diff_row(ui, sc, row.kind, &row.label, &row.step_type, &idx, &row.changes);
        }
    });
}

fn diff_row(ui: &mut egui::Ui, sc: &Scheme, kind: Kind, label: &str, step_type: &str, idx: &str, changes: &[diff::FieldChange]) {
    let (role, word, edge) = match kind {
        Kind::Same => (Role::Neutral, "same", sc.outline_variant),
        Kind::Changed => (Role::Tertiary, "changed", sc.tertiary),
        Kind::Added => (Role::Success, "added", sc.success),
        Kind::Removed => (Role::Error, "removed", sc.error),
        Kind::Moved => (Role::Secondary, "moved", sc.primary),
    };
    let fill = if kind == Kind::Same { sc.surface } else { sc.surface_container };
    let resp = egui::Frame::new().fill(fill).corner_radius(CornerRadius::same(12)).inner_margin(Margin { left: 16, right: 10, top: 6, bottom: 6 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(80.0, 22.0), egui::Layout::left_to_right(egui::Align::Center), |ui| chip(ui, sc, word, role));
            ui.allocate_ui_with_layout(egui::vec2(50.0, 22.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(RichText::new(idx).monospace().color(sc.on_surface_variant));
            });
            let col = if kind == Kind::Same { sc.on_surface_variant } else { sc.on_surface };
            ui.label(RichText::new(label).color(col));
            if !step_type.is_empty() {
                ui.label(RichText::new(format!("{} {step_type}", canvas::icon(step_type))).small().color(sc.on_surface_variant));
            }
        });
        for c in changes {
            let show = |v: &Option<Value>| v.as_ref().map(|x| spec::short(x, 60)).unwrap_or_else(|| "∅".into());
            ui.horizontal_wrapped(|ui| {
                ui.add_space(136.0);
                ui.label(RichText::new(format!("{}:", c.field)).monospace().small().color(sc.on_surface_variant));
                if c.old.is_some() {
                    ui.label(RichText::new(show(&c.old)).monospace().small().strikethrough().color(sc.error));
                }
                if c.new.is_some() {
                    ui.label(RichText::new(show(&c.new)).monospace().small().color(sc.success));
                }
            });
        }
    });
    let r = resp.response.rect;
    ui.painter().rect_filled(egui::Rect::from_min_max(r.left_top(), egui::pos2(r.left() + 4.0, r.bottom())), CornerRadius { nw: 12, sw: 12, ne: 0, se: 0 }, edge);
    ui.add_space(4.0);
}

// --- dialogs ---

fn dialogs(app: &mut App, ctx: &egui::Context, sc: &Scheme) {
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if let Some(target) = app.pending_select.clone() {
        let mut close = esc;
        dialog(ctx, "Discard changes?", |ui| {
            ui.label(RichText::new("This automation has unsaved edits. Switching drops them.").color(sc.on_surface_variant));
            ui.add_space(12.0);
            right_row(ui, 40.0, |ui| {
                if ui.add(sc.danger("Discard")).clicked() {
                    app.editor.spec = app.editor.base.clone();
                    app.editor.name = app.editor.base_meta.0.clone();
                    app.editor.cron = app.editor.base_meta.1.clone();
                    app.editor.timezone = app.editor.base_meta.2.clone();
                    app.force_select(&target);
                }
                if ui.add(sc.text_button("Keep editing", sc.primary)).clicked() {
                    close = true;
                }
            });
        });
        if close {
            app.pending_select = None;
        }
    }
    if let Some(v) = app.confirm_rollback {
        let mut close = esc;
        dialog(ctx, &format!("Roll back to v{v}?"), |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new(format!("v{v}'s spec is published as a new version and becomes current. Nothing is deleted; you can roll forward the same way.")).color(sc.on_surface_variant));
            ui.label(RichText::new("If it widens what the automation can do, your org's approval policy may hold it.").small().color(sc.on_surface_variant));
            ui.add_space(8.0);
            field_label(ui, sc, "Note on the new version");
            ui.add(egui::TextEdit::singleline(&mut app.rollback_note).desired_width(f32::INFINITY).margin(Margin::symmetric(12, 8)));
            ui.add_space(12.0);
            right_row(ui, 40.0, |ui| {
                if ui.add(sc.filled("Roll back")).clicked() {
                    let note = app.rollback_note.clone();
                    app.rollback(v, note);
                    close = true;
                }
                if ui.add(sc.text_button("Cancel", sc.primary)).clicked() {
                    close = true;
                }
            });
        });
        if close {
            app.confirm_rollback = None;
        }
    }
    if app.confirm_delete {
        let name = app.current().map(|a| a.name.clone()).unwrap_or_default();
        let mut close = esc;
        dialog(ctx, "Delete automation?", |ui| {
            ui.label(RichText::new(format!("\"{name}\", its schedule and webhook stop for good. Past runs go with it.")).color(sc.on_surface_variant));
            ui.add_space(12.0);
            right_row(ui, 40.0, |ui| {
                if ui.add(sc.danger("Delete")).clicked() {
                    app.delete();
                    close = true;
                }
                if ui.add(sc.text_button("Cancel", sc.primary)).clicked() {
                    close = true;
                }
            });
        });
        if close {
            app.confirm_delete = false;
        }
    }
    if app.confirm_rotate {
        let mut close = esc;
        dialog(ctx, "Rotate webhook token?", |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new("You get a new URL, shown once. Whatever posts to the old one (GitHub, Stripe...) stops starting runs until you update it.").color(sc.on_surface_variant));
            ui.add_space(12.0);
            right_row(ui, 40.0, |ui| {
                if ui.add(sc.filled("🔄 Rotate")).clicked() {
                    app.rotate_webhook();
                    close = true;
                }
                if ui.add(sc.text_button("Cancel", sc.primary)).clicked() {
                    close = true;
                }
            });
        });
        if close {
            app.confirm_rotate = false;
        }
    }
    if let Some(run_id) = app.approve_dlg.clone() {
        let mut close = esc;
        dialog(ctx, "Approve and resume", |ui| {
            ui.set_width(440.0);
            ui.label(RichText::new("Marks the approval as approved by you and the run continues with the next step.").color(sc.on_surface_variant));
            ui.add_space(8.0);
            field_label(ui, sc, "Payload for later steps ({{resume.*}}), optional JSON");
            ui.add(egui::TextEdit::multiline(&mut app.approve_payload).font(egui::TextStyle::Monospace).hint_text("{\"ticket\": \"OPS-142\"}").desired_rows(2).desired_width(f32::INFINITY));
            let parsed: Result<Option<Value>, String> = match app.approve_payload.trim() {
                "" => Ok(None),
                t => serde_json::from_str(t).map(Some).map_err(|e| e.to_string()),
            };
            if let Err(e) = &parsed {
                ui.label(RichText::new(format!("not valid JSON: {e}")).small().color(sc.error));
            }
            ui.add_space(12.0);
            right_row(ui, 40.0, |ui| {
                if ui.add_enabled(parsed.is_ok(), sc.filled("✔  Approve")).clicked() {
                    app.approve(run_id.clone(), parsed.clone().ok().flatten());
                    close = true;
                }
                if ui.add(sc.text_button("Cancel", sc.primary)).clicked() {
                    close = true;
                }
            });
        });
        if close {
            app.approve_dlg = None;
        }
    }
    new_dialog(app, ctx, sc, esc);
}

fn new_dialog(app: &mut App, ctx: &egui::Context, sc: &Scheme, esc: bool) {
    if app.new_dlg.is_none() {
        return;
    }
    let mut close = esc;
    let mut go = false;
    let presets = app.presets.clone();
    let agents = app.agents.clone();
    dialog(ctx, "New automation", |ui| {
        ui.set_width(620.0);
        let d = app.new_dlg.as_mut().unwrap();
        field_label(ui, sc, "START FROM");
        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            let blank = d.preset.is_none();
            if preset_card(ui, sc, "✚", "Blank", "An empty workflow; add steps on the canvas.", "", blank).clicked() {
                d.preset = None;
            }
            for (k, p) in presets.iter().enumerate() {
                let n = Spec::from_value(&p.workflow_spec).map(|s| s.steps.len()).unwrap_or(0);
                let meta = format!("{} · {n} steps", if p.trigger_type == "cron" { format!("cron {}", p.cron_expr.clone().unwrap_or_default()) } else { p.trigger_type.clone() });
                if preset_card(ui, sc, canvas::trigger_icon(&p.trigger_type), &p.name, &p.description, &meta, d.preset == Some(k)).clicked() {
                    d.preset = Some(k);
                    if d.name.is_empty() {
                        d.name = p.id.clone();
                    }
                }
            }
        });
        ui.add_space(8.0);
        ui.columns(2, |cols| {
            field_label(&mut cols[0], sc, "Name");
            cols[0].add(egui::TextEdit::singleline(&mut d.name).hint_text("rotate-db-password").desired_width(f32::INFINITY).margin(Margin::symmetric(12, 8)));
            field_label(&mut cols[1], sc, "Runs as agent");
            let cur = agents.iter().find(|a| a.id == d.agent).map(|a| a.name.clone()).unwrap_or_else(|| "pick an agent".into());
            egui::ComboBox::from_id_salt("agent").selected_text(cur).width(cols[1].available_width() - 8.0).show_ui(&mut cols[1], |ui| {
                for a in &agents {
                    ui.selectable_value(&mut d.agent, a.id.clone(), &a.name);
                }
            });
        });
        if d.preset.is_none() {
            ui.horizontal(|ui| {
                field_label(ui, sc, "Trigger");
                for t in ["manual", "cron", "webhook"] {
                    if ui.selectable_label(d.trigger == t, format!("{} {t}", canvas::trigger_icon(t))).clicked() {
                        d.trigger = t.into();
                    }
                }
                if d.trigger == "cron" {
                    ui.add(egui::TextEdit::singleline(&mut d.cron).font(egui::TextStyle::Monospace).desired_width(120.0));
                }
            });
        }
        ui.add_space(12.0);
        let ok = !d.name.trim().is_empty() && !d.agent.is_empty();
        right_row(ui, 40.0, |ui| {
            if ui.add_enabled(ok, sc.filled("Create")).clicked() {
                go = true;
            }
            if ui.add(sc.text_button("Cancel", sc.primary)).clicked() {
                close = true;
            }
        });
    });
    if go {
        app.create();
    }
    if close {
        app.new_dlg = None;
    }
}

fn preset_card(ui: &mut egui::Ui, sc: &Scheme, icon: &str, title: &str, desc: &str, meta: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 54.0), egui::Sense::click());
    let p = ui.painter();
    let bg = if selected {
        sc.secondary_container
    } else if resp.hovered() {
        theme::mix(sc.surface_container_high, sc.on_surface, 0.06)
    } else {
        sc.surface_container_high
    };
    p.rect_filled(rect.shrink2(egui::vec2(0.0, 2.0)), CornerRadius::same(14), bg);
    if selected {
        p.rect_stroke(rect.shrink2(egui::vec2(0.0, 2.0)), CornerRadius::same(14), Stroke::new(1.5f32, sc.primary), egui::StrokeKind::Inside);
    }
    let ic = egui::pos2(rect.left() + 24.0, rect.center().y);
    p.text(ic, egui::Align2::CENTER_CENTER, icon, egui::FontId::proportional(16.0), sc.primary);
    let clip = p.with_clip_rect(rect.shrink(4.0));
    // arrows in preset names don't exist in the default fonts
    let title = title.replace('→', "->");
    let desc = desc.replace('→', "->");
    clip.text(egui::pos2(rect.left() + 46.0, rect.center().y - 9.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(14.5), sc.on_surface);
    clip.text(egui::pos2(rect.left() + 46.0, rect.center().y + 10.0), egui::Align2::LEFT_CENTER, desc, egui::FontId::proportional(11.5), sc.on_surface_variant);
    clip.text(egui::pos2(rect.right() - 12.0, rect.center().y - 9.0), egui::Align2::RIGHT_CENTER, meta, egui::FontId::monospace(11.0), sc.on_surface_variant);
    resp
}

#[cfg(test)]
mod tests {
    use super::cron_words;

    #[test]
    fn cron_in_words() {
        assert_eq!(cron_words("0 6 * * 1"), "Mondays at 06:00 (timezone below)");
        assert_eq!(cron_words("*/15 * * * *"), "every 15 minutes");
        assert_eq!(cron_words("30 2 * * *"), "every day at 02:30 (timezone below)");
        assert!(cron_words("bad").starts_with("5 fields"));
    }
}
