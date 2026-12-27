//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-acid-rain`.

fn main() {
    let mut slice = slice_acid_rain::AcidRainSlice::default();
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-acid-rain WASI guest error: {err}");
        std::process::exit(1);
    }
}
