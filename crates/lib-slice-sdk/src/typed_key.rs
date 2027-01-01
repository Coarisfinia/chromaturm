//! Tier 3 Strictly Typed KV-Store primitives: `TypedKey<V>`, compile-time FNV-1a
//! `SchemaTyped` hashing, and the `TypedStore` trait.

use core::fmt;
use core::marker::PhantomData;

use crate::types::TypedKeyHeader;

const FNV_OFFSET_BASIS_64: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME_64: u64 = 0x0000_0100_0000_01b3;

/// Compile-time 64-bit FNV-1a hash over a byte slice.
pub const fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS_64;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(FNV_PRIME_64);
        i += 1;
    }
    hash
}

/// Compile-time 64-bit FNV-1a hash over a string slice.
pub const fn fnv1a_64_str(s: &str) -> u64 {
    fnv1a_64(s.as_bytes())
}

/// Combines two 64-bit hashes deterministically at compile time.
pub const fn fnv1a_64_pair(a: u64, b: u64) -> u64 {
    let bytes = [
        (a & 0xff) as u8,
        ((a >> 8) & 0xff) as u8,
        ((a >> 16) & 0xff) as u8,
        ((a >> 24) & 0xff) as u8,
        ((a >> 32) & 0xff) as u8,
        ((a >> 40) & 0xff) as u8,
        ((a >> 48) & 0xff) as u8,
        ((a >> 56) & 0xff) as u8,
        (b & 0xff) as u8,
        ((b >> 8) & 0xff) as u8,
        ((b >> 16) & 0xff) as u8,
        ((b >> 24) & 0xff) as u8,
        ((b >> 32) & 0xff) as u8,
        ((b >> 40) & 0xff) as u8,
        ((b >> 48) & 0xff) as u8,
        ((b >> 56) & 0xff) as u8,
    ];
    fnv1a_64(&bytes)
}

/// Error returned when decoding a `SchemaTyped` value from raw bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    UnexpectedEof,
    TrailingBytes,
    InvalidUtf8,
    InvalidValue(&'static str),
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof => write!(f, "unexpected end of buffer"),
            Self::TrailingBytes => write!(f, "unexpected trailing bytes"),
            Self::InvalidUtf8 => write!(f, "invalid UTF-8 string"),
            Self::InvalidValue(msg) => write!(f, "invalid value: {msg}"),
        }
    }
}

impl std::error::Error for CodecError {}

/// Error returned by [`TypedStore`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// The `schema_hash` on the key did not match the stored entry's `schema_hash`.
    SchemaMismatch { expected: u64, found: u64 },
    /// The key was not permitted for the requesting slice.
    PermissionDenied,
    /// Decoding the stored payload into `V` failed.
    Codec(CodecError),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SchemaMismatch { expected, found } => {
                write!(
                    f,
                    "typed-store schema hash mismatch (expected 0x{expected:016x}, found 0x{found:016x})"
                )
            }
            Self::PermissionDenied => write!(f, "typed-store permission denied"),
            Self::Codec(err) => write!(f, "typed-store codec error: {err}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// Trait implemented by any value stored in Chromaturm's Tier 3 [`TypedStore`].
///
/// Every implementor carries a compile-time `SCHEMA_HASH` derived from its
/// canonical type name and binary layout so type mismatches across the WASM
/// boundary are rejected immediately at runtime.
pub trait SchemaTyped: Sized {
    const SCHEMA_NAME: &'static str;
    const SCHEMA_HASH: u64 = fnv1a_64_str(Self::SCHEMA_NAME);

    fn encode(&self) -> Vec<u8>;
    fn decode(bytes: &[u8]) -> Result<Self, CodecError>;
}

/// Strongly typed key carrying its exact value type `V` at compile time and its
/// `schema_hash` across the WASM boundary at runtime.
#[derive(PartialEq, Eq, Hash)]
pub struct TypedKey<V> {
    pub namespace: &'static str,
    pub id: u64,
    pub schema_hash: u64,
    _marker: PhantomData<fn() -> V>,
}

impl<V> Clone for TypedKey<V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<V> Copy for TypedKey<V> {}

impl<V> fmt::Debug for TypedKey<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TypedKey")
            .field("namespace", &self.namespace)
            .field("id", &self.id)
            .field("schema_hash", &format_args!("0x{:016x}", self.schema_hash))
            .finish()
    }
}

impl<V: SchemaTyped> TypedKey<V> {
    /// Creates a compile-time typed key bound to `V::SCHEMA_HASH`.
    pub const fn new(namespace: &'static str, id: u64) -> Self {
        Self {
            namespace,
            id,
            schema_hash: V::SCHEMA_HASH,
            _marker: PhantomData,
        }
    }

    /// Converts this typed key into a WIT-compatible header.
    pub fn to_header(self) -> TypedKeyHeader {
        TypedKeyHeader::new(self.namespace, self.id, self.schema_hash)
    }
}

