//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-factions`.

fn main() {
    let mut slice = slice_factions::FactionsSlice::new();
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-factions WASI guest error: {err}");
        std::process::exit(1);
    }
}
