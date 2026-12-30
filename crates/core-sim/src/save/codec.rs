//! Deterministic `CHROMATURM_SAVE_V1` binary envelope codec with FIPS 180-4 SHA-256
//! integrity checks and RLE-compressed `32x32x32` voxel chunks.

use std::collections::BTreeMap;
use std::sync::Arc;

use chromaturm_slice_sdk::{ChunkCoord, ExpressionId, Snapshot, VoxelMaterialId};
use lib_crypto::{Sha256, encode_hex_lower};

use crate::entity::{EntityRecord, ExpressionSlot};
use crate::fallback::EntityTombstone;
use crate::simulation::ReservationLease;
use crate::voxel::{CHUNK_VOLUME, VoxelChunk};

use super::codec_events::{SaveReader, SaveWriter};
use super::snapshot::{
    DormantTombstone, EntityRegistrySnapshot, SaveGameSnapshot, TypedStoreEntry,
};
use super::{SAVE_FORMAT_VERSION, SAVE_HEADER_BYTES, SAVE_MAGIC, SaveError};

/// Encodes `snapshot` into a deterministic `CHROMATURM_SAVE_V1` binary envelope
/// with an embedded 32-byte SHA-256 digest over `(magic || version || payload_len || payload)`.
pub fn encode_save_bytes(snapshot: &SaveGameSnapshot) -> Vec<u8> {
    let payload = encode_payload(snapshot);
    let payload_len = u32::try_from(payload.len()).expect("save payload exceeds u32::MAX");
    let digest = compute_envelope_sha256(snapshot.format_version, payload_len, &payload);

    let mut out = Vec::with_capacity(SAVE_HEADER_BYTES + payload.len());
    out.extend_from_slice(SAVE_MAGIC);
    out.extend_from_slice(&snapshot.format_version.to_le_bytes());
    out.extend_from_slice(&payload_len.to_le_bytes());
    out.extend_from_slice(&digest);
    out.extend_from_slice(&payload);
    out
}

/// Computes the canonical 32-byte SHA-256 checksum for `snapshot`.
pub fn save_sha256_bytes(snapshot: &SaveGameSnapshot) -> [u8; 32] {
    let payload = encode_payload(snapshot);
    let payload_len = u32::try_from(payload.len()).expect("save payload exceeds u32::MAX");
    compute_envelope_sha256(snapshot.format_version, payload_len, &payload)
}

/// Computes the canonical 64-character lowercase hex SHA-256 checksum for `snapshot`.
pub fn save_sha256_hex(snapshot: &SaveGameSnapshot) -> String {
    encode_hex_lower(&save_sha256_bytes(snapshot))
}

/// Decodes and validates a `CHROMATURM_SAVE_V1` binary envelope.
pub fn decode_save_bytes(bytes: &[u8]) -> Result<SaveGameSnapshot, SaveError> {
    if bytes.len() < SAVE_MAGIC.len() {
        return Err(SaveError::Truncated);
    }
    if &bytes[..SAVE_MAGIC.len()] != SAVE_MAGIC {
        return Err(SaveError::InvalidMagic);
    }
    if bytes.len() < SAVE_HEADER_BYTES {
        return Err(SaveError::Truncated);
    }

    let format_version = u32::from_le_bytes(bytes[18..22].try_into().expect("4 bytes"));
    if format_version != SAVE_FORMAT_VERSION {
        return Err(SaveError::UnsupportedVersion {
            found: format_version,
            expected: SAVE_FORMAT_VERSION,
        });
    }

    let payload_len = u32::from_le_bytes(bytes[22..26].try_into().expect("4 bytes")) as usize;
    let mut expected_sha = [0u8; 32];
    expected_sha.copy_from_slice(&bytes[26..58]);

    let expected_total = SAVE_HEADER_BYTES
        .checked_add(payload_len)
        .ok_or(SaveError::InvalidData("payload length overflow"))?;
    if bytes.len() < expected_total {
        return Err(SaveError::Truncated);
    }
    if bytes.len() > expected_total {
        return Err(SaveError::TrailingBytes);
    }

    let payload = &bytes[SAVE_HEADER_BYTES..];
    let computed_sha = compute_envelope_sha256(format_version, payload_len as u32, payload);
    if computed_sha != expected_sha {
        return Err(SaveError::ChecksumMismatch {
            expected: expected_sha,
            found: computed_sha,
        });
    }

    decode_payload(format_version, payload)
}

