//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-worldgen`.

use slice_worldgen::WorldgenSlice;
fn main() {
    let preset = std::env::var("CHROMATURM_SCENARIO").unwrap_or_default();
    let scenario = preset.as_str();
    run(if scenario.starts_with("tower") {
        WorldgenSlice::new(lib_worldgen_contract::WorldSeed(0x2077_7000))
    } else {
        WorldgenSlice::default()
    });
}
fn run(mut slice: WorldgenSlice) {
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-worldgen WASI guest error: {err}");
        std::process::exit(1);
    }
}
