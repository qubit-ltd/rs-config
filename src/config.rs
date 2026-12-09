// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! # Configuration Manager
//!
//! Provides storage, retrieval, and management of configurations.

#![allow(private_bounds)]

/// Private persistence representations and bounded wire decoding helpers.
mod internal;

// Defines the builder while retaining access to private configuration fields.
mod config_builder;
use std::collections::BTreeMap;

pub use config_builder::ConfigBuilder;
use qubit_budget::MeasuredBudgetError;
use qubit_budget::json::JsonDecodeSession;
use qubit_budget::json::JsonEncodeSession;
use qubit_budget::json::JsonResource;
use qubit_json::decode::JsonDecodeError;
use qubit_json::decode::JsonDecodeErrorSource;
use qubit_json::decode::JsonDecoder;
use qubit_json::encode::JsonEncodeError;
use qubit_json::encode::JsonEncoder;
use qubit_utils::Transient;
use qubit_value::ValueWireEncodeError;
use qubit_value::ValueWireEncodePreflight;
use qubit_value::ValueWireRefV1;
use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;
use serde::Serializer;
use serde::de::Error as _;

use self::internal::ConfigSerdeRepr;
use self::internal::ConfigWire;
use self::internal::ConfigWireV1;
use self::internal::ConfigWireV1Ref;
use self::internal::JsonAdmittedConfigWireSeed;
use crate::ConfigError;
use crate::ConfigWireDecodeError;
use crate::ConfigWireEncodeError;
use crate::ConfigWireLimitKind;
use crate::ConfigWireLimits;
use crate::Property;
use crate::options::ReadPolicy;

// Property metadata and read-only accessors.
mod access;
// Mutating operations and final-value enforcement.
mod mutation;
// Typed and structured value reads.
mod read;
// Loading and merging external configuration sources.
mod source_loading;
// Serde-based structured serialization and deserialization.
mod structured_serde;
// Iteration and section traversal over visible properties.
mod traversal;

/// Configuration Manager
///
/// Manages a set of configuration properties with type-safe read/write
/// interfaces.
///
/// # Features
///
/// - Supports multiple data types
/// - Supports variable substitution (`${var_name}` format)
/// - Supports configuration merging
/// - Supports final value protection
/// - Thread-safe (when wrapped in `Arc<RwLock<Config>>`)
///
/// # Persistence
///
/// Serde serialization emits the stable V1 JSON persistence format with an
/// explicit `version` field and lexically ordered property keys.
/// Deserialization accepts both V1 and the unversioned top-level form emitted
/// before V1. Persistence includes configuration data and its existing
/// metadata, but not the runtime [`ReadPolicy`] used by direct reads. Both
/// ordinary Serde deserialization and the bounded JSON decoders restore
/// [`ReadPolicy::default`]; legacy `read_options` is accepted and ignored.
/// [`PartialEq`] also ignores this runtime policy, so equality after a
/// roundtrip does not imply identical read behavior. Restore a configuration's
/// direct-read policy with [`Config::set_default_read_policy`], or scope a
/// temporary policy with [`Config::read_with`].
///
/// # Examples
///
/// ```rust
/// use qubit_config::Config;
///
/// let mut config = Config::new();
///
/// // Set configuration values (type inference)
/// config.set("port", 8080).unwrap();                    // inferred as i32
/// config.set("host", "localhost").unwrap();
/// // &str is converted to String
/// config.set("debug", true).unwrap();                   // inferred as bool
/// config.set("timeout", 30.5).unwrap();                 // inferred as f64
/// config.set("code", 42u8).unwrap();                    // inferred as u8
///
/// // Set multiple values (type inference)
/// config.set("ports", vec![8080, 8081, 8082]).unwrap(); // inferred as i32
/// config.set("hosts", vec!["host1", "host2"]).unwrap();
/// // &str elements are converted
///
/// // Read configuration values (type inference)
/// let port: i32 = config.get("port").unwrap();
/// let host: String = config.get("host").unwrap();
/// let debug: bool = config.get("debug").unwrap();
/// let code: u8 = config.get("code").unwrap();
///
/// // Read configuration values (turbofish)
/// let port = config.get::<i32>("port").unwrap();
///
/// // Read configuration value or use default
/// let timeout: f64 = config.get_or("timeout", 30.0).unwrap();
/// ```
#[must_use = "use the returned value"]
#[derive(Debug, Clone)]
pub struct Config {
    /// Configuration description
    description: Option<String>,
    /// Configuration property mapping
    pub(crate) properties: BTreeMap<String, Property>,
    /// Runtime policy used by direct reads on this configuration.
    default_read_policy: Transient<ReadPolicy>,
}

