//! Real zero-dependency SHA-256 hashing, on-disk `/slices/` discovery (WASM and
//! data-only slices), `slices_lock.toml` disk I/O, and risk-tiered diffing
//! (Architecture Sections 6, 7.B, 8).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use crate::permissions::{
    Capability, LockedSliceEntry, RiskAssessment, SliceChangeKind, SliceManifest, SlicesLock,
    assess_removed_slice, assess_slice_change,
};

// ============================================================================
// Pure-Rust, zero-dependency FIPS 180-4 SHA-256 implementation
// ============================================================================

const SHA256_H0: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

const SHA256_K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4,
    0xab1c_5ed5, 0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe,
    0x9bdc_06a7, 0xc19b_f174, 0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f,
    0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da, 0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7,
    0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967, 0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc,
    0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85, 0xa2bf_e8a1, 0xa81a_664b,
    0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070, 0x19a4_c116,
    0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7,
    0xc671_78f2,
];

/// Streaming, zero-dependency, `unsafe`-free FIPS 180-4 SHA-256 hasher.
#[derive(Debug, Clone)]
pub struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffer_len: usize,
    total_bytes: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub const fn new() -> Self {
        Self {
            state: SHA256_H0,
            buffer: [0u8; 64],
            buffer_len: 0,
            total_bytes: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.wrapping_add(data.len() as u64);

        if self.buffer_len > 0 {
            let take = (64 - self.buffer_len).min(data.len());
            self.buffer[self.buffer_len..self.buffer_len + take].copy_from_slice(&data[..take]);
            self.buffer_len += take;
            data = &data[take..];

            if self.buffer_len == 64 {
                let block = self.buffer;
                self.compress_block(&block);
                self.buffer_len = 0;
            }
        }

        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress_block(&block);
            data = &data[64..];
        }

        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffer_len = data.len();
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_bytes.wrapping_mul(8);

        self.buffer[self.buffer_len] = 0x80;
        self.buffer_len += 1;

        if self.buffer_len > 56 {
            self.buffer[self.buffer_len..64].fill(0);
            let block = self.buffer;
            self.compress_block(&block);
            self.buffer_len = 0;
        }

        self.buffer[self.buffer_len..56].fill(0);
        self.buffer[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let final_block = self.buffer;
        self.compress_block(&final_block);

        let mut digest = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            digest[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
        }
        digest
    }

    pub fn finalize_hex(self) -> String {
        encode_hex_lower(&self.finalize())
    }

    fn compress_block(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, slot) in w.iter_mut().enumerate().take(16) {
            let offset = i * 4;
            *slot = u32::from_be_bytes([
                block[offset],
                block[offset + 1],
                block[offset + 2],
                block[offset + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;

        for (&k, &wi) in SHA256_K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k)
                .wrapping_add(wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}

/// Computes the raw 32-byte SHA-256 digest of `data`.
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize()
}

/// Computes the lowercase 64-character hex SHA-256 digest of `data`.
pub fn sha256_hex(data: &[u8]) -> String {
    encode_hex_lower(&sha256_bytes(data))
}

/// Streams a file from disk and returns its lowercase hex SHA-256 digest.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

// ============================================================================
// On-disk `/slices/` discovery & `slices_lock.toml` diffing
// ============================================================================

/// Kind of slice discovered on disk (Architecture Section 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceKind {
    /// Executable WASI 0.3 component slice (`manifest.toml` + `slice.wasm` + optional `assets/`).
    Wasm,
    /// Pure content slice (`manifest.toml` + optional `assets/`, zero executable code).
    DataOnly,
}

/// Metadata and verified digest for one slice discovered under `/slices/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredSlice {
    pub root_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub manifest: SliceManifest,
    pub kind: SliceKind,
    pub wasm_path: Option<PathBuf>,
    /// Deterministic sorted relative paths (under `assets/`) of bundled asset files.
    pub asset_files: Vec<PathBuf>,
    /// Real SHA-256 digest: hash of `slice.wasm` for WASM slices, or canonical
    /// `manifest.toml` + sorted `assets/` digest for data-only slices.
    pub sha256: String,
}

/// Error returned while scanning `/slices/` or loading/saving `slices_lock.toml`.
#[derive(Debug)]
pub enum SliceLoadError {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    ManifestParse {
        path: PathBuf,
        message: String,
    },
    LockParse {
        path: PathBuf,
        message: String,
    },
    MissingWasmBinary {
        slice_id: String,
        expected_path: PathBuf,
    },
    InvalidRelativePath {
        slice_id: String,
        entry: String,
    },
    DuplicateSliceId {
        slice_id: String,
        first_dir: PathBuf,
        second_dir: PathBuf,
    },
}

impl fmt::Display for SliceLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "I/O error at '{}': {source}", path.display()),
            Self::ManifestParse { path, message } => {
                write!(f, "failed to parse manifest '{}': {message}", path.display())
            }
            Self::LockParse { path, message } => {
                write!(
                    f,
                    "failed to parse slices lockfile '{}': {message}",
                    path.display()
                )
            }
            Self::MissingWasmBinary {
                slice_id,
                expected_path,
            } => write!(
                f,
                "slice '{slice_id}' declares a WASM binary but '{}' was not found",
                expected_path.display()
            ),
            Self::InvalidRelativePath { slice_id, entry } => write!(
                f,
                "slice '{slice_id}' declares unsafe path '{entry}' (must stay inside slice directory)"
            ),
            Self::DuplicateSliceId {
                slice_id,
                first_dir,
                second_dir,
            } => write!(
                f,
                "duplicate slice id '{slice_id}' found in '{}' and '{}'",
                first_dir.display(),
                second_dir.display()
            ),
        }
    }
}

