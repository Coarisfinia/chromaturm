//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-vending`.

fn main() {
    let mut slice = slice_vending::VendingSlice::new();
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-vending WASI guest error: {err}");
        std::process::exit(1);
    }
}
