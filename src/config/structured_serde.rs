// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Structured configuration deserialization façade.

use serde::de::DeserializeOwned;

use super::Config;
use crate::ConfigDeserializeOptions;
use crate::ConfigResult;
use crate::ConfigSerdeExt;

impl Config {
    /// Reads an exact property or subtree into an owned Serde target.
    ///
    /// An empty prefix selects the entire config. Dotted child keys become
    /// nested objects; an exact property coexisting with descendants conflicts.
    /// Typed scalar requests convert the original source, while deserialize_any
    /// uses natural JSON categories, including text for wide integers.
    ///
    /// This operation does not interpolate and rejects fields observable
    /// when Serde requests an ignored value from the source deserializer. It
    /// is not complete schema validation: flatten structs, untagged enums,
    /// and custom `Deserialize` implementations can buffer fields before
    /// this callback. For a closed target, use
    /// `#[serde(deny_unknown_fields)]` on an ordinary struct and on each struct
    /// payload of an untagged enum. Serde rejection is returned as a sanitized
    /// deserialization error, not necessarily `UnknownProperties` with paths.
    /// That attribute cannot be combined with `flatten`; use a closed nested
    /// struct or validate the keys against the application's schema before
    /// deserializing. Use [`Self::deserialize_with`] for explicit alternatives.
    /// Rich Rust targets must request a supported Serde shape; universal round
    /// trips are not promised.
    /// With the crate's `time` feature, native getters read `time::Date`,
    /// `time::Time`, `time::PrimitiveDateTime`, and `time::UtcDateTime`
    /// directly. Their default `time` Serde implementations request tuples of
    /// 2, 4, 6, and 6 elements respectively (unless that dependency is
    /// separately built with `serde-human-readable`). This reader projects
    /// temporal scalars as canonical strings, so directly deserializing one of
    /// these types reports a shape error. For business-struct fields, use an
    /// explicit Serde field adapter that deserializes `String` and parses the
    /// canonical date, time, datetime, or RFC 3339 instant text. This keeps the
    /// native `get` and `get_optional` getter behavior available.
    /// Targets requesting Serde's bytes or byte-buffer methods use the
    /// configured conversion to `String`, then receive its UTF-8 bytes.
    /// Ordinary `Vec<u8>` instead requests a numeric sequence; no Base64 or
    /// hexadecimal decoding is implied.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Owned target type that implements [`DeserializeOwned`].
    ///
    /// # Parameters
    ///
    /// * `prefix` - Exact configuration key or subtree prefix to deserialize.
    ///
    /// # Returns
    ///
    /// The owned target value produced from the selected property or subtree.
    ///
    /// # Errors
    ///
    /// Returns structured lookup, conversion, budget, conflict, unknown-field,
    /// or sanitized Serde errors with root-relative paths.
    pub fn deserialize<T: DeserializeOwned>(&self, prefix: impl AsRef<str>) -> ConfigResult<T> {
        ConfigSerdeExt::deserialize(self, prefix)
    }

    /// Reads an exact property or subtree with explicit per-read options.
    ///
    /// Interpolation visits actual String leaves once using scope, root, then
    /// permitted environment fallback. Ignored fields still undergo admission.
    /// For dotted child keys, the selected subtree is the lookup scope. For an
    /// exact structured property such as a JSON object, lookup uses this
    /// reader's scope; JSON member names do not become configuration keys.
    /// `UnknownFieldPolicy::Reject` is limited to unknown fields observable by
    /// ignored-value requests received by the source deserializer; it cannot
    /// see every field buffered by flatten structs, untagged enums, or custom
    /// `Deserialize` code.
    /// Conversion policy and limits remain those of this config's ReadPolicy.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Owned target type that implements [`DeserializeOwned`].
    ///
    /// # Parameters
    ///
    /// * `prefix` - Exact configuration key or subtree prefix to deserialize.
    /// * `options` - Per-read interpolation and unknown-field options.
    ///
    /// # Returns
    ///
    /// The owned target value produced from the selected property or subtree.
    ///
    /// # Errors
    ///
    /// Returns structured lookup, interpolation, conversion, budget, conflict,
    /// unknown-field, or sanitized Serde errors with root-relative paths.
    pub fn deserialize_with<T: DeserializeOwned>(
        &self,
        prefix: impl AsRef<str>,
        options: ConfigDeserializeOptions,
    ) -> ConfigResult<T> {
        ConfigSerdeExt::deserialize_with(self, prefix, options)
    }
}
