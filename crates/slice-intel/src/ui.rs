use crate::{sim::*, *};
use IntelCmd::*;
use lib_i18n_contract::LocalizedText;
use lib_render_desc::Accent;
use lib_ui_contract::{viewport::*, *};

fn text(key: &str) -> String {
    LocalizedText::key(key).wire()
}
struct UiPanelProjection;
impl UiPanelProjection {
    fn button(key: &str, cmd: IntelCmd) -> UiNode {
        UiNode::Button {
            label: text(key),
            action: UiAction::Dispatch(cmd.to_envelope()),
        }
    }
}
impl IntelSlice {
    pub(crate) fn project(&mut self, f: &mut Frame<'_>) {
        let mut v = Viewport {
            signals: self.arcs.iter().map(|(_, a)| a.clone()).collect(),
            ..Default::default()
        };
        for (&id, c) in &self.calls {
            if let Some(p) = self.position(f.q, id) {
                v.accents.push(WorldAccent {
                    anchor: head(p),
                    shape: Accent::TwoFingersToEar {
                        raised: ((f.tick - c.started) as f32 / 8.).min(1.),
                    },
                    rgb: [255, 190, 40],
                    label: text("intel.call"),
                });
                if let Some(a) = c.runner.and_then(|r| self.position(f.q, r)) {
                    v.signals.push(SignalArc {
                        from: head(a),
                        to: head(p),
                        rgb: [40, 235, 255],
                    });
                }
            }
        }
        for (&id, (_, key)) in &self.labels {
            if let Some(p) = self.position(f.q, id) {
                v.accents.push(WorldAccent {
                    anchor: if self.cameras.contains_key(&id) {
                        p
                    } else {
                        head(p)
                    },
                    shape: if key == "intel.jammed" || key == "intel.blocked" {
                        Accent::Burst
                    } else {
                        Accent::Label
                    },
                    rgb: [255, 165, 55],
                    label: text(key),
                });
            }
        }
        for (&id, &(until, spoof)) in &self.cameras {
            if let Some(p) = self.position(f.q, id) {
                let dark = self.unpowered.contains(&id) || until > f.tick && !spoof;
                v.points.push(PickPoint {
                    id,
                    position: p,
                    selected: false,
                    selectable: false,
                });
                v.accents.push(WorldAccent {
                    anchor: p,
                    shape: if dark {
                        Accent::Burst
                    } else {
                        Accent::Cone {
                            length: CAMERA_RANGE,
                        }
                    },
                    rgb: if dark {
                        [95, 105, 125]
                    } else if until > f.tick {
                        [0, 255, 255]
                    } else {
                        [255, 50, 80]
                    },
                    label: String::new(),
                });
            }
        }
        let mut nodes = vec![];
        if let Some((entity, p)) = self.context {
            let z = room(
                f.q,
                entity.and_then(|id| self.position(f.q, id)).unwrap_or(p),
            );
            let zone = self.zones.get(&z);
            let mut hint = String::new();
            if let Some(id) = entity {
                if self.cameras.contains_key(&id) {
                    nodes.push(UiPanelProjection::button("intel.blind", Blind(id)));
                    nodes.push(UiPanelProjection::button("intel.spoof", Spoof(id)));
                } else if !self.muted.contains(&id) {
                    hint = self
                        .position(f.q, id)
                        .and_then(|a| self.runner(f, a))
                        .map_or_else(
                            || text("intel.range"),
                            |r| {
                                LocalizedText::key("intel.odds")
                                    .arg("chance", self.odds(f, id, r))
                                    .wire()
                            },
                        );
                    if self.contacts.contains(&id) || f.q.entity_has_tag(id, "team_lead") {
                        nodes.push(UiPanelProjection::button("intel.extract", Extract(id)));
                    }
                    if self.captive.contains_key(&id) {
                        for (key, cmd) in [
                            ("intel.clear", AllClear(id)),
                            ("intel.lure", Lure(id)),
                            ("intel.tap", Tap(id)),
                            ("intel.scramble", Scramble(id)),
                        ] {
                            nodes.push(UiPanelProjection::button(key, cmd));
                        }
                    }
                }
            }
            if entity.is_none()
                || entity.is_some_and(|id| {
                    self.captive.contains_key(&id) || self.cameras.contains_key(&id)
                })
            {
                nodes.push(UiPanelProjection::button(
                    if zone.is_some_and(|a| a.policy) {
                        "intel.disable"
                    } else {
                        "intel.policy"
                    },
                    TogglePolicy(z),
                ));
                v.hints.resize(nodes.len(), hint.clone());
                if !zone.is_some_and(|a| a.mesh) {
                    nodes.push(UiPanelProjection::button("intel.mesh", InstallMesh(z)));
                }
                if !zone.is_some_and(|a| a.jammer) {
                    nodes.push(UiPanelProjection::button("intel.jammer", InstallJammer(z)));
                }
                let off = zone.is_some_and(|a| a.blackout);
                nodes.push(UiPanelProjection::button(
                    if off { "intel.restore" } else { "intel.outage" },
                    Power(z, off),
                ));
            } else {
                v.hints.resize(nodes.len(), hint);
            }
            if !nodes.is_empty() {
                v.context = Some(p);
            }
        }
        nodes.insert(0, UiNode::Viewport(v));
        let cmd = RegisterUiPanelCmd::new(UiPanel {
            panel_id: "intel_overlay".into(),
            owner_slice: SLICE_ID.into(),
            title: text("intel.title"),
            dock: UiDock::Context,
            order: 2,
            nodes,
        });
        let hash = fnv1a_64(&cmd.encode_contract());
        if self.hash != hash {
            self.hash = hash;
            f.out.push_contract_command(&cmd);
        }
    }
}
