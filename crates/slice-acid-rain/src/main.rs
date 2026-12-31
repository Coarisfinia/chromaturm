//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-acid-rain`.

use slice_acid_rain::AcidRainSlice;
fn main() {
    let preset = std::env::var("CHROMATURM_SCENARIO").unwrap_or_default();
    let scenario = preset.as_str();
    run(AcidRainSlice::new(match scenario {
        "tower" | "tower-rain" | "stress" | "stress-rain" | "roof-rain" | "enclave" => {
            let (
                seed,
                clear_ticks,
                drizzle_ticks,
                downpour_ticks,
                exposed_mood_penalty,
                spark_interval_ticks,
            ) = match scenario {
                "tower" => (0xAC1D_25D0, 120, 10, 10, 4.0, 2),
                "tower-rain" => (0xAC1D_25D0, 2, 2, 40, 4.0, 1),
                "stress" => (0xAC1D_0200, 100, 10, 10, 3.0, 2),
                "stress-rain" => (0xAC1D_0200, 3, 3, 40, 3.0, 2),
                "roof-rain" => (0xAC1D_2077, 3, 2, 20, 5.0, 1),
                _ => (0xAC1D_E2E0, 4, 4, 6, 5.0, 2),
            };
            slice_acid_rain::AcidRainConfig {
                seed,
                clear_ticks,
                drizzle_ticks,
                downpour_ticks,
                exposed_mood_penalty,
                spark_interval_ticks,
                phase_jitter_ticks: 0,
            }
        }
        _ => Default::default(),
    }));
}
fn run(mut slice: AcidRainSlice) {
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-acid-rain WASI guest error: {err}");
        std::process::exit(1);
    }
}