impl std::error::Error for SliceLoadError {}

/// Risk-tiered assessment for a single discovered or removed slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceChangeAssessment {
    pub slice_id: String,
    pub discovered: Option<DiscoveredSlice>,
    pub prior: Option<LockedSliceEntry>,
    pub risk: RiskAssessment,
}

impl SliceChangeAssessment {
    pub fn is_removed(&self) -> bool {
        self.risk.change_kind == SliceChangeKind::Removed
    }

    pub fn is_unchanged(&self) -> bool {
        self.risk.change_kind == SliceChangeKind::Unchanged
    }
}

/// Complete diff between the on-disk `/slices/` directory and `slices_lock.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SliceScanDiff {
    pub assessments: Vec<SliceChangeAssessment>,
}

impl SliceScanDiff {
    /// Returns `true` if any slice is new, updated, or removed compared to `slices_lock.toml`.
    pub fn has_changes(&self) -> bool {
        self.assessments.iter().any(|a| !a.is_unchanged())
    }

    pub fn get(&self, slice_id: &str) -> Option<&SliceChangeAssessment> {
        self.assessments.iter().find(|a| a.slice_id == slice_id)
    }

    pub fn by_kind(&self, kind: SliceChangeKind) -> Vec<&SliceChangeAssessment> {
        self.assessments
            .iter()
            .filter(|a| a.risk.change_kind == kind)
            .collect()
    }

