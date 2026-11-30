// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================

#[cfg(feature = "bigdecimal")]
use std::str::FromStr;
use std::time::Duration;

#[cfg(feature = "bigdecimal")]
use bigdecimal::BigDecimal;
#[cfg(feature = "num-bigint")]
use num_bigint::BigInt;
#[cfg(feature = "time")]
use qubit_config::ConfigDeserializeOptions;
#[cfg(feature = "time")]
use qubit_config::ConfigSerdeExt;
#[cfg(feature = "time")]
use qubit_config::UnknownFieldPolicy;
#[cfg(feature = "time")]
use qubit_datatype::ConversionLimits;
#[cfg(feature = "time")]
use qubit_datatype::ConversionOperationLimits;
#[cfg(feature = "time")]
use qubit_datatype::StructuredConversionLimits;
#[cfg(feature = "time")]
use time::Date;
#[cfg(feature = "time")]
use time::Month;
#[cfg(feature = "time")]
use time::PrimitiveDateTime;
#[cfg(feature = "time")]
use time::Time;
#[cfg(feature = "time")]
use time::UtcDateTime;
#[cfg(feature = "url")]
use url::Url;

use crate::Config;
use crate::ConfigError;
use crate::DataConversionError;
use crate::DataType;
use crate::Deserialize;
use crate::DurationConversionPolicy;
use crate::DurationRoundingPolicy;
use crate::DurationUnit;
use crate::InvalidValueReason;
use crate::MultiValues;
use crate::Property;
use crate::ReadPolicy;
use crate::Value;

#[cfg(feature = "time")]
mod temporal_string_adapter {
    use serde::Deserialize;
    use serde::Deserializer;
    use serde::de::Error;
    use time::Date;
    use time::PrimitiveDateTime;
    use time::Time;
    use time::UtcDateTime;

    pub(super) fn date<'de, D>(deserializer: D) -> Result<Date, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        Date::parse(&text, &time::format_description::well_known::Iso8601::DEFAULT).map_err(D::Error::custom)
    }

    pub(super) fn time<'de, D>(deserializer: D) -> Result<Time, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        Time::parse(&text, &time::format_description::well_known::Iso8601::DEFAULT).map_err(D::Error::custom)
    }

    pub(super) fn datetime<'de, D>(deserializer: D) -> Result<PrimitiveDateTime, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        PrimitiveDateTime::parse(&text, &time::format_description::well_known::Iso8601::DEFAULT)
            .map_err(D::Error::custom)
    }

    pub(super) fn instant<'de, D>(deserializer: D) -> Result<UtcDateTime, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        UtcDateTime::parse(&text, &time::format_description::well_known::Rfc3339).map_err(D::Error::custom)
    }
}

#[cfg(feature = "time")]
#[derive(Deserialize)]
struct AdaptedTemporalFields {
    #[serde(deserialize_with = "temporal_string_adapter::date")]
    date: Date,
    #[serde(deserialize_with = "temporal_string_adapter::time")]
    time: Time,
    #[serde(deserialize_with = "temporal_string_adapter::datetime")]
    datetime: PrimitiveDateTime,
    #[serde(deserialize_with = "temporal_string_adapter::instant")]
    instant: UtcDateTime,
}

/// Captures a deserialized property as JSON for shape assertions.
#[derive(Deserialize, Debug, PartialEq)]
struct AnyStruct {
    val: serde_json::Value,
}

/// Builds a config containing one collection-shaped property.
fn config_with_mv(key: &str, mv: MultiValues) -> Config {
    let mut config = Config::new();
    let property = Property::new(key, mv).expect("the test property key should be canonical");
    config.insert_property(key, property).unwrap();
    config
}

/// Builds a config containing one scalar-shaped property.
fn config_with_value(key: &str, value: Value) -> Config {
    let mut config = Config::new();
    let property = Property::new(key, value).expect("the test property key should be canonical");
    config.insert_property(key, property).unwrap();
    config
}

#[test]
fn test_deserialize_bool_single() {
    let mut config = Config::new();
    config.set("x.val", true).unwrap();
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::Value::Bool(true));
}

