//! Tier 4 Slice-to-Slice Typed Event Contracts (Architecture Section 3).
//!
//! Instead of untyped string topics or modifying `core-sim` for cross-slice
//! interactions, a producer slice publishes a tiny WIT interface (for example
//! `wit/cyberware-api.wit`) and a matching Rust [`SliceContractEvent`] type.
//! Consumer slices subscribe via a compile-time [`ContractTopic`] carrying both
//! `interface_id` and `schema_hash`, and the Central Event Bus verifies
//! `schema_hash` at runtime before routing any batch.

use core::fmt;

use crate::bus::CoreEvent;
use crate::typed_key::{CodecError, fnv1a_64_str};

/// Compile-time typed subscription descriptor for a Tier 4 slice-to-slice interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContractTopic {
    /// Canonical WIT interface identifier (e.g. `"chromaturm:cyberware/events@0.1.0"`).
    pub interface_id: &'static str,
    /// Compile-time schema hash verifying wire layout compatibility across slices.
    pub schema_hash: u64,
}

impl ContractTopic {
    /// Constructs a `ContractTopic` with an explicit interface identifier and schema hash.
    pub const fn new(interface_id: &'static str, schema_hash: u64) -> Self {
        Self {
            interface_id,
            schema_hash,
        }
    }

    /// Constructs the compile-time `ContractTopic` for a strongly typed [`SliceContractEvent`].
    pub const fn of<E: SliceContractEvent>() -> Self {
        Self {
            interface_id: E::INTERFACE_ID,
            schema_hash: E::SCHEMA_HASH,
        }
    }

    /// Constructs the compile-time `ContractTopic` for a strongly typed [`SliceContractCommand`].
    pub const fn of_command<C: SliceContractCommand>() -> Self {
        Self {
            interface_id: C::INTERFACE_ID,
            schema_hash: C::SCHEMA_HASH,
        }
    }

    /// Returns `true` if `envelope` matches both `interface_id` and `schema_hash`.
    pub fn matches_envelope(&self, envelope: &ContractEventEnvelope) -> bool {
        self.interface_id == envelope.interface_id && self.schema_hash == envelope.schema_hash
    }

    /// Returns `true` if command `envelope` matches both `interface_id` and `schema_hash`.
    pub fn matches_command_envelope(&self, envelope: &ContractCommandEnvelope) -> bool {
        self.interface_id == envelope.interface_id && self.schema_hash == envelope.schema_hash
    }
}

/// Wire envelope routed by the Central Event Bus for Tier 4 cross-slice events.
///
/// Mirrors `record contract-event-envelope` in `wit/core-protocol.wit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractEventEnvelope {
    pub interface_id: String,
    pub schema_hash: u64,
    pub payload: Vec<u8>,
}

impl ContractEventEnvelope {
    pub fn new(interface_id: impl Into<String>, schema_hash: u64, payload: Vec<u8>) -> Self {
        Self {
            interface_id: interface_id.into(),
            schema_hash,
            payload,
        }
    }

    /// Verifies `interface_id` and `schema_hash`, then decodes into `E`.
    pub fn decode<E: SliceContractEvent>(&self) -> Result<E, ContractError> {
        E::from_envelope(self)
    }
}

/// Wire envelope routed by the Central Event Bus for Tier 4 typed slice commands
/// dispatched via [`crate::CoreCommand::DispatchContract`].
///
/// Mirrors `record contract-command-envelope` in `wit/core-protocol.wit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractCommandEnvelope {
    pub interface_id: String,
    pub schema_hash: u64,
    pub payload: Vec<u8>,
}

impl ContractCommandEnvelope {
    pub fn new(interface_id: impl Into<String>, schema_hash: u64, payload: Vec<u8>) -> Self {
        Self {
            interface_id: interface_id.into(),
            schema_hash,
            payload,
        }
    }

    /// Verifies `interface_id` and `schema_hash`, then decodes into `C`.
    pub fn decode<C: SliceContractCommand>(&self) -> Result<C, ContractError> {
        C::from_envelope(self)
    }
}

/// Error raised when routing or decoding a Tier 4 cross-slice contract event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContractError {
    /// Envelope belonged to a different WIT interface than expected.
    InterfaceMismatch { expected: String, found: String },
    /// Envelope carried an incompatible `schema_hash` for the same WIT interface.
    SchemaMismatch {
        interface_id: String,
        expected: u64,
        found: u64,
    },
    /// Binary payload failed to decode into the target contract event type.
    Codec(CodecError),
}

