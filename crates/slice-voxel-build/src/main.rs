//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-voxel-build`.

fn main() {
    let mut slice = slice_voxel_build::VoxelBuildSlice::new(4);
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-voxel-build WASI guest error: {err}");
        std::process::exit(1);
    }
}
