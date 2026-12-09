// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================

#![allow(private_bounds)]

use std::cell::RefCell;

/// Private sealing implementation for supported reader types.
mod internal;

use qubit_datatype::DataConversionTarget;
use qubit_value::IntoValueDefault;
use qubit_value::StrictValueRead;

use crate::Config;
use crate::ConfigError;
use crate::ConfigNames;
use crate::ConfigResult;
use crate::Property;
use crate::config_path::ensure_config_key;
use crate::config_path::ensure_config_path;
use crate::config_section::ConfigSection;
use crate::conversion::FromConfig;
use crate::helpers::is_effectively_missing;
use crate::helpers::is_effectively_missing_with_context;
use crate::helpers::parse_property_from_reader;
use crate::helpers::with_property_read_context;
use crate::options::ReadPolicy;
use crate::utils::InterpolationSession;

/// Read-only configuration interface.
///
/// This trait allows consumers to read configuration values without requiring
/// ownership of a [`crate::Config`]. Both [`crate::Config`] and
/// [`crate::ConfigSection`] implement it.
///
/// The trait is sealed because its default methods rely on invariants shared by
/// [`Config`] and [`ConfigSection`]. Consumers can use it as a generic bound
/// but cannot provide third-party implementations.
///
/// # Examples
///
/// Generic consumers can read either a complete configuration or a section:
///
/// ```rust
/// use qubit_config::{Config, ConfigReader, ConfigResult};
///
/// fn read_endpoint(reader: &impl ConfigReader) -> ConfigResult<(String, u16)> {
///     Ok((reader.get("host")?, reader.get("port")?))
/// }
///
/// let mut config = Config::new();
/// config.set("host", "localhost")?;
/// config.set("port", 8080_u16)?;
///
/// assert_eq!(read_endpoint(&config)?, ("localhost".to_string(), 8080));
/// # Ok::<(), qubit_config::ConfigError>(())
/// ```
pub trait ConfigReader: internal::Sealed {
    /// Returns a reference to the raw [`Property`] for `name`, if present.
    ///
    /// For a [`ConfigSection`], `name` is resolved relative to the view
    /// prefix (same rules as [`Self::get`]).
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration key relative to the current reader.
    ///
    /// # Returns
    ///
    /// The matching property, or `None` when the key is absent.
    ///
    /// # Errors
    ///
    /// Returns an error when `name` is not a valid key in the reader's scope.
    fn get_property(&self, name: impl AsRef<str>) -> ConfigResult<Option<&Property>>;

    /// Number of configuration entries visible to this reader (all keys for
    /// [`crate::Config`]; relative keys only for a [`ConfigSection`]).
    ///
    /// # Returns
    ///
    /// The number of visible entries.
    #[must_use = "use the returned value"]
    fn len(&self) -> usize;

    /// Returns `true` when [`Self::len`] is zero.
    ///
    /// # Returns
    ///
    /// `true` when this reader has no visible entries.
    #[must_use = "use the returned value"]
    fn is_empty(&self) -> bool;

    /// All keys visible to this reader (relative keys for a section).
    ///
    /// # Returns
    ///
    /// Owned visible keys in reader order.
    #[must_use = "use the returned value"]
    fn keys(&self) -> Vec<String>;

    /// Returns whether a property exists for the given key.
    ///
    /// # Parameters
    ///
    /// * `name` - Full configuration key (for [`crate::ConfigSection`],
    ///   relative keys are resolved against the view prefix).
    ///
    /// # Returns
    ///
    /// `true` if the key is present.
    fn contains(&self, name: impl AsRef<str>) -> ConfigResult<bool>;

