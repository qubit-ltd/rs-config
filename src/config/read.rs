// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Typed and structured configuration reads.

use qubit_datatype::DataConversionTarget;
use qubit_value::IntoValueDefault;
use qubit_value::StrictValueRead;

use super::Config;
use crate::ConfigNames;
use crate::ConfigResult;
use crate::ConfigSection;
use crate::Property;
use crate::config_reader::ConfigReader;
use crate::conversion::FromConfig;
use crate::options::ReadPolicy;
use crate::utils;

impl Config {
    // ========================================================================
    // Core Generic Methods
    // ========================================================================

    /// Converts the selected property to `T`. Scalar targets use the first
    /// value; collection targets consume the collection according to their
    /// [`FromConfig`] implementation.
    ///
    /// Core read API with type inference.
    ///
    /// String-backed values are converted without interpolating placeholders.
    /// Use [`Self::get_interpolated`] for explicit interpolation. A stored
    /// concrete empty collection remains present; whether it can convert to
    /// `T` depends on the target's [`FromConfig`] implementation. Built-in
    /// collection conversions report missing elements as non-defaultable,
    /// while a custom conversion may return a defaultable
    /// [`ValueMissing`](qubit_value::ValueMissing).
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type supported by [`FromConfig`]
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration item name
    ///
    /// # Returns
    ///
    /// The value of the specified type on success, or a [`crate::ConfigError`]
    /// on failure.
    ///
    /// # Errors
    ///
    /// - [`crate::ConfigError::PropertyNotFound`] if the key does not exist
    /// - [`crate::ConfigError::PropertyHasNoValue`] if configuration policy
    ///   classifies a scalar string as missing before conversion
    /// - [`crate::ConfigError::ValueError`] for value-layer missing storage or
    ///   collection failures, retaining their original context
    /// - The original missing or conversion error if conversion fails,
    ///   including a custom conversion's defaultable `ValueMissing`
    ///
    /// # Examples
    ///
    /// ```rust
    /// use qubit_config::Config;
    ///
    /// let mut config = Config::new();
    /// config.set("port", 8080).unwrap();
    /// config.set("host", "localhost").unwrap();
    ///
    /// // Method 1: Type inference
    /// let port: i32 = config.get("port").unwrap();
    /// let host: String = config.get("host").unwrap();
    ///
    /// // Method 2: Turbofish
    /// let port = config.get::<i32>("port").unwrap();
    /// let host = config.get::<String>("host").unwrap();
    ///
    /// // Method 3: Inference from usage
    /// fn start_server(port: i32, host: String) { }
    /// start_server(config.get("port").unwrap(), config.get("host").unwrap());
    /// ```
    pub fn get<T>(&self, name: impl AsRef<str>) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        <Self as ConfigReader>::get(self, name)
    }

    /// Converts the selected property to `T`. Scalar targets use the first
    /// value; collection targets consume the collection according to their
    /// [`FromConfig`] implementation. Before conversion, the reader checks
    /// scalar string missingness using the interpolated text and active read
    /// policy. The converter still receives the original [`Property`] and a
    /// [`ConfigParseContext`](crate::conversion::ConfigParseContext); built-in
    /// conversions interpolate only the string value or collection items they
    /// read. Custom conversions can use the context's
    /// [`substitute_string`](crate::conversion::ConfigParseContext::substitute_string)
    /// method to expand text themselves.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type supported by [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration item name.
    ///
    /// # Returns
    ///
    /// The interpolated and converted value.
    ///
    /// # Errors
    ///
    /// Returns missing-value, interpolation, resource-limit, or conversion
    /// errors with key context. Scalar missingness is checked before
    /// [`FromConfig`] runs; a custom implementation receives the original
    /// property and parse context, while built-in conversions expand only the
    /// string values they read.
    #[inline(always)]
    pub fn get_interpolated<T>(&self, name: impl AsRef<str>) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        <Self as ConfigReader>::get_interpolated(self, name)
    }

    /// Gets a configuration value only when the stored value already has the
    /// exact requested type.
    ///
    /// Unlike [`Self::get`], this method preserves the pre-conversion read
    /// semantics. For example, a stored string `"1"` can be read as `bool` by
    /// [`Self::get`], but [`Self::get_strict`] returns
    /// [`crate::ConfigError::TypeMismatch`].
    ///
    /// # Type Parameters
    ///
    /// * `T` - Exact target type supported by both value shapes.
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration item name
    ///
    /// # Returns
    ///
    /// The exact typed value on success, or a [`crate::ConfigError`] on
    /// failure.
    ///
    /// # Errors
    ///
    /// Returns [`crate::ConfigError::InvalidKey`] for an invalid name,
    /// [`crate::ConfigError::PropertyNotFound`] when the property is absent,
    /// or [`crate::ConfigError::TypeMismatch`] when its stored type differs.
    pub fn get_strict<T>(&self, name: impl AsRef<str>) -> ConfigResult<T>
    where
        T: StrictValueRead,
    {
        let name = name.as_ref();
        let property = self.get_property_by_name(name)?;

        property.get_first::<T>().map_err(|e| utils::map_value_error(name, e))
    }

    /// Gets a configuration value or returns a default value.
    ///
    /// Returns `default` when the key is absent, storage is unset, the value
    /// is policy-missing, or a custom conversion reports a defaultable
    /// [`ValueMissing`](qubit_value::ValueMissing). Built-in collection
    /// conversion keeps missing elements non-defaultable. Other conversion
    /// errors are returned. This ordinary read does not interpolate strings;
    /// use [`Self::get_interpolated_or`] to opt in. Concrete empty collections
    /// remain stored values and are passed to the selected conversion.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type supported by [`FromConfig`]
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration item name
    /// * `default` - Default value
    ///
    /// # Returns
    ///
    /// Returns the configuration value or default value. Conversion errors are
    /// returned instead of being hidden by the default, except that a custom
    /// conversion's defaultable `ValueMissing` uses the default.
    ///
    /// # Errors
    ///
    /// Returns an invalid-key or conversion error for a configured value that
    /// cannot be read as `T`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use qubit_config::Config;
    ///
    /// let config = Config::new();
    ///
    /// let port: i32 = config.get_or("port", 8080).unwrap();
    /// let host: String = config.get_or("host", "localhost").unwrap();
    ///
    /// assert_eq!(port, 8080);
    /// assert_eq!(host, "localhost");
    /// ```
    pub fn get_or<T>(&self, name: impl AsRef<str>, default: impl IntoValueDefault<T>) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        <Self as ConfigReader>::get_or(self, name, default)
    }

    /// Gets an interpolated configuration value or a typed default.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type supported by [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration item name.
    /// * `default` - Fallback used only when the value is absent or missing.
    ///
    /// # Returns
    ///
    /// The interpolated value or supplied default.
    ///
    /// # Errors
    ///
    /// A defaultable `ValueMissing` from a custom conversion uses the default.
    /// Interpolation and other conversion errors are returned instead of
    /// being hidden.
    #[inline(always)]
    pub fn get_interpolated_or<T>(&self, name: impl AsRef<str>, default: impl IntoValueDefault<T>) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        <Self as ConfigReader>::get_interpolated_or(self, name, default)
    }

    /// Gets the value from the first candidate whose conversion succeeds.
    ///
    /// Every candidate key is validated before lookup. Absent, unset, and
    /// policy-missing values are skipped; present values, including empty
    /// collections, are passed to the target conversion. A successful
    /// conversion selects that candidate. A defaultable `ValueMissing` from a
    /// custom conversion skips to the next candidate; other conversion errors
    /// stop the search. Built-in collection element missing errors are
    /// non-defaultable. All keys are prechecked in input order before lookup;
    /// candidates are then converted in priority order, selecting the first
    /// success. A custom `FromConfig` receives the original `Property` and
    /// parse context, and its defaultable `ValueMissing` advances to the next
    /// key. Built-in collection items are converted individually. Exhaustion
    /// returns an error with candidate paths in lookup order.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type supported by [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `names` - Candidate keys checked in priority order.
    ///
    /// # Returns
    ///
    /// Parsed value from the first candidate whose conversion succeeds.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidKey`](crate::ConfigError::InvalidKey) if
    /// any candidate key is invalid; every key is validated in input order
    /// before lookup, including candidates that would not otherwise be read.
    /// See [`ConfigNames`](crate::ConfigNames) for the candidate-list contract.
    /// A defaultable `ValueMissing` from a custom conversion is treated as
    /// missing and advances to the next candidate. Other conversion and
    /// non-defaultable collection-item missing errors stop. If all valid
    /// candidates are absent, policy-missing, or defaultably missing after
    /// conversion, the error's
    /// `candidate_paths()` contains root-relative paths in lookup order; an
    /// `InvalidKey` instead reports the original invalid key through `path()`
    /// and has no candidate paths.
    pub fn get_any<T>(&self, names: impl ConfigNames) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        <Self as ConfigReader>::get_any(self, names)
    }

    /// Gets the first candidate whose interpolated conversion succeeds.
    ///
    /// Every candidate key is validated before lookup. Absent, unset, and
    /// policy-missing values are skipped; present values, including empty
    /// collections, are passed to the target conversion. A successful
    /// conversion selects that candidate. A defaultable `ValueMissing` from a
    /// custom conversion skips to the next candidate; other conversion and
    /// interpolation errors stop the search. Built-in collection element
    /// missing errors are non-defaultable. All keys are prechecked before
    /// lookup, then converted in priority order until the first success. A
    /// custom conversion receives the original `Property` and parse context;
    /// its defaultable `ValueMissing` advances to the next key. Built-in
    /// collection strings are expanded and converted item by item. Exhaustion
    /// returns an error with candidate paths in lookup order. Scalar
    /// blankness is checked on expanded text.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type supported by [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `names` - Candidate keys checked in priority order.
    ///
    /// # Returns
    ///
    /// The converted value from the first candidate whose interpolated
    /// conversion succeeds.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidKey`](crate::ConfigError::InvalidKey) if
    /// any candidate key is invalid; every key is validated in input order
    /// before lookup, including candidates that would not otherwise be read.
    /// See [`ConfigNames`](crate::ConfigNames) for the candidate-list contract.
    /// A defaultable `ValueMissing` from a custom conversion advances to the
    /// next candidate. Other missing-value, interpolation, resource-limit,
    /// conversion, and non-defaultable collection-item missing errors are
    /// returned. Scalar blankness is checked on expanded text; collection
    /// strings are expanded one element at a time. An empty `Vec<T>` succeeds,
    /// while an empty collection read as a built-in scalar is an error.
    #[inline(always)]
    pub fn get_any_interpolated<T>(&self, names: impl ConfigNames) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        <Self as ConfigReader>::get_any_interpolated(self, names)
    }

    /// Gets an optional value from the first candidate whose conversion
    /// succeeds.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type supported by [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `names` - Candidate keys checked in priority order.
    ///
    /// # Returns
    ///
    /// `Ok(Some(value))` for the first successful conversion, or `Ok(None)`
    /// when every candidate is absent, policy-missing, or defaultably missing
    /// during conversion.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidKey`](crate::ConfigError::InvalidKey) if
    /// any candidate key is invalid; every key is validated in input order
    /// before lookup, including candidates that would not otherwise be read.
    /// See [`ConfigNames`](crate::ConfigNames) for the candidate-list contract.
    /// All keys are validated before lookup; candidates are then checked and
    /// converted in priority order. A defaultable `ValueMissing` from a custom
    /// conversion advances to the next candidate. Other conversion errors and
    /// non-defaultable collection-item missing errors stop immediately. Custom
    /// conversions receive the original `Property` and parse context; built-in
    /// collections convert each element separately.
    pub fn get_optional_any<T>(&self, names: impl ConfigNames) -> ConfigResult<Option<T>>
    where
        T: FromConfig,
    {
        <Self as ConfigReader>::get_optional_any(self, names)
    }

    /// Gets an optional interpolated value from the first candidate whose
    /// conversion succeeds.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type supported by [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `names` - Candidate keys checked in priority order.
    ///
    /// # Returns
    ///
    /// `Some(value)` for the first successful conversion, or `None` when every
    /// candidate is absent, policy-missing, or defaultably missing during
    /// conversion. All keys are validated before lookup, then candidates are
    /// checked and converted in priority order. For each candidate, scalar
    /// string missingness is checked on interpolated text before conversion.
    /// Custom conversions receive the original [`Property`] and
    /// [`ConfigParseContext`](crate::conversion::ConfigParseContext); built-in
    /// conversions interpolate only the string value or collection items they
    /// read. A concrete empty collection is present. Custom conversions can
    /// use [`ConfigParseContext::substitute_string`](crate::conversion::ConfigParseContext::substitute_string)
    /// to expand text.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidKey`](crate::ConfigError::InvalidKey) if
    /// any candidate key is invalid; every key is validated in input order
    /// before lookup, including candidates that would not otherwise be read.
    /// See [`ConfigNames`](crate::ConfigNames) for the candidate-list contract.
    /// Returns invalid-key, selected-value interpolation, resource-limit, and
    /// other conversion errors. A defaultable `ValueMissing` from a custom
    /// conversion advances to the next candidate; other errors, including a
    /// non-defaultable missing collection element, stop immediately. Scalar
    /// strings are checked for blankness after expansion; built-in collection
    /// strings expand and convert one element at a time. An empty `Vec<T>`
    /// succeeds, while an empty collection read as a built-in scalar is an
    /// error.
    #[inline(always)]
    pub fn get_optional_any_interpolated<T>(&self, names: impl ConfigNames) -> ConfigResult<Option<T>>
    where
        T: FromConfig,
    {
        <Self as ConfigReader>::get_optional_any_interpolated(self, names)
    }

    /// Gets the first candidate whose conversion succeeds, or `default` when
    /// every candidate is effectively missing.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type supported by [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `names` - Candidate keys checked in priority order.
    /// * `default` - Fallback used when every candidate is absent, unset,
    ///   policy-missing, or defaultably missing during conversion.
    ///
    /// # Returns
    ///
    /// The first successfully converted value, or `default` after exhaustion.
    /// All keys are validated before candidates are checked and converted in
    /// priority order. Custom conversions receive the original `Property` and
    /// parse context; built-in collections convert each element separately.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidKey`](crate::ConfigError::InvalidKey) if
    /// any candidate key is invalid; every key is validated in input order
    /// before lookup, including candidates that would not otherwise be read.
    /// See [`ConfigNames`](crate::ConfigNames) for the candidate-list contract.
    /// A defaultable `ValueMissing` from conversion acts as a missing candidate
    /// and permits trying the next key. Invalid keys, non-defaultable missing,
    /// conversion, and value-access errors are returned immediately instead
    /// of using the default.
    pub fn get_any_or<T>(&self, names: impl ConfigNames, default: impl IntoValueDefault<T>) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        <Self as ConfigReader>::get_any_or(self, names, default)
    }

    /// Gets the first successfully converted interpolated candidate, or
    /// `default` when every candidate is effectively missing.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type supported by [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `names` - Candidate keys checked in priority order.
    /// * `default` - Fallback used when every candidate is absent, unset,
    ///   policy-missing, or defaultably missing during conversion.
    /// # Returns
    ///
    /// The first successfully converted value, or `default` after exhaustion.
    /// All keys are validated before candidates are checked and converted in
    /// priority order. Scalar string blankness is checked on expanded text;
    /// built-in collections expand and convert each string element separately.
    /// Custom conversions receive the original `Property` and parse context.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidKey`](crate::ConfigError::InvalidKey) if
    /// any candidate key is invalid; every key is validated in input order
    /// before lookup, including candidates that would not otherwise be read.
    /// See [`ConfigNames`](crate::ConfigNames) for the candidate-list contract.
    /// A defaultable `ValueMissing` from conversion acts as a missing candidate
    /// and permits trying the next key. Invalid keys, non-defaultable missing,
    /// interpolation, resource-limit, conversion, and value-access errors are
    /// returned immediately instead of using the default.
    #[inline(always)]
    pub fn get_any_interpolated_or<T>(
        &self,
        names: impl ConfigNames,
        default: impl IntoValueDefault<T>,
    ) -> ConfigResult<T>
    where
        T: FromConfig,
    {
        <Self as ConfigReader>::get_any_interpolated_or(self, names, default)
    }

    /// Gets a list of configuration values, converting each stored element to
    /// `T`. An unset or policy-missing property returns an error, while a
    /// concrete empty collection returns an empty vector.
    ///
    /// Gets all values of a configuration item (multi-value configuration).
    ///
    /// # Type Parameters
    ///
    /// * `T` - Element type implementing [`DataConversionTarget`].
    ///
    /// Elements use the built-in data conversion pipeline. Implementing
    /// [`FromConfig`] for a custom scalar target does not by itself make that
    /// target usable with this method.
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration item name
    ///
    /// # Returns
    ///
    /// Returns a list of values on success, or an error on failure.
    ///
    /// # Errors
    ///
    /// Returns an error when the property is absent or effectively missing, or
    /// when any stored element cannot be converted to `T`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use qubit_config::Config;
    ///
    /// let mut config = Config::new();
    /// config.set("ports", vec![8080, 8081, 8082]).unwrap();
    ///
    /// let ports: Vec<i32> = config.get_list("ports").unwrap();
    /// assert_eq!(ports, vec![8080, 8081, 8082]);
    /// ```
    pub fn get_list<T>(&self, name: impl AsRef<str>) -> ConfigResult<Vec<T>>
    where
        T: DataConversionTarget,
    {
        <Self as ConfigReader>::get(self, name)
    }

    /// Gets all configuration values only when the stored values already have
    /// the exact requested element type.
    ///
    /// Unlike [`Self::get_list`], this method does not convert stored values.
    /// An absent or unset property returns an error. A concrete empty
    /// collection returns an empty vector. Non-empty values must have the
    /// exact requested element type; otherwise
    /// [`crate::ConfigError::TypeMismatch`] is returned.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Exact element type supported by both value shapes.
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration item name
    ///
    /// # Returns
    ///
    /// A vector of exact typed values on success, or a [`crate::ConfigError`]
    /// when the property is absent, unset, or has a different stored type. A
    /// concrete empty collection returns an empty vector.
    ///
    /// # Errors
    ///
    /// Returns [`crate::ConfigError::InvalidKey`] for an invalid name,
    /// [`crate::ConfigError::PropertyNotFound`] when the property is absent, or
    /// [`crate::ConfigError::TypeMismatch`] when a stored value has another
    /// type.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use qubit_config::Config;
    /// use qubit_datatype::DataType;
    ///
    /// let mut config = Config::new();
    /// config.set_null("unset", DataType::String)?;
    /// config.set("empty", Vec::<String>::new())?;
    /// assert!(config.get_list_strict::<String>("unset").is_err());
    /// assert_eq!(config.get_list_strict::<String>("empty")?, Vec::<String>::new());
    /// # Ok::<(), qubit_config::ConfigError>(())
    /// ```
    pub fn get_list_strict<T>(&self, name: impl AsRef<str>) -> ConfigResult<Vec<T>>
    where
        T: StrictValueRead,
    {
        let name = name.as_ref();
        let property = self.get_property_by_name(name)?;
        property.get_list::<T>().map_err(|e| utils::map_value_error(name, e))
    }

    // ========================================================================
    // Optional and Unset Semantics
    // ========================================================================

    /// Returns `true` if the property exists and is unset.
    ///
    /// This distinguishes between:
    /// - Key does not exist → `contains()` returns `false` and this returns
    ///   `false`.
    /// - Key exists with an unset value → this returns `true`.
    /// - Key exists with a concrete empty collection or empty string → this
    ///   returns `false`.
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration item name
    ///
    /// # Returns
    ///
    /// `true` only when the property exists and its value container is unset.
    ///
    /// # Errors
    ///
    /// Returns [`crate::ConfigError::InvalidKey`] when `name` is not a valid
    /// configuration key.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use qubit_config::Config;
    /// use qubit_datatype::DataType;
    ///
    /// let mut config = Config::new();
    /// config.set_null("nullable", DataType::String).unwrap();
    ///
    /// assert!(config.is_unset("nullable").unwrap());
    /// assert!(!config.is_unset("missing").unwrap());
    /// ```
    pub fn is_unset(&self, name: impl AsRef<str>) -> ConfigResult<bool> {
        <Self as ConfigReader>::is_unset(self, name)
    }

    /// Gets an optional configuration value without interpolating strings.
    ///
    /// Distinguishes between three states:
    /// - `Ok(Some(value))` – key exists and has a value
    /// - `Ok(None)` – key does not exist or is effectively missing
    /// - `Err(e)` – key exists and has a value, but conversion failed, except a
    ///   custom conversion's defaultable `ValueMissing`, which is treated as
    ///   missing
    ///
    /// Concrete empty collections remain present and deserialize as an empty
    /// collection when `T` is a compatible collection type. A custom
    /// conversion may classify an empty collection as a defaultable missing
    /// value; built-in collection item missing errors remain non-defaultable.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration item name
    ///
    /// # Returns
    ///
    /// `Ok(Some(value))`, `Ok(None)`, or `Err` as described above.
    ///
    /// # Errors
    ///
    /// Returns conversion errors for configured values that cannot be read as
    /// `T`, except a custom conversion's defaultable `ValueMissing`, which is
    /// treated as missing.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use qubit_config::Config;
    ///
    /// let mut config = Config::new();
    /// config.set("port", 8080).unwrap();
    ///
    /// let port: Option<i32> = config.get_optional("port").unwrap();
    /// assert_eq!(port, Some(8080));
    ///
    /// let missing: Option<i32> = config.get_optional("missing").unwrap();
    /// assert_eq!(missing, None);
    /// ```
    pub fn get_optional<T>(&self, name: impl AsRef<str>) -> ConfigResult<Option<T>>
    where
        T: FromConfig,
    {
        <Self as ConfigReader>::get_optional(self, name)
    }

    /// Gets an optional value after interpolating string-backed values.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target type supported by [`FromConfig`].
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration item name.
    ///
    /// # Returns
    ///
    /// `Ok(Some(value))` for a configured value, `Ok(None)` when absent or
    /// effectively missing after interpolation or a defaultable conversion
    /// `ValueMissing`, or `Err` on other failures. For a present property,
    /// scalar string missingness is checked against interpolated text before
    /// conversion. The converter receives the original [`Property`] and
    /// [`ConfigParseContext`](crate::conversion::ConfigParseContext); built-in
    /// conversions interpolate only the string value or collection items they
    /// read. Custom conversions can call
    /// [`ConfigParseContext::substitute_string`](crate::conversion::ConfigParseContext::substitute_string)
    /// when they need expanded text.
    ///
    /// # Errors
    ///
    /// Returns interpolation, resource-limit, or conversion errors with key
    /// context. Scalar missingness is checked on interpolated text before
    /// conversion. Custom [`FromConfig`] implementations receive the original
    /// [`Property`] and parse context; built-in conversions expand only the
    /// string values they read. See
    /// [`ConfigParseContext::substitute_string`](crate::conversion::ConfigParseContext::substitute_string)
    /// for custom interpolation.
    #[inline(always)]
    pub fn get_optional_interpolated<T>(&self, name: impl AsRef<str>) -> ConfigResult<Option<T>>
    where
        T: FromConfig,
    {
        <Self as ConfigReader>::get_optional_interpolated(self, name)
    }

    /// Gets an optional list of configuration values.
    ///
    /// String elements are converted without interpolating placeholders.
    ///
    /// Distinguishes between three states:
    /// - `Ok(Some(vec))` – key exists and has values
    /// - `Ok(None)` – key does not exist or is effectively missing
    /// - `Err(e)` – key exists and has values, but conversion failed
    ///
    /// A concrete empty collection returns `Ok(Some(Vec::new()))`.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Target element type supported by [`DataConversionTarget`].
    ///
    /// # Parameters
    ///
    /// * `name` - Configuration item name
    ///
    /// # Returns
    ///
    /// `Ok(Some(vec))`, `Ok(None)`, or `Err` as described above.
    ///
    /// # Errors
    ///
    /// Returns conversion errors for configured list elements that cannot be
    /// read as `T`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use qubit_config::Config;
    ///
    /// let mut config = Config::new();
    /// config.set("ports", vec![8080, 8081]).unwrap();
    ///
    /// let ports: Option<Vec<i32>> = config.get_optional_list("ports").unwrap();
    /// assert_eq!(ports, Some(vec![8080, 8081]));
    ///
    /// let missing: Option<Vec<i32>> = config.get_optional_list("missing").unwrap();
    /// assert_eq!(missing, None);
    /// ```
    pub fn get_optional_list<T>(&self, name: impl AsRef<str>) -> ConfigResult<Option<Vec<T>>>
    where
        T: DataConversionTarget,
    {
        <Self as ConfigReader>::get_optional(self, name)
    }
}
impl ConfigReader for Config {
    /// Returns the policy used by direct reads on this configuration.
    ///
    /// # Returns
    ///
    /// The policy currently configured for direct reads.
    #[inline]
    fn read_policy(&self) -> &ReadPolicy {
        Config::default_read_policy(self)
    }

