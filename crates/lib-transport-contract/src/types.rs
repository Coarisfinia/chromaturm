use std::collections::BTreeMap;

use chromaturm_slice_sdk::{CodecError, EntityId, SchemaTyped, TypedKey, Vec3};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-transport`.
pub const TRANSPORT_NAMESPACE: &str = "slice_transport";

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-movement`.
pub const MOVEMENT_NAMESPACE: &str = "slice_movement";

/// Maximum number of shafts encoded in a single [`TransportNetworkSnapshot`].
pub const MAX_TRANSPORT_SHAFTS: usize = 512;

/// Tier 3 `TypedKey` storing the live [`TransportNetworkSnapshot`] published by `slice-transport`.
pub const TRANSPORT_NETWORK_KEY: TypedKey<TransportNetworkSnapshot> =
    TypedKey::new(TRANSPORT_NAMESPACE, 1);

/// Returns the deterministic Tier 3 [`TypedKey`] storing `entity`'s latest [`MovementStatusSnapshot`].
pub const fn entity_movement_status_key(entity: EntityId) -> TypedKey<MovementStatusSnapshot> {
    TypedKey::new(MOVEMENT_NAMESPACE, entity.to_u64())
}

/// Classification of cargo carried by a pawn for vertical transport compatibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum CargoClass {
    /// Unencumbered pawn.
    #[default]
    None = 0,
    /// Personal or light parcel (permitted in Mag-Rail, Pneumatic Tube, Freight Lift, and climbing).
    Light = 1,
    /// Oversized heavy freight (requires Freight Lift; rejected by Pneumatic Tube, Mag-Rail, and climbing).
    HeavyFreight = 2,
}

impl CargoClass {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::None),
            1 => Ok(Self::Light),
            2 => Ok(Self::HeavyFreight),
            _ => Err(CodecError::InvalidValue("unknown CargoClass discriminant")),
        }
    }
}

/// Type of vertical transport shaft installed in the background `-Z` transport layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum TransportShaftKind {
    /// 1-tile powered vertical commuter spine: fast zip up & down when powered;
    /// emergency slide-down only if unpowered.
    MagRail = 0,
    /// High-speed translucent acrylic tube with neon rings: ultra-fast multi-floor transit
    /// for citizens & light cargo; refuses/jams on oversized heavy freight.
    PneumaticTube = 1,
    /// Open industrial freight lift / counterweight cage: supports oversized heavy freight
    /// and multi-pawn rides.
    FreightLift = 2,
}

impl TransportShaftKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::MagRail),
            1 => Ok(Self::PneumaticTube),
            2 => Ok(Self::FreightLift),
            _ => Err(CodecError::InvalidValue(
                "unknown TransportShaftKind discriminant",
            )),
        }
    }

    pub const fn default_capacity(self) -> u8 {
        match self {
            Self::MagRail => 1,
            Self::PneumaticTube => 1,
            Self::FreightLift => 4,
        }
    }

    pub const fn accepts_cargo(self, cargo: CargoClass) -> bool {
        match self {
            Self::MagRail | Self::PneumaticTube => !matches!(cargo, CargoClass::HeavyFreight),
            Self::FreightLift => true,
        }
    }

    /// Returns the effective vertical transit speed in tiles/tick for this shaft kind,
    /// or `None` if this shaft cannot serve `(going_up, powered, cargo)`.
    pub const fn vertical_speed_per_tick(
        self,
        going_up: bool,
        powered: bool,
        cargo: CargoClass,
    ) -> Option<f32> {
        if !self.accepts_cargo(cargo) {
            return None;
        }
        match self {
            Self::MagRail => {
                if powered {
                    if going_up { Some(1.60) } else { Some(1.80) }
                } else if going_up {
                    None
                } else {
                    // Emergency gravity slide-down when unpowered.
                    Some(0.95)
                }
            }
            Self::PneumaticTube => {
                if powered {
                    Some(3.20)
                } else {
                    None
                }
            }
            Self::FreightLift => {
                if powered {
                    Some(0.85)
                } else {
                    None
                }
            }
        }
    }
}

/// Reason a background transport shaft rejected a pawn's transit request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum TransportRejectReason {
    OversizedHeavyCargo = 0,
    UnpoweredUpward = 1,
    ShaftFull = 2,
}

impl TransportRejectReason {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::OversizedHeavyCargo),
            1 => Ok(Self::UnpoweredUpward),
            2 => Ok(Self::ShaftFull),
            _ => Err(CodecError::InvalidValue(
                "unknown TransportRejectReason discriminant",
            )),
        }
    }
}

/// Active vertical/locomotion mode reported by `slice-movement` for inspection & testing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum VerticalTravelMode {
    #[default]
    Walking = 0,
    Climbing = 1,
    BlockedMissingLimbs = 2,
    BlockedHeavyCargoNoLift = 3,
    MagRailUp = 4,
    MagRailDown = 5,
    MagRailEmergencySlide = 6,
    PneumaticTube = 7,
    FreightLift = 8,
}

