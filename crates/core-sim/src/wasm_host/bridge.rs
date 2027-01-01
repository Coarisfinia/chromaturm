use std::collections::BTreeSet;
use std::fs;
use std::net::SocketAddr;

use chromaturm_slice_sdk::wasi_protocol::{
    MAX_WIRE_FRAME_BYTES, StoreWireError, StoreWireRequest, StoreWireResponse, WorldQueryRequest,
    WorldQueryResponse,
};
use chromaturm_slice_sdk::{RawTypedStore, WorldQuery};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use wasmtime::Trap;
use wasmtime_wasi::{FsPerms, WasiCtx, WasiCtxBuilder};

use super::capability::has_parent_traversal;
use super::streams::{DuplexStdin, DuplexStdout};
use super::{HostError, SliceResourceLimiter, SliceResourceLimits, WasiCapabilityScope};

/// Constructs a scoped WASI 0.3 [`WasiCtx`] strictly enforcing [`WasiCapabilityScope`]:
/// - `fs:isolated` -> preopened read-write at `/isolated`
/// - `fs:read(p)` -> preopened read-only at `/host_read/<idx>`
/// - `fs:write(p)` -> preopened read-write at `/host_write/<idx>`
/// - `network:full` -> `inherit_network()` + `allow_ip_name_lookup(true)`
/// - `network:domains(...)` -> `socket_addr_check` restricting connections to approved literal addresses
/// - default -> all outbound network denied, zero unapproved host filesystem mounts.
pub(super) fn build_scoped_wasi_ctx(
    scope: &WasiCapabilityScope,
    stdin: Option<DuplexStdin>,
    stdout: Option<DuplexStdout>,
) -> Result<WasiCtx, HostError> {
    let mut builder = WasiCtxBuilder::new();
    builder.env("CHROMATURM_COMPONENT_ID", &scope.slice_id);
    if let Some(name) = &scope.scenario {
        builder.env("CHROMATURM_SCENARIO", name);
    }

    if let Some(stdin_stream) = stdin {
        builder.stdin(stdin_stream);
    }
    if let Some(stdout_stream) = stdout {
        builder.stdout(stdout_stream);
    }

    // 1. Implicit fs:isolated sandbox directory
    if !scope.isolated_dir.as_os_str().is_empty() && !has_parent_traversal(&scope.isolated_dir) {
        if !scope.isolated_dir.is_dir() {
            fs::create_dir_all(&scope.isolated_dir).map_err(|err| {
                HostError::InstantiationFailed {
                    slice_id: scope.slice_id.clone(),
                    reason: format!(
                        "failed to create fs:isolated directory '{}': {err}",
                        scope.isolated_dir.display()
                    ),
                }
            })?;
        }
        builder
            .preopened_dir(&scope.isolated_dir, "/isolated", FsPerms::ReadWrite)
            .map_err(|err| HostError::InstantiationFailed {
                slice_id: scope.slice_id.clone(),
                reason: format!("failed to preopen fs:isolated dir: {err}"),
            })?;
    }

    // 2. Approved host read-only directories
    for (idx, host_path) in scope.host_read_paths.iter().enumerate() {
        if host_path.is_dir() {
            builder
                .preopened_dir(host_path, format!("/host_read/{idx}"), FsPerms::ReadOnly)
                .map_err(|err| HostError::InstantiationFailed {
                    slice_id: scope.slice_id.clone(),
                    reason: format!("failed to preopen fs:read '{}': {err}", host_path.display()),
                })?;
        }
    }

    // 3. Approved host read-write directories
    for (idx, host_path) in scope.host_write_paths.iter().enumerate() {
        if host_path.is_dir() {
            builder
                .preopened_dir(host_path, format!("/host_write/{idx}"), FsPerms::ReadWrite)
                .map_err(|err| HostError::InstantiationFailed {
                    slice_id: scope.slice_id.clone(),
                    reason: format!(
                        "failed to preopen fs:write '{}': {err}",
                        host_path.display()
                    ),
                })?;
        }
    }

    // 4. Outbound network policy (deny-by-default unless approved).
    // Literal `ip:port` entries in `network:domains` are enforced via `socket_addr_check`;
    // unpinned hostnames fail closed and DNS lookup stays disabled unless `network:full`
    // is explicitly approved so guests have no covert DNS exfiltration channel.
    if scope.allow_network_full {
        builder.inherit_network();
        builder.allow_ip_name_lookup(true);
    } else if !scope.allowed_domains.is_empty() {
        let allowed_addrs: BTreeSet<SocketAddr> = scope
            .allowed_domains
            .iter()
            .filter_map(|entry| entry.parse::<SocketAddr>().ok())
            .collect();
        builder.allow_ip_name_lookup(false);
        builder.socket_addr_check(move |addr, _use| {
            let permitted = allowed_addrs.contains(&addr);
            Box::pin(async move { permitted })
        });
    } else {
        builder.allow_ip_name_lookup(false);
    }

    Ok(builder.build())
}