    /// Looks up a property by its canonical name.
    ///
    /// # Parameters
    ///
    /// * `name` - Canonical property name to look up.
    ///
    /// # Returns
    ///
    /// The property when it exists, or `None` when the key is absent.
    ///
    /// # Errors
    ///
    /// Returns an error when `name` is not a valid configuration key.
    #[inline]
    fn get_property(&self, name: impl AsRef<str>) -> ConfigResult<Option<&Property>> {
        Config::get_property(self, name)
    }

    /// Returns the number of properties stored in this configuration.
    ///
    /// # Returns
    ///
    /// The number of stored properties.
    #[inline]
    fn len(&self) -> usize {
        Config::len(self)
    }

    /// Checks whether this configuration contains no properties.
    ///
    /// # Returns
    ///
    /// `true` when no properties are stored.
    #[inline]
    fn is_empty(&self) -> bool {
        Config::is_empty(self)
    }

    /// Returns owned canonical names for all stored properties.
    ///
    /// # Returns
    ///
    /// The stored property names in canonical order.
    #[inline]
    fn keys(&self) -> Vec<String> {
        Config::keys(self)
    }

    /// Checks whether a canonical property name is present.
    ///
    /// # Parameters
    ///
    /// * `name` - Canonical property name to check.
    ///
    /// # Returns
    ///
    /// Whether the key is present.
    ///
    /// # Errors
    ///
    /// Returns an error when `name` is not a valid configuration key.
    #[inline]
    fn contains(&self, name: impl AsRef<str>) -> ConfigResult<bool> {
        Config::contains(self, name)
    }

