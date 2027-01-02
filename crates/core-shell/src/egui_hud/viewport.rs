//! All projection, picking and gestures use egui logical points, including on HiDPI.
use crate::renderer::{Camera, math::Vec4f, picking::screen_to_world_ray};
use chromaturm_core::{SliceContractCommand, Vec3};
use egui::{Color32, Pos2, Rect, Stroke};
use lib_ui_contract::{UiAction, UiDock, UiNode, UiTree, viewport::*};

pub(crate) fn draw(
    ctx: &egui::Context,
    tree: &UiTree,
    camera: &Camera,
    actions: &mut Vec<UiAction>,
) {
    let screen = ctx.screen_rect();
    let vp = camera.view_projection(screen.width() / screen.height());
    let project = |p: Vec3| {
        let v = vp.mul_vec4(Vec4f::new(p.x, p.y, p.z, 1.));
        (v.w > 0. && v.z >= 0.).then(|| {
            screen.center() + egui::vec2(v.x * screen.width(), -v.y * screen.height()) * (0.5 / v.w)
        })
    };
    let painter = ctx
        .layer_painter(egui::LayerId::background())
        .with_clip_rect(ctx.available_rect());
    let cam_dist = {
        let d = camera.position;
        let t = camera.target;
        ((d.x - t.x).powi(2) + (d.y - t.y).powi(2) + (d.z - t.z).powi(2)).sqrt()
    };
    let zoomed_out = cam_dist >= 26.0;
    let hover_pos = ctx.input(|i| i.pointer.hover_pos());
    let panels: Vec<_> = tree
        .panels
        .iter()
        .filter(|p| p.dock == UiDock::Context)
        .filter_map(|panel| match panel.nodes.first() {
            Some(UiNode::Viewport(v)) => Some((panel, v)),
            _ => None,
        })
        .collect();
    let points: Vec<_> = panels
        .iter()
        .flat_map(|(_, v)| &v.points)
        .filter_map(|p| Some((p, project(p.position)?)))
        .collect();
    let phase = ctx.input(|i| i.time as f32 * 1.6).fract();

    for (index, (_, view)) in panels.iter().enumerate() {
        if !view.callouts.is_empty() && view.callout_mode != ViewportCalloutMode::Off {
            draw_pawn_callouts(&painter, view, &project, hover_pos, zoomed_out);
        }
        for accent in &view.accents {
            if let Some(at) = project(accent.anchor) {
                draw_accent(&painter, accent, at, phase, &project);
            }
        }
        if index == 0 {
            for (p, xy) in &points {
                if p.selected {
                    painter.circle_stroke(*xy, 9., Stroke::new(1.50_f32, super::theme::NEON_GREEN));
                }
            }
        }
        for arc in &view.signals {
            let (Some(a), Some(b)) = (project(arc.from), project(arc.to)) else {
                continue;
            };
            let [r, g, b1] = arc.rgb;
            for (width, alpha) in [(12., 30), (6., 85), (2., 255)] {
                let color = super::theme::signal_color([r, g, b1], alpha);
                let path = (0..=24)
                    .map(|i| {
                        let t = i as f32 / 24.;
                        a.lerp(b, t) - egui::vec2(0., t * (1. - t) * a.distance(b).clamp(36., 180.))
                    })
                    .collect();
                painter.add(egui::Shape::line(path, Stroke::new(width, color)));
                painter.circle_filled(a, 3. + width * 0.6, color);
                painter.circle_stroke(b, 10., Stroke::new(width, color));
            }
            let spark = a.lerp(b, phase)
                - egui::vec2(0., phase * (1. - phase) * a.distance(b).clamp(36., 180.));
            painter.circle_filled(spark, 3.2, Color32::WHITE);
            painter.text(
                a - egui::vec2(0., 12. + phase * 7.),
                egui::Align2::CENTER_BOTTOM,
                if phase < 0.5 { "10110" } else { "01101" },
                egui::FontId::monospace(11.),
                super::theme::signal_color(arc.rgb, 255),
            );
            for i in 0..4 {
                let t = (phase + i as f32 * 0.25).fract();
                let xy = b + egui::vec2((t * 37.).sin() * 6., t * 14. - 7.);
                painter.line_segment(
                    [xy - egui::vec2(6., 0.), xy + egui::vec2(6., 0.)],
                    Stroke::new(1.3_f32, super::theme::signal_color(arc.rgb, 210)),
                );
            }
            painter.circle_filled(a, 2.5, Color32::WHITE);
            painter.line_segment(
                [b - egui::vec2(6., 6.), b + egui::vec2(6., 6.)],
                Stroke::new(2.0_f32, Color32::WHITE),
            );
        }
        if index + 1 != panels.len() {
            continue;
        }
        if let Some(pos) = panels.iter().find_map(|(_, v)| v.context.and_then(project)) {
            egui::Area::new(egui::Id::new("world_context"))
                .fixed_pos(pos)
                .constrain_to(ctx.available_rect())
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        for (panel, v) in &panels {
                            if v.context.is_none() {
                                continue;
                            }
                            for (i, node) in panel.nodes.iter().skip(1).enumerate() {
                                if let UiNode::Button { label, action } = node {
                                    let mut response = ui.button(label);
                                    if let Some(hint) = v.hints.get(i).filter(|s| !s.is_empty()) {
                                        response = response.on_hover_text(hint);
                                    }
                                    if response.clicked() {
                                        actions.push(action.clone())
                                    }
                                }
                            }
                        }
                    });
                });
        }
        if ctx.is_pointer_over_area() {
            continue;
        }
        let (pointer, mods) = ctx.input(|i| (i.pointer.clone(), i.modifiers));
        let Some(end) = pointer.interact_pos() else {
            continue;
        };
        let start = pointer
            .press_origin()
            .or_else(|| ctx.data(|d| d.get_temp::<Pos2>(egui::Id::new("world_press"))))
            .unwrap_or(end);
        if pointer.primary_pressed() {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("world_press"), end));
        }
        if !ctx.available_rect().contains(start) || !ctx.available_rect().contains(end) {
            continue;
        }
        let hit = |select: bool| {
            points
                .iter()
                .filter(|(p, xy)| (!select || p.selectable) && xy.distance(end) <= 13.)
                .min_by(|a, b| a.1.distance(end).total_cmp(&b.1.distance(end)))
                .map(|(p, _)| *p)
        };
        let cmd = if pointer.secondary_clicked() {
            let ray = screen_to_world_ray(camera, end.x, end.y, screen.width(), screen.height());
            let plane = if ray.direction.y.abs() > ray.direction.z.abs() {
                let y = points
                    .iter()
                    .find(|(p, _)| p.selected)
                    .map_or(camera.target.y, |(p, _)| p.position.y.floor());
                (y - ray.origin.y) / ray.direction.y
            } else if ray.direction.z.abs() > 1e-5 {
                -ray.origin.z / ray.direction.z
            } else {
                continue;
            };
            let at = ray.at(plane);
            let target = hit(false);
            ViewportCmd::Context {
                entity: target.map(|p| p.id),
                position: target.map_or(Vec3::new(at.x, at.y, at.z), |p| p.position),
            }
        } else {
            let rect = Rect::from_two_pos(start, end);
            let drag = start.distance(end) > 5.;
            if pointer.primary_down() && drag {
                painter.rect_filled(
                    rect,
                    0.,
                    super::theme::with_alpha(super::theme::NEON_GREEN, 40),
                );
                painter.rect_stroke(
                    rect,
                    0.,
                    Stroke::new(1.0_f32, Color32::LIGHT_GREEN),
                    egui::StrokeKind::Inside,
                );
            }
            if !pointer.primary_released() {
                continue;
            }
            let ids = if drag {
                points
                    .iter()
                    .filter(|(p, xy)| p.selectable && rect.contains(*xy))
                    .map(|(p, _)| p.id)
                    .collect()
            } else {
                hit(true).map(|p| p.id).into_iter().collect()
            };
            ViewportCmd::Select {
                ids,
                toggle: mods.shift || mods.ctrl,
            }
        };
        actions.push(UiAction::Dispatch(cmd.to_envelope()));
    }
}

