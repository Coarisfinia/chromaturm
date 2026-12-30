//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-provenance`.

fn main() {
    let mut slice = slice_provenance::ProvenanceSlice::new();
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-provenance WASI guest error: {err}");
        std::process::exit(1);
    }
}