/// Converts a canonical slice ID (e.g. `"slice-acid-rain"`) to its Tier 3 store
/// namespace (e.g. `"slice_acid_rain"`).
pub fn canonical_slice_namespace(slice_id: &str) -> String {
    slice_id.replace('-', "_")
}

/// Dyn-compatible raw host boundary for Tier 3 [`TypedStore`] implementations.
///
/// Any type implementing `RawTypedStore` (including `dyn RawTypedStore`) automatically
/// implements [`TypedStore`].
pub trait RawTypedStore {
    /// Best-effort projections only. Each write still requires namespace and schema validation.
    fn publish_raw(&mut self, entries: Vec<(TypedKeyHeader, Vec<u8>)>) {
        for (key, value) in entries {
            let _ = self.set_raw(&key, value);
        }
    }

    /// Missing and incompatible projections both produce None, retaining input order.
    fn projections(&self, keys: &[TypedKeyHeader]) -> Vec<Option<Vec<u8>>> {
        keys.iter()
            .map(|k| self.get_raw(k).ok().flatten())
            .collect()
    }

    fn get_raw(&self, key: &TypedKeyHeader) -> Result<Option<Vec<u8>>, StoreError>;
    fn set_raw(&mut self, key: &TypedKeyHeader, value: Vec<u8>) -> Result<(), StoreError>;
    fn remove_raw(&mut self, key: &TypedKeyHeader) -> Result<bool, StoreError>;

    /// Migration API (namespace-owner only): reads `(schema_hash, raw_bytes)` for
    /// `(namespace, id)` regardless of `schema_hash`, allowing a slice to migrate
    /// v1 entries into v2 without failing with [`StoreError::SchemaMismatch`].
    ///
    /// Calling this on a foreign namespace returns [`StoreError::PermissionDenied`].
    fn get_raw_any_schema(
        &self,
        namespace: &str,
        id: u64,
    ) -> Result<Option<(u64, Vec<u8>)>, StoreError>;

    /// Migration API (namespace-owner only): deletes `(namespace, id)` regardless of
    /// its stored `schema_hash`, allowing a slice to replace a v1 schema entry with v2.
    ///
    /// Calling this on a foreign namespace returns [`StoreError::PermissionDenied`].
    fn remove_any_schema(&mut self, namespace: &str, id: u64) -> Result<bool, StoreError>;
}

/// Tier 3 strictly typed key-value store interface.
///
/// Reading or writing the wrong Rust type for an existing `(namespace, id)`
/// fails immediately with [`StoreError::SchemaMismatch`].
pub trait TypedStore: RawTypedStore {
    fn read_projections<V: SchemaTyped>(
        &self,
        keys: impl Iterator<Item = TypedKey<V>>,
    ) -> Vec<Option<V>> {
        let keys: Vec<_> = keys.map(TypedKey::to_header).collect();
        self.projections(&keys)
            .into_iter()
            .map(|bytes| V::decode(&bytes?).ok())
            .collect()
    }

    fn get<V: SchemaTyped>(&self, key: TypedKey<V>) -> Result<Option<V>, StoreError> {
        let header = key.to_header();
        match self.get_raw(&header)? {
            Some(bytes) => V::decode(&bytes).map(Some).map_err(StoreError::Codec),
            None => Ok(None),
        }
    }

    fn set<V: SchemaTyped>(&mut self, key: TypedKey<V>, value: &V) -> Result<(), StoreError> {
        let header = key.to_header();
        self.set_raw(&header, value.encode())
    }

    fn remove<V: SchemaTyped>(&mut self, key: TypedKey<V>) -> Result<bool, StoreError> {
        let header = key.to_header();
        self.remove_raw(&header)
    }

    /// Migrates an entry owned by `namespace` at `id` from schema `V1` to schema `V2`.
    ///
    /// - Returns `Ok(true)` if a `V1` entry was found, decoded, upgraded, and rewritten as `V2`.
    /// - Returns `Ok(false)` if no entry exists or if it is already stored under `V2::SCHEMA_HASH`.
    /// - Returns `Err(StoreError::PermissionDenied)` if the caller does not own `namespace`.
    /// - Returns `Err(StoreError::SchemaMismatch)` if the entry has an unexpected third schema.
    fn migrate<V1: SchemaTyped, V2: SchemaTyped, F>(
        &mut self,
        namespace: &'static str,
        id: u64,
        upgrade: F,
    ) -> Result<bool, StoreError>
    where
        F: FnOnce(V1) -> V2,
    {
        let Some((found_hash, bytes)) = self.get_raw_any_schema(namespace, id)? else {
            return Ok(false);
        };
        if found_hash == V2::SCHEMA_HASH {
            return Ok(false);
        }
        if found_hash != V1::SCHEMA_HASH {
            return Err(StoreError::SchemaMismatch {
                expected: V1::SCHEMA_HASH,
                found: found_hash,
            });
        }
        let old_val = V1::decode(&bytes).map_err(StoreError::Codec)?;
        let new_val = upgrade(old_val);
        self.remove_any_schema(namespace, id)?;
        self.set(TypedKey::<V2>::new(namespace, id), &new_val)?;
        Ok(true)
    }
}

