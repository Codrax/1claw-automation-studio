// The node graph: paints a spec laid out by graph.rs, with pan / zoom,
// click to select, and two overlays: the editor's (validation + dry run path)
// and a run's (steps lighting up, pulses travelling along the edges).

use crate::api::{Automation, DryRun};
use crate::app::Cam;
use crate::graph::{self, EdgeKind, NodeKind};
use crate::run::StepState;
use crate::spec::{self, Issue, Spec};
use crate::theme::{Scheme, mix};
use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

const COL: f32 = 270.0;
const ROW: f32 = 96.0;
const NODE: Vec2 = vec2(220.0, 60.0);
const PILL: Vec2 = vec2(180.0, 44.0);

pub enum Overlay<'a> {
    Edit { issues: &'a [Issue], dry: Option<&'a DryRun> },
    Run { states: &'a [StepState] },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Step(usize),
    Trigger,
    End,
}

pub fn icon(kind: &str) -> &'static str {
    match kind {
        "get_secret" => "🔑",
        "put_secret" => "💾",
        "rotate_secret" => "🔄",
        "http_request" => "🌐",
        "ai_generate" => "✨",
        "memory_get" | "memory_put" | "memory_search" => "💡",
        "notify" => "🔔",
        "notify_human" => "👤",
        "approval_request" => "✋",
        "condition" => "🔀",
        "execute_binding" => "⚙",
        "log" => "📜",
        "wait" => "⏳",
        _ => "⚡",
    }
}

pub fn trigger_icon(t: &str) -> &'static str {
    match t {
        "cron" => "📅",
        "webhook" => "🔗",
        "manual" => "▶",
        _ => "⚡",
    }
}

pub fn effect_color(sc: &Scheme, effect: &str) -> Color32 {
    let fixed = |r, g, b| {
        let c = Color32::from_rgb(r, g, b);
        if sc.dark { c } else { mix(c, Color32::BLACK, 0.25) }
    };
    match effect {
        "read" => sc.primary,
        "write" => sc.tertiary,
        "network" => fixed(0x4C, 0xB8, 0xE8),
        "notify" => fixed(0x5C, 0xC8, 0x8A),
        "park" => fixed(0xF0, 0xA8, 0x3C),
        "ai" => fixed(0xA8, 0x8C, 0xF8),
        _ => sc.on_surface_variant,
    }
}

pub fn state_color(sc: &Scheme, s: StepState) -> Color32 {
    match s {
        StepState::Done => sc.success,
        StepState::Failed => sc.error,
        StepState::Running => sc.primary,
        StepState::Parked => effect_color(sc, "park"),
        StepState::Skipped | StepState::Cancelled => sc.outline,
        StepState::Pending => sc.outline_variant,
    }
}

fn key_field(s: &spec::Step) -> Option<String> {
    let k = ["path", "url", "if", "message", "prompt", "query", "key", "binding_id", "seconds"].iter().find(|k| s.contains_key(**k))?;
    Some(spec::short(&s[*k], 30))
}

struct View {
    rect: Rect,
    center: Vec2,
    cam: Cam,
}

impl View {
    fn to_screen(&self, w: Vec2) -> Pos2 {
        self.rect.center() + self.cam.offset + (w - self.center) * self.cam.zoom
    }
}

fn sample_cubic(a: Pos2, c1: Pos2, c2: Pos2, b: Pos2, n: usize, out: &mut Vec<Pos2>) {
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        let p = a.to_vec2() * (u * u * u) + c1.to_vec2() * (3.0 * u * u * t) + c2.to_vec2() * (3.0 * u * t * t) + b.to_vec2() * (t * t * t);
        out.push(p.to_pos2());
    }
}