#[test]
fn test_deserialize_bool_multi() {
    let mut config = Config::new();
    config.set("x.val", vec![true, false]).unwrap();
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!([true, false]));
}

#[test]
fn test_deserialize_int8() {
    let config = config_with_value("x.val", Value::Int8(42i8));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!(42));
}

#[test]
fn test_deserialize_int16() {
    let config = config_with_value("x.val", Value::Int16(1000i16));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!(1000));
}

#[test]
fn test_deserialize_int32() {
    let config = config_with_value("x.val", Value::Int32(8080i32));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!(8080));
}

#[test]
fn test_deserialize_int64() {
    let config = config_with_value("x.val", Value::Int64(9999i64));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!(9999));
}

#[test]
fn test_deserialize_uint8() {
    let config = config_with_value("x.val", Value::UInt8(255u8));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!(255));
}

#[test]
fn test_deserialize_uint16() {
    let config = config_with_value("x.val", Value::UInt16(1000u16));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!(1000));
}

#[test]
fn test_deserialize_uint32() {
    let config = config_with_value("x.val", Value::UInt32(42u32));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!(42));
}

#[test]
fn test_deserialize_uint64() {
    let config = config_with_value("x.val", Value::UInt64(42u64));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!(42));
}

#[test]
fn test_deserialize_float32() {
    let config = config_with_value("x.val", Value::Float32(1.5f32));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert!(s.val.is_number());
}

#[test]
fn test_deserialize_float64() {
    let config = config_with_value("x.val", Value::Float64(1.5f64));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert!(s.val.is_number());
}

#[test]
fn test_deserialize_float32_nan_is_rejected() {
    let config = config_with_mv("x.val", MultiValues::Float32(vec![f32::NAN]));
    let error = config.deserialize::<AnyStruct>("x").unwrap_err();

    let ConfigError::ConversionError {
        key,
        source_index,
        source,
    } = error
    else {
        panic!("expected a conversion error");
    };
    assert_eq!(key, "x.val[0]");
    assert_eq!(source_index, Some(0));
    assert_eq!(
        source,
        DataConversionError::invalid(DataType::Float32, DataType::Json, InvalidValueReason::NonFinite,)
    );
}

#[test]
fn test_deserialize_float64_infinity_is_rejected_with_source_index() {
    let config = config_with_mv("x.val", MultiValues::Float64(vec![1.0, f64::INFINITY]));
    let error = config.deserialize::<AnyStruct>("x").unwrap_err();

    let ConfigError::ConversionError {
        key,
        source_index,
        source,
    } = error
    else {
        panic!("expected a conversion error");
    };
    assert_eq!(key, "x.val[1]");
    assert_eq!(source_index, Some(1));
    assert_eq!(
        source,
        DataConversionError::invalid(DataType::Float64, DataType::Json, InvalidValueReason::NonFinite,)
    );
}

#[test]
fn test_deserialize_duration() {
    let config = config_with_value("x.val", Value::Duration(Duration::from_millis(500)));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!("500ms"));
}

#[test]
fn test_deserialize_duration_rejects_implicit_precision_loss() {
    let config = config_with_value("x.val", Value::Duration(Duration::from_micros(1500)));
    let error = config.deserialize::<AnyStruct>("x").unwrap_err();

    assert!(matches!(
        error,
        ConfigError::ConversionError { source, .. }
            if source.reason() == Some(&InvalidValueReason::PrecisionLoss)
    ));
}

#[test]
fn test_deserialize_duration_allows_explicit_half_up_rounding() {
    let mut config = config_with_value("x.val", Value::Duration(Duration::from_micros(1500)));
    config.set_default_read_policy(
        ReadPolicy::builder()
            .duration_policy(
                DurationConversionPolicy::builder()
                    .rounding_policy(DurationRoundingPolicy::HalfUp)
                    .build(),
            )
            .build(),
    );

    let value: AnyStruct = config.deserialize("x").unwrap();

    assert_eq!(value.val, serde_json::json!("2ms"));
}