    /// Reads a property using strict value conversion.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Strict target type supported by the stored value.
    ///
    /// # Parameters
    ///
    /// * `name` - Canonical property name whose value is read.
    ///
    /// # Returns
    ///
    /// The exact typed value on success.
    ///
    /// # Errors
    ///
    /// Returns a missing-property, invalid-key, or type-mismatch error.
    #[inline]
    fn get_strict<T>(&self, name: impl AsRef<str>) -> ConfigResult<T>
    where
        T: StrictValueRead,
    {
        Config::get_strict(self, name)
    }

    /// Reads each property value as a list using strict conversion.
    ///
    /// # Type Parameters
    ///
    /// * `T` - Strict element type supported by each stored value.
    ///
    /// # Parameters
    ///
    /// * `name` - Canonical property name whose values are read.
    ///
    /// # Returns
    ///
    /// All stored values when each has the requested exact type.
    ///
    /// # Errors
    ///
    /// Returns a missing-property or type-mismatch error.
    #[inline]
    fn get_list_strict<T>(&self, name: impl AsRef<str>) -> ConfigResult<Vec<T>>
    where
        T: StrictValueRead,
    {
        Config::get_list_strict(self, name)
    }

    /// Checks whether any property name starts with the supplied prefix.
    ///
    /// # Parameters
    ///
    /// * `prefix` - Name prefix to search for among stored properties.
    ///
    /// # Returns
    ///
    /// Whether any stored property name starts with `prefix`.
    #[inline]
    fn contains_key_prefix(&self, prefix: &str) -> bool {
        Config::contains_key_prefix(self, prefix)
    }

