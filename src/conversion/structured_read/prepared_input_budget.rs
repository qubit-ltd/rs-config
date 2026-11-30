// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Complete logical-input admission, independent of target conversion usage.

use std::fmt::Display;
use std::fmt::Write;

use qubit_budget::MeasuredBudgetError;
use qubit_budget::ResourceBudget;
use qubit_budget::ResourceQuantity;
use qubit_budget::json::JsonMeasurement;
use qubit_budget::json::JsonValueBudget;
use qubit_datatype::ConversionLimits;
use qubit_datatype::ConversionResource;
use qubit_datatype::DataConversionError;
use qubit_datatype::DataConverter;
use qubit_datatype::DataListConversionError;
use qubit_datatype::DataType;
use qubit_datatype::InvalidValueReason;
use qubit_value::ValueError;
use qubit_value::ValueRef;

use super::internal::counting_writer::CountingWriter;
use super::prepared_read::PreparedConfigRead;
use super::traversal;
use super::traversal::ReadView;
use super::traversal::Visit;
use crate::ConfigError;
use crate::ConfigResult;
use crate::ReadPolicy;

/// Independent admission counters for the prepared logical input.
///
/// The structure budget measures the selected, expanded projection's JSON
/// shape, while the input budget counts UTF-8 bytes from keys and text values.
/// Target conversion has its own leaf session and does not consume these
/// admission counters.
pub(super) struct PreparedInputBudget<'a> {
    /// Read policy supplying the structured and operation-level limits.
    options: &'a ReadPolicy,
    /// Cumulative JSON shape budget for the selected, expanded logical input,
    /// including collection nodes, keys, scalar shapes, and payload bytes.
    structure: JsonValueBudget<ConversionResource, u64>,
    /// Cumulative UTF-8 source-text byte budget, charged independently of the
    /// JSON shape budget and of later target conversion.
    input: ResourceBudget<ConversionResource, u64>,
}

impl<'a> PreparedInputBudget<'a> {
    /// Creates independent input and structure budgets from one read policy.
    ///
    /// These budgets admit the complete prepared input before target
    /// conversion; they are separate from the leaf `ConversionSession` used
    /// while parsing individual values.
    ///
    /// # Parameters
    ///
    /// * `options` - Read policy that supplies the independent resource limits.
    ///
    /// # Returns
    ///
    /// A fresh pair of budgets initialized from the policy's current limits.
    pub(super) fn new(options: &'a ReadPolicy) -> Self {
        let limits = options.conversion_limits();
        let value_limits = (*limits.structured().value())
            .into_builder()
            .structure_limits(
                limits
                    .structured()
                    .value()
                    .structure_limits()
                    .to_builder()
                    .nodes_limit(*limits.operation().structured_nodes_limit())
                    .build(),
            )
            .payload_bytes_limit(*limits.operation().structured_payload_bytes_limit())
            .build();
        Self {
            options,
            structure: JsonValueBudget::new(value_limits),
            input: ResourceBudget::from_limit(*limits.operation().input_bytes_limit()),
        }
    }

