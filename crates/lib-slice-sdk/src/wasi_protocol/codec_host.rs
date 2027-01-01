use crate::typed_key::CodecError;

use super::decoder::Decoder;
use super::encoder::Encoder;
use super::{HostToGuest, StoreWireResponse, WorldQueryResponse};

impl HostToGuest {
    pub fn encode(&self) -> Vec<u8> {
        let mut enc = Encoder::new();
        match self {
            Self::Describe => enc.u8(0),
            Self::OnLoad { state_snapshot } => {
                enc.u8(1);
                enc.snapshot(state_snapshot);
            }
            Self::OnTick {
                state_snapshot,
                tick,
                events,
            } => {
                enc.u8(2);
                enc.snapshot(state_snapshot);
                enc.u64(*tick);
                enc.u32(events.len() as u32);
                for ev in events {
                    enc.core_event(ev);
                }
            }
            Self::Save { state_snapshot } => {
                enc.u8(3);
                enc.snapshot(state_snapshot);
            }
            Self::Load {
                state_snapshot,
                incoming,
            } => {
                enc.u8(4);
                enc.snapshot(state_snapshot);
                enc.snapshot(incoming);
            }
            Self::OnUnload { state_snapshot } => {
                enc.u8(5);
                enc.snapshot(state_snapshot);
            }
            Self::QueryResponse(resp) => {
                enc.u8(6);
                match resp {
                    WorldQueryResponse::ElementMetadata(meta) => {
                        enc.u8(8);
                        enc.bool(meta.naming_pool.is_some());
                        if let Some(name) = &meta.naming_pool {
                            enc.str(name);
                        }
                        enc.strings(&meta.tags);
                    }
                    WorldQueryResponse::NamingPool(pool) => {
                        enc.u8(9);
                        enc.bool(pool.is_some());
                        if let Some(pool) = pool {
                            enc.strings(&pool.prefixes);
                            enc.strings(&pool.roots);
                            enc.strings(&pool.suffixes);
                        }
                    }
                    WorldQueryResponse::Positions(items) => {
                        enc.u8(7);
                        enc.u32(items.len() as u32);
                        for (id, p) in items {
                            enc.entity(*id);
                            enc.vec3(*p);
                        }
                    }
                    WorldQueryResponse::Version(v) => {
                        enc.u8(6);
                        enc.u64(*v);
                    }
                    WorldQueryResponse::Voxel(m) => {
                        enc.u8(0);
                        enc.u16(*m);
                    }
                    WorldQueryResponse::OptI32(opt) => {
                        enc.u8(1);
                        match opt {
                            Some(v) => {
                                enc.bool(true);
                                enc.i32(*v);
                            }
                            None => enc.bool(false),
                        }
                    }
                    WorldQueryResponse::OptTransform(opt) => {
                        enc.u8(2);
                        match opt {
                            Some(t) => {
                                enc.bool(true);
                                enc.transform(*t);
                            }
                            None => enc.bool(false),
                        }
                    }
                    WorldQueryResponse::Bool(v) => {
                        enc.u8(3);
                        enc.bool(*v);
                    }
                    WorldQueryResponse::Entities(list) => {
                        enc.u8(4);
                        enc.u32(list.len() as u32);
                        for e in list {
                            enc.entity(*e);
                        }
                    }
                    WorldQueryResponse::OptEntity(opt) => {
                        enc.u8(5);
                        match opt {
                            Some(e) => {
                                enc.bool(true);
                                enc.entity(*e);
                            }
                            None => enc.bool(false),
                        }
                    }
                }
            }
            Self::StoreResponse(resp) => {
                enc.u8(7);
                match resp {
                    StoreWireResponse::Projections(values) => {
                        enc.u8(4);
                        enc.u32(values.len() as u32);
                        for v in values {
                            enc.bool(v.is_some());
                            if let Some(v) = v {
                                enc.bytes(v);
                            }
                        }
                    }
                    StoreWireResponse::OptBytes(res) => {
                        enc.u8(0);
                        match res {
                            Ok(opt) => {
                                enc.bool(true);
                                match opt {
                                    Some(b) => {
                                        enc.bool(true);
                                        enc.bytes(b);
                                    }
                                    None => enc.bool(false),
                                }
                            }
                            Err(e) => {
                                enc.bool(false);
                                enc.store_wire_error(e);
                            }
                        }
                    }
                    StoreWireResponse::Unit(res) => {
                        enc.u8(1);
                        match res {
                            Ok(()) => enc.bool(true),
                            Err(e) => {
                                enc.bool(false);
                                enc.store_wire_error(e);
                            }
                        }
                    }
                    StoreWireResponse::Bool(res) => {
                        enc.u8(2);
                        match res {
                            Ok(b) => {
                                enc.bool(true);
                                enc.bool(*b);
                            }
                            Err(e) => {
                                enc.bool(false);
                                enc.store_wire_error(e);
                            }
                        }
                    }
                    StoreWireResponse::OptRawSchema(res) => {
                        enc.u8(3);
                        match res {
                            Ok(opt) => {
                                enc.bool(true);
                                match opt {
                                    Some((hash, bytes)) => {
                                        enc.bool(true);
                                        enc.u64(*hash);
                                        enc.bytes(bytes);
                                    }
                                    None => enc.bool(false),
                                }
                            }
                            Err(e) => {
                                enc.bool(false);
                                enc.store_wire_error(e);
                            }
                        }
                    }
                }
            }
        }
        enc.into_vec()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut dec = Decoder::new(bytes);
        let msg = match dec.u8()? {
            0 => Self::Describe,
            1 => Self::OnLoad {
                state_snapshot: dec.snapshot()?,
            },
            2 => {
                let state_snapshot = dec.snapshot()?;
                let tick = dec.u64()?;
                let count = dec.u32()? as usize;
                let mut events = Vec::with_capacity(count.min(4096));
                for _ in 0..count {
                    events.push(dec.core_event()?);
                }
                Self::OnTick {
                    state_snapshot,
                    tick,
                    events,
                }
            }
            3 => Self::Save {
                state_snapshot: dec.snapshot()?,
            },
            4 => Self::Load {
                state_snapshot: dec.snapshot()?,
                incoming: dec.snapshot()?,
            },
            5 => Self::OnUnload {
                state_snapshot: dec.snapshot()?,
            },
            6 => {
                let resp = match dec.u8()? {
                    8 => WorldQueryResponse::ElementMetadata(crate::ElementMetadata {
                        naming_pool: if dec.bool()? {
                            Some(dec.string()?)
                        } else {
                            None
                        },
                        tags: dec.strings()?,
                    }),
                    9 => WorldQueryResponse::NamingPool(if dec.bool()? {
                        Some(crate::NamingPool {
                            prefixes: dec.strings()?,
                            roots: dec.strings()?,
                            suffixes: dec.strings()?,
                        })
                    } else {
                        None
                    }),
                    6 => WorldQueryResponse::Version(dec.u64()?),
                    7 => {
                        let mut items = Vec::new();
                        for _ in 0..dec.u32()? {
                            items.push((dec.entity()?, dec.vec3()?));
                        }
                        WorldQueryResponse::Positions(items)
                    }
                    0 => WorldQueryResponse::Voxel(dec.u16()?),
                    1 => WorldQueryResponse::OptI32(if dec.bool()? {
                        Some(dec.i32()?)
                    } else {
                        None
                    }),
                    2 => WorldQueryResponse::OptTransform(if dec.bool()? {
                        Some(dec.transform()?)
                    } else {
                        None
                    }),
                    3 => WorldQueryResponse::Bool(dec.bool()?),
                    4 => {
                        let count = dec.u32()? as usize;
                        let mut list = Vec::with_capacity(count.min(4096));
                        for _ in 0..count {
                            list.push(dec.entity()?);
                        }
                        WorldQueryResponse::Entities(list)
                    }
                    5 => WorldQueryResponse::OptEntity(if dec.bool()? {
                        Some(dec.entity()?)
                    } else {
                        None
                    }),
                    _ => return Err(CodecError::InvalidValue("invalid WorldQueryResponse tag")),
                };
                Self::QueryResponse(resp)
            }
            7 => {
                let resp = match dec.u8()? {
                    0 => {
                        if dec.bool()? {
                            let opt = if dec.bool()? {
                                Some(dec.bytes()?)
                            } else {
                                None
                            };
                            StoreWireResponse::OptBytes(Ok(opt))
                        } else {
                            StoreWireResponse::OptBytes(Err(dec.store_wire_error()?))
                        }
                    }
                    1 => {
                        if dec.bool()? {
                            StoreWireResponse::Unit(Ok(()))
                        } else {
                            StoreWireResponse::Unit(Err(dec.store_wire_error()?))
                        }
                    }
                    2 => {
                        if dec.bool()? {
                            StoreWireResponse::Bool(Ok(dec.bool()?))
                        } else {
                            StoreWireResponse::Bool(Err(dec.store_wire_error()?))
                        }
                    }
                    3 => {
                        if dec.bool()? {
                            let opt = if dec.bool()? {
                                Some((dec.u64()?, dec.bytes()?))
                            } else {
                                None
                            };
                            StoreWireResponse::OptRawSchema(Ok(opt))
                        } else {
                            StoreWireResponse::OptRawSchema(Err(dec.store_wire_error()?))
                        }
                    }
                    4 => {
                        let mut items = Vec::new();
                        for _ in 0..dec.u32()? {
                            items.push(if dec.bool()? {
                                Some(dec.bytes()?)
                            } else {
                                None
                            });
                        }
                        StoreWireResponse::Projections(items)
                    }
                    _ => return Err(CodecError::InvalidValue("invalid StoreWireResponse tag")),
                };
                Self::StoreResponse(resp)
            }
            _ => return Err(CodecError::InvalidValue("invalid HostToGuest tag")),
        };
        dec.finish()?;
        Ok(msg)
    }
}