    /// Checks whether the path has visible descendant properties.
    ///
    /// # Parameters
    ///
    /// * `path` - Canonical section path to check.
    ///
    /// # Returns
    ///
    /// Whether the path has visible descendant properties.
    ///
    /// # Errors
    ///
    /// Returns an error when `path` is not a valid section path.
    #[inline]
    fn contains_section(&self, path: &str) -> ConfigResult<bool> {
        Config::contains_section(self, path)
    }

    /// Iterates over properties whose names start with the supplied prefix.
    ///
    /// # Parameters
    ///
    /// * `prefix` - Name prefix used to select yielded properties.
    ///
    /// # Returns
    ///
    /// An iterator over matching properties in canonical order.
    #[inline]
    fn iter_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = (&'a str, &'a Property)> + 'a {
        Config::iter_prefix(self, prefix)
    }

    /// Iterates over every property in canonical name order.
    ///
    /// # Returns
    ///
    /// An iterator over all stored properties in canonical order.
    #[inline]
    fn iter<'a>(&'a self) -> impl Iterator<Item = (&'a str, &'a Property)> + 'a {
        Config::iter(self)
    }

    /// Creates a read-only section rooted at the supplied canonical path.
    ///
    /// # Parameters
    ///
    /// * `path` - Canonical root-relative section path.
    ///
    /// # Returns
    ///
    /// A read-only section rooted at `path`.
    ///
    /// # Errors
    ///
    /// Returns an error when `path` is not a valid section path.
    #[inline]
    fn section(&self, path: &str) -> ConfigResult<ConfigSection<'_>> {
        Config::section(self, path)
    }
}