impl fmt::Display for ContractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InterfaceMismatch { expected, found } => {
                write!(
                    f,
                    "contract interface mismatch (expected '{expected}', found '{found}')"
                )
            }
            Self::SchemaMismatch {
                interface_id,
                expected,
                found,
            } => {
                write!(
                    f,
                    "contract schema hash mismatch for '{interface_id}' (expected 0x{expected:016x}, found 0x{found:016x})"
                )
            }
            Self::Codec(err) => write!(f, "contract codec error: {err}"),
        }
    }
}

impl std::error::Error for ContractError {}

/// Trait implemented by strongly typed Tier 4 slice-to-slice event contracts.
///
/// Producer slices publish events implementing this trait, and consumer slices
/// subscribe via [`ContractTopic::of::<E>()`] without modifying `core-sim`.
pub trait SliceContractEvent: Sized + fmt::Debug + Clone + PartialEq {
    /// Canonical WIT interface identifier (e.g. `"chromaturm:cyberware/events@0.1.0"`).
    const INTERFACE_ID: &'static str;

    /// Compile-time schema layout hash checked at runtime by the Central Event Bus.
    ///
    /// Defaults to FNV-1a of `INTERFACE_ID`; override with a layout-specific hash
    /// (e.g. `fnv1a_64_str("chromaturm:cyberware/events@0.1.0|...")`) to detect
    /// breaking wire layout changes within the same interface ID.
    const SCHEMA_HASH: u64 = fnv1a_64_str(Self::INTERFACE_ID);

    /// Encodes this typed contract event into canonical bytes for bus transport.
    fn encode_contract(&self) -> Vec<u8>;

    /// Decodes a typed contract event from canonical wire bytes.
    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError>;

    /// Returns the compile-time [`ContractTopic`] identifying this event contract.
    fn contract_topic() -> ContractTopic {
        ContractTopic::of::<Self>()
    }

    /// Wraps this event in a wire [`ContractEventEnvelope`] tagged with `INTERFACE_ID`
    /// and `SCHEMA_HASH`.
    fn to_envelope(&self) -> ContractEventEnvelope {
        ContractEventEnvelope {
            interface_id: Self::INTERFACE_ID.to_string(),
            schema_hash: Self::SCHEMA_HASH,
            payload: self.encode_contract(),
        }
    }

    /// Validates `interface_id` and `schema_hash`, then decodes the wire envelope.
    fn from_envelope(envelope: &ContractEventEnvelope) -> Result<Self, ContractError> {
        if envelope.interface_id != Self::INTERFACE_ID {
            return Err(ContractError::InterfaceMismatch {
                expected: Self::INTERFACE_ID.to_string(),
                found: envelope.interface_id.clone(),
            });
        }
        if envelope.schema_hash != Self::SCHEMA_HASH {
            return Err(ContractError::SchemaMismatch {
                interface_id: Self::INTERFACE_ID.to_string(),
                expected: Self::SCHEMA_HASH,
                found: envelope.schema_hash,
            });
        }
        Self::decode_contract(&envelope.payload).map_err(ContractError::Codec)
    }
}

/// Trait implemented by strongly typed Tier 4 slice command contracts
/// (e.g., `DesignateBuild`, `SetMoveTarget`, `ModifyNeedCmd`).
///
/// Shell UI or peer slices dispatch commands via [`crate::CoreCommand::DispatchContract`],
/// and target slices receive them via [`crate::Slice::handled_contract_commands`] with
/// strict runtime `schema_hash` verification.
pub trait SliceContractCommand: Sized + fmt::Debug + Clone + PartialEq {
    /// Canonical WIT interface identifier (e.g. `"chromaturm:voxel-build/commands@0.1.0"`).
    const INTERFACE_ID: &'static str;

    /// Compile-time schema layout hash checked at runtime by the Central Event Bus.
    const SCHEMA_HASH: u64 = fnv1a_64_str(Self::INTERFACE_ID);

    /// Encodes this typed contract command into canonical wire bytes.
    fn encode_contract(&self) -> Vec<u8>;

    /// Decodes a typed contract command from canonical wire bytes.
    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError>;

    /// Returns the compile-time [`ContractTopic`] identifying this command contract.
    fn contract_topic() -> ContractTopic {
        ContractTopic::of_command::<Self>()
    }

