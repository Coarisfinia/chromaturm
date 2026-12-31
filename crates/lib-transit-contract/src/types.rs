//! Core strongly typed identifiers, enums, lane specs, and focus bounds for `lib-transit-contract`.

use std::fmt;

use chromaturm_slice_sdk::{CodecError, TypedKey};

use crate::codec::{ByteReader, write_f32, write_u32};
use crate::summary::TransitSummarySnapshot;

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-foreground-transit`.
pub const TRANSIT_NAMESPACE: &str = "slice_foreground_transit";

/// Tier 3 `TypedKey` storing the live [`TransitSummarySnapshot`] for Thin Shell rendering & HUD.
pub const TRANSIT_SUMMARY_KEY: TypedKey<TransitSummarySnapshot> =
    TypedKey::new(TRANSIT_NAMESPACE, 1);

/// Renderable tag marking foreground `+Z` transit geometry as strictly click-through.
pub const TAG_FOREGROUND_TRANSIT: &str = "foreground_transit";

/// Maximum transit lanes serialized in a single [`TransitSummarySnapshot`].
pub const MAX_LANES_IN_SNAPSHOT: usize = 32;

/// Maximum active foreground vehicles serialized in a single [`TransitSummarySnapshot`].
pub const MAX_VEHICLES_IN_SNAPSHOT: usize = 64;

/// Maximum passengers carried by a single foreground transit vehicle.
pub const MAX_PASSENGERS_PER_VEHICLE: usize = 16;

/// Default depth-fade alpha applied when a foreground `+Z` vehicle overlaps focused room/pawn bounds.
pub const DEFAULT_DEPTH_FADE_ALPHA: f32 = 0.35;

/// Default world-space corridor X bounds and ground boulevard coordinates (`+Z` plane).
pub const DEFAULT_BOULEVARD_MIN_X: f32 = -12.0;
pub const DEFAULT_BOULEVARD_MAX_X: f32 = 46.0;
pub const DEFAULT_BOULEVARD_Y: f32 = 4.0;
pub const DEFAULT_BOULEVARD_Z: f32 = 7.4;

/// Strongly typed identifier for a foreground `+Z` transit lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TransitLaneId(pub u32);

impl TransitLaneId {
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn as_u32(self) -> u32 {
        self.0
    }
}

impl fmt::Display for TransitLaneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "lane-{}", self.0)
    }
}

/// Vertical altitude tier of a foreground `+Z` transit lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TransitLaneKind {
    GroundBoulevard,
    LowSkyLane,
    MidSkyLane,
    HighSkyLane,
}

impl TransitLaneKind {
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::GroundBoulevard => 0,
            Self::LowSkyLane => 1,
            Self::MidSkyLane => 2,
            Self::HighSkyLane => 3,
        }
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::GroundBoulevard),
            1 => Ok(Self::LowSkyLane),
            2 => Ok(Self::MidSkyLane),
            3 => Ok(Self::HighSkyLane),
            _ => Err(CodecError::InvalidValue("unknown TransitLaneKind")),
        }
    }

    pub const fn is_sky_lane(self) -> bool {
        !matches!(self, Self::GroundBoulevard)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::GroundBoulevard => "BOULEVARD",
            Self::LowSkyLane => "LOW SKY",
            Self::MidSkyLane => "MID SKY",
            Self::HighSkyLane => "HIGH SKY",
        }
    }
}

/// Specification of a foreground `+Z` boulevard or flying-car sky-lane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitLaneSpec {
    pub id: TransitLaneId,
    pub kind: TransitLaneKind,
    pub altitude_y: f32,
    pub z_depth: f32,
    pub speed_x: f32,
    /// Horizontal travel direction (`+1` = left-to-right, `-1` = right-to-left).
    pub direction: i8,
}

impl TransitLaneSpec {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_u32(out, self.id.as_u32());
        out.push(self.kind.as_u8());
        write_f32(out, self.altitude_y);
        write_f32(out, self.z_depth);
        write_f32(out, self.speed_x);
        let dir = if self.direction >= 0 { 1i8 } else { -1i8 };
        out.push(dir as u8);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let id = TransitLaneId::new(r.read_u32()?);
        let kind = TransitLaneKind::from_u8(r.read_u8()?)?;
        let altitude_y = r.read_finite_f32()?;
        let z_depth = r.read_finite_f32()?;
        let speed_x = r.read_finite_f32()?;
        if speed_x < 0.0 {
            return Err(CodecError::InvalidValue("lane speed_x must be >= 0"));
        }
        let direction = r.read_i8()?;
        if direction != 1 && direction != -1 {
            return Err(CodecError::InvalidValue("lane direction must be +1 or -1"));
        }
        Ok(Self {
            id,
            kind,
            altitude_y,
            z_depth,
            speed_x,
            direction,
        })
    }
}

/// Strongly typed identifier for an active foreground `+Z` vehicle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VehicleId(pub u64);

impl VehicleId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl fmt::Display for VehicleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "veh-{}", self.0)
    }
}

/// Visual & functional archetype of a foreground `+Z` vehicle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VehicleKind {
    AmbientSpinner,
    DeliveryVan,
    GangTruck,
    RaiderHoverVan,
    MegacorpDrone,
    RestockCourier,
    InterTowerShuttle,
}

impl VehicleKind {
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::AmbientSpinner => 0,
            Self::DeliveryVan => 1,
            Self::GangTruck => 2,
            Self::RaiderHoverVan => 3,
            Self::MegacorpDrone => 4,
            Self::RestockCourier => 5,
            Self::InterTowerShuttle => 6,
        }
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::AmbientSpinner),
            1 => Ok(Self::DeliveryVan),
            2 => Ok(Self::GangTruck),
            3 => Ok(Self::RaiderHoverVan),
            4 => Ok(Self::MegacorpDrone),
            5 => Ok(Self::RestockCourier),
            6 => Ok(Self::InterTowerShuttle),
            _ => Err(CodecError::InvalidValue("unknown VehicleKind")),
        }
    }

    pub const fn is_ground_vehicle(self) -> bool {
        matches!(self, Self::DeliveryVan | Self::GangTruck)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::AmbientSpinner => "Spinner",
            Self::DeliveryVan => "Delivery Van",
            Self::GangTruck => "Gang Truck",
            Self::RaiderHoverVan => "Raider Hover-Van",
            Self::MegacorpDrone => "Megacorp Drone",
            Self::RestockCourier => "Restock Courier",
            Self::InterTowerShuttle => "Inter-Tower Shuttle",
        }
    }
}

/// Purpose of a foreground `+Z` vehicle transit run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TransitMission {
    AmbientTraffic,
    RaiderArrival,
    MegacorpRetaliation,
    MegacorpRestock,
    InterTowerHail,
}

impl TransitMission {
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::AmbientTraffic => 0,
            Self::RaiderArrival => 1,
            Self::MegacorpRetaliation => 2,
            Self::MegacorpRestock => 3,
            Self::InterTowerHail => 4,
        }
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::AmbientTraffic),
            1 => Ok(Self::RaiderArrival),
            2 => Ok(Self::MegacorpRetaliation),
            3 => Ok(Self::MegacorpRestock),
            4 => Ok(Self::InterTowerHail),
            _ => Err(CodecError::InvalidValue("unknown TransitMission")),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::AmbientTraffic => "AMBIENT",
            Self::RaiderArrival => "RAIDER DROP",
            Self::MegacorpRetaliation => "CORP RETAL",
            Self::MegacorpRestock => "RESTOCK",
            Self::InterTowerHail => "SHUTTLE",
        }
    }
}

/// Lifecycle phase of a foreground `+Z` vehicle along its lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VehiclePhase {
    Cruising,
    ApproachingDrop,
    Disembarking,
    Departing,
}

impl VehiclePhase {
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Cruising => 0,
            Self::ApproachingDrop => 1,
            Self::Disembarking => 2,
            Self::Departing => 3,
        }
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Cruising),
            1 => Ok(Self::ApproachingDrop),
            2 => Ok(Self::Disembarking),
            3 => Ok(Self::Departing),
            _ => Err(CodecError::InvalidValue("unknown VehiclePhase")),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Cruising => "CRUISING",
            Self::ApproachingDrop => "APPROACH",
            Self::Disembarking => "DISEMBARK",
            Self::Departing => "DEPARTING",
        }
    }
}

/// World-space XY bounds of the currently focused room or pawn used for foreground depth-fade.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ForegroundFocusBounds {
    pub min_x: f32,
    pub max_x: f32,
    pub min_y: f32,
    pub max_y: f32,
}

impl ForegroundFocusBounds {
    pub fn new(min_x: f32, max_x: f32, min_y: f32, max_y: f32) -> Self {
        Self {
            min_x: min_x.min(max_x),
            max_x: min_x.max(max_x),
            min_y: min_y.min(max_y),
            max_y: min_y.max(max_y),
        }
    }

    /// Returns `true` when an axis-aligned XY footprint centered at `(x, y)` overlaps these bounds.
    pub fn overlaps_xy(&self, x: f32, y: f32, half_width: f32, half_height: f32) -> bool {
        (x + half_width) >= self.min_x
            && (x - half_width) <= self.max_x
            && (y + half_height) >= self.min_y
            && (y - half_height) <= self.max_y
    }

    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_f32(out, self.min_x);
        write_f32(out, self.max_x);
        write_f32(out, self.min_y);
        write_f32(out, self.max_y);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let min_x = r.read_finite_f32()?;
        let max_x = r.read_finite_f32()?;
        let min_y = r.read_finite_f32()?;
        let max_y = r.read_finite_f32()?;
        Ok(Self::new(min_x, max_x, min_y, max_y))
    }
}