fn compute_envelope_sha256(version: u32, payload_len: u32, payload: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(SAVE_MAGIC);
    hasher.update(&version.to_le_bytes());
    hasher.update(&payload_len.to_le_bytes());
    hasher.update(payload);
    hasher.finalize()
}

fn encode_payload(snapshot: &SaveGameSnapshot) -> Vec<u8> {
    let mut w = SaveWriter::new();
    w.u64(snapshot.tick);
    w.u32(snapshot.config_tick_hz);

    // 1. EntityRegistrySnapshot (deterministic order)
    w.u32(snapshot.entities.slot_generations.len() as u32);
    for &generation in &snapshot.entities.slot_generations {
        w.u32(generation);
    }
    w.u32(snapshot.entities.free_indices.len() as u32);
    for &idx in &snapshot.entities.free_indices {
        w.u32(idx);
    }
    w.u32(snapshot.entities.records.len() as u32);
    for record in snapshot.entities.records.values() {
        encode_entity_record(&mut w, record);
    }

    // 2. Reservations (BTreeMap order)
    w.u32(snapshot.reservations.len() as u32);
    for (&target, lease) in &snapshot.reservations {
        w.entity(target);
        w.entity(lease.claimant);
        w.u64(lease.expires_at_tick);
    }

    // 3. Sparse VoxelChunks (BTreeMap order, deterministic RLE per 32x32x32 chunk)
    w.u32(snapshot.voxel_chunks.len() as u32);
    for (&coord, chunk) in &snapshot.voxel_chunks {
        w.i32(coord.x);
        w.i32(coord.y);
        w.i32(coord.z);
        encode_voxel_chunk_rle(&mut w, chunk.raw_slice());
    }

    // 4. TypedStore entries (BTreeMap order)
    w.u32(snapshot.typed_store.len() as u32);
    for ((ns, id), entry) in &snapshot.typed_store {
        w.str(ns);
        w.u64(*id);
        w.u64(entry.schema_hash);
        w.bytes(&entry.payload);
    }

    // 5. Mounted slice snapshots (BTreeMap order)
    w.u32(snapshot.slice_snapshots.len() as u32);
    for (slice_id, snap) in &snapshot.slice_snapshots {
        w.str(slice_id);
        w.u32(snap.schema_version);
        w.bytes(&snap.payload);
    }

    // 6. Dormant tombstones (BTreeMap order)
    w.u32(snapshot.dormant_tombstones.len() as u32);
    for (&entity_id, tombstones) in &snapshot.dormant_tombstones {
        w.entity(entity_id);
        w.u32(tombstones.len() as u32);
        for t in tombstones {
            encode_dormant_tombstone(&mut w, t);
        }
    }

    // 7. Dormant slice snapshots (BTreeMap order)
    w.u32(snapshot.dormant_slice_snapshots.len() as u32);
    for (slice_id, snap) in &snapshot.dormant_slice_snapshots {
        w.str(slice_id);
        w.u32(snap.schema_version);
        w.bytes(&snap.payload);
    }

    // 8. Queued next-tick events
    w.u32(snapshot.pending_events.len() as u32);
    for ev in &snapshot.pending_events {
        w.core_event(ev);
    }

    w.buf
}