#[test]
fn test_deserialize_duration_honors_output_unit() {
    let mut config = config_with_value("x.val", Value::Duration(Duration::from_micros(1500)));
    config.set_default_read_policy(
        ReadPolicy::builder()
            .duration_policy(
                DurationConversionPolicy::builder()
                    .output_unit(DurationUnit::Microseconds)
                    .build(),
            )
            .build(),
    );

    let value: AnyStruct = config.deserialize("x").unwrap();

    assert_eq!(value.val, serde_json::json!("1500µs"));
}

#[cfg(feature = "url")]
#[test]
fn test_deserialize_url() {
    let url = Url::parse("https://example.com").unwrap();
    let config = config_with_value("x.val", Value::new(url));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert!(s.val.as_str().unwrap().contains("example.com"));
}

#[test]
fn test_deserialize_string_map_single() {
    let mut map = std::collections::HashMap::new();
    map.insert("key".to_string(), "value".to_string());
    let config = config_with_value("x.val", Value::StringMap(map));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert!(s.val.is_object());
    assert_eq!(s.val["key"], serde_json::json!("value"));
}

#[test]
fn test_deserialize_string_map_multi() {
    let mut map1 = std::collections::HashMap::new();
    map1.insert("k1".to_string(), "v1".to_string());
    let mut map2 = std::collections::HashMap::new();
    map2.insert("k2".to_string(), "v2".to_string());
    let config = config_with_mv("x.val", MultiValues::StringMap(vec![map1, map2]));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!([{"k1": "v1"}, {"k2": "v2"}]));
}

#[test]
fn test_deserialize_json_single() {
    let json_val = serde_json::json!({"nested": true});
    let config = config_with_value("x.val", Value::Json(json_val.clone()));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, json_val);
}

#[test]
fn test_deserialize_json_multi() {
    let j1 = serde_json::json!(1);
    let j2 = serde_json::json!(2);
    let config = config_with_mv("x.val", MultiValues::Json(vec![j1, j2]));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!([1, 2]));
}

#[test]
fn test_deserialize_char() {
    let config = config_with_value("x.val", Value::Char('A'));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!("A"));
}

#[cfg(feature = "num-bigint")]
#[test]
fn test_deserialize_big_integer() {
    for expected in [
        "12345678901234567",
        "123456789012345678901234567890",
        "-123456789012345678901234567890",
    ] {
        let big = BigInt::parse_bytes(expected.as_bytes(), 10).unwrap();
        let config = config_with_value("x.val", Value::BigInteger(big));
        let s: AnyStruct = config.deserialize("x").unwrap();
        assert_eq!(s.val, serde_json::json!(expected));
    }
}

#[cfg(feature = "bigdecimal")]
#[test]
fn test_deserialize_big_decimal() {
    let dec = BigDecimal::from_str("3.14159265358979").unwrap();
    let config = config_with_value("x.val", Value::BigDecimal(dec));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!("3.14159265358979"));
}

#[cfg(feature = "time")]
#[test]
fn test_deserialize_datetime() {
    for (input, expected) in [
        ("2026-04-09 12:00:00", "2026-04-09T12:00:00"),
        ("2026-04-09 12:00:00.123", "2026-04-09T12:00:00.123"),
    ] {
        let dt = PrimitiveDateTime::parse(
            &input.replace(" ", "T"),
            &time::format_description::well_known::Iso8601::DEFAULT,
        )
        .unwrap();
        let config = config_with_value("x.val", Value::DateTime(dt));
        let s: AnyStruct = config.deserialize("x").unwrap();
        assert_eq!(s.val, serde_json::json!(expected));
    }
}

#[cfg(feature = "time")]
#[test]
fn test_deserialize_date() {
    let d = Date::from_calendar_date(2026, Month::try_from(4).unwrap(), 9).unwrap();
    let config = config_with_value("x.val", Value::Date(d));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!("2026-04-09"));
}

#[cfg(feature = "time")]
#[test]
fn test_deserialize_time() {
    for (millis, expected) in [(0, "12:00:00"), (123, "12:00:00.123")] {
        let time = Time::from_hms_milli(12, 0, 0, millis).unwrap();
        let config = config_with_value("x.val", Value::Time(time));
        let s: AnyStruct = config.deserialize("x").unwrap();
        assert_eq!(s.val, serde_json::json!(expected));
    }
}