/// polyline with rounded corners
fn rounded(points: &[Pos2], r: f32) -> Vec<Pos2> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut out = vec![points[0]];
    for w in points.windows(3) {
        let (a, b, c) = (w[0], w[1], w[2]);
        let r1 = r.min((b - a).length() / 2.0);
        let r2 = r.min((c - b).length() / 2.0);
        let p1 = b - (b - a).normalized() * r1;
        let p2 = b + (c - b).normalized() * r2;
        out.push(p1);
        for i in 1..8 {
            let t = i as f32 / 8.0;
            let q = p1.to_vec2() * (1.0 - t) * (1.0 - t) + b.to_vec2() * 2.0 * (1.0 - t) * t + p2.to_vec2() * t * t;
            out.push(q.to_pos2());
        }
        out.push(p2);
    }
    out.push(*points.last().unwrap());
    out
}

fn point_at(poly: &[Pos2], t: f32) -> Pos2 {
    let total: f32 = poly.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    let mut d = total * t.clamp(0.0, 1.0);
    for w in poly.windows(2) {
        let l = (w[1] - w[0]).length();
        if d <= l && l > 0.0 {
            return w[0] + (w[1] - w[0]) * (d / l);
        }
        d -= l;
    }
    *poly.last().unwrap_or(&Pos2::ZERO)
}

fn arrow(p: &egui::Painter, poly: &[Pos2], color: Color32, size: f32) {
    if poly.len() < 2 {
        return;
    }
    let tip = poly[poly.len() - 1];
    let mut k = poly.len() - 2;
    while k > 0 && (tip - poly[k]).length() < size {
        k -= 1;
    }
    let dir = (tip - poly[k]).normalized();
    let n = vec2(-dir.y, dir.x);
    p.add(Shape::convex_polygon(vec![tip, tip - dir * size + n * size * 0.55, tip - dir * size - n * size * 0.55], color, Stroke::NONE));
}

fn glow(p: &egui::Painter, r: Rect, rad: f32, color: Color32, strength: f32) {
    for i in 1..=4 {
        let e = i as f32 * 3.0;
        let a = (strength * (0.22 - i as f32 * 0.045)).max(0.0);
        p.rect_stroke(r.expand(e), CornerRadius::same((rad + e) as u8), Stroke::new(3.0f32, color.gamma_multiply(a)), egui::StrokeKind::Outside);
    }
}

