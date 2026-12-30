//! Built-in item descriptors, constants, and pre-task hook registration for `slice-common-sense`.

use chromaturm_slice_sdk::TickOutput;
use lib_inventory_contract::{EquipmentSpec, MAT_POLYMER, MAT_TITANIUM, MaterialComposition};
use lib_jobs_contract::RegisterPreTaskHookCmd;
use lib_render_desc::{SocketAnchorTier, SocketId, SocketZone};

use crate::SLICE_ID;

/// Canonical element ID for the late-game Shrink Ray tool.
pub const ELEMENT_SHRINK_RAY: &str = "slice_common_sense:shrink_ray";

/// Canonical display name used to recognize Shrink Ray equipment in a pawn's inventory.
pub const SHRINK_RAY_ITEM_NAME: &str = "Shrink Ray";

/// Canonical pre-task hook ID registered with `slice-jobs`.
pub const HOOK_ID_COMMON_SENSE: &str = "common_sense:pre_task_opportunity";

/// Canonical element ID of live acid-rain hazard puddles observed automatically.
pub const ELEMENT_ACID_PUDDLE: &str = "slice_acid_rain:acid_puddle";

/// Disjoint base for `JobId`s allocated by `slice-common-sense` pre-task sub-jobs.
pub const SUB_JOB_ID_BASE: u64 = 0x3400_0000_0000_0000;

/// Returns the pure-Rust [`EquipmentSpec`] for the late-game **Shrink Ray** tool.
pub fn shrink_ray_equipment_spec() -> EquipmentSpec {
    EquipmentSpec {
        item_name: SHRINK_RAY_ITEM_NAME.to_string(),
        mount_socket: SocketId::RightHand,
        mount_zone: SocketZone::Default,
        anchor: SocketAnchorTier::OutermostLayerPoint,
        layer_order: 20,
        thickness: 0.015,
        weight_mult: 1.0,
        armor_mult: 0.0,
        coverage: Vec::new(),
        composition: MaterialComposition::new(vec![(MAT_TITANIUM, 60), (MAT_POLYMER, 40)])
            .expect("60% titanium + 40% polymer sums to 100%"),
        base_volume_l: 1.8,
        container: None,
    }
}

/// Emits the Tier 4 [`RegisterPreTaskHookCmd`] wiring `slice-common-sense` into `slice-jobs`.
pub(crate) fn emit_hook_registration(out: &mut TickOutput) {
    out.push_contract_command(&RegisterPreTaskHookCmd {
        hook_id: HOOK_ID_COMMON_SENSE.to_string(),
        owner_slice: SLICE_ID.to_string(),
        match_kind: None,
        match_tag: None,
    });
}
