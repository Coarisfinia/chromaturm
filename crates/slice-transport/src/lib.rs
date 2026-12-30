//! Uniform vertical slice: `slice-transport`.
//!
//! Owns the visible background `-Z` vertical transport network (Mag-Rail / Grav-Pole,
//! Pneumatic Transit Tube, and Open Industrial Freight Lift / Counterweight Cage),
//! handles Tier 4 shaft registration/power commands, and publishes a read-only
//! [`TransportNetworkSnapshot`] to Tier 3 `TypedStore` for `slice-movement` with
//! zero direct `slice-*` crate coupling.

mod content;
mod sim;
mod state;

pub use content::{
    ELEMENT_FREIGHT_LIFT_CAGE, ELEMENT_MAG_RAIL_SPINE, ELEMENT_PNEUMATIC_TUBE, MAT_ACRYLIC_GLASS,
    MAT_FREIGHT_HAZARD, MAT_MAG_RAIL_GLOW, material_defs,
};
pub use lib_transport_contract::{
    CargoClass, RegisterTransportShaftCmd, RemoveTransportShaftCmd, SetShaftPowerCmd,
    TRANSPORT_NETWORK_KEY, TransportNetworkSnapshot, TransportShaftDesc, TransportShaftKind,
};
pub use state::TransportSlice;

#[cfg(test)]
mod transport_tests;
