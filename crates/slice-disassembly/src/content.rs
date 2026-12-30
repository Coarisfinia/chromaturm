//! Co-located content definitions for `slice-disassembly`:
//! - Built-in field disassembly & assembly recipes
//! - Showcase `WristTorch` procedural primitive-kitbash attachment (`RightArm::OuterSkinPoint`)
//! - Strictly typed `StatKey` registrations (`ASSEMBLY_XP`, `ASSEMBLY_SKILL`, tool implants)

use chromaturm_slice_sdk::TickOutput;
use lib_disassembly_contract::{
    ASSEMBLY_SKILL, ASSEMBLY_XP, AssemblyIngredient, AssemblyRecipe, DisassemblyRecipe,
    WRIST_TORCH_HP,
};
use lib_inventory_contract::{
    MAT_CARBON_FIBER, MAT_GOLD_ALLOY, MAT_POLYMER, MAT_STEEL, MAT_SYNTHWEAVE, MAT_TITANIUM,
    MaterialComposition, MaterialId,
};
use lib_render_desc::{
    AttachmentDesc, PrimitiveDesc, PrimitiveShape, SocketAnchorTier, SocketId, SocketZone,
};
use lib_stat_contract::RegisterStatCmd;

use crate::SLICE_ID;

pub const ELEMENT_WRIST_TORCH: &str = "slice_disassembly:wrist_torch";
pub const ELEMENT_FIELD_PATCH_KIT: &str = "slice_disassembly:field_patch_kit";
pub const ELEMENT_SCRAP_BLADE: &str = "slice_disassembly:scrap_blade";
pub const ATTACHMENT_WRIST_TORCH: &str = "slice_disassembly:wrist_torch_rig";

pub const RECIPE_ASM_FIELD_PATCH_KIT: &str = "slice_disassembly:asm_field_patch_kit";
pub const RECIPE_ASM_SCRAP_BLADE: &str = "slice_disassembly:asm_scrap_blade";

pub const TOOL_IMPLANT_HP_MAX: f32 = 30.0;

/// Deterministic element ID for spawned material scrap entities.
pub fn scrap_element_id(material_id: MaterialId) -> String {
    match material_id {
        MAT_STEEL => "slice_disassembly:scrap_steel".into(),
        MAT_SYNTHWEAVE => "slice_disassembly:scrap_synthweave".into(),
        MAT_TITANIUM => "slice_disassembly:scrap_titanium".into(),
        MAT_POLYMER => "slice_disassembly:scrap_polymer".into(),
        MAT_CARBON_FIBER => "slice_disassembly:scrap_carbon_fiber".into(),
        MAT_GOLD_ALLOY => "slice_disassembly:scrap_gold_alloy".into(),
        other => format!("slice_disassembly:scrap_mat_{}", other.as_u32()),
    }
}

/// Human-readable display name for a material scrap item.
pub fn scrap_display_name(material_id: MaterialId) -> String {
    match material_id {
        MAT_STEEL => "Steel Scrap".into(),
        MAT_SYNTHWEAVE => "Synthweave Scrap".into(),
        MAT_TITANIUM => "Titanium Scrap".into(),
        MAT_POLYMER => "Polymer Scrap".into(),
        MAT_CARBON_FIBER => "Carbon Fiber Scrap".into(),
        MAT_GOLD_ALLOY => "Gold Alloy Scrap".into(),
        other => format!("Material #{} Scrap", other.as_u32()),
    }
}

/// Pure-Rust procedural primitive-kitbash attachment for the `WristTorch` tool implant
/// anchored to `RightArm::OuterSkinPoint` (`ForearmOuter` zone).
pub fn wrist_torch_attachment() -> AttachmentDesc {
    AttachmentDesc::new(
        ATTACHMENT_WRIST_TORCH,
        SocketId::RightArm,
        SocketAnchorTier::OuterSkinPoint,
    )
    .with_zone(SocketZone::ForearmOuter)
    .with_stack_layer(15, 0.018)
    .with_primitive(
        PrimitiveDesc::new(PrimitiveShape::Cylinder, [0.032, 0.13, 0.032], 2)
            .with_offset([0.020, 0.02, -0.015]),
    )
    .with_primitive(
        PrimitiveDesc::new(PrimitiveShape::TaperedPrism, [0.024, 0.065, 0.024], 3)
            .with_offset([0.024, -0.075, -0.015])
            .with_emissive([1.0, 0.54, 0.10]),
    )
}

