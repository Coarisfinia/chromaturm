//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-voxel-build`.

use slice_voxel_build::VoxelBuildSlice;
fn main() {
    let preset = std::env::var("CHROMATURM_SCENARIO").unwrap_or_default();
    let scenario = preset.as_str();
    run(VoxelBuildSlice::new(match scenario {
        "tower" | "tower-rain" => 2048,
        "stress" | "stress-rain" => 4096,
        "roof" | "roof-rain" => 128,
        "enclave" => 32,
        _ => 4,
    }));
}
fn run(mut slice: VoxelBuildSlice) {
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-voxel-build WASI guest error: {err}");
        std::process::exit(1);
    }
}