impl PartialEq for Config {
    /// Compares only the persisted configuration data.
    ///
    /// # Parameters
    ///
    /// * `other` - Configuration whose persisted fields are compared.
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.description == other.description && self.properties == other.properties
    }
}

impl Serialize for Config {
    /// Serializes this configuration through the stable V1 persistence format.
    ///
    /// # Type Parameters
    ///
    /// * `S` - Serde serializer that receives the persisted representation.
    ///
    /// # Parameters
    ///
    /// * `self` - Configuration whose stable wire fields are serialized.
    /// * `serializer` - Destination serializer for the configuration.
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        ConfigWireV1Ref::from(self).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Config {
    /// Deserializes either the stable V1 format or the legacy unversioned form.
    ///
    /// This entry point applies [`ConfigWireLimits::default`] to decoded Serde
    /// structure, payload, properties, and property keys. A general
    /// deserializer does not expose its original bytes or lexical tokens, so
    /// this implementation cannot enforce the raw-input limit. Use
    /// [`Config::decode_json_slice`] for untrusted JSON bytes.
    ///
    /// # Type Parameters
    ///
    /// * `D` - Deserializer supplying the persisted configuration value.
    ///
    /// # Parameters
    ///
    /// * `deserializer` - Source of the V1 or legacy wire representation.
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        ConfigWire::deserialize(deserializer).and_then(|wire| {
            Self::try_from(wire).map_err(|error| D::Error::custom(crate::config_error::escape_diagnostic(&error)))
        })
    }
}

impl TryFrom<ConfigSerdeRepr> for Config {
    /// Error returned when the wire fields violate configuration invariants.
    type Error = String;

    /// Builds a configuration only when every map key matches its property.
    ///
    /// # Parameters
    ///
    /// * `value` - Deserialized wire representation to validate.
    ///
    /// # Returns
    ///
    /// A configuration whose property-name invariant is satisfied.
    ///
    /// # Errors
    ///
    /// Returns an error naming the first mismatched map key and property name.
    fn try_from(value: ConfigSerdeRepr) -> Result<Self, Self::Error> {
        let ConfigSerdeRepr {
            description,
            properties,
            read_options: _,
        } = value;
        Self::from_wire_parts(description, properties)
    }
}

impl TryFrom<ConfigWireV1> for Config {
    /// Error returned when the wire version or property names are invalid.
    type Error = String;

    /// Builds a configuration from the stable V1 persistence format.
    ///
    /// # Parameters
    ///
    /// * `value` - V1 wire value to validate and convert.
    ///
    /// # Errors
    ///
    /// Returns an error when the wire version is unsupported or a map key does
    /// not match its embedded property name.
    fn try_from(value: ConfigWireV1) -> Result<Self, Self::Error> {
        if value.version != 1 {
            return Err(format!("unsupported config wire version {}; expected 1", value.version,));
        }
        Self::from_wire_parts(value.description, value.properties.into_iter().collect())
    }
}

impl TryFrom<ConfigWire> for Config {
    /// Error returned when the selected wire representation is invalid.
    type Error = String;

    /// Builds a configuration from any accepted persisted representation.
    ///
    /// # Errors
    ///
    /// Returns the validation failure for the selected wire representation.
    ///
    /// # Parameters
    ///
    /// * `value` - Accepted V1 or legacy wire representation to convert.
    fn try_from(value: ConfigWire) -> Result<Self, Self::Error> {
        match value {
            ConfigWire::V1(value) => Self::try_from(value),
            ConfigWire::Legacy(value) => Self::try_from(value),
        }
    }
}

