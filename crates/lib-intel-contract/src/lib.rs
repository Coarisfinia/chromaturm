//! Commands for a particular receiver or detention zone.
use chromaturm_slice_sdk::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IntelCmd {
    Blind(EntityId),
    Spoof(EntityId),
    Extract(EntityId),
    AllClear(EntityId),
    Lure(EntityId),
    Tap(EntityId),
    Scramble(EntityId),
    TogglePolicy(VoxelPos),
    InstallMesh(VoxelPos),
    InstallJammer(VoxelPos),
    Power(VoxelPos, bool),
    Link(EntityId, u64),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Incapacitated {
    pub pawn: EntityId,
    pub lethal: bool,
    pub faction: Option<u64>,
}

macro_rules! contract {
    ($ty:ty,$trait:ident,$name:literal,$schema:literal) => {
        impl $trait for $ty {
            const INTERFACE_ID: &'static str = $name;
            const SCHEMA_HASH: u64 = fnv1a_64_str($schema);
            fn encode_contract(&self) -> Vec<u8> {
                postcard::to_allocvec(self).expect("fixed size signal")
            }
            fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
                let (value, rest) = postcard::take_from_bytes(bytes)
                    .map_err(|_| CodecError::InvalidValue($name))?;
                if !rest.is_empty() {
                    return Err(CodecError::InvalidValue($name));
                }
                Ok(value)
            }
        }
    };
}
contract!(
    IntelCmd,
    SliceContractCommand,
    "chromaturm:intel/designate@0.1.0",
    "intel:v1:blind,spoof,extract,clear,lure,tap,scramble(id),policy,mesh,jammer(pos),power(pos,bool),link(id,faction)"
);
contract!(
    Incapacitated,
    SliceContractEvent,
    "chromaturm:intel/incapacitated@0.1.0",
    "incapacitated:v1:id,lethal,faction?"
);