impl VerticalTravelMode {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Walking),
            1 => Ok(Self::Climbing),
            2 => Ok(Self::BlockedMissingLimbs),
            3 => Ok(Self::BlockedHeavyCargoNoLift),
            4 => Ok(Self::MagRailUp),
            5 => Ok(Self::MagRailDown),
            6 => Ok(Self::MagRailEmergencySlide),
            7 => Ok(Self::PneumaticTube),
            8 => Ok(Self::FreightLift),
            _ => Err(CodecError::InvalidValue(
                "unknown VerticalTravelMode discriminant",
            )),
        }
    }

    pub const fn for_shaft(kind: TransportShaftKind, going_up: bool, powered: bool) -> Self {
        match kind {
            TransportShaftKind::MagRail => {
                if !powered {
                    Self::MagRailEmergencySlide
                } else if going_up {
                    Self::MagRailUp
                } else {
                    Self::MagRailDown
                }
            }
            TransportShaftKind::PneumaticTube => Self::PneumaticTube,
            TransportShaftKind::FreightLift => Self::FreightLift,
        }
    }
}

/// Descriptor for a single vertical transport shaft in the background `-Z` layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportShaftDesc {
    pub shaft_id: u32,
    pub kind: TransportShaftKind,
    pub x: i32,
    pub z: i32,
    pub min_y: i32,
    pub max_y: i32,
    pub powered: bool,
    pub capacity: u8,
    pub active_riders: u8,
}

impl TransportShaftDesc {
    pub const ENCODED_LEN: usize = 24;

    /// Returns `true` if this shaft spans both `from_y` and `to_y` (within a 1-tile floor tolerance).
    pub fn covers_floors(&self, from_y: f32, to_y: f32) -> bool {
        let low = self.min_y as f32 - 1.0;
        let high = self.max_y as f32 + 1.0;
        from_y >= low && from_y <= high && to_y >= low && to_y <= high
    }

    /// Center entry coordinate `(x + 0.5, z + 0.5)` of this shaft column.
    pub fn entrance_xz(&self) -> (f32, f32) {
        (self.x as f32 + 0.5, self.z as f32 + 0.5)
    }

    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.shaft_id.to_le_bytes());
        out.push(self.kind.as_u8());
        out.extend_from_slice(&self.x.to_le_bytes());
        out.extend_from_slice(&self.z.to_le_bytes());
        out.extend_from_slice(&self.min_y.to_le_bytes());
        out.extend_from_slice(&self.max_y.to_le_bytes());
        out.push(u8::from(self.powered));
        out.push(self.capacity);
        out.push(self.active_riders);
    }

    pub fn decode_from(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < Self::ENCODED_LEN {
            return Err(CodecError::UnexpectedEof);
        }
        let shaft_id = u32::from_le_bytes(bytes[0..4].try_into().expect("4"));
        let kind = TransportShaftKind::from_u8(bytes[4])?;
        let x = i32::from_le_bytes(bytes[5..9].try_into().expect("4"));
        let z = i32::from_le_bytes(bytes[9..13].try_into().expect("4"));
        let min_y = i32::from_le_bytes(bytes[13..17].try_into().expect("4"));
        let max_y = i32::from_le_bytes(bytes[17..21].try_into().expect("4"));
        let powered = match bytes[21] {
            0 => false,
            1 => true,
            _ => return Err(CodecError::InvalidValue("invalid bool for powered")),
        };
        let capacity = bytes[22].max(1);
        let active_riders = bytes[23];
        Ok(Self {
            shaft_id,
            kind,
            x,
            z,
            min_y,
            max_y,
            powered,
            capacity,
            active_riders,
        })
    }
}

/// Read-only snapshot of all registered background transport shafts published by `slice-transport`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TransportNetworkSnapshot {
    pub shafts: Vec<TransportShaftDesc>,
}

impl TransportNetworkSnapshot {
    /// Selects the fastest available transport shaft connecting `from.y` and `to.y` for `cargo`.
    /// Breaks speed ties by choosing the shaft closest horizontally to `from`, then lowest `shaft_id`.
    pub fn best_shaft_for(
        &self,
        from: Vec3,
        to: Vec3,
        cargo: CargoClass,
    ) -> Option<(TransportShaftDesc, f32)> {
        self.best_shaft_for_with_occupancy(from, to, cargo, &BTreeMap::new())
    }