impl Config {
    /// Creates a new empty configuration.
    ///
    /// # Returns
    ///
    /// A configuration with no properties and the default direct-read policy.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use qubit_config::Config;
    ///
    /// let config = Config::new();
    /// assert!(config.is_empty());
    /// ```
    #[inline]
    pub fn new() -> Self {
        Self::builder().build()
    }

    /// Creates a builder initialized with an empty configuration.
    #[inline]
    pub fn builder() -> ConfigBuilder {
        ConfigBuilder::new()
    }

    /// Encodes this configuration as a V1 JSON wire document with the
    /// configuration crate's default JSON budget profile.
    ///
    /// Runtime read policy is not persisted; decoding restores
    /// [`ReadPolicy::default`]. See [`Config::set_default_read_policy`] and
    /// [`Config::read_with`] to restore or temporarily select a policy.
    ///
    /// # Returns
    ///
    /// The complete encoded JSON document.
    ///
    /// # Errors
    ///
    /// Returns a value-representation, resource-limit, or JSON serialization
    /// error. Ordinary [`serde::Serialize`] behavior is unchanged.
    pub fn encode_json_vec(&self) -> Result<Vec<u8>, ConfigWireEncodeError> {
        self.encode_json_vec_with_limits(ConfigWireLimits::default())
    }

    /// Encodes this configuration as a V1 JSON wire document under an
    /// explicit configuration profile.
    ///
    /// Generic JSON costs are charged by rs-budget while configuration
    /// property invariants remain local to this crate.
    ///
    /// # Parameters
    ///
    /// * `limits` - Shared and configuration-specific resource limits.
    ///
    /// # Returns
    ///
    /// The complete encoded JSON document.
    ///
    /// # Errors
    ///
    /// Returns a value-representation error, a shared budget error, a JSON
    /// serialization error, or a configuration-specific limit error.
    pub fn encode_json_vec_with_limits(&self, limits: ConfigWireLimits) -> Result<Vec<u8>, ConfigWireEncodeError> {
        self.check_config_limits_encode(limits)?;
        let mut preflight = ValueWireEncodePreflight::new_u64_limits(limits.json_encode());
        for property in self.properties.values() {
            preflight
                .check_container(property.value())
                .map_err(ValueWireEncodeError::from)?;
            let _ = ValueWireRefV1::try_from(property.value())?;
        }
        let session = JsonEncodeSession::from_limits(limits.json_encode());
        JsonEncoder::new(session)
            .to_vec(&ConfigWireV1Ref::from(self))
            .map_err(map_encode_json_error)
    }

    /// Decodes a complete configuration JSON wire document with the
    /// configuration crate's default JSON budget profile.
    ///
    /// The persisted document does not contain the runtime read policy, so the
    /// returned configuration uses [`ReadPolicy::default`]. Legacy
    /// `read_options` fields continue to be accepted and ignored. Equality
    /// with the original configuration compares persisted data only; use
    /// [`Config::set_default_read_policy`] or [`Config::read_with`] when the
    /// original read behavior must be restored.
    ///
    /// # Parameters
    ///
    /// * `input` - Complete untrusted configuration JSON document.
    ///
    /// # Returns
    ///
    /// The decoded configuration.
    ///
    /// # Errors
    ///
    /// Returns a [`ConfigWireDecodeError::Syntax`] when the JSON adapter
    /// rejects the document syntax, [`ConfigWireDecodeError::Adapter`] when
    /// the adapter cannot admit or read the input, or
    /// [`ConfigWireDecodeError::Budget`] or
    /// [`ConfigWireDecodeError::Quantity`] when shared JSON accounting fails.
    /// Configuration-specific resource ceilings produce
    /// [`ConfigWireDecodeError::LimitExceeded`] or
    /// [`ConfigWireDecodeError::LimitQuantity`]. A decoded value that violates
    /// the persisted wire shape produces
    /// [`ConfigWireDecodeError::Representation`], which provides a `path` JSON
    /// Pointer to a safe location (for example,
    /// `/properties/server.port/value`). A path may include a key from the
    /// input `properties` map before that key passes configuration-domain
    /// validation. Pointer segments escape `~` as `~0` and `/` as `~1`.
    /// Unknown field names and unsafe nested segments may be omitted, so a path
    /// may stop at the document root or a parent object. The `reason` is
    /// classified by
    /// [`crate::ConfigWireRepresentationErrorKind`] as `MissingField`,
    /// `InvalidType`, `UnknownField`, or `InvalidValue`. The rejected value
    /// and underlying Serde messages remain redacted. Wire fields that satisfy
    /// the shape but violate a
    /// configuration invariant produce
    /// [`ConfigWireDecodeError::InvalidConfig`].
    /// [`ConfigWireDecodeError::Json`] represents an adapter deserialization
    /// failure and carries the line and column supplied by the adapter; those
    /// coordinates do not locate a `Representation` error. Unlike ordinary
    /// [`Deserialize`],
    /// this API also admits the original JSON slice against its raw-input
    /// limit.
    pub fn decode_json_slice(input: &[u8]) -> Result<Self, ConfigWireDecodeError> {
        Self::decode_json_slice_with_limits(input, ConfigWireLimits::default())
    }