#[cfg(feature = "time")]
#[test]
fn test_deserialize_instant() {
    for (input, expected) in [
        ("2026-04-09T12:00:00Z", "2026-04-09T12:00:00+00:00"),
        ("2026-04-09T12:00:00.123Z", "2026-04-09T12:00:00.123+00:00"),
    ] {
        let instant: UtcDateTime = UtcDateTime::parse(input, &time::format_description::well_known::Rfc3339).unwrap();
        let config = config_with_value("x.val", Value::Instant(instant));
        let s: AnyStruct = config.deserialize("x").unwrap();
        assert_eq!(s.val, serde_json::json!(expected));
    }
}

#[cfg(feature = "time")]
#[test]
fn test_structured_temporal_budget_uses_canonical_projection() {
    let date = Date::from_calendar_date(2026, Month::April, 9).unwrap();
    let time = Time::from_hms(12, 0, 0).unwrap();
    let datetime = PrimitiveDateTime::new(date, time);
    let instant: UtcDateTime = datetime.assume_utc().into();
    let cases = [
        (Value::Date(date), 10),
        (Value::Time(time), 8),
        (Value::Time(Time::from_hms_milli(12, 0, 0, 123).unwrap()), 12),
        (Value::DateTime(datetime), 19),
        (Value::Instant(instant), 25),
    ];
    for (value, bytes) in cases {
        let mut config = config_with_value("x.val", value);
        config.set_default_read_policy(
            ReadPolicy::builder()
                .conversion_limits(
                    ConversionLimits::builder()
                        .operation_limits(
                            ConversionOperationLimits::builder()
                                .max_structured_payload_bytes(bytes)
                                .build(),
                        )
                        .build(),
                )
                .build(),
        );
        let result = config.deserialize::<serde_json::Value>("x.val");
        assert!(result.is_ok(), "value at {bytes} bytes: {result:?}");
        config.set_default_read_policy(
            ReadPolicy::builder()
                .conversion_limits(
                    ConversionLimits::builder()
                        .operation_limits(
                            ConversionOperationLimits::builder()
                                .max_structured_payload_bytes(bytes - 1)
                                .build(),
                        )
                        .build(),
                )
                .build(),
        );
        assert!(config.deserialize::<serde_json::Value>("x.val").is_err());
    }
}

#[cfg(feature = "time")]
#[test]
fn test_structured_temporal_single_text_limit_uses_projected_bytes() {
    let date = Date::from_calendar_date(2026, Month::April, 9).unwrap();
    let time = Time::from_hms(12, 0, 0).unwrap();
    let datetime = PrimitiveDateTime::new(date, time);
    let instant: UtcDateTime = datetime.assume_utc().into();
    for (value, key, projection) in [
        (Value::Date(date), "date", "2026-04-09"),
        (Value::Time(time), "time", "12:00:00"),
        (
            Value::Time(Time::from_hms_milli(12, 0, 0, 123).unwrap()),
            "fractional-time",
            "12:00:00.123",
        ),
        (Value::DateTime(datetime), "datetime", "2026-04-09T12:00:00"),
        (Value::Instant(instant), "instant", "2026-04-09T12:00:00+00:00"),
    ] {
        let bytes = projection.len();
        let mut config = config_with_value(key, value);
        for (limit, expected_success) in [(bytes, true), (bytes - 1, false)] {
            config.set_default_read_policy(
                ReadPolicy::builder()
                    .conversion_limits(
                        ConversionLimits::builder()
                            .structured_limits(
                                StructuredConversionLimits::builder()
                                    .max_text_bytes(u64::try_from(limit).unwrap())
                                    .build(),
                            )
                            .build(),
                    )
                    .build(),
            );
            let result = config.deserialize::<serde_json::Value>(key);
            assert_eq!(result.is_ok(), expected_success, "{key} at {limit} bytes: {result:?}");
            if let Ok(value) = result {
                assert_eq!(value, serde_json::json!(projection));
            }
        }
    }
}

