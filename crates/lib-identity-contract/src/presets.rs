//! Curated high-contrast 3-color palettes, faction liveries, and default open role pips.

use lib_render_desc::PawnPalette;

use crate::types::RolePipDef;

/// 8 mutually distinct, high-contrast 3-color palettes auto-assigned to player pawns on start
/// or recruitment so core crew members never blend together at tower zoom or room zoom.
pub const PLAYER_CREW_PALETTES: [PawnPalette; 8] = [
    // 0: Electric Cyan & Cobalt Runner
    PawnPalette::new([34, 72, 124], [214, 174, 72], [20, 236, 255]),
    // 1: Crimson Trench & Neon Amber
    PawnPalette::new([148, 36, 48], [46, 52, 68], [255, 168, 28]),
    // 2: Emerald Rig & Lime Visor
    PawnPalette::new([32, 110, 74], [204, 198, 170], [64, 255, 126]),
    // 3: Violet Cyber & Hot Magenta
    PawnPalette::new([98, 42, 138], [186, 186, 212], [255, 42, 186]),
    // 4: Ochre Industrial & Ice Blue
    PawnPalette::new([166, 108, 32], [58, 66, 76], [96, 224, 255]),
    // 5: Slate Tactical & Coral Red
    PawnPalette::new([64, 78, 92], [224, 128, 64], [255, 78, 96]),
    // 6: Teal Bomber & Gold Accent
    PawnPalette::new([28, 114, 126], [148, 52, 76], [255, 220, 56]),
    // 7: Ivory Synth-Coat & Electric Indigo
    PawnPalette::new([178, 186, 198], [44, 58, 96], [124, 110, 255]),
];

/// Sterile Megacorp / Factory-Vat uniform palette (dark glass, corp-blue/white telemetry).
pub const MEGACORP_VAT_PALETTE: PawnPalette =
    PawnPalette::new([34, 42, 56], [208, 220, 236], [116, 196, 255]);

/// Weathered Street / Gang faction livery palette (rust/crimson bandana trim + amber/red visor).
pub const STREET_GANG_PALETTE: PawnPalette =
    PawnPalette::new([76, 44, 48], [210, 62, 54], [255, 124, 44]);

/// Returns the deterministic high-contrast player crew palette for recruitment slot `index`.
pub const fn player_crew_palette_for_slot(index: usize) -> PawnPalette {
    PLAYER_CREW_PALETTES[index % PLAYER_CREW_PALETTES.len()]
}

/// Default open role-pip definitions seeded by `slice-pawn-identity` (extensible via `RegisterRolePipCmd`).
pub fn default_role_pips() -> Vec<RolePipDef> {
    vec![
        RolePipDef {
            tag: "cyberdeck".into(),
            role_id: "netrunner".into(),
            label_key: "identity.role.netrunner".into(),
            glyph: "N".into(),
            rgb: [196, 92, 255],
        },
        RolePipDef {
            tag: "ranged".into(),
            role_id: "ranged".into(),
            label_key: "identity.role.ranged".into(),
            glyph: "R".into(),
            rgb: [46, 226, 255],
        },
        RolePipDef {
            tag: "melee".into(),
            role_id: "melee".into(),
            label_key: "identity.role.melee".into(),
            glyph: "M".into(),
            rgb: [255, 144, 52],
        },
        RolePipDef {
            tag: "colonist_pawn".into(),
            role_id: "melee".into(),
            label_key: "identity.role.melee".into(),
            glyph: "M".into(),
            rgb: [255, 144, 52],
        },
    ]
}
