#!/usr/bin/env bash
# Builds every uniform vertical slice crate (`crates/slice-*`) for WASI 0.3
# (`wasm32-wasip3`) and stages the runtime distribution layout (Architecture Section 8)
# alongside the `core-sim` / `core-shell` / `app-chromaturm` workspace layout:
#
#   <out>/slices/<slice-id>/
#     ├── manifest.toml
#     ├── slice.wasm
#     └── assets/          (copied when present in the slice crate)
#
# Usage:
#   ./scripts/build-slices-wasi.sh [--out <dir>] [--debug | --release] [--dry-run]

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

TARGET="wasm32-wasip3"
OUT_DIR="${REPO_ROOT}/dist"
PROFILE="release"
DRY_RUN=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --out)
            if [[ $# -lt 2 ]]; then
                echo "error: --out requires a directory argument" >&2
                exit 2
            fi
            OUT_DIR="$2"
            shift 2
            ;;
        --release)
            PROFILE="release"
            shift
            ;;
        --debug)
            PROFILE="debug"
            shift
            ;;
        --dry-run)
            DRY_RUN=1
            shift
            ;;
        -h|--help)
            sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "error: unknown option '$1'" >&2
            exit 2
            ;;
    esac
done

hash_file() {
    local file="$1"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$file" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$file" | awk '{print $1}'
    else
        echo "(sha256 tool unavailable)"
    fi
}

parse_manifest_field() {
    local manifest="$1"
    local field="$2"
    awk -F'=' -v key="$field" '
        /^[[:space:]]*\[/ { exit }
        {
            k = $1
            gsub(/^[[:space:]]+|[[:space:]]+$/, "", k)
            if (k == key) {
                v = substr($0, index($0, "=") + 1)
                gsub(/#.*$/, "", v)
                gsub(/^[[:space:]]*"|"[[:space:]]*$/, "", v)
                print v
                exit
            }
        }
    ' "$manifest"
}

SLICE_DIRS=()
for dir in "${REPO_ROOT}"/crates/slice-*; do
    if [[ -d "$dir" && -f "${dir}/Cargo.toml" && -f "${dir}/manifest.toml" ]]; then
        SLICE_DIRS+=("$dir")
    fi
done

if [[ ${#SLICE_DIRS[@]} -eq 0 ]]; then
    echo "error: no crates/slice-* packages found under ${REPO_ROOT}" >&2
    exit 1
fi

if [[ "$DRY_RUN" -eq 0 ]]; then
    if ! command -v rustup >/dev/null 2>&1; then
        echo "error: rustup is required to verify target '${TARGET}'" >&2
        exit 1
    fi
    if ! rustup target list --installed | grep -qx "${TARGET}"; then
        cat >&2 <<EOF
error: Rust target '${TARGET}' is not installed.

Activate WASI 0.3 slice builds once online with:
  rustup target add ${TARGET}
  ./scripts/build-slices-wasi.sh --out "${OUT_DIR}"
EOF
        exit 1
    fi
fi

STAGED_ROOT="${OUT_DIR}/slices"
echo "Staging ${#SLICE_DIRS[@]} Chromaturm slices for ${TARGET} (${PROFILE}) -> ${STAGED_ROOT}"

if [[ "$DRY_RUN" -eq 0 ]]; then
    mkdir -p "${STAGED_ROOT}"
fi

for dir in "${SLICE_DIRS[@]}"; do
    crate_dir_name="$(basename "$dir")"
    manifest_path="${dir}/manifest.toml"
    slice_id="$(parse_manifest_field "$manifest_path" "id")"
    wasm_entry="$(parse_manifest_field "$manifest_path" "wasm")"

    if [[ -z "$slice_id" ]]; then
        echo "error: ${manifest_path} is missing required field 'id'" >&2
        exit 1
    fi
    if [[ ! "$slice_id" =~ ^[a-zA-Z0-9_-]+$ ]]; then
        echo "error: ${manifest_path} has invalid id '${slice_id}' (must match ^[a-zA-Z0-9_-]+$)" >&2
        exit 1
    fi

    crate_snake="${crate_dir_name//-/_}"
    stage_dir="${STAGED_ROOT}/${slice_id}"
    built_wasm="${REPO_ROOT}/target/${TARGET}/${PROFILE}/${crate_snake}.wasm"

    if [[ "$DRY_RUN" -eq 1 ]]; then
        if [[ -n "$wasm_entry" ]]; then
            if [[ "$PROFILE" == "release" ]]; then
                echo "  [dry-run] cargo build --package ${crate_dir_name} --target ${TARGET} --release"
            else
                echo "  [dry-run] cargo build --package ${crate_dir_name} --target ${TARGET}"
            fi
            echo "  [dry-run] stage ${stage_dir}/{manifest.toml, ${wasm_entry}}"
        else
            echo "  [dry-run] data-only slice -> stage ${stage_dir}/manifest.toml"
        fi
        if [[ -d "${dir}/assets" ]]; then
            echo "  [dry-run] copy ${dir}/assets -> ${stage_dir}/assets"
        fi
        continue
    fi

    rm -rf "${stage_dir}"
    mkdir -p "${stage_dir}"
    cp "${manifest_path}" "${stage_dir}/manifest.toml"

    if [[ -n "$wasm_entry" ]]; then
        echo "  [build] ${crate_dir_name} -> ${TARGET} (${PROFILE})"
        if [[ "$PROFILE" == "release" ]]; then
            cargo build \
                --manifest-path "${REPO_ROOT}/Cargo.toml" \
                --package "${crate_dir_name}" \
                --target "${TARGET}" \
                --release
        else
            cargo build \
                --manifest-path "${REPO_ROOT}/Cargo.toml" \
                --package "${crate_dir_name}" \
                --target "${TARGET}"
        fi

        if [[ ! -f "${built_wasm}" ]]; then
            echo "error: expected built artifact '${built_wasm}' not found" >&2
            echo "note: ensure '${crate_dir_name}/Cargo.toml' sets crate-type = [\"cdylib\"] for WASI component builds" >&2
            exit 1
        fi

        cp "${built_wasm}" "${stage_dir}/${wasm_entry}"
        digest="$(hash_file "${stage_dir}/${wasm_entry}")"
        echo "  [staged] ${slice_id} (${wasm_entry} sha256=${digest})"
    else
        echo "  [staged] ${slice_id} (data-only)"
    fi

    if [[ -d "${dir}/assets" ]]; then
        cp -R "${dir}/assets" "${stage_dir}/assets"
        echo "  [assets] copied ${slice_id}/assets/"
    fi
done

echo "Done. Runtime slice directory ready at: ${STAGED_ROOT}"
