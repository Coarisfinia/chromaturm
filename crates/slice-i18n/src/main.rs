//! WASI 0.3 (`wasm32-wasip3`) component entrypoint for `slice-i18n`.

fn main() {
    let mut slice = slice_i18n::I18nSlice::default();
    if let Err(err) = chromaturm_slice_sdk::wasi_protocol::run_slice_guest(&mut slice) {
        eprintln!("slice-i18n WASI guest error: {err}");
        std::process::exit(1);
    }
}