    /// Builds the updated [`SlicesLock`] after the user confirms the Slice Changes Modal.
    ///
    /// `decisions` maps `slice_id -> enabled`. Any discovered slice not explicitly present
    /// in `decisions` falls back to its risk-tiered `toggle_default.initial_checked()`.
    /// Removed slices are omitted from the new lockfile (their entities remain safely
    /// tombstoned in save data until restored or explicitly purged).
    pub fn build_updated_lock(&self, decisions: &BTreeMap<String, bool>) -> SlicesLock {
        let mut lock = SlicesLock::new();
        for assessment in &self.assessments {
            let Some(discovered) = &assessment.discovered else {
                continue;
            };
            let enabled = decisions
                .get(&assessment.slice_id)
                .copied()
                .unwrap_or_else(|| assessment.risk.toggle_default.initial_checked());

            let approved_capabilities: BTreeSet<Capability> = if enabled {
                let mut caps = discovered.manifest.elevated_capabilities();
                caps.insert(Capability::FsIsolated);
                caps
            } else if let Some(prior) = &assessment.prior {
                prior.approved_capabilities.clone()
            } else {
                let mut caps = BTreeSet::new();
                caps.insert(Capability::FsIsolated);
                caps
            };

            lock.upsert(LockedSliceEntry {
                id: discovered.manifest.id.clone(),
                version: discovered.manifest.version.clone(),
                sha256: discovered.sha256.clone(),
                enabled,
                approved_capabilities,
            });
        }
        lock
    }
}