    /// Selects the fastest available transport shaft that still has spare `capacity` given
    /// per-tick `occupancy` (`shaft_id -> current_riders`).
    pub fn best_shaft_for_with_occupancy(
        &self,
        from: Vec3,
        to: Vec3,
        cargo: CargoClass,
        occupancy: &BTreeMap<u32, u8>,
    ) -> Option<(TransportShaftDesc, f32)> {
        let going_up = to.y > from.y;
        let mut best: Option<(TransportShaftDesc, f32, f32)> = None;

        for &shaft in &self.shafts {
            if !shaft.covers_floors(from.y, to.y) {
                continue;
            }
            let current_riders = occupancy
                .get(&shaft.shaft_id)
                .copied()
                .unwrap_or(shaft.active_riders);
            if current_riders >= shaft.capacity.max(1) {
                continue;
            }
            let Some(speed) = shaft
                .kind
                .vertical_speed_per_tick(going_up, shaft.powered, cargo)
            else {
                continue;
            };
            let (sx, sz) = shaft.entrance_xz();
            let horiz_dist = (sx - from.x).hypot(sz - from.z);
            let is_better = match best {
                None => true,
                Some((best_shaft, best_speed, best_dist)) => {
                    speed > best_speed + 1e-4
                        || ((speed - best_speed).abs() <= 1e-4
                            && (horiz_dist < best_dist - 1e-4
                                || ((horiz_dist - best_dist).abs() <= 1e-4
                                    && shaft.shaft_id < best_shaft.shaft_id)))
                }
            };
            if is_better {
                best = Some((shaft, speed, horiz_dist));
            }
        }

        best.map(|(shaft, speed, _)| (shaft, speed))
    }

    /// Returns a spanning powered PneumaticTube or MagRail that rejected `CargoClass::HeavyFreight`
    /// when no compatible FreightLift was available.
    pub fn heavy_cargo_rejecting_shaft(
        &self,
        from_y: f32,
        to_y: f32,
    ) -> Option<TransportShaftDesc> {
        self.shafts
            .iter()
            .copied()
            .filter(|s| {
                s.covers_floors(from_y, to_y)
                    && s.powered
                    && !s.kind.accepts_cargo(CargoClass::HeavyFreight)
            })
            .min_by_key(|s| {
                // Prefer reporting PneumaticTube jam first, then shaft_id.
                let prio = u8::from(s.kind != TransportShaftKind::PneumaticTube);
                (prio, s.shaft_id)
            })
    }
}

impl SchemaTyped for TransportNetworkSnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_transport_contract/network_snapshot:v1";

    fn encode(&self) -> Vec<u8> {
        let count = u32::try_from(self.shafts.len()).unwrap_or(u32::MAX);
        let mut out = Vec::with_capacity(4 + self.shafts.len() * TransportShaftDesc::ENCODED_LEN);
        out.extend_from_slice(&count.to_le_bytes());
        for shaft in &self.shafts {
            shaft.encode_into(&mut out);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < 4 {
            return Err(CodecError::UnexpectedEof);
        }
        let count = u32::from_le_bytes(bytes[0..4].try_into().expect("4")) as usize;
        if count > MAX_TRANSPORT_SHAFTS {
            return Err(CodecError::InvalidValue(
                "TransportNetworkSnapshot shaft count exceeds limit",
            ));
        }
        let expected = count
            .checked_mul(TransportShaftDesc::ENCODED_LEN)
            .and_then(|n| n.checked_add(4))
            .ok_or(CodecError::InvalidValue(
                "TransportNetworkSnapshot byte length overflow",
            ))?;
        if bytes.len() < expected {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > expected {
            return Err(CodecError::TrailingBytes);
        }
        let mut shafts = Vec::with_capacity(count);
        for i in 0..count {
            let offset = 4 + i * TransportShaftDesc::ENCODED_LEN;
            shafts.push(TransportShaftDesc::decode_from(
                &bytes[offset..offset + TransportShaftDesc::ENCODED_LEN],
            )?);
        }
        Ok(Self { shafts })
    }
}

/// Per-entity vertical movement & transport status published by `slice-movement`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MovementStatusSnapshot {
    pub mode: VerticalTravelMode,
    pub active_shaft_id: Option<u32>,
    pub last_vertical_speed: f32,
    pub climb_capable: bool,
    pub cargo: CargoClass,
}

impl SchemaTyped for MovementStatusSnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_transport_contract/movement_status:v1";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12);
        out.push(self.mode.as_u8());
        match self.active_shaft_id {
            None => {
                out.push(0);
                out.extend_from_slice(&0u32.to_le_bytes());
            }
            Some(id) => {
                out.push(1);
                out.extend_from_slice(&id.to_le_bytes());
            }
        }
        out.extend_from_slice(&self.last_vertical_speed.to_le_bytes());
        out.push(u8::from(self.climb_capable));
        out.push(self.cargo.as_u8());
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < 12 {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > 12 {
            return Err(CodecError::TrailingBytes);
        }
        let mode = VerticalTravelMode::from_u8(bytes[0])?;
        let active_shaft_id = match bytes[1] {
            0 => None,
            1 => Some(u32::from_le_bytes(bytes[2..6].try_into().expect("4"))),
            _ => return Err(CodecError::InvalidValue("invalid shaft option tag")),
        };
        let last_vertical_speed = f32::from_le_bytes(bytes[6..10].try_into().expect("4"));
        if !last_vertical_speed.is_finite() {
            return Err(CodecError::InvalidValue("non-finite vertical speed"));
        }
        let climb_capable = match bytes[10] {
            0 => false,
            1 => true,
            _ => return Err(CodecError::InvalidValue("invalid climb_capable bool")),
        };
        let cargo = CargoClass::from_u8(bytes[11])?;
        Ok(Self {
            mode,
            active_shaft_id,
            last_vertical_speed,
            climb_capable,
            cargo,
        })
    }
}
