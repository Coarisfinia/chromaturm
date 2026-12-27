//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-coffee`.

fn main() {
    let mut slice = slice_coffee::build_coffee_slice();
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-coffee WASI guest error: {err}");
        std::process::exit(1);
    }
}
