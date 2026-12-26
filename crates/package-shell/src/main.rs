//! Chromaturm Headless Shell Runner (Step 1 verification harness).
//!
//! Demonstrates the Thin Wrapper <-> Thin Core <-> Uniform Slices contract
//! end-to-end without requiring a GPU or display server:
//! 1. Parses and validates slice `manifest.toml` files and risk-tiered confirmation defaults.
//! 2. Mounts all four uniform slices (`slice-voxel-build`, `slice-movement`,
//!    `slice-needs`, `slice-faulty-vending`).
//! 3. Seeds the cyberpunk rooftop apartment scene, runs fixed-timestep ticks, and
//!    feeds the typed `RenderDelta` stream into `RenderDeltaConsumer`.

use std::fs;
use std::path::Path;

use chromaturm_core::{
    CoreCommand, DispenseItemCmd, Simulation, SimulationConfig, SliceManifest, SpawnEntityCmd,
    Transform, VoxelPos, assess_slice_change,
};
use chromaturm_shell::render_consumer::RenderDeltaConsumer;
use chromaturm_shell::ui::SliceModalRow;
use slice_faulty_vending::FaultyVendingSlice;
use slice_movement::MovementSlice;
use slice_needs::NeedsSlice;
use slice_voxel_build::{MAT_CATWALK_GRATE, MAT_NEON_CONCRETE, VoxelBuildSlice};

fn main() {
    println!("=== Chromaturm Thin Wrapper (Headless Step 1 Runner) ===");

    inspect_workspace_slice_manifests();

    let mut sim = Simulation::new(SimulationConfig {
        tick_hz: 20,
        max_ticks_per_frame: 5,
    });
    let mut consumer = RenderDeltaConsumer::new(16);

    let mut voxel_slice = VoxelBuildSlice::new(8);
    for x in 0..4 {
        for z in 0..4 {
            let mat = if x == 3 {
                MAT_CATWALK_GRATE
            } else {
                MAT_NEON_CONCRETE
            };
            voxel_slice.enqueue_build(VoxelPos::new(x, 0, z), mat);
        }
    }

    sim.mount_slice(Box::new(voxel_slice))
        .expect("mount slice-voxel-build");
    sim.mount_slice(Box::new(MovementSlice::new(0.5)))
        .expect("mount slice-movement");
    sim.mount_slice(Box::new(NeedsSlice::default()))
        .expect("mount slice-needs");
    // 100% chance in this CLI smoke run so the spark + Annoyed face reaction is immediately visible.
    sim.mount_slice(Box::new(FaultyVendingSlice::new(0x2077, 100)))
        .expect("mount slice-faulty-vending");

    println!("Mounted slices: {:?}", sim.active_slice_ids());

    // Seed rooftop apartment entities via typed CoreCommands.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_faulty_vending:synth_noodle_vender".into(),
        transform: Transform::from_xyz(1.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(2.0, 1.0, 1.0),
        mesh: None,
    }));

    // Tick 0: spawn entities and place initial voxel slab.
    let d0 = sim.sim_tick();
    consumer.consume(d0);

    let ids = sim.entity_ids();
    let vender = ids[0];
    let runner = ids[1];

    // Queue a synth-noodle dispense command for Tick 1.
    sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
        dispenser: vender,
        recipient: runner,
        item_element_id: "slice_faulty_vending:synth_noodles".into(),
    }));

    // Run ticks 1..=3 so ItemDispensed -> FaultyVending -> Mood/Spark/Expression propagate.
    for _ in 0..3 {
        let delta = sim.sim_tick();
        consumer.consume(delta);
    }

    let remeshed = consumer.drain_remesh_queue();
    let runner_state = consumer.renderable(runner).expect("runner renderable");
    println!(
        "Completed {} ticks | solid voxels: {} | dirty chunks queued: {} | renderables: {} | runner face: {:?} (atlas #{})",
        sim.tick(),
        sim.voxels().solid_voxel_count(),
        remeshed.len(),
        consumer.renderable_count(),
        runner_state.expression,
        runner_state.expression_atlas_index,
    );
}

fn inspect_workspace_slice_manifests() {
    let manifest_paths = [
        "crates/slice-voxel-build/manifest.toml",
        "crates/slice-movement/manifest.toml",
        "crates/slice-needs/manifest.toml",
        "crates/slice-faulty-vending/manifest.toml",
    ];

    for rel in manifest_paths {
        let path = Path::new(rel);
        if let Ok(raw) = fs::read_to_string(path) {
            match SliceManifest::parse_toml(&raw) {
                Ok(manifest) => {
                    let assessment = assess_slice_change(&manifest, "dev-local-sha256", None);
                    let row = SliceModalRow::from_assessment(&assessment);
                    println!(
                        "  [manifest] {} v{} -> default_checked={} ({:?}), elements={}",
                        row.slice_id,
                        manifest.version,
                        row.checked,
                        row.badge.unwrap_or("none"),
                        manifest.elements.len(),
                    );
                }
                Err(err) => {
                    eprintln!("  [manifest] FAILED to parse {rel}: {err}");
                }
            }
        }
    }
}