fn decode_payload(format_version: u32, payload: &[u8]) -> Result<SaveGameSnapshot, SaveError> {
    let mut r = SaveReader::new(payload);
    let tick = r.u64()?;
    let config_tick_hz = r.u32()?;

    // 1. EntityRegistrySnapshot
    let slot_count = r.count()?;
    let mut slot_generations = Vec::with_capacity(slot_count.min(4096));
    for _ in 0..slot_count {
        slot_generations.push(r.u32()?);
    }
    let free_count = r.count()?;
    let mut free_indices = Vec::with_capacity(free_count.min(4096));
    for _ in 0..free_count {
        free_indices.push(r.u32()?);
    }
    let rec_count = r.count()?;
    let mut records = BTreeMap::new();
    for _ in 0..rec_count {
        let rec = decode_entity_record(&mut r)?;
        records.insert(rec.id, rec);
    }

    // 2. Reservations
    let res_count = r.count()?;
    let mut reservations = BTreeMap::new();
    for _ in 0..res_count {
        let target = r.entity()?;
        let claimant = r.entity()?;
        let expires_at_tick = r.u64()?;
        reservations.insert(
            target,
            ReservationLease {
                claimant,
                expires_at_tick,
            },
        );
    }

    // 3. Sparse VoxelChunks
    let chunk_count = r.count()?;
    let mut voxel_chunks = BTreeMap::new();
    for _ in 0..chunk_count {
        let coord = ChunkCoord::new(r.i32()?, r.i32()?, r.i32()?);
        let chunk = decode_voxel_chunk_rle(&mut r)?;
        voxel_chunks.insert(coord, Arc::new(chunk));
    }

    // 4. TypedStore
    let kv_count = r.count()?;
    let mut typed_store = BTreeMap::new();
    for _ in 0..kv_count {
        let ns = r.string()?;
        let id = r.u64()?;
        let schema_hash = r.u64()?;
        let payload_bytes = r.bytes()?;
        typed_store.insert(
            (ns, id),
            TypedStoreEntry {
                schema_hash,
                payload: payload_bytes,
            },
        );
    }

    // 5. Mounted slice snapshots
    let slice_count = r.count()?;
    let mut slice_snapshots = BTreeMap::new();
    for _ in 0..slice_count {
        let slice_id = r.string()?;
        let schema_version = r.u32()?;
        let data = r.bytes()?;
        slice_snapshots.insert(slice_id, Snapshot::new(schema_version, data));
    }

    // 6. Dormant tombstones
    let tomb_entity_count = r.count()?;
    let mut dormant_tombstones = BTreeMap::new();
    for _ in 0..tomb_entity_count {
        let entity_id = r.entity()?;
        let list_len = r.count()?;
        let mut list = Vec::with_capacity(list_len.min(64));
        for _ in 0..list_len {
            list.push(decode_dormant_tombstone(&mut r)?);
        }
        dormant_tombstones.insert(entity_id, list);
    }

    // 7. Dormant slice snapshots
    let dormant_slice_count = r.count()?;
    let mut dormant_slice_snapshots = BTreeMap::new();
    for _ in 0..dormant_slice_count {
        let slice_id = r.string()?;
        let schema_version = r.u32()?;
        let data = r.bytes()?;
        dormant_slice_snapshots.insert(slice_id, Snapshot::new(schema_version, data));
    }

    // 8. Queued next-tick events
    let ev_count = r.count()?;
    let mut pending_events = Vec::with_capacity(ev_count.min(4096));
    for _ in 0..ev_count {
        pending_events.push(r.core_event()?);
    }

    r.ensure_eof()?;

    Ok(SaveGameSnapshot {
        format_version,
        tick,
        config_tick_hz,
        entities: EntityRegistrySnapshot {
            slot_generations,
            free_indices,
            records,
        },
        reservations,
        voxel_chunks,
        typed_store,
        slice_snapshots,
        dormant_tombstones,
        dormant_slice_snapshots,
        pending_events,
    })
}

fn encode_entity_record(w: &mut SaveWriter, record: &EntityRecord) {
    w.entity(record.id);
    w.str(&record.element_id);
    w.str(&record.active_element_id);
    w.transform(record.transform);
    w.transform(record.prev_transform);
    w.opt_mesh(record.mesh);
    w.u8(record.expression as u8);
    w.u32(record.expression_slots.len() as u32);
    for slot in record.expression_slots.values() {
        w.str(&slot.source_slice);
        w.u8(slot.expression as u8);
        w.u8(slot.priority);
        match slot.expires_at_tick {
            Some(t) => {
                w.bool(true);
                w.u64(t);
            }
            None => w.bool(false),
        }
        w.u64(slot.updated_tick);
    }
    match &record.tombstone {
        Some(t) => {
            w.bool(true);
            w.str(&t.original_element_id);
            w.str(&t.owner_slice_id);
            w.bytes(&t.serialized_blob);
            w.str(&t.resolved_fallback);
        }
        None => w.bool(false),
    }
}