fn draw_accent(
    p: &egui::Painter,
    a: &WorldAccent,
    at: Pos2,
    t: f32,
    project: &impl Fn(Vec3) -> Option<Pos2>,
) {
    use egui::vec2;
    use lib_render_desc::Accent;
    let color = |alpha| super::theme::signal_color(a.rgb, alpha);
    match a.shape {
        Accent::TwoFingersToEar { raised } => {
            let wrist = at + vec2(13., 31. - 25. * raised);
            let elbow = at + vec2(22., 28. - 8. * raised);
            for width in [7_f32, 3.] {
                let stroke = Stroke::new(
                    width,
                    if width > 4. {
                        Color32::BLACK
                    } else {
                        color(255)
                    },
                );
                p.line_segment([at + vec2(6., 16.), elbow], stroke);
                p.line_segment([elbow, wrist], stroke);
            }
            for dx in [0., 4.] {
                let end = wrist + vec2(dx - 5., -10.);
                p.line_segment(
                    [wrist + vec2(dx, 0.), end],
                    Stroke::new(2_f32, Color32::WHITE),
                );
            }
            for phase in [t, (t + 0.5).fract()] {
                p.circle_stroke(
                    at,
                    14. + phase * 15.,
                    Stroke::new(2_f32, color((230. * (1. - phase)) as u8)),
                );
            }
        }
        Accent::Cone { length } => {
            let mut fan = vec![at];
            for i in 0..=16 {
                let angle = 0.65_f32.atan() + (i as f32 / 8. - 1.) * 0.8_f32.acos();
                let mut end = a.anchor;
                end.x -= angle.cos() * length;
                end.y -= angle.sin() * length;
                if let Some(edge) = project(end) {
                    fan.push(edge);
                }
            }
            if fan.len() > 2 {
                p.add(egui::Shape::convex_polygon(
                    fan,
                    color(32),
                    Stroke::new(1_f32, color(145)),
                ));
            }
            p.circle_filled(at, 9. + 3. * t, color(60));
            p.circle_filled(at, 4., color(255));
            p.circle_filled(at, 1.8, Color32::WHITE);
        }
        Accent::Burst => {
            for i in 0..9 {
                let d = egui::Vec2::angled(i as f32 * 2.4 + t);
                p.line_segment(
                    [at + d * (5. + t * 9.), at + d * (10. + t * 12.)],
                    Stroke::new(2_f32, color(220)),
                );
            }
        }
        Accent::Label => {}
    }
    if !a.label.is_empty() {
        let g = p.layout_no_wrap(a.label.clone(), egui::FontId::monospace(13.), color(255));
        let xy = at - vec2(g.size().x / 2., 46.);
        p.rect_filled(
            Rect::from_min_size(xy, g.size()).expand(4.),
            3.,
            Color32::BLACK,
        );
        p.galley(xy, g, color(255));
    }
}

