//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-combat`.

fn main() {
    let mut slice = slice_combat::CombatSlice::default();
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-combat WASI guest error: {err}");
        std::process::exit(1);
    }
}