    /// Admits the input, key, and value represented by one traversal visit.
    ///
    /// The structure budget covers the logical JSON shape. The separate input
    /// budget counts UTF-8 text bytes; an overlay override counts its owned
    /// text as input. Neither budget is the leaf target-conversion session.
    ///
    /// The optional text override is owned overlay content and is charged as
    /// input text. This admission is independent from conversion work later
    /// performed by a target parser.
    ///
    /// # Parameters
    ///
    /// * `visit` - Current value, key, path, and source-position metadata.
    /// * `text_override` - `Some(text)` charges owned overlay text; `None`
    ///   admits the value from the traversal visit.
    ///
    /// # Returns
    ///
    /// `Ok(())` when the visit and any overlay text fit their applicable
    /// budgets.
    ///
    /// # Errors
    ///
    /// Returns a budget or conversion error with the visit's diagnostic
    /// context.
    pub(super) fn admit_visit(&mut self, visit: &Visit<'_>, text_override: Option<&str>) -> ConfigResult<()> {
        if let Some(key) = visit.key {
            self.input(key, visit)?;
            self.admit(JsonMeasurement::Key { bytes: key.len() }, visit)?;
        }
        if let Some(text) = text_override {
            return self.text(text, visit);
        }
        match visit.value {
            ReadView::Scalar(value) => self.scalar(value, visit),
            ReadView::Text(value) => self.text(value, visit),
            ReadView::Missing(_) | ReadView::Json(serde_json::Value::Null) => {
                self.admit(JsonMeasurement::Null { depth: visit.depth }, visit)
            }
            ReadView::Json(serde_json::Value::Bool(_)) => {
                self.admit(JsonMeasurement::Boolean { depth: visit.depth }, visit)
            }
            ReadView::Json(serde_json::Value::String(value)) => self.text(value, visit),
            ReadView::Json(serde_json::Value::Number(value)) => self.display(value, true, visit),
            ReadView::Collection(values) => self.admit(
                JsonMeasurement::Array {
                    depth: visit.depth,
                    items: values.len(),
                },
                visit,
            ),
            ReadView::Json(serde_json::Value::Array(values)) => self.admit(
                JsonMeasurement::Array {
                    depth: visit.depth,
                    items: values.len(),
                },
                visit,
            ),
            ReadView::Json(serde_json::Value::Object(values)) => self.admit(
                JsonMeasurement::Object {
                    depth: visit.depth,
                    entries: values.len(),
                },
                visit,
            ),
            ReadView::Object(values) => self.admit(
                JsonMeasurement::Object {
                    depth: visit.depth,
                    entries: values.len(),
                },
                visit,
            ),
            ReadView::StringMap(values) => self.admit(
                JsonMeasurement::Object {
                    depth: visit.depth,
                    entries: values.len(),
                },
                visit,
            ),
        }
    }

    /// Admits one JSON shape measurement as a structure-budget transaction.
    ///
    /// A failed measurement does not commit its structural charge. Previously
    /// committed input-byte charges remain consumed.
    ///
    /// # Parameters
    ///
    /// * `measurement` - JSON shape or payload charge for the current value.
    /// * `visit` - Source metadata used to attach path and index on rejection.
    ///
    /// # Returns
    ///
    /// `Ok(())` when the measurement is committed to the structure budget.
    ///
    /// # Errors
    ///
    /// Returns a budget error when the measurement exceeds a configured limit.
    fn admit(&mut self, measurement: JsonMeasurement, visit: &Visit<'_>) -> ConfigResult<()> {
        let mut transaction = self.structure.transaction();
        transaction
            .try_admit(measurement)
            .and_then(|()| transaction.commit())
            .map_err(|error| budget_error(visit, error))
    }

    /// Charges the UTF-8 byte length of source text to the independent input
    /// budget.
    ///
    /// # Parameters
    ///
    /// * `text` - UTF-8 source text whose bytes are charged.
    /// * `visit` - Source metadata used to report a rejected charge.
    ///
    /// # Returns
    ///
    /// `Ok(())` when all UTF-8 bytes fit the input budget.
    ///
    /// # Errors
    ///
    /// Returns a budget error when the input-byte limit is exceeded.
    fn input(&mut self, text: &str, visit: &Visit<'_>) -> ConfigResult<()> {
        self.input
            .try_consume_usize(text.len())
            .map_err(|error| budget_error(visit, error))
    }

    /// Charges text bytes and admits the text's JSON string shape.
    ///
    /// # Parameters
    ///
    /// * `text` - UTF-8 text charged to both budgets.
    /// * `visit` - Source metadata used for depth and diagnostic context.
    ///
    /// # Returns
    ///
    /// `Ok(())` when the text fits both budgets.
    ///
    /// # Errors
    ///
    /// Returns a budget error when either applicable limit is exceeded.
    fn text(&mut self, text: &str, visit: &Visit<'_>) -> ConfigResult<()> {
        self.input(text, visit)?;
        self.admit(
            JsonMeasurement::String {
                depth: visit.depth,
                bytes: text.len(),
            },
            visit,
        )
    }