pub(super) fn classify_wasmtime_error(
    slice_id: &str,
    limits: SliceResourceLimits,
    limiter: &SliceResourceLimiter,
    err: &wasmtime::Error,
) -> HostError {
    if let Some(attempted_bytes) = limiter.memory_denied_bytes() {
        return HostError::MemoryLimitExceeded {
            slice_id: slice_id.to_string(),
            limit_bytes: limits.effective_memory_limit_bytes(),
            attempted_bytes,
        };
    }
    if let Some(trap) = err.downcast_ref::<Trap>() {
        match trap {
            Trap::OutOfFuel => {
                return HostError::FuelExhausted {
                    slice_id: slice_id.to_string(),
                    fuel_limit: limits.fuel_per_tick,
                };
            }
            Trap::Interrupt => {
                return HostError::EpochTimeout {
                    slice_id: slice_id.to_string(),
                    timeout_ms: limits.epoch_timeout_ms,
                };
            }
            Trap::AllocationTooLarge => {
                return HostError::MemoryLimitExceeded {
                    slice_id: slice_id.to_string(),
                    limit_bytes: limits.effective_memory_limit_bytes(),
                    attempted_bytes: limits.effective_memory_limit_bytes().saturating_add(1),
                };
            }
            _ => {}
        }
    }
    for cause in err.chain() {
        if let Some(trap) = cause.downcast_ref::<Trap>() {
            match trap {
                Trap::OutOfFuel => {
                    return HostError::FuelExhausted {
                        slice_id: slice_id.to_string(),
                        fuel_limit: limits.fuel_per_tick,
                    };
                }
                Trap::Interrupt => {
                    return HostError::EpochTimeout {
                        slice_id: slice_id.to_string(),
                        timeout_ms: limits.epoch_timeout_ms,
                    };
                }
                Trap::AllocationTooLarge => {
                    return HostError::MemoryLimitExceeded {
                        slice_id: slice_id.to_string(),
                        limit_bytes: limits.effective_memory_limit_bytes(),
                        attempted_bytes: limits.effective_memory_limit_bytes().saturating_add(1),
                    };
                }
                _ => {}
            }
        }
    }
    let msg = format!("{err:#}");
    if msg.contains("all fuel consumed") || msg.contains("OutOfFuel") {
        return HostError::FuelExhausted {
            slice_id: slice_id.to_string(),
            fuel_limit: limits.fuel_per_tick,
        };
    }
    if msg.contains("wasm trap: interrupt") {
        return HostError::EpochTimeout {
            slice_id: slice_id.to_string(),
            timeout_ms: limits.epoch_timeout_ms,
        };
    }
    HostError::ExecutionFailed {
        slice_id: slice_id.to_string(),
        reason: msg,
    }
}

pub(super) async fn write_async_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    payload: &[u8],
) -> std::io::Result<()> {
    if payload.len() > MAX_WIRE_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "wire frame exceeds maximum size",
        ));
    }
    let len = payload.len() as u32;
    writer.write_all(&len.to_le_bytes()).await?;
    writer.write_all(payload).await?;
    writer.flush().await
}

pub(super) async fn read_async_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> std::io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    let mut read_total = 0usize;
    while read_total < 4 {
        let n = reader.read(&mut len_buf[read_total..]).await?;
        if n == 0 {
            if read_total == 0 {
                return Ok(None);
            }
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "truncated wire frame length prefix",
            ));
        }
        read_total += n;
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_WIRE_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("wire frame length {len} exceeds limit {MAX_WIRE_FRAME_BYTES}"),
        ));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    Ok(Some(buf))
}