fn draw_pawn_callouts(
    painter: &egui::Painter,
    view: &Viewport,
    project: &impl Fn(Vec3) -> Option<Pos2>,
    hover_pos: Option<Pos2>,
    zoomed_out: bool,
) {
    let font_role = egui::FontId::monospace(9.5);
    let font_name = egui::FontId::monospace(10.0);
    for c in &view.callouts {
        let Some(anchor) = project(c.position) else {
            continue;
        };
        let hovered = hover_pos.is_some_and(|hp| hp.distance(anchor) <= 26.0);
        let visible = match view.callout_mode {
            ViewportCalloutMode::Off => false,
            ViewportCalloutMode::Always => true,
            ViewportCalloutMode::Auto => c.selected || hovered || zoomed_out || c.in_combat,
        };
        if !visible {
            continue;
        }
        let accent = super::theme::signal_color(c.accent_rgb, 255);
        let role_col = super::theme::signal_color(c.role_rgb, 255);
        let bg = if c.selected || hovered {
            super::theme::BG_CARD
        } else {
            super::theme::BG_GLASS
        };
        let border = if c.selected { accent } else { role_col };

        let label_text = if hovered || c.selected {
            format!("{} · {}", c.callsign, c.role_label)
        } else {
            c.callsign.clone()
        };
        let galley_name =
            painter.layout_no_wrap(label_text, font_name.clone(), super::theme::TEXT_PRIMARY);
        let galley_pip = painter.layout_no_wrap(
            c.role_glyph.clone(),
            font_role.clone(),
            super::theme::BG_CARD,
        );
        let pip_w = (galley_pip.size().x + 6.0).max(13.0);
        let total_w = pip_w + 5.0 + galley_name.size().x + 8.0;
        let total_h = galley_name.size().y.max(13.0) + 4.0;
        let top_left = Pos2::new(anchor.x - total_w * 0.5, anchor.y - total_h - 6.0);
        let rect = Rect::from_min_size(top_left, egui::vec2(total_w, total_h));

        painter.rect_filled(rect, 3.0, bg);
        painter.rect_stroke(
            rect,
            3.0,
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );

        let pip_rect = Rect::from_min_size(
            Pos2::new(rect.min.x + 2.0, rect.min.y + 2.0),
            egui::vec2(pip_w, total_h - 4.0),
        );
        painter.rect_filled(pip_rect, 2.0, role_col);
        painter.galley(
            Pos2::new(
                pip_rect.center().x - galley_pip.size().x * 0.5,
                pip_rect.center().y - galley_pip.size().y * 0.5,
            ),
            galley_pip,
            Color32::BLACK,
        );
        painter.galley(
            Pos2::new(
                pip_rect.max.x + 4.0,
                rect.center().y - galley_name.size().y * 0.5,
            ),
            galley_name,
            Color32::WHITE,
        );
    }
}
