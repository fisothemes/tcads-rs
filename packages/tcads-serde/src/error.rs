use crate::Integer;
use std::fmt;
use tcads_core::ads::{AdsSymbolInfoError, AdsTypeInfoError};

#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    #[error("Type mismatch: expected {expected}")]
    TypeMismatch { expected: String },
    /// The Rust type has `expected` fields or elements, but the PLC has `got`.
    #[error(
        "Shape mismatch: Rust struct expected {expected} fields, but PLC type has {got} fields"
    )]
    ShapeMismatch { expected: usize, got: usize },
    #[error("Size mismatch: data buffer has {got} bytes, but PLC type requires {expected} bytes")]
    SizeMismatch { expected: usize, got: usize },
    #[error("Type not found in provider: {0}")]
    TypeNotFound(String),
    #[error("Invalid byte length for type. Got {0} bytes.")]
    InvalidByteLength(usize),
    #[error("Unsupported ADS type: {0:?}")]
    UnsupportedType(tcads_core::ads::AdsTypeId),
    #[error("Enum discriminant {0} not found in type {1}")]
    UnknownEnumDiscriminant(Integer, String),
    #[error("Enum variant '{0}' not found in type {1}")]
    UnknownEnumVariant(String, String),
    #[error("Field '{0}' not found in type {1}")]
    UnknownField(String, String),
    /// A map has to name every field, because the missing ones would be overwritten with zeros. A
    /// union only needs one.
    #[error("Field '{0}' of type {1} is missing in the value")]
    MissingField(String, String),
    #[error(
        "Cannot serialize `None`: PLC memory has no null representation, so `Option::None` \
         would be indistinguishable from a real zero value of type {0} on read-back"
    )]
    NoneNotRepresentable(String),
    #[error("Value too large for field: {value} bytes does not fit in {expected} bytes")]
    ValueTooLarge { expected: usize, value: usize },
    /// A `STRING` only has the characters of Windows-1252.
    #[error("A STRING can't hold the character '{0}', use a WSTRING instead")]
    UnsupportedCharacter(char),
    /// The PLC can cause this by cutting a text in the middle of a character. Read the bytes instead
    /// if you want to keep the part before it.
    #[error("A STRING is not valid UTF-8: {0}")]
    InvalidUtf8(#[from] std::str::Utf8Error),
    #[error("RPC call inputs/outputs must be a plain tuple (or `()` for none), got {got}")]
    InvalidRpcShape { got: String },
    #[error("I/O or encoding error: {0}")]
    Custom(String),
    #[error(transparent)]
    TypeInfo(#[from] AdsTypeInfoError),
    #[error(transparent)]
    SymbolInfo(#[from] AdsSymbolInfoError),
    #[error("Cannot losslessly convert {from} to {to}")]
    LossyConversion { from: String, to: &'static str },
}

pub type Result<T> = std::result::Result<T, Error>;

impl serde::de::Error for Error {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Error::Custom(msg.to_string())
    }
}

impl serde::ser::Error for Error {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Error::Custom(msg.to_string())
    }
}