#[cfg(feature = "time")]
#[test]
fn test_structured_temporal_cumulative_budget_includes_date_time_and_utc_instant() {
    let date = Date::from_calendar_date(2026, Month::April, 9).unwrap();
    let time = Time::from_hms(12, 0, 0).unwrap();
    let datetime = PrimitiveDateTime::new(date, time);
    let instant: UtcDateTime = datetime.assume_utc().into();
    let mut config = Config::new();
    config.set("date", date).unwrap();
    config.set("time", time).unwrap();
    config.set("datetime", datetime).unwrap();
    config.set("instant", instant).unwrap();
    for (limit, expected_success) in [(85, true), (84, false)] {
        config.set_default_read_policy(
            ReadPolicy::builder()
                .conversion_limits(
                    ConversionLimits::builder()
                        .operation_limits(
                            ConversionOperationLimits::builder()
                                .max_structured_payload_bytes(limit)
                                .build(),
                        )
                        .build(),
                )
                .build(),
        );
        let result = config.deserialize::<serde_json::Value>("");
        assert_eq!(
            result.is_ok(),
            expected_success,
            "cumulative payload at {limit} bytes: {result:?}"
        );
    }
}

#[cfg(feature = "time")]
#[test]
fn test_structured_temporal_collection_budget_and_section_delegation() {
    let mut config = Config::new();
    config
        .set(
            "group.times",
            vec![
                Time::from_hms(12, 0, 0).unwrap(),
                Time::from_hms_milli(12, 0, 0, 123).unwrap(),
            ],
        )
        .unwrap();
    let limits = ConversionLimits::builder()
        .operation_limits(
            ConversionOperationLimits::builder()
                .max_structured_payload_bytes(20)
                .build(),
        )
        .build();
    config.set_default_read_policy(ReadPolicy::builder().conversion_limits(limits).build());
    assert!(config.deserialize::<Vec<serde_json::Value>>("group.times").is_ok());
    assert!(
        config
            .section("group")
            .unwrap()
            .deserialize::<Vec<serde_json::Value>>("times")
            .is_ok()
    );

    let limits = ConversionLimits::builder()
        .operation_limits(
            ConversionOperationLimits::builder()
                .max_structured_payload_bytes(19)
                .build(),
        )
        .build();
    config.set_default_read_policy(ReadPolicy::builder().conversion_limits(limits).build());
    assert!(config.deserialize::<Vec<serde_json::Value>>("group.times").is_err());
    assert!(
        config
            .section("group")
            .unwrap()
            .deserialize::<Vec<serde_json::Value>>("times")
            .is_err()
    );
}

#[cfg(feature = "time")]
#[test]
fn test_structured_temporal_canonical_year_error_keeps_path() {
    let config = config_with_value(
        "x.date",
        Value::Date(Date::from_calendar_date(-1, Month::try_from(4).unwrap(), 9).unwrap()),
    );
    let error = config.deserialize::<serde_json::Value>("x.date").unwrap_err();
    assert_eq!(error.path(), Some("x.date"));
}

#[cfg(feature = "time")]
#[test]
fn test_structured_temporal_interpolation_uses_expanded_text_budget() {
    let mut config = Config::new();
    config.set("clock", "12:00:00.123").unwrap();
    config.set("time", "${clock}").unwrap();
    for (limit, expected_success) in [(12, true), (11, false)] {
        config.set_default_read_policy(
            ReadPolicy::builder()
                .conversion_limits(
                    ConversionLimits::builder()
                        .operation_limits(
                            ConversionOperationLimits::builder()
                                .max_structured_payload_bytes(limit)
                                .build(),
                        )
                        .build(),
                )
                .build(),
        );
        let result = config.deserialize_with::<serde_json::Value>(
            "time",
            ConfigDeserializeOptions {
                interpolate: true,
                ..Default::default()
            },
        );
        assert_eq!(result.is_ok(), expected_success);
    }
}