    /// Counts formatted text without producing a complete intermediate copy.
    ///
    /// # Parameters
    ///
    /// * `value` - Displayable scalar rendered into the bounded counting sink.
    /// * `number` - Whether the rendered representation is a JSON number.
    /// * `visit` - Source metadata used for depth and error reporting.
    ///
    /// # Returns
    ///
    /// `Ok(())` when the formatted representation fits its applicable budgets.
    ///
    /// # Errors
    ///
    /// Returns a budget or conversion error when formatting or admission fails.
    fn display(&mut self, value: &impl Display, number: bool, visit: &Visit<'_>) -> ConfigResult<()> {
        let probe = if number {
            JsonMeasurement::Number {
                depth: visit.depth,
                bytes: 0,
            }
        } else {
            JsonMeasurement::String {
                depth: visit.depth,
                bytes: 0,
            }
        };
        self.structure
            .transaction()
            .try_admit(probe)
            .map_err(|error| budget_error(visit, error))?;
        let limits = self.options.conversion_limits();
        let mut bound = ResourceBudget::from_limit(*limits.operation().structured_payload_bytes_limit());
        if let Err(error) = bound.try_consume(self.structure.used_payload_bytes().unwrap_or(0)) {
            return Err(budget_error(visit, error.into()));
        }
        let text = ResourceBudget::from_limit(*limits.structured().max_text_bytes_limit());
        if text.remaining() < bound.remaining() {
            bound = text;
        }
        let initial = bound.used();
        let mut writer = CountingWriter {
            budget: bound,
            error: None,
        };
        let formatted = write!(&mut writer, "{value}");
        if let Some(error) = writer.error {
            return Err(budget_error(visit, error));
        }
        formatted.map_err(|_| conversion_error(visit, InvalidValueReason::OutOfRange))?;
        let bytes = match usize::try_from_u64(writer.budget.used() - initial) {
            Ok(bytes) => bytes,
            Err(error) => {
                return Err(budget_error(
                    visit,
                    MeasuredBudgetError::quantity(ConversionResource::StructuredPayloadBytes, error),
                ));
            }
        };
        self.admit(
            if number {
                JsonMeasurement::Number {
                    depth: visit.depth,
                    bytes,
                }
            } else {
                JsonMeasurement::String {
                    depth: visit.depth,
                    bytes,
                }
            },
            visit,
        )
    }

