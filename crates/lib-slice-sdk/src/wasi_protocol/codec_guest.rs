use crate::typed_key::CodecError;

use super::decoder::Decoder;
use super::encoder::Encoder;
use super::{GuestToHost, SliceWireMetadata, StoreWireRequest, WorldQueryRequest};

impl GuestToHost {
    pub fn encode(&self) -> Vec<u8> {
        let mut enc = Encoder::new();
        match self {
            Self::Metadata(meta) => {
                enc.u8(0);
                enc.u32(meta.protocol_version);
                enc.str(&meta.id);
                enc.u32(meta.subscriptions.len() as u32);
                for &t in &meta.subscriptions {
                    enc.event_topic(t);
                }
                enc.u32(meta.published_contracts.len() as u32);
                for c in &meta.published_contracts {
                    enc.owned_contract_topic(c);
                }
                enc.u32(meta.contract_subscriptions.len() as u32);
                for c in &meta.contract_subscriptions {
                    enc.owned_contract_topic(c);
                }
                enc.u32(meta.handled_contract_commands.len() as u32);
                for c in &meta.handled_contract_commands {
                    enc.owned_contract_topic(c);
                }
                enc.u32(meta.registered_elements.len() as u32);
                for e in &meta.registered_elements {
                    enc.element_registration(e);
                }
                enc.snapshot(&meta.initial_snapshot);
                enc.bytes(&meta.visuals);
            }
            Self::OnLoadResult {
                result,
                state_snapshot,
            } => {
                enc.u8(1);
                match result {
                    Ok(()) => enc.bool(true),
                    Err(msg) => {
                        enc.bool(false);
                        enc.str(msg);
                    }
                }
                enc.snapshot(state_snapshot);
            }
            Self::OnTickResult {
                output,
                state_snapshot,
            } => {
                enc.u8(2);
                enc.tick_output(output);
                enc.snapshot(state_snapshot);
            }
            Self::SaveResult(res) => {
                enc.u8(3);
                match res {
                    Ok(snap) => {
                        enc.bool(true);
                        enc.snapshot(snap);
                    }
                    Err(msg) => {
                        enc.bool(false);
                        enc.str(msg);
                    }
                }
            }
            Self::LoadResult {
                result,
                state_snapshot,
            } => {
                enc.u8(4);
                match result {
                    Ok(()) => enc.bool(true),
                    Err(msg) => {
                        enc.bool(false);
                        enc.str(msg);
                    }
                }
                enc.snapshot(state_snapshot);
            }
            Self::CheckpointFailed(reason) => {
                enc.u8(8);
                enc.str(reason);
            }
            Self::OnUnloadAck => enc.u8(5),
            Self::QueryRequest(req) => {
                enc.u8(6);
                match req {
                    WorldQueryRequest::GetVoxel(p) => {
                        enc.u8(0);
                        enc.voxel_pos(*p);
                    }
                    WorldQueryRequest::ColumnTopY { x, z } => {
                        enc.u8(1);
                        enc.i32(*x);
                        enc.i32(*z);
                    }
                    WorldQueryRequest::EntityTransform(e) => {
                        enc.u8(2);
                        enc.entity(*e);
                    }
                    WorldQueryRequest::EntityHasTag { entity, tag } => {
                        enc.u8(3);
                        enc.entity(*entity);
                        enc.str(tag);
                    }
                    WorldQueryRequest::EntitiesWithTag(tag) => {
                        enc.u8(4);
                        enc.str(tag);
                    }
                    WorldQueryRequest::EntitiesInRadius { center, radius } => {
                        enc.u8(5);
                        enc.vec3(*center);
                        enc.f32(*radius);
                    }
                    WorldQueryRequest::EntityMetadata(entity) => {
                        enc.u8(15);
                        enc.entity(*entity);
                    }
                    WorldQueryRequest::ElementMetadata(id) => {
                        enc.u8(13);
                        enc.str(id);
                    }
                    WorldQueryRequest::NamingPool(name) => {
                        enc.u8(14);
                        enc.str(name);
                    }
                    WorldQueryRequest::Positions(ids, sky) => {
                        enc.u8(12);
                        enc.bool(*sky);
                        enc.u32(ids.len() as u32);
                        for id in ids {
                            enc.entity(*id);
                        }
                    }
                    WorldQueryRequest::Chunks(cs) => {
                        enc.u8(7);
                        enc.u32(cs.len() as u32);
                        for c in cs {
                            enc.i32(c.x);
                            enc.i32(c.y);
                            enc.i32(c.z);
                        }
                    }
                    WorldQueryRequest::Tagged(p, r, t) => {
                        enc.u8(8);
                        enc.vec3(*p);
                        enc.f32(*r);
                        enc.str(t);
                    }
                    WorldQueryRequest::Version(c) => {
                        enc.u8(9);
                        enc.i32(c.x);
                        enc.i32(c.y);
                        enc.i32(c.z);
                    }
                    WorldQueryRequest::Los(a, b) => {
                        enc.u8(10);
                        enc.vec3(*a);
                        enc.vec3(*b);
                    }
                    WorldQueryRequest::Fov(a, b, r, m) => {
                        enc.u8(11);
                        enc.vec3(*a);
                        enc.vec3(*b);
                        enc.f32(*r);
                        enc.f32(*m);
                    }
                    WorldQueryRequest::IsReserved(target) => {
                        enc.u8(6);
                        enc.entity(*target);
                    }
                }
            }
            Self::StoreRequest(req) => {
                enc.u8(7);
                match req {
                    StoreWireRequest::Publish(items) => {
                        enc.u8(5);
                        enc.u32(items.len() as u32);
                        for (k, v) in items {
                            enc.key_header(k);
                            enc.bytes(v);
                        }
                    }
                    StoreWireRequest::Projections(keys) => {
                        enc.u8(6);
                        enc.u32(keys.len() as u32);
                        for k in keys {
                            enc.key_header(k);
                        }
                    }
                    StoreWireRequest::GetRaw(k) => {
                        enc.u8(0);
                        enc.key_header(k);
                    }
                    StoreWireRequest::SetRaw { key, value } => {
                        enc.u8(1);
                        enc.key_header(key);
                        enc.bytes(value);
                    }
                    StoreWireRequest::RemoveRaw(k) => {
                        enc.u8(2);
                        enc.key_header(k);
                    }
                    StoreWireRequest::GetRawAnySchema { namespace, id } => {
                        enc.u8(3);
                        enc.str(namespace);
                        enc.u64(*id);
                    }
                    StoreWireRequest::RemoveAnySchema { namespace, id } => {
                        enc.u8(4);
                        enc.str(namespace);
                        enc.u64(*id);
                    }
                }
            }
        }
        enc.into_vec()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut dec = Decoder::new(bytes);
        let msg = match dec.u8()? {
            0 => {
                let protocol_version = dec.u32()?;
                let id = dec.string()?;
                let sub_count = dec.u32()? as usize;
                let mut subscriptions = Vec::with_capacity(sub_count.min(64));
                for _ in 0..sub_count {
                    subscriptions.push(dec.event_topic()?);
                }
                let pub_count = dec.u32()? as usize;
                let mut published_contracts = Vec::with_capacity(pub_count.min(256));
                for _ in 0..pub_count {
                    published_contracts.push(dec.owned_contract_topic()?);
                }
                let csub_count = dec.u32()? as usize;
                let mut contract_subscriptions = Vec::with_capacity(csub_count.min(256));
                for _ in 0..csub_count {
                    contract_subscriptions.push(dec.owned_contract_topic()?);
                }
                let cmd_count = dec.u32()? as usize;
                let mut handled_contract_commands = Vec::with_capacity(cmd_count.min(256));
                for _ in 0..cmd_count {
                    handled_contract_commands.push(dec.owned_contract_topic()?);
                }
                let elem_count = dec.u32()? as usize;
                let mut registered_elements = Vec::with_capacity(elem_count.min(1024));
                for _ in 0..elem_count {
                    registered_elements.push(dec.element_registration()?);
                }
                let initial_snapshot = dec.snapshot()?;
                Self::Metadata(SliceWireMetadata {
                    protocol_version,
                    id,
                    subscriptions,
                    published_contracts,
                    contract_subscriptions,
                    handled_contract_commands,
                    registered_elements,
                    initial_snapshot,
                    visuals: dec.bytes()?,
                })
            }
            1 => {
                let result = if dec.bool()? {
                    Ok(())
                } else {
                    Err(dec.string()?)
                };
                let state_snapshot = dec.snapshot()?;
                Self::OnLoadResult {
                    result,
                    state_snapshot,
                }
            }
            2 => {
                let output = dec.tick_output()?;
                let state_snapshot = dec.snapshot()?;
                Self::OnTickResult {
                    output,
                    state_snapshot,
                }
            }
            3 => {
                let res = if dec.bool()? {
                    Ok(dec.snapshot()?)
                } else {
                    Err(dec.string()?)
                };
                Self::SaveResult(res)
            }
            4 => {
                let result = if dec.bool()? {
                    Ok(())
                } else {
                    Err(dec.string()?)
                };
                let state_snapshot = dec.snapshot()?;
                Self::LoadResult {
                    result,
                    state_snapshot,
                }
            }
            8 => Self::CheckpointFailed(dec.string()?),
            5 => Self::OnUnloadAck,
            6 => {
                let req = match dec.u8()? {
                    15 => WorldQueryRequest::EntityMetadata(dec.entity()?),
                    13 => WorldQueryRequest::ElementMetadata(dec.string()?),
                    14 => WorldQueryRequest::NamingPool(dec.string()?),
                    12 => {
                        let sky = dec.bool()?;
                        let mut ids = Vec::new();
                        let n = dec.u32()?;
                        if n > 65536 {
                            return Err(CodecError::InvalidValue("position batch too large"));
                        }
                        for _ in 0..n {
                            ids.push(dec.entity()?);
                        }
                        WorldQueryRequest::Positions(ids, sky)
                    }
                    0 => WorldQueryRequest::GetVoxel(dec.voxel_pos()?),
                    1 => WorldQueryRequest::ColumnTopY {
                        x: dec.i32()?,
                        z: dec.i32()?,
                    },
                    2 => WorldQueryRequest::EntityTransform(dec.entity()?),
                    3 => WorldQueryRequest::EntityHasTag {
                        entity: dec.entity()?,
                        tag: dec.string()?,
                    },
                    4 => WorldQueryRequest::EntitiesWithTag(dec.string()?),
                    5 => WorldQueryRequest::EntitiesInRadius {
                        center: dec.vec3()?,
                        radius: dec.f32()?,
                    },
                    6 => WorldQueryRequest::IsReserved(dec.entity()?),
                    7 => {
                        let mut cs = Vec::new();
                        for _ in 0..dec.u32()? {
                            cs.push(crate::ChunkCoord::new(dec.i32()?, dec.i32()?, dec.i32()?));
                        }
                        WorldQueryRequest::Chunks(cs)
                    }
                    8 => WorldQueryRequest::Tagged(dec.vec3()?, dec.f32()?, dec.string()?),
                    9 => WorldQueryRequest::Version(crate::ChunkCoord::new(
                        dec.i32()?,
                        dec.i32()?,
                        dec.i32()?,
                    )),
                    10 => WorldQueryRequest::Los(dec.vec3()?, dec.vec3()?),
                    11 => WorldQueryRequest::Fov(dec.vec3()?, dec.vec3()?, dec.f32()?, dec.f32()?),
                    _ => return Err(CodecError::InvalidValue("invalid WorldQueryRequest tag")),
                };
                Self::QueryRequest(req)
            }
            7 => {
                let req = match dec.u8()? {
                    5 => {
                        let mut items = Vec::new();
                        for _ in 0..dec.u32()? {
                            items.push((dec.key_header()?, dec.bytes()?));
                        }
                        StoreWireRequest::Publish(items)
                    }
                    6 => {
                        let count = dec.u32()?;
                        if count > 128 {
                            return Err(CodecError::InvalidValue("too many projections"));
                        }
                        let mut keys = Vec::new();
                        for _ in 0..count {
                            keys.push(dec.key_header()?);
                        }
                        StoreWireRequest::Projections(keys)
                    }
                    0 => StoreWireRequest::GetRaw(dec.key_header()?),
                    1 => StoreWireRequest::SetRaw {
                        key: dec.key_header()?,
                        value: dec.bytes()?,
                    },
                    2 => StoreWireRequest::RemoveRaw(dec.key_header()?),
                    3 => StoreWireRequest::GetRawAnySchema {
                        namespace: dec.string()?,
                        id: dec.u64()?,
                    },
                    4 => StoreWireRequest::RemoveAnySchema {
                        namespace: dec.string()?,
                        id: dec.u64()?,
                    },
                    _ => return Err(CodecError::InvalidValue("invalid StoreWireRequest tag")),
                };
                Self::StoreRequest(req)
            }
            _ => return Err(CodecError::InvalidValue("invalid GuestToHost tag")),
        };
        dec.finish()?;
        Ok(msg)
    }
}