fn decode_entity_record(r: &mut SaveReader<'_>) -> Result<EntityRecord, SaveError> {
    let id = r.entity()?;
    let element_id = r.string()?;
    let active_element_id = r.string()?;
    let transform = r.transform()?;
    let prev_transform = r.transform()?;
    let mesh = r.opt_mesh()?;
    let expression = ExpressionId::from_u8(r.u8()?)
        .map_err(|_| SaveError::InvalidData("invalid entity ExpressionId"))?;

    let slot_count = r.count()?;
    let mut expression_slots = BTreeMap::new();
    for _ in 0..slot_count {
        let source_slice = r.string()?;
        let expr = ExpressionId::from_u8(r.u8()?)
            .map_err(|_| SaveError::InvalidData("invalid slot ExpressionId"))?;
        let priority = r.u8()?;
        let expires_at_tick = if r.bool()? { Some(r.u64()?) } else { None };
        let updated_tick = r.u64()?;
        expression_slots.insert(
            source_slice.clone(),
            ExpressionSlot {
                source_slice,
                expression: expr,
                priority,
                expires_at_tick,
                updated_tick,
            },
        );
    }

    let tombstone = if r.bool()? {
        Some(EntityTombstone {
            original_element_id: r.string()?,
            owner_slice_id: r.string()?,
            serialized_blob: r.bytes()?,
            resolved_fallback: r.string()?,
        })
    } else {
        None
    };

    Ok(EntityRecord {
        id,
        element_id,
        active_element_id,
        transform,
        prev_transform,
        mesh,
        expression,
        expression_slots,
        tombstone,
    })
}

fn encode_dormant_tombstone(w: &mut SaveWriter, t: &DormantTombstone) {
    w.str(&t.original_element_id);
    w.str(&t.owner_slice_id);
    w.bytes(&t.serialized_blob);
    w.str(&t.resolved_fallback);
}

fn decode_dormant_tombstone(r: &mut SaveReader<'_>) -> Result<DormantTombstone, SaveError> {
    Ok(DormantTombstone {
        original_element_id: r.string()?,
        owner_slice_id: r.string()?,
        serialized_blob: r.bytes()?,
        resolved_fallback: r.string()?,
    })
}

fn encode_voxel_chunk_rle(w: &mut SaveWriter, voxels: &[VoxelMaterialId]) {
    debug_assert_eq!(voxels.len(), CHUNK_VOLUME);
    let mut runs: Vec<(u16, VoxelMaterialId)> = Vec::new();
    let mut i = 0;
    while i < voxels.len() {
        let mat = voxels[i];
        let mut run_len: usize = 1;
        while i + run_len < voxels.len()
            && voxels[i + run_len] == mat
            && run_len < usize::from(u16::MAX)
        {
            run_len += 1;
        }
        runs.push((run_len as u16, mat));
        i += run_len;
    }
    w.u32(runs.len() as u32);
    for (run_len, mat) in runs {
        w.u16(run_len);
        w.u16(mat);
    }
}

fn decode_voxel_chunk_rle(r: &mut SaveReader<'_>) -> Result<VoxelChunk, SaveError> {
    let run_count = r.count()?;
    if run_count > CHUNK_VOLUME {
        return Err(SaveError::InvalidData(
            "voxel RLE run count exceeds chunk volume",
        ));
    }
    let mut voxels = vec![0 as VoxelMaterialId; CHUNK_VOLUME].into_boxed_slice();
    let mut offset = 0usize;
    for _ in 0..run_count {
        let run_len = usize::from(r.u16()?);
        let mat = r.u16()?;
        if run_len == 0 {
            return Err(SaveError::InvalidData("zero-length voxel RLE run"));
        }
        let end = offset
            .checked_add(run_len)
            .ok_or(SaveError::InvalidData("voxel RLE length overflow"))?;
        if end > CHUNK_VOLUME {
            return Err(SaveError::InvalidData("voxel RLE exceeds chunk volume"));
        }
        if mat != 0 {
            voxels[offset..end].fill(mat);
        }
        offset = end;
    }
    if offset != CHUNK_VOLUME {
        return Err(SaveError::InvalidData(
            "voxel RLE did not fill chunk volume",
        ));
    }
    Ok(VoxelChunk::from_raw_voxels(voxels))
}
