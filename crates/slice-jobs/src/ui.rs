//! Pure stateless vertical UI projection for `slice-jobs`.
//!
//! Renders an Approach B `JOBS` HUD panel docked into `slice-ui-base` showing
//! active, queued, blocked, and completed colony jobs with priority badges,
//! pawn assignments, and click-to-unfold details.

use lib_jobs_contract::{JobStatus, JobsSummarySnapshot};
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiNode, UiPanel, UiSourceCardKind,
    UiTone,
};

use crate::SLICE_ID;

pub const JOBS_PANEL_ID: &str = "jobs";

/// Pure stateless projection of [`JobsSummarySnapshot`] into a docked [`UiPanel`].
pub fn project_jobs_panel(snap: &JobsSummarySnapshot) -> RegisterUiPanelCmd {
    let mut nodes = Vec::new();

    nodes.push(UiNode::KeyValue {
        key: "Queue".into(),
        value: format!(
            "{} active · {} queued · {} done",
            snap.total_active, snap.total_queued, snap.total_completed
        ),
    });

    if snap.registered_hooks > 0 {
        nodes.push(UiNode::KeyValue {
            key: "Pre-Task Hooks".into(),
            value: format!("{} active", snap.registered_hooks),
        });
    }

    if !snap.jobs.is_empty() {
        nodes.push(UiNode::SectionHeader("COLONY JOBS".into()));
        for job in snap.jobs.iter().take(6) {
            let tone = match job.status {
                JobStatus::InProgress => UiTone::Cyan,
                JobStatus::Reserved => UiTone::Amber,
                JobStatus::Blocked => UiTone::Magenta,
                JobStatus::Queued => UiTone::Neutral,
                JobStatus::Completed => UiTone::Green,
                JobStatus::Cancelled => UiTone::Danger,
            };

            let mut chips = vec![
                UiChip::new(job.kind.short_label(), UiTone::Neutral),
                UiChip::new(format!("P{}", job.priority.as_u8()), tone),
                UiChip::new(
                    format!("{}/{}", job.work_done_ticks, job.required_work_ticks),
                    tone,
                ),
            ];
            if job.parent_job_id.is_some() {
                chips.push(UiChip::new("PRE-TASK", UiTone::Magenta));
            }

            let pawn_line = match job.assigned_pawn {
                Some(p) => format!("Assigned: pawn #{:x}", p.index),
                None => "Assigned: unassigned".into(),
            };
            let target_line = match job.target_voxel {
                Some(v) => format!("Target voxel: ({}, {}, {})", v.x, v.y, v.z),
                None => "Target: entity/local".into(),
            };

            let detail = UiAccordionDetail {
                summary: format!("{} [{}]", job.title, job.status.label()),
                math_line: format!(
                    "Progress: {}/{} ticks · Priority P{}",
                    job.work_done_ticks,
                    job.required_work_ticks,
                    job.priority.as_u8()
                ),
                ceiling_line: pawn_line,
                modifiers: Vec::new(),
                influences: vec![target_line],
            };

            nodes.push(UiNode::SourceCard {
                item_id: format!("jobs:job_{}", job.job_id.to_u64()),
                title: job.title.clone(),
                source_slice: SLICE_ID.into(),
                accent_tag: tone,
                kind: UiSourceCardKind::PassiveAugment {
                    badge: job.status.label().into(),
                    damaged_hp: None,
                },
                chips,
                detail: Some(detail),
            });
        }
    }

    let panel = UiPanel {
        panel_id: JOBS_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: lib_i18n_contract::LocalizedText::key("jobs.title").wire(),
        dock: UiDock::Right,
        order: 5,
        nodes,
    };
    RegisterUiPanelCmd::new(panel)
}
