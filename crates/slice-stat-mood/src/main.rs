//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-stat-mood`.

fn main() {
    let mut slice = slice_stat_mood::StatMoodSlice::default();
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-stat-mood WASI guest error: {err}");
        std::process::exit(1);
    }
}
