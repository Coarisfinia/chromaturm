//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-pawn-stats`.

fn main() {
    let mut slice = slice_pawn_stats::PawnStatsSlice::default();
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-pawn-stats WASI guest error: {err}");
        std::process::exit(1);
    }
}