    /// Wraps this command in a wire [`ContractCommandEnvelope`] tagged with
    /// `INTERFACE_ID` and `SCHEMA_HASH`.
    fn to_envelope(&self) -> ContractCommandEnvelope {
        ContractCommandEnvelope {
            interface_id: Self::INTERFACE_ID.to_string(),
            schema_hash: Self::SCHEMA_HASH,
            payload: self.encode_contract(),
        }
    }

    /// Validates `interface_id` and `schema_hash`, then decodes the wire envelope.
    fn from_envelope(envelope: &ContractCommandEnvelope) -> Result<Self, ContractError> {
        if envelope.interface_id != Self::INTERFACE_ID {
            return Err(ContractError::InterfaceMismatch {
                expected: Self::INTERFACE_ID.to_string(),
                found: envelope.interface_id.clone(),
            });
        }
        if envelope.schema_hash != Self::SCHEMA_HASH {
            return Err(ContractError::SchemaMismatch {
                interface_id: Self::INTERFACE_ID.to_string(),
                expected: Self::SCHEMA_HASH,
                found: envelope.schema_hash,
            });
        }
        Self::decode_contract(&envelope.payload).map_err(ContractError::Codec)
    }
}

/// Extracts and decodes all Tier 4 contract events matching `E::INTERFACE_ID`
/// from a tick's `CoreEvent` batch.
pub fn decode_contract_events<E: SliceContractEvent>(
    events: &[CoreEvent],
) -> Vec<Result<E, ContractError>> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::Contract(envelope) if envelope.interface_id == E::INTERFACE_ID => {
                Some(E::from_envelope(envelope))
            }
            _ => None,
        })
        .collect()
}

/// Extracts and decodes all Tier 4 contract commands matching `C::INTERFACE_ID`
/// from a tick's `CoreEvent` batch.
pub fn decode_contract_commands<C: SliceContractCommand>(
    events: &[CoreEvent],
) -> Vec<Result<C, ContractError>> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::ContractCommand(envelope) if envelope.interface_id == C::INTERFACE_ID => {
                Some(C::from_envelope(envelope))
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::EntityId;

    #[derive(Debug, Clone, PartialEq)]
    struct ImplantShortCircuited {
        entity: EntityId,
        severity: u8,
    }

    impl SliceContractEvent for ImplantShortCircuited {
        const INTERFACE_ID: &'static str = "chromaturm:cyberware/events@0.1.0";
        const SCHEMA_HASH: u64 =
            fnv1a_64_str("chromaturm:cyberware/events@0.1.0|ImplantShortCircuited(u64,u8)");

        fn encode_contract(&self) -> Vec<u8> {
            let mut buf = Vec::with_capacity(9);
            buf.extend_from_slice(&self.entity.to_u64().to_le_bytes());
            buf.push(self.severity);
            buf
        }

        fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
            if bytes.len() < 9 {
                return Err(CodecError::UnexpectedEof);
            }
            if bytes.len() > 9 {
                return Err(CodecError::TrailingBytes);
            }
            let mut raw = [0u8; 8];
            raw.copy_from_slice(&bytes[..8]);
            Ok(Self {
                entity: EntityId::from_u64(u64::from_le_bytes(raw)),
                severity: bytes[8],
            })
        }
    }

    #[test]
    fn contract_event_roundtrip_and_schema_mismatch_rejection() {
        let ev = ImplantShortCircuited {
            entity: EntityId::new(7, 2),
            severity: 85,
        };
        let topic = ContractTopic::of::<ImplantShortCircuited>();
        let env = ev.to_envelope();
        assert!(topic.matches_envelope(&env));
        assert_eq!(env.decode::<ImplantShortCircuited>().unwrap(), ev);

        // Tampered schema_hash is cleanly rejected.
        let mut bad_schema = env.clone();
        bad_schema.schema_hash ^= 0x1;
        assert!(!topic.matches_envelope(&bad_schema));
        assert_eq!(
            bad_schema.decode::<ImplantShortCircuited>(),
            Err(ContractError::SchemaMismatch {
                interface_id: ImplantShortCircuited::INTERFACE_ID.to_string(),
                expected: ImplantShortCircuited::SCHEMA_HASH,
                found: bad_schema.schema_hash,
            })
        );

        // Wrong interface_id is cleanly rejected.
        let mut bad_iface = env;
        bad_iface.interface_id = "chromaturm:weather/events@0.1.0".to_string();
        assert!(matches!(
            bad_iface.decode::<ImplantShortCircuited>(),
            Err(ContractError::InterfaceMismatch { .. })
        ));
    }
}