/// Scans a `/slices/` directory for `<slice-dir>/manifest.toml` + optional `slice.wasm`
/// and computes real SHA-256 digests for both WASM and data-only slices.
///
/// Returns slices sorted deterministically by `manifest.id`.
pub fn discover_slices(slices_dir: &Path) -> Result<Vec<DiscoveredSlice>, SliceLoadError> {
    let read_dir = match fs::read_dir(slices_dir) {
        Ok(rd) => rd,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(SliceLoadError::Io {
                path: slices_dir.to_path_buf(),
                source,
            });
        }
    };

    let mut subdirs: Vec<PathBuf> = Vec::new();
    for entry in read_dir {
        let entry = entry.map_err(|source| SliceLoadError::Io {
            path: slices_dir.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        let file_name = entry.file_name();
        if file_name.to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_dir() {
            subdirs.push(path);
        }
    }
    subdirs.sort();

    let mut discovered = Vec::with_capacity(subdirs.len());
    let mut seen_ids: BTreeMap<String, PathBuf> = BTreeMap::new();

    for slice_dir in subdirs {
        let manifest_path = slice_dir.join("manifest.toml");
        if !manifest_path.is_file() {
            continue;
        }
        let manifest_bytes = fs::read(&manifest_path).map_err(|source| SliceLoadError::Io {
            path: manifest_path.clone(),
            source,
        })?;
        let manifest_str =
            String::from_utf8(manifest_bytes.clone()).map_err(|err| SliceLoadError::ManifestParse {
                path: manifest_path.clone(),
                message: format!("manifest.toml is not valid UTF-8: {err}"),
            })?;
        let manifest =
            SliceManifest::parse_toml(&manifest_str).map_err(|message| {
                SliceLoadError::ManifestParse {
                    path: manifest_path.clone(),
                    message,
                }
            })?;

        if let Some(first_dir) = seen_ids.insert(manifest.id.clone(), slice_dir.clone()) {
            return Err(SliceLoadError::DuplicateSliceId {
                slice_id: manifest.id,
                first_dir,
                second_dir: slice_dir,
            });
        }

        let asset_files = collect_sorted_assets(&slice_dir.join("assets"))?;

        let (kind, wasm_path, sha256) = if let Some(wasm_rel) = &manifest.wasm_entry {
            validate_safe_relative_path(&manifest.id, wasm_rel)?;
            let candidate = slice_dir.join(wasm_rel);
            if !candidate.is_file() {
                return Err(SliceLoadError::MissingWasmBinary {
                    slice_id: manifest.id,
                    expected_path: candidate,
                });
            }
            let digest = sha256_file(&candidate).map_err(|source| SliceLoadError::Io {
                path: candidate.clone(),
                source,
            })?;
            (SliceKind::Wasm, Some(candidate), digest)
        } else {
            let implicit_wasm = slice_dir.join("slice.wasm");
            if implicit_wasm.is_file() {
                let digest = sha256_file(&implicit_wasm).map_err(|source| SliceLoadError::Io {
                    path: implicit_wasm.clone(),
                    source,
                })?;
                (SliceKind::Wasm, Some(implicit_wasm), digest)
            } else {
                let digest = hash_data_only_slice(&slice_dir, &manifest_bytes, &asset_files)?;
                (SliceKind::DataOnly, None, digest)
            }
        };

        discovered.push(DiscoveredSlice {
            root_dir: slice_dir,
            manifest_path,
            manifest,
            kind,
            wasm_path,
            asset_files,
            sha256,
        });
    }

    discovered.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    Ok(discovered)
}

/// Loads `slices_lock.toml` from disk, returning an empty [`SlicesLock`] if the file does not exist.
pub fn load_slices_lock(path: &Path) -> Result<SlicesLock, SliceLoadError> {
    let raw = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(SlicesLock::new()),
        Err(source) => {
            return Err(SliceLoadError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    SlicesLock::parse_toml(&raw).map_err(|message| SliceLoadError::LockParse {
        path: path.to_path_buf(),
        message,
    })
}

/// Writes `slices_lock.toml` deterministically to disk, creating parent directories if needed.
pub fn save_slices_lock(path: &Path, lock: &SlicesLock) -> Result<(), SliceLoadError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| SliceLoadError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let content = lock.to_toml_string();
    fs::write(path, content).map_err(|source| SliceLoadError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Diffs discovered on-disk slices against `lock`, emitting a risk-tiered
/// [`SliceChangeAssessment`] for every new, updated, unchanged, and removed slice.
pub fn diff_slices_against_lock(
    discovered: Vec<DiscoveredSlice>,
    lock: &SlicesLock,
) -> SliceScanDiff {
    let mut assessments = Vec::with_capacity(discovered.len() + lock.entries.len());
    let mut present_ids = BTreeSet::new();

    for slice in discovered {
        let id = slice.manifest.id.clone();
        present_ids.insert(id.clone());
        let prior = lock.get(&id).cloned();
        let risk = assess_slice_change(&slice.manifest, &slice.sha256, prior.as_ref());
        assessments.push(SliceChangeAssessment {
            slice_id: id,
            discovered: Some(slice),
            prior,
            risk,
        });
    }

    for (id, prior) in &lock.entries {
        if !present_ids.contains(id) {
            let risk = assess_removed_slice(prior);
            assessments.push(SliceChangeAssessment {
                slice_id: id.clone(),
                discovered: None,
                prior: Some(prior.clone()),
                risk,
            });
        }
    }

    assessments.sort_by(|a, b| a.slice_id.cmp(&b.slice_id));
    SliceScanDiff { assessments }
}

/// Convenience pipeline: loads `slices_lock.toml`, scans `/slices/`, and computes the diff.
pub fn scan_and_diff_slices(
    slices_dir: &Path,
    lock_path: &Path,
) -> Result<(SlicesLock, SliceScanDiff), SliceLoadError> {
    let lock = load_slices_lock(lock_path)?;
    let discovered = discover_slices(slices_dir)?;
    let diff = diff_slices_against_lock(discovered, &lock);
    Ok((lock, diff))
}

fn validate_safe_relative_path(slice_id: &str, rel: &str) -> Result<(), SliceLoadError> {
    let path = Path::new(rel);
    if path.is_absolute() {
        return Err(SliceLoadError::InvalidRelativePath {
            slice_id: slice_id.to_string(),
            entry: rel.to_string(),
        });
    }
    for comp in path.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(SliceLoadError::InvalidRelativePath {
                slice_id: slice_id.to_string(),
                entry: rel.to_string(),
            });
        }
    }
    Ok(())
}

fn collect_sorted_assets(assets_root: &Path) -> Result<Vec<PathBuf>, SliceLoadError> {
    if !assets_root.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    collect_files_recursive(assets_root, assets_root, &mut files)?;
    files.sort();
    Ok(files)
}

fn collect_files_recursive(
    root: &Path,
    current: &Path,
    out: &mut Vec<PathBuf>,
) -> Result<(), SliceLoadError> {
    let mut entries: Vec<PathBuf> = fs::read_dir(current)
        .map_err(|source| SliceLoadError::Io {
            path: current.to_path_buf(),
            source,
        })?
        .map(|res| {
            res.map(|e| e.path()).map_err(|source| SliceLoadError::Io {
                path: current.to_path_buf(),
                source,
            })
        })
        .collect::<Result<_, _>>()?;
    entries.sort();

    for path in entries {
        if path.is_dir() {
            collect_files_recursive(root, &path, out)?;
        } else if path.is_file() {
            let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
            out.push(rel);
        }
    }
    Ok(())
}

/// Computes a canonical, deterministic SHA-256 digest over a data-only slice's
/// `manifest.toml` and sorted `assets/` tree.
fn hash_data_only_slice(
    slice_dir: &Path,
    manifest_bytes: &[u8],
    sorted_assets: &[PathBuf],
) -> Result<String, SliceLoadError> {
    let mut hasher = Sha256::new();
    hasher.update(b"chromaturm-data-slice-v1\0");
    hasher.update(b"manifest.toml\0");
    hasher.update(&(manifest_bytes.len() as u64).to_le_bytes());
    hasher.update(manifest_bytes);

    let assets_root = slice_dir.join("assets");
    for rel in sorted_assets {
        let canonical_rel = normalize_slash_path(rel);
        let full = assets_root.join(rel);
        let metadata = fs::metadata(&full).map_err(|source| SliceLoadError::Io {
            path: full.clone(),
            source,
        })?;

        hasher.update(b"asset\0");
        hasher.update(&(canonical_rel.len() as u64).to_le_bytes());
        hasher.update(canonical_rel.as_bytes());
        hasher.update(&metadata.len().to_le_bytes());

        let mut file = File::open(&full).map_err(|source| SliceLoadError::Io {
            path: full.clone(),
            source,
        })?;
        let mut buf = [0u8; 16 * 1024];
        loop {
            let n = file.read(&mut buf).map_err(|source| SliceLoadError::Io {
                path: full.clone(),
                source,
            })?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
    }

    Ok(hasher.finalize_hex())
}

fn normalize_slash_path(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::ToggleDefault;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn unique_temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "chromaturm_slice_loader_test_{}_{}_{}",
            std::process::id(),
            n,
            label
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sha256_matches_nist_fips_180_4_test_vectors() {
        // Vector 1: empty string ""
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        // Vector 2: "abc"
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        // Vector 3: 448-bit message (exercises block padding boundary at 56 bytes)
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        // Vector 4: 896-bit message (two blocks)
        assert_eq!(
            sha256_hex(
                b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu"
            ),
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1"
        );

        // Vector 5: 1,000,000 repetitions of 'a' (streaming multi-chunk update)
        let mut hasher = Sha256::new();
        let chunk = [b'a'; 1000];
        for _ in 0..1000 {
            hasher.update(&chunk);
        }
        assert_eq!(
            hasher.finalize_hex(),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn discovers_wasm_and_data_only_slices_and_diffs_against_lockfile() {
        let root = unique_temp_dir("discover_and_diff");
        let slices_dir = root.join("slices");
        let lock_path = root.join("slices_lock.toml");

        // 1. WASM slice (safe, zero extra permissions)
        let wasm_slice = slices_dir.join("slice-neon-rain");
        fs::create_dir_all(&wasm_slice).unwrap();
        fs::write(
            wasm_slice.join("manifest.toml"),
            r#"
id = "slice-neon-rain"
version = "0.1.0"
description = "Acid rain weather slice"
wasm = "slice.wasm"
capabilities = ["fs:isolated"]
"#,
        )
        .unwrap();
        let wasm_v1 = b"\0asm\x01\0\0\0v1-bytes";
        fs::write(wasm_slice.join("slice.wasm"), wasm_v1).unwrap();

        // 2. Data-only slice (manifest + assets, no slice.wasm)
        let data_slice = slices_dir.join("slice-ramen-pack");
        fs::create_dir_all(data_slice.join("assets/props")).unwrap();
        fs::write(
            data_slice.join("manifest.toml"),
            r#"
id = "slice-ramen-pack"
version = "1.0.0"
description = "Cyberpunk ramen stall assets"
capabilities = ["fs:isolated"]

[[elements]]
id = "slice_ramen_pack:ramen_stool"
tags = ["seat_1x1"]
fallbacks = ["tag:seat_1x1", "core:prop_static"]
"#,
        )
        .unwrap();
        fs::write(data_slice.join("assets/props/stool.ron"), "(seat: true)").unwrap();

        // Initial scan against non-existent lockfile -> both are NewZeroExtraPermissions (ON).
        let (lock0, diff0) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
        assert!(lock0.entries.is_empty());
        assert!(diff0.has_changes());
        assert_eq!(diff0.assessments.len(), 2);

        let rain0 = diff0.get("slice-neon-rain").unwrap();
        assert_eq!(rain0.discovered.as_ref().unwrap().kind, SliceKind::Wasm);
        assert_eq!(rain0.discovered.as_ref().unwrap().sha256, sha256_hex(wasm_v1));
        assert_eq!(rain0.risk.change_kind, SliceChangeKind::NewZeroExtraPermissions);
        assert_eq!(rain0.risk.toggle_default, ToggleDefault::On);

        let ramen0 = diff0.get("slice-ramen-pack").unwrap();
        assert_eq!(ramen0.discovered.as_ref().unwrap().kind, SliceKind::DataOnly);
        assert_eq!(ramen0.discovered.as_ref().unwrap().asset_files.len(), 1);
        assert_eq!(ramen0.risk.toggle_default, ToggleDefault::On);

        // Save approved lockfile to disk and verify round-trip -> Unchanged.
        let lock1 = diff0.build_updated_lock(&BTreeMap::new());
        save_slices_lock(&lock_path, &lock1).unwrap();
        let (reloaded, diff1) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
        assert_eq!(reloaded, lock1);
        assert!(!diff1.has_changes());

        // Mutate WASM binary (same permissions), remove data-only slice, add elevated slice.
        fs::write(wasm_slice.join("slice.wasm"), b"\0asm\x01\0\0\0v2-bytes").unwrap();
        fs::remove_dir_all(&data_slice).unwrap();

        let elevated_slice = slices_dir.join("slice-telemetry");
        fs::create_dir_all(&elevated_slice).unwrap();
        fs::write(
            elevated_slice.join("manifest.toml"),
            r#"
id = "slice-telemetry"
version = "0.2.0"
wasm = "slice.wasm"
capabilities = ["fs:isolated", "network:domains(metrics.local:443)"]
"#,
        )
        .unwrap();
        fs::write(elevated_slice.join("slice.wasm"), b"\0asm\x01\0\0\0telemetry").unwrap();

        let (_, diff2) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
        assert!(diff2.has_changes());
        assert_eq!(
            diff2.get("slice-neon-rain").unwrap().risk.change_kind,
            SliceChangeKind::UpdatedIdenticalPermissions
        );
        assert_eq!(
            diff2.get("slice-neon-rain").unwrap().risk.toggle_default,
            ToggleDefault::PreservePrior(true)
        );
        assert_eq!(
            diff2.get("slice-ramen-pack").unwrap().risk.change_kind,
            SliceChangeKind::Removed
        );
        assert_eq!(
            diff2.get("slice-telemetry").unwrap().risk.change_kind,
            SliceChangeKind::NewWithElevatedCapabilities
        );
        assert_eq!(
            diff2.get("slice-telemetry").unwrap().risk.toggle_default,
            ToggleDefault::Off
        );

        let _ = fs::remove_dir_all(&root);
    }
}