/// None = no click, Some(None) = clicked the background, Some(Some(hit)) = a node
pub fn show(ui: &mut egui::Ui, sc: &Scheme, spec: &Spec, auto: Option<&Automation>, cam: &mut Cam, selected: Option<Hit>, overlay: Overlay) -> Option<Option<Hit>> {
    let g = graph::build(spec);
    let lay = graph::layout(&g);
    let rect = ui.available_rect_before_wrap();
    let resp = ui.allocate_rect(rect, egui::Sense::click_and_drag());
    let time = ui.input(|i| i.time) as f32;

    // world bounds
    let world = |v: usize| vec2(lay.col[v] as f32 * COL, lay.layer[v] as f32 * ROW);
    let size_of = |v: usize| match g.nodes[v] {
        NodeKind::Step(_) => NODE,
        _ => PILL,
    };
    let mut bmin = vec2(f32::MAX, f32::MAX);
    let mut bmax = vec2(f32::MIN, f32::MIN);
    for v in 0..g.nodes.len() {
        let (w, s) = (world(v), size_of(v) / 2.0);
        bmin = bmin.min(w - s);
        bmax = bmax.max(w + s);
    }
    bmax.x = bmax.x.max(lay.width * COL + 30.0);
    let center = (bmin + bmax) / 2.0;
    if !cam.user && (cam.last - rect.size()).length() > 1.0 {
        cam.fit = true;
    }
    cam.last = rect.size();
    if cam.fit {
        cam.fit = false;
        cam.user = false;
        let sz = bmax - bmin;
        cam.zoom = ((rect.width() - 60.0) / sz.x).min((rect.height() - 60.0) / sz.y).clamp(0.4, 1.15);
        cam.offset = Vec2::ZERO;
    }

    // pan / zoom
    if resp.dragged() && resp.drag_delta() != Vec2::ZERO {
        cam.offset += resp.drag_delta();
        cam.user = true;
    }
    if resp.hovered() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let f = pinch * (scroll * 0.0018).exp();
        if (f - 1.0).abs() > 1e-4 {
            let nz = (cam.zoom * f).clamp(0.3, 2.5);
            if let Some(ptr) = resp.hover_pos() {
                let anchor = ptr - rect.center() - cam.offset;
                cam.offset -= anchor * (nz / cam.zoom - 1.0);
            }
            cam.zoom = nz;
            cam.user = true;
        }
    }
    if resp.double_clicked() {
        cam.fit = true;
    }
    let view = View { rect, center, cam: *cam };
    let z = cam.zoom;
    let p = ui.painter_at(rect);

    // background with a dot grid that moves with the camera
    let bg = if sc.dark { mix(sc.surface, Color32::BLACK, 0.25) } else { sc.surface_container_low };
    p.rect_filled(rect, CornerRadius::same(18), bg);
    let step = 28.0 * z;
    if step > 8.0 {
        let o = view.to_screen(Vec2::ZERO);
        let dot = mix(bg, sc.on_surface, 0.12);
        let x0 = rect.left() + (o.x - rect.left()).rem_euclid(step);
        let y0 = rect.top() + (o.y - rect.top()).rem_euclid(step);
        let mut y = y0;
        while y < rect.bottom() {
            let mut x = x0;
            while x < rect.right() {
                p.circle_filled(pos2(x, y), 1.1, dot);
                x += step;
            }
            y += step;
        }
    }

    let node_rect = |v: usize| Rect::from_center_size(view.to_screen(world(v)), size_of(v) * z);
    let n = spec.steps.len();

    // per step state for the overlay
    let (states, on_path): (Vec<Option<StepState>>, Vec<bool>) = match &overlay {
        Overlay::Run { states } => ((0..n).map(|i| states.get(i).copied()).collect(), (0..n).map(|i| states.get(i).is_some_and(|s| !matches!(s, StepState::Pending | StepState::Skipped))).collect()),
        Overlay::Edit { dry: Some(d), .. } => (vec![None; n], (0..n).map(|i| d.steps.iter().find(|s| s.index == i).is_some_and(|s| s.skipped_by.is_none())).collect()),
        _ => (vec![None; n], vec![false; n]),
    };
    let dry_mode = matches!(overlay, Overlay::Edit { dry: Some(_), .. });
    let run_mode = matches!(overlay, Overlay::Run { .. });
    let reached = |v: usize| -> bool {
        match g.nodes[v] {
            NodeKind::Trigger => dry_mode || run_mode,
            NodeKind::Step(i) => on_path[i],
            NodeKind::End => {
                if run_mode {
                    n > 0 && states.iter().all(|s| matches!(s, Some(StepState::Done) | Some(StepState::Skipped)))
                } else {
                    dry_mode && on_path.last().copied().unwrap_or(true)
                }
            }
            NodeKind::Stop(_) => false,
        }
    };

    // --- edges ---
    for (k, e) in g.edges.iter().enumerate() {
        let (ra, rb) = (node_rect(e.from), node_rect(e.to));
        let route = &lay.routes[k];
        let mut poly = vec![];
        if route.len() == 2 {
            let (a, b) = (ra.center_bottom(), rb.center_top());
            let dy = (b.y - a.y).abs().max(20.0) * 0.5;
            sample_cubic(a, a + vec2(0.0, dy), b - vec2(0.0, dy), b, 24, &mut poly);
        } else {
            let lane = view.to_screen(vec2(route[1][0] * COL, 0.0)).x;
            let (a, b) = (ra.right_center(), rb.right_center());
            poly = rounded(&[a, pos2(lane, a.y), pos2(lane, b.y), b], 18.0 * z);
        }
        let to_state = match g.nodes[e.to] {
            NodeKind::Step(i) => states[i],
            _ => None,
        };
        let from_ok = reached(e.from) && !matches!(g.nodes[e.from], NodeKind::Step(i) if matches!(states[i], Some(StepState::Running | StepState::Parked | StepState::Failed)));
        let lit = from_ok && (reached(e.to) || (run_mode && matches!(to_state, Some(StepState::Running))));
        // a condition that was false in this run takes the other branch
        let lit = lit && !(run_mode && e.kind == EdgeKind::False && !matches!(g.nodes[e.to], NodeKind::Step(i) if on_path[i]));
        let (mut color, mut width) = (sc.outline, 2.0 * z);
        if lit {
            color = if run_mode {
                match to_state {
                    Some(StepState::Failed) => sc.error,
                    Some(StepState::Running | StepState::Parked) => sc.primary,
                    _ => sc.success,
                }
            } else {
                sc.primary
            };
            width = 3.0 * z;
            p.add(Shape::line(poly.clone(), Stroke::new(width * 3.0, color.gamma_multiply(0.18))));
        } else if dry_mode || run_mode {
            color = sc.outline_variant;
        }
        if e.kind == EdgeKind::False {
            p.extend(Shape::dashed_line(&poly, Stroke::new(width, color), 7.0 * z, 5.0 * z));
        } else {
            p.add(Shape::line(poly.clone(), Stroke::new(width, color)));
        }
        arrow(&p, &poly, color, 10.0 * z);
        if e.kind != EdgeKind::Next {
            let m = point_at(&poly, if route.len() == 2 { 0.45 } else { 0.5 });
            let t = if e.kind == EdgeKind::True { "yes" } else { "no" };
            let gal = p.layout_no_wrap(t.into(), FontId::proportional(11.0 * z.max(0.7)), sc.on_surface_variant);
            let r = Rect::from_center_size(m, gal.size() + vec2(10.0, 4.0));
            p.rect_filled(r, CornerRadius::same(8), bg);
            p.galley(r.center() - gal.size() / 2.0, gal, sc.on_surface_variant);
        }
        // pulses of light: the dry-run path flows continuously, a run pulses into the running step
        let pulse = if run_mode { lit && matches!(to_state, Some(StepState::Running)) } else { dry_mode && lit };
        if pulse {
            for j in 0..2 {
                let t = (time * 0.8 + j as f32 * 0.5 + k as f32 * 0.17).fract();
                let q = point_at(&poly, t);
                p.circle_filled(q, 9.0 * z, color.gamma_multiply(0.18));
                p.circle_filled(q, 5.0 * z, color.gamma_multiply(0.55));
                p.circle_filled(q, 2.6 * z, Color32::WHITE.gamma_multiply(0.9));
            }
            ui.ctx().request_repaint();
        }
    }

    // --- nodes ---
    let mut hit = None;
    let ptr = resp.interact_pointer_pos();
    for v in 0..g.nodes.len() {
        let r = node_rect(v);
        if !rect.intersects(r.expand(20.0)) {
            continue;
        }
        let me = match g.nodes[v] {
            NodeKind::Step(i) => Some(Hit::Step(i)),
            NodeKind::Trigger => Some(Hit::Trigger),
            NodeKind::End => Some(Hit::End),
            NodeKind::Stop(_) => None,
        };
        let sel = me.is_some() && me == selected;
        if resp.clicked() && ptr.is_some_and(|q| r.contains(q)) {
            hit = me;
        }
        match g.nodes[v] {
            NodeKind::Step(i) => draw_step(ui, &p, sc, spec, i, r, z, sel, time, &overlay, states[i], dry_mode && !on_path[i]),
            NodeKind::Trigger => {
                let (t, sub) = match auto {
                    Some(a) => (
                        a.trigger_type.as_str(),
                        match a.trigger_type.as_str() {
                            "cron" => a.cron_expr.clone().unwrap_or_default(),
                            "webhook" => "POST webhook".into(),
                            "event" => "on event".into(),
                            _ => "run by hand".into(),
                        },
                    ),
                    None => ("manual", "trigger".into()),
                };
                pill(&p, sc, r, z, trigger_icon(t), &sub, sel, reached(v), sc.primary);
            }
            NodeKind::End => pill(&p, sc, r, z, "🏁", "done", sel, reached(v), sc.success),
            NodeKind::Stop(_) => pill(&p, sc, r, z, "⛔", "stop", false, false, sc.outline),
        }
    }
    resp.clicked().then_some(hit)
}

