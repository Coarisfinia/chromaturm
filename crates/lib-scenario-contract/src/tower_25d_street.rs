use crate::ScenarioHost;
use chromaturm_slice_sdk::{build::DesignateBuild, *};
use lib_door_contract::{DoorState, RegisterDoorCmd, RevealZoneBounds};
use lib_factions_contract::{
    BaseHydrationState, BasePerimeterBounds, BreakoutCutFreeCmd, FactionBaseId, FactionId,
    FactionKind, RegisterBountyKioskCmd, RegisterFactionBaseCmd, RegisterFactionCmd,
    ReportStarterThugCallInCmd,
};
use lib_render_desc::slots::*;
use lib_worldgen_contract::RevealZoneCmd;

/// World voxel coordinate of the Floor 1 starter tower exterior exit door.
pub const TOWER_EXIT_DOOR_POS: VoxelPos = VoxelPos::new(21, 5, 2);

/// Inclusive voxel bounds of the cluttered cyberpunk street outside the exit door.
pub const STREET_REVEAL_MIN: VoxelPos = VoxelPos::new(22, 4, 0);
pub const STREET_REVEAL_MAX: VoxelPos = VoxelPos::new(33, 11, 5);

/// Dispatches `DesignateBuild` contracts for the cluttered cyberpunk street outside the exit door
/// (`x = 22..=33`, `y = 4..=10`, `z = 0..=5`): rain-slicked asphalt, neon bollards, stacked
/// shipping crates, street barricades, and a neon streetlamp/debris cluster.
pub(super) fn dispatch_cyberpunk_street_voxels(sim: &mut impl ScenarioHost) {
    let mut designate = |pos: VoxelPos, material| {
        sim.dispatch_contract_command(&DesignateBuild { pos, material });
    };

    // Rain-slicked asphalt pavement & curb strips (y = 4, x = 22..=33, z = 0..=5).
    for x in 22..=33 {
        for z in 0..=5 {
            let mat = if z == 5 {
                MAT_CHROME_STEEL
            } else if z == 4 && (x % 3 == 0) {
                MAT_NEON_CYAN
            } else if (x == 24 || x == 29) && (1..=3).contains(&z) {
                MAT_CATWALK_GRATE
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 4, z), mat);
        }
    }

    // Low rain-slicked concrete street parapet along the back edge (z = 0).
    for x in 22..=33 {
        let mat = if x % 4 == 2 {
            MAT_CHROME_STEEL
        } else {
            MAT_NEON_CONCRETE
        };
        designate(VoxelPos::new(x, 5, 0), mat);
    }

    // Neon street bollards lining the wet pavement.
    for (bx, glow) in [(23, MAT_NEON_CYAN), (29, MAT_NEON_AMBER)] {
        designate(VoxelPos::new(bx, 5, 4), MAT_CHROME_STEEL);
        designate(VoxelPos::new(bx, 6, 4), glow);
    }

    // Stacked cyberpunk shipping crates cluttering the mid-street.
    for x in 25..=26 {
        for z in 1..=2 {
            designate(VoxelPos::new(x, 5, z), MAT_CHROME_STEEL);
        }
    }
    designate(VoxelPos::new(25, 6, 1), MAT_FREIGHT_HAZARD);
    designate(VoxelPos::new(26, 6, 1), MAT_NEON_CONCRETE);
    designate(VoxelPos::new(26, 6, 2), MAT_FREIGHT_HAZARD);
    designate(VoxelPos::new(26, 7, 1), MAT_NEON_AMBER);

    // Street barricade with hazard warning strip.
    designate(VoxelPos::new(28, 5, 2), MAT_CHROME_STEEL);
    designate(VoxelPos::new(28, 5, 3), MAT_FREIGHT_HAZARD);
    designate(VoxelPos::new(29, 5, 2), MAT_FREIGHT_HAZARD);
    designate(VoxelPos::new(29, 6, 2), MAT_NEON_AMBER);

    // Derelict streetlamp mast & neon sign overhang + street debris.
    for y in 5..=9 {
        designate(VoxelPos::new(31, y, 1), MAT_CHROME_STEEL);
    }
    designate(VoxelPos::new(30, 9, 1), MAT_CHROME_STEEL);
    designate(VoxelPos::new(30, 9, 2), MAT_NEON_MAGENTA);
    designate(VoxelPos::new(31, 9, 2), MAT_NEON_CYAN);

    // Scattered derelict street debris near the far curb.
    designate(VoxelPos::new(32, 5, 2), MAT_NEON_CONCRETE);
    designate(VoxelPos::new(32, 5, 3), MAT_CHROME_STEEL);
    designate(VoxelPos::new(33, 5, 3), MAT_NEON_CONCRETE);
}

