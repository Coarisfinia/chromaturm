//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-movement`.

fn main() {
    let mut slice = slice_movement::MovementSlice::new(0.5);
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-movement WASI guest error: {err}");
        std::process::exit(1);
    }
}
