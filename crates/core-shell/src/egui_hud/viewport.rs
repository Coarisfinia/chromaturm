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
    for panel in tree.panels.iter().filter(|p| p.dock == UiDock::Context) {
        let Some(UiNode::Viewport(view)) = panel.nodes.first() else {
            continue;
        };
        let points: Vec<_> = view
            .points
            .iter()
            .filter_map(|p| Some((p, project(p.position)?)))
            .collect();
        for (p, xy) in &points {
            if p.selected {
                painter.circle_stroke(*xy, 9., Stroke::new(1.50_f32, super::theme::NEON_GREEN));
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
            painter.circle_filled(a, 2.5, Color32::WHITE);
            painter.line_segment(
                [b - egui::vec2(6., 6.), b + egui::vec2(6., 6.)],
                Stroke::new(2.0_f32, Color32::WHITE),
            );
        }
        if let Some(pos) = view.context.and_then(project) {
            egui::Area::new(egui::Id::new(&panel.panel_id))
                .fixed_pos(pos)
                .constrain_to(ctx.available_rect())
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        for node in &panel.nodes {
                            if let UiNode::Button { label, action } = node
                                && ui.button(label).clicked()
                            {
                                actions.push(action.clone())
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