    /// Decodes a complete configuration JSON wire document with an explicit
    /// configuration profile.
    ///
    /// The persisted document does not contain the runtime read policy, so the
    /// returned configuration uses [`ReadPolicy::default`]. Legacy
    /// `read_options` fields continue to be accepted and ignored. Equality
    /// with the original configuration compares persisted data only; use
    /// [`Config::set_default_read_policy`] or [`Config::read_with`] when the
    /// original read behavior must be restored.
    ///
    /// # Parameters
    ///
    /// * `input` - Complete untrusted configuration JSON document.
    /// * `limits` - Shared and configuration-specific resource limits.
    ///
    /// # Returns
    ///
    /// The decoded configuration.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigWireDecodeError::Syntax`] for rejected JSON syntax,
    /// [`ConfigWireDecodeError::Adapter`] for an input-adapter failure, and
    /// [`ConfigWireDecodeError::Budget`] or [`ConfigWireDecodeError::Quantity`]
    /// for shared JSON accounting failures. Configuration-specific ceilings
    /// produce [`ConfigWireDecodeError::LimitExceeded`] or
    /// [`ConfigWireDecodeError::LimitQuantity`]. A value that violates the
    /// persisted wire shape produces [`ConfigWireDecodeError::Representation`]
    /// with a `path` JSON Pointer to a safe location, such as
    /// `/properties/server.port/value`. A path may include a key from the
    /// input `properties` map before that key passes configuration-domain
    /// validation. Pointer segments escape `~` as `~0` and `/` as `~1`.
    /// Unknown field names and unsafe nested segments may be omitted, so a path
    /// may stop at the document root or a parent object. The `reason` is
    /// classified by
    /// [`crate::ConfigWireRepresentationErrorKind`] as `MissingField`,
    /// `InvalidType`, `UnknownField`, or `InvalidValue`. The rejected value
    /// and underlying Serde messages remain redacted. Values with a valid wire
    /// shape that violate a configuration invariant produce
    /// [`ConfigWireDecodeError::InvalidConfig`].
    /// [`ConfigWireDecodeError::Json`] reports an adapter deserialization
    /// failure and carries the line and column supplied by the adapter. These
    /// coordinates do not locate `Representation` failures.
    pub fn decode_json_slice_with_limits(
        input: &[u8],
        limits: ConfigWireLimits,
    ) -> Result<Self, ConfigWireDecodeError> {
        let session = JsonDecodeSession::from_limits(limits.json_decode());
        let wire = JsonDecoder::new(session)
            .decode_unique_seed_utf8(JsonAdmittedConfigWireSeed::new(limits), input)
            .map_err(map_decode_json_error)??;
        let config = Self::try_from(wire).map_err(ConfigWireDecodeError::InvalidConfig)?;
        Ok(config)
    }