    /// Converts a stored scalar shape into its corresponding JSON budget
    /// measurement.
    ///
    /// # Parameters
    ///
    /// * `value` - Native scalar whose representation is charged.
    /// * `visit` - Source metadata used to charge depth and report errors.
    ///
    /// # Returns
    ///
    /// `Ok(())` when the scalar's JSON representation is admitted.
    ///
    /// # Errors
    ///
    /// Returns a budget or conversion error when the scalar cannot be admitted.
    fn scalar(&mut self, value: ValueRef<'_>, visit: &Visit<'_>) -> ConfigResult<()> {
        match value {
            ValueRef::Unset(_) => self.admit(JsonMeasurement::Null { depth: visit.depth }, visit),
            ValueRef::Bool(_) => self.admit(JsonMeasurement::Boolean { depth: visit.depth }, visit),
            ValueRef::String(value) => self.text(value, visit),
            ValueRef::Char(value) => self.display(&value, false, visit),
            ValueRef::Int8(value) => self.display(&value, true, visit),
            ValueRef::Int16(value) => self.display(&value, true, visit),
            ValueRef::Int32(value) => self.display(&value, true, visit),
            ValueRef::Int64(value) => self.display(&value, true, visit),
            ValueRef::UInt8(value) => self.display(&value, true, visit),
            ValueRef::UInt16(value) => self.display(&value, true, visit),
            ValueRef::UInt32(value) => self.display(&value, true, visit),
            ValueRef::UInt64(value) => self.display(&value, true, visit),
            ValueRef::Int128(value) => self.display(&value, false, visit),
            ValueRef::UInt128(value) => self.display(&value, false, visit),
            ValueRef::Float32(value) => {
                let number: serde_json::Number = value
                    .to_string()
                    .parse()
                    .map_err(|_| conversion_error(visit, InvalidValueReason::NonFinite))?;
                self.display(&number, true, visit)
            }
            ValueRef::Float64(value) => {
                let number = serde_json::Number::from_f64(value)
                    .ok_or_else(|| conversion_error(visit, InvalidValueReason::NonFinite))?;
                self.display(&number, true, visit)
            }
            #[cfg(feature = "num-bigint")]
            ValueRef::BigInteger(value) => {
                self.options
                    .conversion_limits()
                    .numeric()
                    .big_integer()
                    .check(value)
                    .map_err(|error| budget_error(visit, error))?;
                self.display(&value, false, visit)
            }
            #[cfg(feature = "bigdecimal")]
            ValueRef::BigDecimal(value) => {
                self.options
                    .conversion_limits()
                    .numeric()
                    .big_decimal()
                    .check(value)
                    .map_err(|error| budget_error(visit, error))?;
                self.display(&value, false, visit)
            }
            #[cfg(feature = "time")]
            ValueRef::Date(value) => self.projected_text(DataConverter::from(value), visit),
            #[cfg(feature = "time")]
            ValueRef::Time(value) => self.projected_text(DataConverter::from(value), visit),
            #[cfg(feature = "time")]
            ValueRef::DateTime(value) => self.projected_text(DataConverter::from(value), visit),
            #[cfg(feature = "time")]
            ValueRef::Instant(value) => self.projected_text(DataConverter::from(value), visit),
            #[cfg(feature = "url")]
            ValueRef::Url(value) => self.display(&value, false, visit),
            ValueRef::Duration(value) => {
                self.projected_text(DataConverter::from(value), visit)
            }
            _ => Err(source_error(
                visit,
                DataConversionError::unsupported(DataConverter::from(value).data_type(), DataType::Json),
            )),
        }
    }

    /// Measures canonical text produced by the scalar's structured projection.
    ///
    /// # Parameters
    ///
    /// * `value` - Scalar converter whose canonical text is projected.
    /// * `visit` - Source metadata used for limits and diagnostics.
    ///
    /// # Returns
    ///
    /// `Ok(())` when the projected text fits the complete input's structure
    /// budget.
    ///
    /// # Errors
    ///
    /// Returns a formatting, conversion, or structured-budget error with the
    /// visit's source context.
    fn projected_text(&mut self, value: DataConverter<'_>, visit: &Visit<'_>) -> ConfigResult<()> {
        let limits = formatting_limits(self.options.conversion_limits());
        let text = value
            .to_with::<String>(self.options.conversion_policy(), &limits)
            .map_err(|error| source_error(visit, error))?;
        self.admit(
            JsonMeasurement::String {
                depth: visit.depth,
                bytes: text.len(),
            },
            visit,
        )
    }
}

/// Determines the source value type used to describe a projection error.
///
/// # Parameters
///
/// * `visit` - Traversal metadata containing the current borrowed value.
///
/// # Returns
///
/// The source data type represented by the current traversal value.
fn data_type(visit: &Visit<'_>) -> DataType {
    match visit.value {
        ReadView::Scalar(value) => DataConverter::from(value).data_type(),
        ReadView::Collection(value) => value.data_type(),
        ReadView::StringMap(_) => DataType::StringMap,
        ReadView::Text(_) => DataType::String,
        ReadView::Missing(value) => value.source_type().unwrap_or(DataType::Json),
        _ => DataType::Json,
    }
}

/// Adds the visited key and source index to a measured budget error.
///
/// # Parameters
///
/// * `visit` - Current traversal location for the failed resource charge.
/// * `source` - Budget failure describing the rejected resource measurement.
///
/// # Returns
///
/// A configuration error preserving the visit path and source index.
fn budget_error(visit: &Visit<'_>, source: MeasuredBudgetError<ConversionResource, u64>) -> ConfigError {
    ConfigError::from((
        visit.path.as_ref(),
        ValueError::JsonProjectionLimit {
            data_type: data_type(visit),
            source_index: visit.source_index(),
            source,
        },
    ))
}

