//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-biomes-cyberpunk`.

fn main() {
    let mut slice = slice_biomes_cyberpunk::build_cyberpunk_biomes_slice();
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-biomes-cyberpunk WASI guest error: {err}");
        std::process::exit(1);
    }
}