impl<T: RawTypedStore + ?Sized> TypedStore for T {}

/// Helper macro to declare a compile-time `TypedKey<V>` constant.
#[macro_export]
macro_rules! define_typed_key {
    ($vis:vis const $name:ident : $ty:ty = ($ns:expr, $id:expr);) => {
        $vis const $name: $crate::TypedKey<$ty> = $crate::TypedKey::<$ty>::new($ns, $id);
    };
}

// --- Built-in SchemaTyped implementations for common primitives ---

impl SchemaTyped for bool {
    const SCHEMA_NAME: &'static str = "chromaturm:prim/bool:v1";

    fn encode(&self) -> Vec<u8> {
        vec![u8::from(*self)]
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        match bytes {
            [0] => Ok(false),
            [1] => Ok(true),
            [] => Err(CodecError::UnexpectedEof),
            [_] => Err(CodecError::InvalidValue("bool must be 0 or 1")),
            _ => Err(CodecError::TrailingBytes),
        }
    }
}

macro_rules! impl_int_schema_typed {
    ($ty:ty, $name:expr, $len:expr) => {
        impl SchemaTyped for $ty {
            const SCHEMA_NAME: &'static str = $name;

            fn encode(&self) -> Vec<u8> {
                self.to_le_bytes().to_vec()
            }

            fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
                if bytes.len() < $len {
                    return Err(CodecError::UnexpectedEof);
                }
                if bytes.len() > $len {
                    return Err(CodecError::TrailingBytes);
                }
                let mut arr = [0u8; $len];
                arr.copy_from_slice(bytes);
                Ok(Self::from_le_bytes(arr))
            }
        }
    };
}

impl_int_schema_typed!(i32, "chromaturm:prim/i32:v1", 4);
impl_int_schema_typed!(u32, "chromaturm:prim/u32:v1", 4);
impl_int_schema_typed!(i64, "chromaturm:prim/i64:v1", 8);
impl_int_schema_typed!(u64, "chromaturm:prim/u64:v1", 8);
impl_int_schema_typed!(f32, "chromaturm:prim/f32:v1", 4);
impl_int_schema_typed!(f64, "chromaturm:prim/f64:v1", 8);

impl SchemaTyped for String {
    const SCHEMA_NAME: &'static str = "chromaturm:prim/string:v1";

    fn encode(&self) -> Vec<u8> {
        self.as_bytes().to_vec()
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        String::from_utf8(bytes.to_vec()).map_err(|_| CodecError::InvalidUtf8)
    }
}

impl SchemaTyped for lib_render_desc::PawnRigSnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:render_desc/pawn_rig_snapshot:v1";

    fn encode(&self) -> Vec<u8> {
        self.encode_bytes()
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        Self::decode_bytes(bytes).map_err(CodecError::InvalidValue)
    }
}

/// Returns the canonical Tier 3 [`TypedKey`] storing `entity`'s projected [`lib_render_desc::PawnRigSnapshot`].
pub const fn entity_pawn_rig_key(
    entity: crate::EntityId,
) -> TypedKey<lib_render_desc::PawnRigSnapshot> {
    TypedKey::new(
        lib_render_desc::PAWN_RIG_NAMESPACE,
        fnv1a_64_pair(lib_render_desc::PAWN_RIG_KEY_SALT, entity.to_u64()),
    )
}

impl SchemaTyped for Vec<u8> {
    const SCHEMA_NAME: &'static str = "chromaturm:prim/bytes:v1";

    fn encode(&self) -> Vec<u8> {
        self.clone()
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        Ok(bytes.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_hashes_are_distinct_and_deterministic() {
        assert_ne!(u32::SCHEMA_HASH, i32::SCHEMA_HASH);
        assert_ne!(u64::SCHEMA_HASH, f64::SCHEMA_HASH);
        assert_ne!(String::SCHEMA_HASH, Vec::<u8>::SCHEMA_HASH);
        assert_eq!(fnv1a_64_str("chromaturm:prim/u32:v1"), u32::SCHEMA_HASH);
    }

    #[test]
    fn primitive_roundtrips() {
        let v = 42.5_f32;
        assert_eq!(f32::decode(&v.encode()).unwrap(), v);

        let s = "neo-kyoto".to_string();
        assert_eq!(String::decode(&s.encode()).unwrap(), s);

        assert!(bool::decode(&true.encode()).unwrap());
        assert_eq!(
            bool::decode(&[2]),
            Err(CodecError::InvalidValue("bool must be 0 or 1"))
        );
    }

    #[test]
    fn define_typed_key_macro_works() {
        define_typed_key!(
            const TEST_KEY: u64 = ("slice_needs", 7);
        );
        assert_eq!(TEST_KEY.namespace, "slice_needs");
        assert_eq!(TEST_KEY.id, 7);
        assert_eq!(TEST_KEY.schema_hash, u64::SCHEMA_HASH);
    }
}
