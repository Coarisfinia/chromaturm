//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-faulty-vending`.

fn main() {
    let mut slice = slice_faulty_vending::FaultyVendingSlice::default();
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-faulty-vending WASI guest error: {err}");
        std::process::exit(1);
    }
}