/// Builds a value-conversion error with the visited key and source index.
///
/// # Parameters
///
/// * `visit` - Current source location and optional outer collection index.
/// * `reason` - Invalid representation category for the converted scalar.
///
/// # Returns
///
/// A conversion error preserving the visit's diagnostic context.
fn conversion_error(visit: &Visit<'_>, reason: InvalidValueReason) -> ConfigError {
    source_error(
        visit,
        DataConversionError::invalid(data_type(visit), DataType::Json, reason),
    )
}

/// Wraps a conversion failure with its key and optional collection index.
///
/// # Parameters
///
/// * `visit` - Current source location and optional outer collection index.
/// * `source` - Underlying scalar conversion failure.
///
/// # Returns
///
/// A configuration error retaining the source index when one is present.
fn source_error(visit: &Visit<'_>, source: DataConversionError) -> ConfigError {
    match visit.source_index() {
        Some(source_index) => ConfigError::from((
            visit.path.as_ref(),
            ValueError::from(DataListConversionError::new(source_index, source)),
        )),
        None => ConfigError::from_data_conversion_error(&visit.path, source),
    }
}

/// Rich natural-input rendering consumes the input allowance, not the final
/// target's output allowance. Both remain bounded by their real resource
/// domain.
///
/// # Parameters
///
/// * `limits` - Conversion limits whose payload and text bounds are applied.
///
/// # Returns
///
/// A cloned limits value whose output bound is set to the structured payload
/// limit.
fn formatting_limits(limits: &ConversionLimits) -> ConversionLimits {
    limits
        .clone()
        .into_builder()
        .operation_limits(
            (*limits.operation())
                .into_builder()
                .max_output_bytes(limits.operation().max_structured_payload_bytes())
                .build(),
        )
        .build()
}

/// Admits the complete selected logical input before the target visitor runs.
///
/// Every call creates fresh input and structure budgets, independent of the
/// leaf conversion session. A nonempty overlay selects replacement text at
/// its source locations; all other values remain borrowed from the input.
/// The current preparation flow calls this function before building overlays,
/// so this pass admits the original input. Interpolation admits expanded
/// input separately with its own counters, including ignored fields.
/// This function does not modify the prepared tree or retain budget state.
///
/// # Parameters
///
/// * `prepared` - Complete selected input and any already prepared overlays.
/// * `options` - Read policy supplying operation and structured-input limits.
///
/// # Returns
///
/// `Ok(())` when every visited value fits the applicable admission limits.
///
/// # Errors
///
/// Returns an input-budget, representation, or rendering conversion error,
/// retaining the diagnostic path and original collection index when known.
pub(super) fn admit_input(prepared: &PreparedConfigRead<'_>, options: &ReadPolicy) -> ConfigResult<()> {
    let mut budget = PreparedInputBudget::new(options);
    traversal::walk(prepared, !prepared.overlays.is_empty(), |visit| {
        let text = visit
            .location
            .as_ref()
            .and_then(|location| prepared.overlays.get(location));
        budget.admit_visit(visit, text.map(String::as_str))
    })
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::fmt;
    use std::fmt::Display;

    use super::PreparedInputBudget;
    use super::ReadView;
    use super::Visit;
    use crate::ReadPolicy;

    struct FailsFormatting;

    impl Display for FailsFormatting {
        fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
            Err(fmt::Error)
        }
    }

    #[test]
    fn test_formatting_failure_becomes_a_conversion_error() {
        let options = ReadPolicy::builder().build();
        let visit = Visit {
            value: ReadView::Text("value"),
            location: None,
            path: Cow::Borrowed("value"),
            depth: 0,
            key: None,
            original_index: None,
        };
        let mut budget = PreparedInputBudget::new(&options);
        assert!(budget.display(&FailsFormatting, false, &visit).is_err());
    }
}
