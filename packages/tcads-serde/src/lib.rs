#![doc = include_str!("../README.md")]

/// The deserialization engine. Maps raw PLC bytes into native Rust types.
pub mod de;

/// Error types specific to memory-mapping, padding, and dynamic type resolution.
pub mod error;

/// Resolves IEC 61131-3 `ALIAS` types recursively down to their base memory footprints.
pub mod resolvers;

/// The serialization engine. Packs native Rust types perfectly into TwinCAT memory layouts.
pub mod ser;

/// A ready-to-use, in-memory implementation of the `TypeProvider` trait.
pub mod type_cache;

/// Defines the `TypeProvider` trait required to synchronously supply PLC metadata during a parse.
pub mod type_provider;

/// Memory boundary checks and type validation to guarantee safe slicing and prevent out-of-bounds panics.
pub mod validators;

/// Dynamic typing and high-precision numeric enums for parsing unknown PLC memory layouts.
pub mod value;

pub use de::{from_bytes, from_bytes_with, from_rpc_field, from_rpc_fields};
pub use error::{Error, Result};
pub use ser::{rpc_numbers, to_bytes, to_bytes_with, to_rpc_field, to_rpc_fields, to_vec};
pub use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
pub use tcads_core as core;
pub use type_cache::AdsTypeCache;
pub use type_provider::TypeProvider;
pub use value::{Float, Integer, Number, SignedInteger, UnsignedInteger, Value};