/// Built-in field disassembly recipes covering showcase items and world props.
pub fn builtin_disassembly_recipes() -> Vec<DisassemblyRecipe> {
    vec![
        DisassemblyRecipe {
            recipe_id: "slice_disassembly:disasm_ballistic_vest".into(),
            owner_slice: SLICE_ID.into(),
            element_id: "slice_inventory:ballistic_vest".into(),
            display_name: "Ballistic Vest".into(),
            composition: MaterialComposition::new(vec![(MAT_STEEL, 60), (MAT_SYNTHWEAVE, 40)])
                .expect("60 + 40 = 100"),
            total_mass_kg: 8.0,
            base_work_ticks: 6,
        },
        DisassemblyRecipe {
            recipe_id: "slice_disassembly:disasm_courier_pack".into(),
            owner_slice: SLICE_ID.into(),
            element_id: "slice_inventory:courier_pack".into(),
            display_name: "Courier Pack".into(),
            composition: MaterialComposition::new(vec![(MAT_SYNTHWEAVE, 75), (MAT_POLYMER, 25)])
                .expect("75 + 25 = 100"),
            total_mass_kg: 2.4,
            base_work_ticks: 4,
        },
        DisassemblyRecipe {
            recipe_id: "slice_disassembly:disasm_vending_machine".into(),
            owner_slice: SLICE_ID.into(),
            element_id: "slice_faulty_vending:synth_noodle_vender".into(),
            display_name: "Synth-Noodle Vender".into(),
            composition: MaterialComposition::new(vec![(MAT_STEEL, 70), (MAT_POLYMER, 30)])
                .expect("70 + 30 = 100"),
            total_mass_kg: 32.0,
            base_work_ticks: 10,
        },
        DisassemblyRecipe {
            recipe_id: "slice_disassembly:disasm_prop_static".into(),
            owner_slice: SLICE_ID.into(),
            element_id: "core:prop_static".into(),
            display_name: "Salvage Fixture".into(),
            composition: MaterialComposition::pure(MAT_STEEL),
            total_mass_kg: 4.0,
            base_work_ticks: 4,
        },
    ]
}

/// Built-in field assembly recipes craftable anywhere without a workbench.
pub fn builtin_assembly_recipes() -> Vec<AssemblyRecipe> {
    vec![
        AssemblyRecipe {
            recipe_id: RECIPE_ASM_FIELD_PATCH_KIT.into(),
            owner_slice: SLICE_ID.into(),
            output_element_id: ELEMENT_FIELD_PATCH_KIT.into(),
            display_name: "Field Patch Kit".into(),
            output_composition: MaterialComposition::new(vec![
                (MAT_STEEL, 60),
                (MAT_SYNTHWEAVE, 40),
            ])
            .expect("60 + 40 = 100"),
            output_weight_kg: 1.6,
            output_volume_l: 1.0,
            ingredients: vec![
                AssemblyIngredient {
                    material_id: MAT_STEEL,
                    required_mass_kg: 1.0,
                },
                AssemblyIngredient {
                    material_id: MAT_SYNTHWEAVE,
                    required_mass_kg: 0.6,
                },
            ],
            base_work_ticks: 5,
        },
        AssemblyRecipe {
            recipe_id: RECIPE_ASM_SCRAP_BLADE.into(),
            owner_slice: SLICE_ID.into(),
            output_element_id: ELEMENT_SCRAP_BLADE.into(),
            display_name: "Scrap Shiv".into(),
            output_composition: MaterialComposition::pure(MAT_STEEL),
            output_weight_kg: 0.9,
            output_volume_l: 0.4,
            ingredients: vec![AssemblyIngredient {
                material_id: MAT_STEEL,
                required_mass_kg: 1.0,
            }],
            base_work_ticks: 4,
        },
    ]
}

/// Registers core stats owned by `slice-disassembly` in `slice-pawn-stats`:
/// `ASSEMBLY_XP`, derived `ASSEMBLY_SKILL`, and showcase `WRIST_TORCH_HP` (`0..=30 HP`).
/// Peer slices may additionally register `TOOL_IMPLANT_BONUS`, `PRECISION_DRIVER_FINGERS_HP`,
/// or `MAGNETIC_CLAMP_HP` — all are automatically included in `derive_assembly_skill_from_stats`.
pub fn emit_stat_registrations(out: &mut TickOutput) {
    out.push_contract_command(
        &RegisterStatCmd::for_key(ASSEMBLY_XP, "Assembly XP", 0.0, 100.0, 0.0, 0.0, SLICE_ID)
            .with_tags(["skill", "craft"])
            .with_description(
                "Organic field disassembly & assembly experience gained through work.",
            )
            .with_influences([
                "Contributes +0.25/pt to derived Assembly Skill",
                "Grows automatically on every completed field disassembly or assembly",
            ]),
    );
    out.push_contract_command(
        &RegisterStatCmd::for_key(
            ASSEMBLY_SKILL,
            "Assembly Skill",
            1.0,
            60.0,
            9.0,
            0.0,
            SLICE_ID,
        )
        .with_tags(["skill", "derived"])
        .with_description("Derived field disassembly & assembly skill (no bench required).")
        .with_influences([
            "Derived from Tempo (x0.60) + Assembly XP (x0.25) + Tool Implants",
            "Scaled by intact Left/Right hands and all 10 individual fingers",
            "Governs scrap recovery rate (45%-95%) and field work speed",
        ]),
    );
    out.push_contract_command(
        &RegisterStatCmd::for_key(
            WRIST_TORCH_HP,
            "Wrist Torch",
            0.0,
            TOOL_IMPLANT_HP_MAX,
            0.0,
            0.0,
            SLICE_ID,
        )
        .with_thresholds(Some(10.0), Some(5.0), None)
        .with_tags(["cyberware", "equipment", "tool"])
        .with_description(
            "Forearm micro-plasma cutting & welding implant (30 HP durability; active while > 0).",
        )
        .with_influences(["While operational: +6.0 Tool Bonus to derived Assembly Skill"]),
    );
}