#[allow(clippy::too_many_arguments)]
fn pill(p: &egui::Painter, sc: &Scheme, r: Rect, z: f32, icon: &str, text: &str, sel: bool, lit: bool, accent: Color32) {
    let rad = (r.height() / 2.0) as u8;
    let fill = if sel { sc.secondary_container } else { sc.surface_container_high };
    if lit {
        glow(p, r, rad as f32, accent, 0.9);
    }
    p.rect_filled(r, CornerRadius::same(rad), fill);
    p.rect_stroke(r, CornerRadius::same(rad), Stroke::new(if lit || sel { 2.0f32 } else { 1.0 }, if lit { accent } else if sel { sc.primary } else { sc.outline_variant }), egui::StrokeKind::Inside);
    let ic = pos2(r.left() + r.height() / 2.0, r.center().y);
    p.circle_filled(ic, r.height() * 0.34, accent.gamma_multiply(0.22));
    p.text(ic, egui::Align2::CENTER_CENTER, icon, FontId::proportional(15.0 * z), accent);
    p.text(pos2(ic.x + r.height() * 0.5, r.center().y), egui::Align2::LEFT_CENTER, text, FontId::proportional(13.0 * z), sc.on_surface);
}

#[allow(clippy::too_many_arguments)]
fn draw_step(ui: &egui::Ui, p: &egui::Painter, sc: &Scheme, spec: &Spec, i: usize, r: Rect, z: f32, sel: bool, time: f32, overlay: &Overlay, state: Option<StepState>, dim: bool) {
    let s = &spec.steps[i];
    let kind = spec::step_type(s);
    let effect = crate::canvas::effect_of(kind);
    let accent = effect_color(sc, effect);
    let rad = 14.0 * z;
    let mut fill = if sel { sc.secondary_container } else { sc.surface_container_high };
    let mut border = if sel { sc.primary } else { sc.outline_variant };
    let mut bw: f32 = if sel { 2.0 } else { 1.0 };
    let mut fade = 1.0;
    if let Some(st) = state {
        let c = state_color(sc, st);
        match st {
            StepState::Running => {
                let k = 0.6 + 0.4 * (time * 4.0).sin().abs();
                glow(p, r, rad, c, k * 1.4);
                border = c;
                bw = 2.5;
                ui.ctx().request_repaint();
            }
            StepState::Done | StepState::Failed | StepState::Parked => {
                glow(p, r, rad, c, if st == StepState::Parked { 0.7 + 0.3 * (time * 2.0).sin() } else { 0.6 });
                border = c;
                bw = 2.0;
                if st == StepState::Parked {
                    ui.ctx().request_repaint();
                }
            }
            StepState::Pending | StepState::Skipped | StepState::Cancelled => fade = 0.55,
        }
    }
    if dim {
        fade = 0.45;
    } else if matches!(overlay, Overlay::Edit { dry: Some(_), .. }) {
        glow(p, r, rad, sc.primary, 0.55);
        border = sc.primary;
        bw = 2.0;
    }
    if fade < 1.0 {
        fill = mix(fill, sc.surface, 0.35);
    }
    let cr = CornerRadius::same(rad as u8);
    if kind == "condition" {
        // pointy ends so a branch reads as a branch
        let k = r.height() * 0.32;
        let pts = vec![
            pos2(r.left(), r.center().y),
            pos2(r.left() + k, r.top()),
            pos2(r.right() - k, r.top()),
            pos2(r.right(), r.center().y),
            pos2(r.right() - k, r.bottom()),
            pos2(r.left() + k, r.bottom()),
        ];
        p.add(Shape::convex_polygon(pts.clone(), fill, Stroke::NONE));
        let mut closed = pts;
        closed.push(closed[0]);
        p.add(Shape::line(closed, Stroke::new(bw, border.gamma_multiply(fade))));
    } else {
        p.rect_filled(r, cr, fill);
        p.rect_stroke(r, cr, Stroke::new(bw, border.gamma_multiply(fade)), egui::StrokeKind::Inside);
        // effect stripe on the left
        let stripe = Rect::from_min_max(r.left_top(), pos2(r.left() + 5.0 * z, r.bottom()));
        p.rect_filled(stripe, CornerRadius { nw: rad as u8, sw: rad as u8, ne: 0, se: 0 }, accent.gamma_multiply(fade));
    }
    let left = if kind == "condition" { r.left() + r.height() * 0.32 + 4.0 * z } else { r.left() + 14.0 * z };
    let ic = pos2(left + 14.0 * z, r.center().y);
    p.circle_filled(ic, 15.0 * z, accent.gamma_multiply(0.2 * fade));
    p.text(ic, egui::Align2::CENTER_CENTER, icon(kind), FontId::proportional(15.0 * z), accent.gamma_multiply(fade));
    let tx = ic.x + 22.0 * z;
    let fg = if sel { sc.on_secondary_container } else { sc.on_surface };
    let clip = p.with_clip_rect(Rect::from_min_max(pos2(tx, r.top()), pos2(r.right() - 26.0 * z, r.bottom())).intersect(p.clip_rect()));
    let title = spec::label(s, i);
    if z >= 0.55 {
        clip.text(pos2(tx, r.center().y - 9.0 * z), egui::Align2::LEFT_CENTER, title, FontId::proportional(14.0 * z), fg.gamma_multiply(fade));
        let sub = match key_field(s) {
            Some(k) => format!("{i} · {k}"),
            None => format!("{i} · {kind}"),
        };
        clip.text(pos2(tx, r.center().y + 10.0 * z), egui::Align2::LEFT_CENTER, sub, FontId::monospace(10.5 * z), sc.on_surface_variant.gamma_multiply(fade));
    } else {
        clip.text(pos2(tx, r.center().y), egui::Align2::LEFT_CENTER, title, FontId::proportional(14.0 * z), fg.gamma_multiply(fade));
    }

    // badges on the right edge
    let bc = pos2(r.right() - 14.0 * z, r.top() + 14.0 * z);
    match overlay {
        Overlay::Run { .. } => {
            if let Some(st) = state.filter(|s| *s != StepState::Pending) {
                let c = state_color(sc, st);
                let g = match st {
                    StepState::Done => "✔",
                    StepState::Failed => "✖",
                    StepState::Parked => "✋",
                    StepState::Running => "▶",
                    StepState::Skipped => "⏭",
                    StepState::Cancelled => "⛔",
                    StepState::Pending => "",
                };
                p.circle_filled(bc, 9.0 * z, c);
                p.text(bc, egui::Align2::CENTER_CENTER, g, FontId::proportional(10.0 * z), sc.surface);
            }
        }
        Overlay::Edit { issues, dry } => {
            let errs = issues.iter().filter(|x| x.step == Some(i) && x.error).count();
            let warns = issues.iter().filter(|x| x.step == Some(i) && !x.error).count()
                + dry.and_then(|d| d.steps.iter().find(|s| s.index == i)).map_or(0, |s| s.unresolved_templates.len() + s.budget_exceeded.is_some() as usize);
            if errs + warns > 0 {
                let c = if errs > 0 { sc.error } else { effect_color(sc, "park") };
                p.circle_filled(bc, 9.0 * z, c);
                p.text(bc, egui::Align2::CENTER_CENTER, "!", FontId::proportional(12.0 * z), sc.surface);
            }
            if dim {
                p.text(pos2(r.right() - 8.0 * z, r.bottom() - 9.0 * z), egui::Align2::RIGHT_CENTER, "skipped", FontId::proportional(10.0 * z), sc.on_surface_variant);
            }
        }
    }
}

pub fn effect_of(kind: &str) -> &'static str {
    match kind {
        "get_secret" | "memory_get" | "memory_search" => "read",
        "put_secret" | "rotate_secret" | "memory_put" => "write",
        "http_request" | "execute_binding" => "network",
        "notify" | "notify_human" | "log" => "notify",
        "approval_request" | "wait" => "park",
        "ai_generate" => "ai",
        _ => "control",
    }
}
