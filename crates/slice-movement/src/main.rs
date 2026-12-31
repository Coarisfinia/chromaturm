//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-movement`.

use slice_movement::MovementSlice;
fn main() {
    let preset = std::env::var("CHROMATURM_SCENARIO").unwrap_or_default();
    let scenario = preset.as_str();
    run(MovementSlice::new(match scenario {
        "tower" | "tower-rain" => 0.32,
        "stress" | "stress-rain" => 0.28,
        "roof" | "roof-rain" => 0.38,
        _ => 0.5,
    }));
}
fn run(mut slice: MovementSlice) {
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-movement WASI guest error: {err}");
        std::process::exit(1);
    }
}