    /// Checks property count and key sizes against the encoding limits.
    ///
    /// # Parameters
    ///
    /// * `limits` - Configuration-specific ceilings for encoded properties.
    fn check_config_limits_encode(&self, limits: ConfigWireLimits) -> Result<(), ConfigWireEncodeError> {
        let property_count = u64::try_from(self.properties.len()).expect("property count must fit in u64");
        limits
            .properties_limit()
            .check(property_count)
            .map_err(|error| ConfigWireEncodeError::LimitExceeded {
                kind: ConfigWireLimitKind::Properties,
                value: error.exact_observed().expect("point failure carries an exact value"),
                maximum: error.maximum(),
            })?;
        for key in self.properties.keys() {
            let key_bytes = u64::try_from(key.len()).expect("property key length must fit in u64");
            limits.property_key_bytes_limit().check(key_bytes).map_err(|error| {
                ConfigWireEncodeError::LimitExceeded {
                    kind: ConfigWireLimitKind::PropertyKeyBytes,
                    value: error.exact_observed().expect("point failure carries an exact value"),
                    maximum: error.maximum(),
                }
            })?;
        }
        Ok(())
    }

    /// Builds a runtime configuration after validating shared wire fields.
    ///
    /// # Parameters
    ///
    /// * `description` - Optional persisted description to retain.
    /// * `properties` - Properties keyed by their persisted names.
    fn from_wire_parts(description: Option<String>, properties: BTreeMap<String, Property>) -> Result<Self, String> {
        if let Some((key, violation)) = properties
            .keys()
            .filter_map(|key| {
                crate::config_path::validate_config_key(key)
                    .err()
                    .map(|violation| (key, violation))
            })
            .min_by_key(|(key, _)| *key)
        {
            return Err(ConfigError::InvalidKey {
                key: key.clone(),
                violation,
            }
            .to_string());
        }
        if let Some((key, property)) = properties
            .iter()
            .filter(|(key, property)| key.as_str() != property.name())
            .min_by_key(|(key, _)| *key)
        {
            return Err(format!(
                "configuration map key '{key}' does not match property name '{}'",
                property.name(),
            ));
        }
        Ok(Self {
            description,
            properties,
            default_read_policy: Transient::new(ReadPolicy::default()),
        })
    }
}

impl Default for Config {
    /// Creates a new default configuration
    ///
    /// # Returns
    ///
    /// Returns a new configuration instance
    ///
    /// # Examples
    ///
    /// ```rust
    /// use qubit_config::Config;
    ///
    /// let config = Config::default();
    /// assert!(config.is_empty());
    /// ```
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

/// Maps a budget-aware JSON decode failure to the configuration wire error.
///
/// # Parameters
///
/// * `error` - JSON adapter failure carrying its source category and location.
fn map_decode_json_error(error: JsonDecodeError<JsonResource, u64>) -> ConfigWireDecodeError {
    let message = error.to_string();
    match error.into_source() {
        JsonDecodeErrorSource::Budget { source, .. } => match source {
            MeasuredBudgetError::Budget(error) => ConfigWireDecodeError::Budget(error),
            MeasuredBudgetError::Quantity { resource, source } => ConfigWireDecodeError::Quantity { resource, source },
        },
        JsonDecodeErrorSource::InvalidJson { syntax, .. } => ConfigWireDecodeError::Syntax(syntax),
        JsonDecodeErrorSource::Deserialize { line, column, .. } => ConfigWireDecodeError::Json {
            category: serde_json::error::Category::Data,
            line,
            column,
        },
        JsonDecodeErrorSource::EmptyInput { .. }
        | JsonDecodeErrorSource::InvalidUtf8 { .. }
        | JsonDecodeErrorSource::Read { .. }
        | JsonDecodeErrorSource::UnexpectedTopLevel { .. } => ConfigWireDecodeError::Adapter(message),
    }
}

/// Maps a budget-aware JSON encode failure to the configuration wire error.
///
/// # Parameters
///
/// * `error` - JSON adapter failure carrying its budget or serialization cause.
fn map_encode_json_error(error: JsonEncodeError<JsonResource, u64>) -> ConfigWireEncodeError {
    error.into()
}