    /// Converts the selected property to `T` without interpolating strings.
    /// Scalar targets use the first value; collection targets consume the
    /// collection according to their [`FromConfig`] implementation. A
    /// concrete empty collection remains present. Built-in collection
    /// conversions keep missing elements non-defaultable, while a custom
    /// conversion may return a defaultable `ValueMissing`; this required
    /// single-key method returns that original error.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type parsed by [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration key.
    ///
    /// # Returns
    ///
    /// The converted value on success, or a [`crate::ConfigError`] if the key
    /// is absent, effectively missing, or not convertible.
    ///
    /// # Errors
    ///
    /// Returns a missing-property, invalid-key, or conversion error. Use
    /// [`Self::get_interpolated`] to resolve string placeholders explicitly.
    fn get<T>(&self, name: impl AsRef<str>) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        let name = name.as_ref();
        let property = match self.get_property(name)? {
            Some(property) => property,
            None => {
                return Err(ConfigError::PropertyNotFound(self.resolve_key(name)?));
            }
        };
        let resolved = property.name();
        if !property.is_unset() && is_effectively_missing(property, self.read_policy()) {
            return Err(ConfigError::PropertyHasNoValue(resolved.to_owned()));
        }
        parse_property_from_reader(self, resolved, property, self.read_policy())
    }

    /// Converts the selected property to `T`. Scalar targets use the first
    /// value; collection targets consume the collection according to their
    /// [`FromConfig`] implementation. Before conversion, the reader checks
    /// scalar string missingness using interpolated text and the active read
    /// policy. The converter receives the original [`Property`] and a
    /// [`ConfigParseContext`](crate::conversion::ConfigParseContext). Built-in
    /// conversions interpolate only the string value or collection items they
    /// read; custom conversions can expand text with
    /// [`ConfigParseContext::substitute_string`](crate::conversion::ConfigParseContext::substitute_string).
    ///
    /// String-backed values resolve `${...}` placeholders through this reader,
    /// then the root configuration, and, when enabled by
    /// [`crate::options::ReadPolicy`], the process environment.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type parsed from the selected property using
    ///   [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration key.
    ///
    /// # Returns
    ///
    /// The interpolated and converted value.
    ///
    /// # Errors
    ///
    /// Returns missing-value, interpolation, resource-limit, or conversion
    /// errors with key context. The scalar missingness check happens before
    /// [`FromConfig`] runs and uses interpolated text.
    fn get_interpolated<T>(&self, name: impl AsRef<str>) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        let name = name.as_ref();
        let property = match self.get_property(name)? {
            Some(property) => property,
            None => {
                return Err(ConfigError::PropertyNotFound(self.resolve_key(name)?));
            }
        };
        let resolved = property.name();
        let session = RefCell::new(InterpolationSession::new(self.read_policy()));
        with_property_read_context(
            self,
            resolved,
            property,
            self.read_policy(),
            true,
            &session,
            |context| {
                if !property.is_unset() && is_effectively_missing_with_context(property, context)? {
                    return Err(ConfigError::PropertyHasNoValue(resolved.to_owned()));
                }
                T::from_config(property, context)
            },
        )
    }

    /// Reads the first stored value for `name` without cross-type conversion.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Exact target type; requires `T` to implement strict reads from
    ///   both scalar and collection storage.
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration key.
    ///
    /// # Returns
    ///
    /// The exact stored value on success, or a [`crate::ConfigError`] if the
    /// key is absent, unset, or has a different stored type.
    ///
    /// # Errors
    ///
    /// Returns a missing-property, invalid-key, unset-value, or type-mismatch
    /// error.
    fn get_strict<T>(&self, name: impl AsRef<str>) -> ConfigResult<T>
    where
        T: StrictValueRead;

    /// Reads all stored values for `name` and converts each element to `T`.
    /// The result is a `Vec<T>`, where `T` is the element type.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Element type supported by the shared conversion layer.
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration key.
    ///
    /// # Returns
    ///
    /// A `Vec<T>` on success, or a [`crate::ConfigError`] on failure.
    ///
    /// # Errors
    ///
    /// Returns a missing-property, invalid-key, or conversion error.
    fn get_list<T>(&self, name: impl AsRef<str>) -> ConfigResult<Vec<T>>
    where
        T: DataConversionTarget,
    {
        self.get::<Vec<T>>(name)
    }

    /// Reads all stored values for `name` without cross-type conversion.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Exact element type supported by both value shapes.
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration key.
    ///
    /// # Returns
    ///
    /// A vector of exact stored values on success, or a
    /// [`crate::ConfigError`] on failure.
    ///
    /// # Errors
    ///
    /// Returns a missing-property, invalid-key, or stored-type mismatch error.
    fn get_list_strict<T>(&self, name: impl AsRef<str>) -> ConfigResult<Vec<T>>
    where
        T: StrictValueRead;

    /// Gets a value or `default` if the key is absent or effectively missing.
    ///
    /// A defaultable `ValueMissing` from a custom conversion is treated as
    /// missing. Other conversion errors are returned instead of being hidden
    /// by the default.
    /// # Type Parameters
    ///
    /// * `T` - Type converted from the selected configuration property.
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration key relative to the current reader.
    /// * `default` - Fallback value used when the primary value is unavailable.
    ///
    /// # Returns
    ///
    /// The converted property value, or `default` when the property is
    /// absent or effectively missing.
    ///
    /// # Errors
    ///
    /// Returns a key or non-defaultable conversion error. A defaultable
    /// `ValueMissing` uses `default`.
    #[inline]
    fn get_or<T>(&self, name: impl AsRef<str>, default: impl IntoValueDefault<T>) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        self.get_optional(name)
            .map(|value| value.unwrap_or_else(|| default.into_value_default()))
    }

    /// Gets an interpolated value or `default` when the key is missing.
    ///
    /// The typed default is returned directly and is never interpolated.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Type converted from the configured property or returned as the
    ///   typed default.
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration key.
    /// * `default` - Fallback used only for an absent or effectively missing
    ///   value.
    ///
    /// # Returns
    ///
    /// The interpolated value or the supplied default.
    ///
    /// # Errors
    ///
    /// A defaultable `ValueMissing` from conversion uses `default`. Returns
    /// interpolation and other conversion errors instead of hiding them.
    #[inline]
    fn get_interpolated_or<T>(&self, name: impl AsRef<str>, default: impl IntoValueDefault<T>) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        self.get_optional_interpolated(name)
            .map(|value| value.unwrap_or_else(|| default.into_value_default()))
    }

    /// Gets an optional value with the same semantics as
    /// [`crate::Config::get_optional`].
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type parsed by [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration key (relative for a section).
    ///
    /// # Returns
    ///
    /// `Ok(Some(v))`, `Ok(None)` when absent or effectively missing under the
    /// active read policy, or `Err` on conversion failure. A custom
    /// conversion's defaultable `ValueMissing` is treated as missing. Concrete
    /// empty collections are present values; blank strings are missing only
    /// when the policy says so.
    ///
    /// # Errors
    ///
    /// Returns key or conversion errors for a present property, except that a
    /// defaultable `ValueMissing` from conversion is treated as missing.
    fn get_optional<T>(&self, name: impl AsRef<str>) -> ConfigResult<Option<T>>
    where
        T: FromConfig,
    {
        let name = name.as_ref();
        match self.get_property(name)? {
            None => Ok(None),
            Some(property) => {
                let resolved = property.name();
                if is_effectively_missing(property, self.read_policy()) {
                    Ok(None)
                } else {
                    internal::optional_converted_value(parse_property_from_reader(
                        self,
                        resolved,
                        property,
                        self.read_policy(),
                    ))
                }
            }
        }
    }

    /// Gets an optional value after interpolating string-backed values.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type parsed by [`FromConfig`] after interpolation.
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration key.
    ///
    /// # Returns
    ///
    /// `Ok(Some(value))` for a configured value, `Ok(None)` when absent or
    /// effectively missing after interpolation or a defaultable conversion
    /// `ValueMissing`, or `Err` on other failures. For a present property,
    /// scalar string missingness is checked against interpolated text before
    /// conversion. [`FromConfig`] receives the original [`Property`] and
    /// [`ConfigParseContext`](crate::conversion::ConfigParseContext); built-in
    /// conversions interpolate only the string value or collection items they
    /// read. Custom conversions can use
    /// [`ConfigParseContext::substitute_string`](crate::conversion::ConfigParseContext::substitute_string)
    /// to expand text. For a section, placeholders use the section first and
    /// the root configuration as fallback.
    ///
    /// # Errors
    ///
    /// Returns interpolation, resource-limit, or non-defaultable conversion
    /// errors with key context.
    fn get_optional_interpolated<T>(&self, name: impl AsRef<str>) -> ConfigResult<Option<T>>
    where
        T: FromConfig,
    {
        let name = name.as_ref();
        match self.get_property(name)? {
            None => Ok(None),
            Some(property) => {
                let resolved = property.name();
                let session = RefCell::new(InterpolationSession::new(self.read_policy()));
                with_property_read_context(
                    self,
                    resolved,
                    property,
                    self.read_policy(),
                    true,
                    &session,
                    |context| {
                        if is_effectively_missing_with_context(property, context)? {
                            Ok(None)
                        } else {
                            internal::optional_converted_value(T::from_config(property, context))
                        }
                    },
                )
            }
        }
    }

    /// Gets the read policy active for this reader.
    ///
    /// # Returns
    ///
    /// The policy inherited by ordinary reads.
    #[must_use = "use the returned read policy"]
    fn read_policy(&self) -> &ReadPolicy;

    /// Creates a borrowed reader view using `policy` for typed reads.
    ///
    /// # Parameters
    ///
    /// * `policy` - Read policy borrowed by the returned view.
    ///
    /// # Returns
    ///
    /// A view preserving this reader's current scope.
    ///
    /// # Panics
    ///
    /// Panics only if the reader cannot create a valid view of its current
    /// scope, which violates the reader invariant.
    #[inline]
    fn read_with<'a>(&'a self, policy: &'a ReadPolicy) -> ConfigSection<'a> {
        self.section("")
            .expect("the root configuration section must be valid")
            .with_read_policy_override(policy)
    }

    /// Returns this reader's normalized root-relative scope path.
    ///
    /// # Returns
    ///
    /// The root reader returns an empty string.
    #[inline(always)]
    #[must_use = "use the returned scope path"]
    fn scope_path(&self) -> &str {
        ""
    }

    /// Reads the value from the first candidate whose conversion succeeds.
    ///
    /// Every candidate key is validated before lookup. Absent, unset, and
    /// policy-missing candidates are skipped. Present values, including empty
    /// collections, reach target conversion; a successful conversion selects
    /// the candidate. A defaultable `ValueMissing` from a custom conversion is
    /// skipped; other conversion errors and non-defaultable collection-item
    /// missing errors stop the search. Blank strings are missing only when
    /// the active read policy says so. All keys are validated in input order
    /// before lookup; candidates are then converted in priority order, and the
    /// first success wins. A custom conversion receives the original
    /// `Property` and parse context; its defaultable `ValueMissing` advances
    /// to the next candidate. Built-in collection elements are converted
    /// individually. On exhaustion this required read reports all candidate
    /// paths in lookup order.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type parsed by [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `names` - Candidate keys in priority order.
    ///
    /// # Returns
    ///
    /// Parsed value from the first candidate whose conversion succeeds. A
    /// defaultable `ValueMissing` from a custom conversion is treated as
    /// missing and advances to the next candidate; other conversion errors
    /// and non-defaultable collection-item missing errors stop the search.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidKey`](crate::ConfigError::InvalidKey) if
    /// any candidate key is invalid; every key is validated in input order
    /// before lookup, including candidates that would not otherwise be read.
    /// See [`ConfigNames`](crate::ConfigNames) for the candidate-list contract.
    /// After selection, returns other conversion errors and non-defaultable
    /// collection-item missing errors. A defaultable `ValueMissing` from a
    /// custom conversion advances to the next candidate. If no value is
    /// present, returns a missing-candidate error.
    fn get_any<T>(&self, names: impl ConfigNames) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        names.with_config_names(|names| match self.get_optional_any(names)? {
            Some(value) => Ok(value),
            None => Err(internal::missing_candidates_error(self, names)?),
        })
    }

    /// Reads the first candidate whose interpolated conversion succeeds.
    ///
    /// Every candidate key is validated before lookup. Absent, unset, and
    /// policy-missing candidates are skipped. Present values, including empty
    /// collections, reach interpolation and target conversion; a successful
    /// conversion selects the candidate. A defaultable `ValueMissing` from a
    /// custom conversion advances to the next candidate; other conversion,
    /// interpolation, resource-limit, and non-defaultable collection-item
    /// missing errors stop the search. Keys are prechecked in input order,
    /// then converted in priority order; the first success wins. Custom
    /// conversions receive the original `Property` and parse context, while
    /// built-in collection elements are expanded and converted individually.
    /// Scalar blankness is checked after interpolation. On exhaustion this
    /// required read reports all candidate paths in lookup order.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type converted from each candidate using [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `names` - Candidate keys in priority order.
    ///
    /// # Returns
    ///
    /// The interpolated value from the first candidate whose conversion
    /// succeeds. A defaultable `ValueMissing` from a custom conversion
    /// advances to the next candidate; other conversion errors, interpolation
    /// errors, and non-defaultable collection-item missing errors stop.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidKey`](crate::ConfigError::InvalidKey) if
    /// any candidate key is invalid; every key is validated in input order
    /// before lookup, including candidates that would not otherwise be read.
    /// See [`ConfigNames`](crate::ConfigNames) for the candidate-list contract.
    /// After selection, returns the selected value's missing-value,
    /// interpolation, resource-limit, or non-defaultable conversion error. A
    /// defaultable `ValueMissing` is skipped; other selected-key errors stop
    /// the search.
    fn get_any_interpolated<T>(&self, names: impl ConfigNames) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        names.with_config_names(|names| match self.get_optional_any_interpolated(names)? {
            Some(value) => Ok(value),
            None => Err(internal::missing_candidates_error(self, names)?),
        })
    }

    /// Reads an optional value from the first candidate whose conversion
    /// succeeds.
    ///
    /// All keys are validated before lookup. Candidates are then checked and
    /// converted in priority order; absent, unset, and policy-missing
    /// candidates continue to the next key. Concrete empty collections are
    /// present. A defaultable `ValueMissing` from a custom conversion also
    /// continues, while other conversion errors and non-defaultable
    /// collection-item missing errors stop immediately. Exhaustion returns
    /// `None`. Custom conversions receive the original `Property` and parse
    /// context; built-in collections convert each element separately.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type parsed by [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `names` - Candidate keys in priority order.
    ///
    /// # Returns
    ///
    /// `Ok(Some(value))` for the first successful conversion, or `Ok(None)`
    /// when every candidate is absent, unset, policy-missing, or defaultably
    /// missing during conversion.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidKey`](crate::ConfigError::InvalidKey) if
    /// any candidate key is invalid; every key is validated in input order
    /// before lookup, including candidates that would not otherwise be read.
    /// See [`ConfigNames`](crate::ConfigNames) for the candidate-list contract.
    /// Returns invalid-key, selected-value access, and conversion errors. A
    /// defaultable `ValueMissing` from a custom conversion advances to the
    /// next key; other conversion errors and non-defaultable collection-item
    /// missing errors stop immediately. Custom conversions receive the
    /// original `Property` and parse context.
    fn get_optional_any<T>(&self, names: impl ConfigNames) -> ConfigResult<Option<T>>
    where
        T: FromConfig,
    {
        names.with_config_names(|names| internal::get_optional_any_with_options(self, names, self.read_policy(), false))
    }

    /// Reads an optional interpolated value from the first candidate whose
    /// conversion succeeds.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type converted from each candidate using [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `names` - Candidate keys in priority order.
    ///
    /// # Returns
    ///
    /// `Ok(Some(value))` for the first successful conversion, or `Ok(None)`
    /// when every candidate is absent, unset, policy-missing, or defaultably
    /// missing during conversion. All keys are validated before lookup, then
    /// candidates are checked and converted in priority order. A defaultable
    /// `ValueMissing` from a custom conversion advances to the next key. For
    /// each candidate, scalar string missingness is checked on interpolated
    /// text before conversion. [`FromConfig`] receives the original
    /// [`Property`] and parse context; built-in conversions interpolate only
    /// the string value or collection items they read. Empty collections
    /// remain present; other errors and non-defaultable collection-item
    /// missing errors stop immediately. Custom conversions can expand text
    /// with [`ConfigParseContext::substitute_string`](crate::conversion::ConfigParseContext::substitute_string).
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidKey`](crate::ConfigError::InvalidKey) if
    /// any candidate key is invalid; every key is validated in input order
    /// before lookup, including candidates that would not otherwise be read.
    /// See [`ConfigNames`](crate::ConfigNames) for the candidate-list contract.
    /// Returns invalid-key, selected-value interpolation, resource-limit, and
    /// other conversion errors. A defaultable `ValueMissing` from a custom
    /// conversion advances to the next key; all other failures, including a
    /// non-defaultable missing collection element, stop immediately. Scalar
    /// string blankness is checked on expanded text. Built-in collections
    /// expand and convert string elements one at a time. An empty `Vec<T>`
    /// succeeds, while an empty collection read as a built-in scalar is an
    /// error.
    fn get_optional_any_interpolated<T>(&self, names: impl ConfigNames) -> ConfigResult<Option<T>>
    where
        T: FromConfig,
    {
        names.with_config_names(|names| internal::get_optional_any_with_options(self, names, self.read_policy(), true))
    }

    /// Reads the first candidate whose conversion succeeds, using `default`
    /// when every candidate is effectively missing. All keys are validated
    /// before lookup, then candidates are checked and converted in priority
    /// order. Empty collections remain present. A defaultable `ValueMissing`
    /// from a custom conversion advances to the next key; other errors stop
    /// immediately. Custom conversions receive the original `Property` and
    /// parse context; built-in collections convert each element separately.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type converted from each candidate using [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `names` - Candidate keys in priority order.
    /// * `default` - Fallback when every candidate is absent, unset,
    ///   policy-missing, or defaultably missing during conversion.
    ///
    /// # Returns
    ///
    /// The first successfully converted value, or `default` after exhaustion.
    /// A defaultable `ValueMissing` from a custom conversion advances to the
    /// next candidate; other errors are returned immediately.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidKey`](crate::ConfigError::InvalidKey) if
    /// any candidate key is invalid; every key is validated in input order
    /// before lookup, including candidates that would not otherwise be read.
    /// See [`ConfigNames`](crate::ConfigNames) for the candidate-list contract.
    /// After all candidates are missing, returns `default`. Invalid keys,
    /// other conversion errors, and non-defaultable collection-item missing
    /// errors are returned rather than using `default`.
    /// Custom conversions receive the original `Property` and parse context.
    fn get_any_or<T>(&self, names: impl ConfigNames, default: impl IntoValueDefault<T>) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        names.with_config_names(|names| {
            self.get_optional_any(names)
                .map(|value| value.unwrap_or_else(|| default.into_value_default()))
        })
    }

    /// Reads the first successfully converted interpolated candidate, using
    /// `default` when every candidate is effectively missing. All keys are
    /// validated before lookup, then candidates are checked and converted in
    /// priority order. Empty collections remain present. Custom conversions
    /// receive the original `Property` and parse context; built-in collections
    /// expand and convert each string element separately.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type converted from each candidate using [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `names` - Candidate keys in priority order.
    /// * `default` - Fallback when every candidate is absent, unset,
    ///   policy-missing, or defaultably missing during conversion.
    ///
    /// # Returns
    ///
    /// The first successfully converted value, or `default` after exhaustion.
    /// A defaultable `ValueMissing` from a custom conversion advances to the
    /// next candidate; other errors are returned immediately.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidKey`](crate::ConfigError::InvalidKey) if
    /// any candidate key is invalid; every key is validated in input order
    /// before lookup, including candidates that would not otherwise be read.
    /// See [`ConfigNames`](crate::ConfigNames) for the candidate-list contract.
    /// After all candidates are missing, returns `default`. Invalid keys,
    /// interpolation and resource-limit errors, other conversion errors, and
    /// non-defaultable collection-item missing errors are returned rather
    /// than using `default`. Scalar string blankness is checked on expanded
    /// text; built-in collection strings expand and convert one element at a
    /// time. An empty `Vec<T>` succeeds, while an empty collection read as a
    /// built-in scalar is an error.
    fn get_any_interpolated_or<T>(&self, names: impl ConfigNames, default: impl IntoValueDefault<T>) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        names.with_config_names(|names| {
            self.get_optional_any_interpolated(names)
                .map(|value| value.unwrap_or_else(|| default.into_value_default()))
        })
    }

    /// Gets an optional list with the same semantics as
    /// [`crate::Config::get_optional_list`].
    ///
    /// # Type Parameters
    ///
    /// * `T` - Element type supported by the shared conversion layer.
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration key.
    ///
    /// # Returns
    ///
    /// `Ok(Some(vec))`, including `Some(Vec::new())` for a concrete empty
    /// collection; `Ok(None)` only when absent or effectively missing.
    ///
    /// # Errors
    ///
    /// Returns key or element-conversion errors.
    fn get_optional_list<T>(&self, name: impl AsRef<str>) -> ConfigResult<Option<Vec<T>>>
    where
        T: DataConversionTarget,
    {
        self.get_optional::<Vec<T>>(name)
    }

    /// Returns whether any key visible to this reader starts with `prefix`.
    ///
    /// # Parameters
    ///
    /// * `prefix` - Key prefix to test (for a section, keys are relative to
    ///   that view).
    ///
    /// # Returns
    ///
    /// `true` if at least one matching key exists.
    #[must_use = "use the returned value"]
    fn contains_key_prefix(&self, prefix: &str) -> bool;

    /// Returns whether a dotted section visible to this reader has children.
    ///
    /// # Parameters
    ///
    /// * `path` - Section path relative to this reader.
    ///
    /// # Returns
    ///
    /// `true` when at least one descendant belongs to that exact dotted path.
    ///
    /// # Errors
    ///
    /// Returns an error when `path` is not a valid section path.
    fn contains_section(&self, path: &str) -> ConfigResult<bool>;

    /// Iterates `(key, property)` pairs for keys that start with `prefix`.
    ///
    /// # Parameters
    ///
    /// * `prefix` - Key prefix filter.
    ///
    /// # Returns
    ///
    /// An iterator over matching entries without dynamic dispatch.
    fn iter_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = (&'a str, &'a Property)> + 'a;

    /// Iterates all `(key, property)` pairs visible to this reader (same scope
    /// as [`Self::keys`]).
    ///
    /// # Returns
    ///
    /// An iterator borrowing every visible key and property.
    fn iter<'a>(&'a self) -> impl Iterator<Item = (&'a str, &'a Property)> + 'a;

    /// Ensures every visible property is explicitly declared or belongs to an
    /// open section.
    ///
    /// `fields` and `open_sections` contain canonical, non-empty keys
    /// relative to this reader. Fields match exact keys. An open section
    /// accepts only descendants whose keys begin with the section path and a
    /// dot; a property at the section path itself must also be listed in
    /// `fields`.
    ///
    /// This method checks property names only. It does not read values or
    /// change the behavior of ordinary reads or deserialization.
    ///
    /// # Parameters
    ///
    /// * `fields` - Exact property keys allowed in this reader's scope.
    /// * `open_sections` - Section paths whose descendants are allowed.
    ///
    /// # Returns
    ///
    /// `Ok(())` when all visible property keys are allowed.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidKey`] if any declared key is not
    /// canonical, or [`ConfigError::UnknownProperties`] containing sorted,
    /// deduplicated root-relative paths for undeclared properties.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use qubit_config::{Config, ConfigReader};
    ///
    /// let mut config = Config::new();
    /// config.set("server.port", 8080_u16)?;
    /// config.set("server.proxy.host", "localhost")?;
    /// let server = config.section("server")?;
    /// server.ensure_known_keys(&["port"], &["proxy"])?;
    /// # Ok::<(), qubit_config::ConfigError>(())
    /// ```
    fn ensure_known_keys(&self, fields: &[&str], open_sections: &[&str]) -> ConfigResult<()> {
        for name in fields.iter().chain(open_sections.iter()) {
            ensure_config_key(name)?;
        }
        let mut paths = Vec::new();
        for (key, _) in self.iter() {
            let accepted = fields.contains(&key)
                || open_sections
                    .iter()
                    .any(|section| key.strip_prefix(*section).is_some_and(|suffix| suffix.starts_with('.')));
            if !accepted {
                paths.push(self.resolve_key(key)?);
            }
        }
        paths.sort();
        paths.dedup();
        if paths.is_empty() {
            Ok(())
        } else {
            Err(ConfigError::UnknownProperties { paths })
        }
    }

    /// Returns whether `name` exists as an unset property.
    ///
    /// A missing key and a concrete empty collection both return `false`.
    /// Only a property backed by an unset [`qubit_value::ValueContainer`]
    /// returns `true`.
    /// # Parameters
    ///
    /// * `name` - Configuration key relative to the current reader.
    ///
    /// # Returns
    ///
    /// `true` only when the key exists and its stored value is unset.
    ///
    /// # Errors
    ///
    /// Returns key validation errors from the underlying lookup.
    fn is_unset(&self, name: impl AsRef<str>) -> ConfigResult<bool> {
        let name = name.as_ref();
        Ok(self
            .get_property(name)?
            .map(|property| property.is_unset())
            .unwrap_or(false))
    }

    /// Creates a read-only section; property keys resolve strictly relative to
    /// `path`.
    ///
    /// Semantics match [`crate::Config::section`] and
    /// [`crate::ConfigSection::section`]. Calling this method on a section
    /// creates a nested section.
    ///
    /// # Parameters
    ///
    /// * `path` - Canonical dotted section path relative to the current reader;
    ///   an empty path selects the current scope.
    ///
    /// # Returns
    ///
    /// A [`ConfigSection`] borrowing this reader's underlying
    /// [`crate::Config`].
    ///
    /// # Errors
    ///
    /// Returns an error when `path` is not a canonical section path.
    fn section(&self, path: &str) -> ConfigResult<ConfigSection<'_>>;

    /// Creates a read-only section only when it has visible descendant
    /// properties.
    ///
    /// An exact scalar at `path` does not make the section present. The
    /// returned section uses the same strict relative-key and read-policy
    /// semantics as [`Self::section`].
    ///
    /// # Parameters
    ///
    /// * `path` - Canonical dotted section path relative to the current reader;
    ///   an empty path selects the current scope.
    ///
    /// # Returns
    ///
    /// `Some` with the section when at least one descendant property is
    /// visible, or `None` when the section has no visible properties.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidPath`] when `path` is not canonical.
    #[inline]
    fn section_if_present(&self, path: &str) -> ConfigResult<Option<ConfigSection<'_>>> {
        let section = self.section(path)?;
        if section.is_empty() {
            Ok(None)
        } else {
            Ok(Some(section))
        }
    }

    /// Resolves `name` into the canonical key path against the root
    /// [`crate::Config`].
    ///
    /// For a root [`crate::Config`], this returns `name` unchanged. For a
    /// [`crate::ConfigSection`], this prepends the effective section path so
    /// callers can report root-relative key paths in diagnostics.
    ///
    /// # Parameters
    ///
    /// * `name` - Key relative to the current reader scope.
    ///
    /// # Returns
    ///
    /// Root-relative key path string.
    ///
    /// # Errors
    ///
    /// Returns an error when `name` is not a canonical key path.
    #[inline]
    fn resolve_key(&self, name: impl AsRef<str>) -> ConfigResult<String> {
        let name = name.as_ref();
        ensure_config_path(name)?;
        Ok(name.to_string())
    }
}

/// Returns the root configuration backing a supported reader.
/// # Type Parameters
///
/// * `R` - Reader used to resolve the requested configuration values.
///
/// # Parameters
///
/// * `reader` - Configuration reader used to resolve the requested value.
///
/// # Returns
///
/// The root configuration shared by the reader.
#[inline(always)]
pub(crate) fn root_config<R>(reader: &R) -> &Config
where
    R: ConfigReader + ?Sized,
{
    internal::Sealed::root_config(reader)
}

impl internal::Sealed for Config {
    /// Returns the root configuration represented by this reader.
    #[inline(always)]
    fn root_config(&self) -> &Config {
        self
    }
}

impl internal::Sealed for ConfigSection<'_> {
    /// Returns the root configuration backing this section reader.
    #[inline(always)]
    fn root_config(&self) -> &Config {
        ConfigSection::root_config(self)
    }
}