#[cfg(feature = "time")]
#[test]
fn test_structured_temporal_preflight_counts_ignored_fields() {
    #[derive(serde::Deserialize)]
    struct LabelOnly {
        #[serde(rename = "label")]
        _label: String,
    }

    let mut config = Config::new();
    config.set("entry.label", "clock").unwrap();
    config.set("entry.clock", Time::from_hms(12, 0, 0).unwrap()).unwrap();
    config.set_default_read_policy(
        ReadPolicy::builder()
            .conversion_limits(
                ConversionLimits::builder()
                    .operation_limits(
                        ConversionOperationLimits::builder()
                            .max_structured_payload_bytes(7)
                            .build(),
                    )
                    .build(),
            )
            .build(),
    );
    let result = config.deserialize_with::<LabelOnly>(
        "entry",
        ConfigDeserializeOptions {
            interpolate: false,
            unknown_fields: UnknownFieldPolicy::Ignore,
        },
    );
    assert!(
        result.is_err(),
        "the ignored 8-byte time must fail the 7-byte preflight"
    );
}

#[cfg(feature = "time")]
#[test]
fn test_temporal_targets_keep_native_getters_and_require_field_adapters() {
    let mut config = Config::new();
    config
        .set(
            "temporal.date",
            Date::from_calendar_date(2026, Month::try_from(4).unwrap(), 9).unwrap(),
        )
        .unwrap();
    config.set("temporal.time", Time::from_hms(12, 0, 0).unwrap()).unwrap();
    config
        .set(
            "temporal.datetime",
            PrimitiveDateTime::parse(
                "2026-04-09T12:00:00",
                &time::format_description::well_known::Iso8601::DEFAULT,
            )
            .unwrap(),
        )
        .unwrap();
    config
        .set(
            "temporal.instant",
            UtcDateTime::parse("2026-04-09T12:00:00Z", &time::format_description::well_known::Rfc3339).unwrap(),
        )
        .unwrap();

    assert_eq!(config.get::<Date>("temporal.date").unwrap().day(), 9);
    assert_eq!(config.get::<Time>("temporal.time").unwrap().hour(), 12);
    assert_eq!(config.get::<PrimitiveDateTime>("temporal.datetime").unwrap().hour(), 12);
    assert_eq!(config.get::<UtcDateTime>("temporal.instant").unwrap().hour(), 12);

    assert!(config.deserialize::<Date>("temporal.date").is_err());
    assert!(config.deserialize::<Time>("temporal.time").is_err());
    assert!(config.deserialize::<PrimitiveDateTime>("temporal.datetime").is_err());
    assert!(config.deserialize::<UtcDateTime>("temporal.instant").is_err());

    let adapted: AdaptedTemporalFields = config.deserialize("temporal").unwrap();
    assert_eq!(adapted.date.day(), 9);
    assert_eq!(adapted.time.hour(), 12);
    assert_eq!(adapted.datetime.hour(), 12);
    assert_eq!(adapted.instant.hour(), 12);
}

#[test]
fn test_deserialize_int128() {
    for (value, expected) in [
        (42_i128, "42"),
        (i128::MIN, "-170141183460469231731687303715884105728"),
        (i128::MAX, "170141183460469231731687303715884105727"),
    ] {
        let config = config_with_value("x.val", Value::Int128(value));
        let s: AnyStruct = config.deserialize("x").unwrap();
        assert_eq!(s.val, serde_json::json!(expected));
    }
}

#[test]
fn test_deserialize_uint128() {
    for (value, expected) in [(42_u128, "42"), (u128::MAX, "340282366920938463463374607431768211455")] {
        let config = config_with_value("x.val", Value::UInt128(value));
        let s: AnyStruct = config.deserialize("x").unwrap();
        assert_eq!(s.val, serde_json::json!(expected));
    }
}

#[test]
fn test_deserialize_unset_multivalue_is_null() {
    let config = config_with_mv("x.val", MultiValues::Unset(DataType::String));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert!(s.val.is_null());
}

#[test]
fn test_deserialize_empty_string_multivalue_is_array() {
    let config = config_with_mv("x.val", MultiValues::String(Vec::new()));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!([]));
}

#[test]
fn test_deserialize_multi_int32_array() {
    let config = config_with_mv("x.val", MultiValues::Int32(vec![1, 2, 3]));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!([1, 2, 3]));
}

#[test]
fn test_deserialize_multi_string_array() {
    let config = config_with_mv("x.val", MultiValues::String(vec!["a".to_string(), "b".to_string()]));
    let s: AnyStruct = config.deserialize("x").unwrap();
    assert_eq!(s.val, serde_json::json!(["a", "b"]));
}
