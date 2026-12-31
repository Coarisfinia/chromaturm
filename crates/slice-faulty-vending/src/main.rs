//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-faulty-vending`.

use slice_faulty_vending::FaultyVendingSlice;
fn main() {
    let preset = std::env::var("CHROMATURM_SCENARIO").unwrap_or_default();
    let scenario = preset.as_str();
    run(FaultyVendingSlice::new(
        match scenario {
            "tower" | "tower-rain" => 0x2077_25D0,
            "stress" | "stress-rain" => 0x2077_0200,
            "roof" | "roof-rain" => 0x2077,
            "enclave" => 0x2077_E2E1,
            _ => return run(FaultyVendingSlice::default()),
        },
        100,
    ));
}
fn run(mut slice: FaultyVendingSlice) {
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-faulty-vending WASI guest error: {err}");
        std::process::exit(1);
    }
}