/// Registers the closed ground-floor exterior exit door linked to the street reveal zone,
/// and reveals ONLY the starter tower interior (`x = 0..=19`) so the street outside starts
/// shrouded in 2.5D Fog of War.
pub(super) fn configure_exit_door_and_initial_fog(
    sim: &mut impl ScenarioHost,
    exit_door: EntityId,
) {
    sim.dispatch_contract_command(&RegisterDoorCmd {
        door_id: exit_door,
        label: "Street Exit Bulkhead".into(),
        pos: TOWER_EXIT_DOOR_POS,
        height_voxels: 3,
        initial_state: DoorState::Closed,
        occludes_fog: true,
        linked_reveal_zone: Some(RevealZoneBounds::new(STREET_REVEAL_MIN, STREET_REVEAL_MAX)),
        closed_material: MAT_DOOR_BULKHEAD,
    });
    // Reveal the tower interior (cells x=0..=4) while keeping the exterior street (cells x=5..=8) fogged.
    sim.dispatch_contract_command(&RevealZoneCmd::new(
        VoxelPos::new(0, -5, -2),
        VoxelPos::new(19, 17, 5),
    ));
}

/// Seeds the derelict outskirts tower breakout & emergent faction showcase (`slice-factions`)
/// so the `--tower-25d` diorama displays the `FACTIONS` HUD panel and Elbow Blade implant.
pub(super) fn seed_tower_showcase_factions(
    sim: &mut impl ScenarioHost,
    blade_holder: EntityId,
    sentry: EntityId,
    guards: [EntityId; 4],
) {
    let gang_id = FactionId::new(1);
    let gang_base_id = FactionBaseId::new(101);
    let corp_id = FactionId::new(2);
    let corp_base_id = FactionBaseId::new(102);

    sim.dispatch_contract_command(&RegisterFactionCmd {
        faction_id: gang_id,
        name: "Rust Vipers".into(),
        kind: FactionKind::Gang,
        base_id: Some(gang_base_id),
    });
    sim.dispatch_contract_command(&RegisterFactionBaseCmd {
        base_id: gang_base_id,
        faction_id: gang_id,
        bounds: BasePerimeterBounds::new(
            VoxelPos::new(36, 4, 0),
            VoxelPos::new(48, 11, 5),
            VoxelPos::new(36, 5, 2),
        ),
        initial_hydration: BaseHydrationState::AbstractDormant,
        garrison_ids: vec![sentry, guards[2], guards[3]],
        supplies: 75,
        morale: 80,
        raid_readiness: 45,
    });
    sim.dispatch_contract_command(&RegisterFactionCmd {
        faction_id: corp_id,
        name: "Kurogane Sec".into(),
        kind: FactionKind::Megacorp,
        base_id: Some(corp_base_id),
    });
    sim.dispatch_contract_command(&RegisterFactionBaseCmd {
        base_id: corp_base_id,
        faction_id: corp_id,
        bounds: BasePerimeterBounds::new(
            VoxelPos::new(60, 12, 0),
            VoxelPos::new(76, 20, 5),
            VoxelPos::new(60, 14, 2),
        ),
        initial_hydration: BaseHydrationState::AbstractDormant,
        garrison_ids: guards[..2].to_vec(),
        supplies: 140,
        morale: 90,
        raid_readiness: 20,
    });
    sim.dispatch_contract_command(&RegisterBountyKioskCmd {
        kiosk_id: EntityId::from_u64(0xB001),
        label: "Street Bounty Chute".into(),
        pos: VoxelPos::new(28, 5, 4),
        linked_tube_network: Some(1),
        linked_megacorp: Some(corp_id),
    });

    // Cut the 3 starter pawns free using 1/2 durability on the Elbow Blade, and post a small
    // local Alive bounty from a starter thug call-in (teaching the Public Bounty Board).
    sim.dispatch_contract_command(&BreakoutCutFreeCmd {
        actor_id: blade_holder,
    });
    sim.dispatch_contract_command(&ReportStarterThugCallInCmd {
        faction_id: gang_id,
        target_pawn: blade_holder,
        caller_thug_id: sentry,
        reason: "Escaped derelict outskirts lockup past sleeping gang thugs".into(),
    });
}