pub(super) fn dispatch_world_query(
    query: &dyn WorldQuery,
    req: WorldQueryRequest,
) -> WorldQueryResponse {
    match req {
        WorldQueryRequest::GetVoxel(pos) => WorldQueryResponse::Voxel(query.get_voxel(pos)),
        WorldQueryRequest::ColumnTopY { x, z } => {
            WorldQueryResponse::OptI32(query.column_top_y(x, z))
        }
        WorldQueryRequest::EntityTransform(entity) => {
            WorldQueryResponse::OptTransform(query.entity_transform(entity))
        }
        WorldQueryRequest::EntityHasTag { entity, tag } => {
            WorldQueryResponse::Bool(query.entity_has_tag(entity, &tag))
        }
        WorldQueryRequest::EntitiesWithTag(tag) => {
            WorldQueryResponse::Entities(query.entities_with_tag(&tag))
        }
        WorldQueryRequest::EntitiesInRadius { center, radius } => {
            WorldQueryResponse::Entities(query.entities_in_radius(center, radius))
        }
        WorldQueryRequest::Positions(ids, sky) => {
            WorldQueryResponse::Positions(query.positions(&ids, sky))
        }
        WorldQueryRequest::Chunks(c) => WorldQueryResponse::Entities(query.entities_in_chunks(&c)),
        WorldQueryRequest::Tagged(p, r, t) => {
            WorldQueryResponse::Entities(query.entities_in_radius_with_tag(p, r, &t))
        }
        WorldQueryRequest::EntityMetadata(entity) => {
            WorldQueryResponse::ElementMetadata(query.entity_metadata(entity))
        }
        WorldQueryRequest::ElementMetadata(id) => {
            WorldQueryResponse::ElementMetadata(query.element_metadata(&id))
        }
        WorldQueryRequest::NamingPool(name) => {
            WorldQueryResponse::NamingPool(query.naming_pool(&name))
        }
        WorldQueryRequest::Version(c) => WorldQueryResponse::Version(query.chunk_version(c)),
        WorldQueryRequest::Los(a, b) => WorldQueryResponse::Bool(query.has_line_of_sight(a, b)),
        WorldQueryRequest::Fov(a, b, r, m) => {
            WorldQueryResponse::Entities(query.entities_in_fov(a, b, r, m))
        }
        WorldQueryRequest::IsReserved(target) => {
            WorldQueryResponse::OptEntity(query.is_reserved(target))
        }
    }
}

pub(super) fn dispatch_typed_store(
    store: &mut dyn RawTypedStore,
    req: StoreWireRequest,
) -> StoreWireResponse {
    match req {
        StoreWireRequest::Publish(items) => {
            store.publish_raw(items);
            StoreWireResponse::Unit(Ok(()))
        }
        StoreWireRequest::Projections(keys) => {
            let mut values = Vec::new();
            let mut size = 6;
            for key in keys {
                let value = store.get_raw(&key).ok().flatten();
                size += 5 + value.as_ref().map_or(0, Vec::len);
                if size > MAX_WIRE_FRAME_BYTES {
                    return StoreWireResponse::Unit(Err(StoreWireError::PermissionDenied));
                }
                values.push(value);
            }
            StoreWireResponse::Projections(values)
        }
        StoreWireRequest::GetRaw(key) => {
            StoreWireResponse::OptBytes(store.get_raw(&key).map_err(StoreWireError::from))
        }
        StoreWireRequest::SetRaw { key, value } => {
            StoreWireResponse::Unit(store.set_raw(&key, value).map_err(StoreWireError::from))
        }
        StoreWireRequest::RemoveRaw(key) => {
            StoreWireResponse::Bool(store.remove_raw(&key).map_err(StoreWireError::from))
        }
        StoreWireRequest::GetRawAnySchema { namespace, id } => StoreWireResponse::OptRawSchema(
            store
                .get_raw_any_schema(&namespace, id)
                .map_err(StoreWireError::from),
        ),
        StoreWireRequest::RemoveAnySchema { namespace, id } => StoreWireResponse::Bool(
            store
                .remove_any_schema(&namespace, id)
                .map_err(StoreWireError::from),
        ),
    }
}
