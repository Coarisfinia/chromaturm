//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-pawn-identity`.

fn main() {
    let mut slice = slice_pawn_identity::PawnIdentitySlice::default();
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-pawn-identity WASI guest error: {err}");
        std::process::exit(1);
    }
}
