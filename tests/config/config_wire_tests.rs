// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
// Tests for the stable versioned `Config` persistence wire format.

use qubit_budget::BudgetError;
use qubit_budget::Observation;
use qubit_budget::ResourceLimit;
use qubit_budget::StructureLimits;
use qubit_budget::json::JsonDecodeLimits;
use qubit_budget::json::JsonEncodeLimits;
use qubit_budget::json::JsonResource;
use qubit_budget::json::JsonValueLimits;
use qubit_config::Config;
use qubit_config::ConfigWireDecodeError;
use qubit_config::ConfigWireEncodeError;
use qubit_config::ConfigWireLimitKind;
use qubit_config::ConfigWireLimits;
use qubit_config::ConfigWireRepresentationErrorKind;
use qubit_config::options::ReadPolicy;
use qubit_datatype::DataType;
use qubit_json::decode::JsonSyntaxErrorReason;
use qubit_value::MultiValues;
use qubit_value::Value as ScalarValue;
use qubit_value::ValueContainer;
use qubit_value::ValueWireEncodeError;
use serde::Deserialize;
use serde::Deserializer;
use serde::de::IntoDeserializer;
use serde::de::Visitor;
use serde::de::value::Error as ValueDeserializerError;
use serde::de::value::MapDeserializer;
use serde::de::value::SeqDeserializer;
use serde::forward_to_deserialize_any;
use serde_json::Value;
#[cfg(feature = "time")]
use serde_json::error::Category;
use serde_json::from_slice;
use serde_json::from_str;
use serde_json::from_value;
use serde_json::json;
use serde_json::to_string;
use serde_json::to_value;
use serde_json::to_vec;
#[cfg(feature = "time")]
use time::UtcDateTime;

const LEGACY_PROPERTY_WIRE: &[u8] = include_bytes!("../fixtures/config-wire-legacy.json");
const V1_PROPERTY_WIRE: &[u8] = include_bytes!("../fixtures/config-wire-v1.json");
#[cfg(feature = "time")]
const LEGACY_TIME_WIRE: &[u8] = include_bytes!("../fixtures/config-wire-time-legacy.json");
#[cfg(feature = "time")]
const V1_TIME_WIRE: &[u8] = include_bytes!("../fixtures/config-wire-time-v1.json");

/// Serde events used to verify format-independent `Config` deserialization.
enum WireEvent {
    Bool(bool),
    I64(i64),
    I128(i128),
    U64(u64),
    U128(u128),
    F64(f64),
    Str(String),
    String(String),
    None,
    Unit,
    Some(Box<Self>),
    Newtype(Box<Self>),
    Seq(Vec<Self>),
    Map(Vec<(Self, Self)>),
    Bytes(&'static [u8]),
}

impl<'de> IntoDeserializer<'de, ValueDeserializerError> for WireEvent {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self::Deserializer {
        self
    }
}

impl<'de> Deserializer<'de> for WireEvent {
    type Error = ValueDeserializerError;

    fn deserialize_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        match self {
            Self::Bool(value) => visitor.visit_bool(value),
            Self::I64(value) => visitor.visit_i64(value),
            Self::I128(value) => visitor.visit_i128(value),
            Self::U64(value) => visitor.visit_u64(value),
            Self::U128(value) => visitor.visit_u128(value),
            Self::F64(value) => visitor.visit_f64(value),
            Self::Str(value) => visitor.visit_str(&value),
            Self::String(value) => visitor.visit_string(value),
            Self::None => visitor.visit_none(),
            Self::Unit => visitor.visit_unit(),
            Self::Some(value) => visitor.visit_some(*value),
            Self::Newtype(value) => visitor.visit_newtype_struct(*value),
            Self::Seq(values) => visitor.visit_seq(SeqDeserializer::new(values.into_iter())),
            Self::Map(entries) => visitor.visit_map(MapDeserializer::new(entries.into_iter())),
            Self::Bytes(value) => visitor.visit_bytes(value),
        }
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct
        map struct enum identifier ignored_any
    }
}

#[derive(Default)]
struct WireEventCounts {
    negative_numbers: usize,
    positive_numbers: usize,
    strings: usize,
    nulls: usize,
}

fn into_wire_events(value: Value, counts: &mut WireEventCounts) -> WireEvent {
    match value {
        Value::Null => {
            counts.nulls += 1;
            if counts.nulls == 1 {
                WireEvent::None
            } else {
                WireEvent::Unit
            }
        }
        Value::Bool(value) => WireEvent::Bool(value),
        Value::Number(number) => {
            if let Some(value) = number.as_i64().filter(|value| *value < 0) {
                counts.negative_numbers += 1;
                if counts.negative_numbers == 1 {
                    WireEvent::I128(i128::from(value))
                } else {
                    WireEvent::I64(value)
                }
            } else if let Some(value) = number.as_u64() {
                counts.positive_numbers += 1;
                if counts.positive_numbers == 1 {
                    WireEvent::Newtype(Box::new(WireEvent::U128(u128::from(value))))
                } else {
                    WireEvent::U64(value)
                }
            } else {
                WireEvent::F64(number.as_f64().expect("the JSON number should fit in f64"))
            }
        }
        Value::String(value) => {
            counts.strings += 1;
            let event = if counts.strings.is_multiple_of(2) {
                WireEvent::String(value)
            } else {
                WireEvent::Str(value)
            };
            if counts.strings == 1 {
                WireEvent::Some(Box::new(event))
            } else {
                event
            }
        }
        Value::Array(values) => WireEvent::Seq(
            values
                .into_iter()
                .map(|value| into_wire_events(value, counts))
                .collect(),
        ),
        Value::Object(values) => WireEvent::Map(
            values
                .into_iter()
                .map(|(key, value)| (WireEvent::String(key), into_wire_events(value, counts)))
                .collect(),
        ),
    }
}

fn replace_wire_field_event(event: &mut WireEvent, field: &str, replacement: &mut Option<WireEvent>) -> bool {
    match event {
        WireEvent::Map(entries) => {
            for (key, value) in entries {
                let matches_field = matches!(key, WireEvent::Str(key) | WireEvent::String(key) if key == field);
                if matches_field {
                    *value = replacement.take().expect("replacement should be available");
                    return true;
                }
                if replace_wire_field_event(value, field, replacement) {
                    return true;
                }
            }
            false
        }
        WireEvent::Seq(values) => values
            .iter_mut()
            .any(|value| replace_wire_field_event(value, field, replacement)),
        WireEvent::Some(value) | WireEvent::Newtype(value) => replace_wire_field_event(value, field, replacement),
        _ => false,
    }
}

/// Verifies serialization emits the stable V1 envelope in deterministic order.
#[test]
fn test_config_wire_serialization_is_versioned_and_deterministic() {
    let mut first = Config::new();
    first
        .set("zebra", "last")
        .expect("setting the first property should succeed");
    first
        .set("apple", "first")
        .expect("setting the second property should succeed");

    let mut second = Config::new();
    second
        .set("apple", "first")
        .expect("setting the first property should succeed");
    second
        .set("zebra", "last")
        .expect("setting the second property should succeed");

    let first_json = to_string(&first).expect("serializing the first config should succeed");
    let second_json = to_string(&second).expect("serializing the second config should succeed");
    let wire: Value = from_str(&first_json).expect("serialized config should be valid JSON");

    assert_eq!(wire["version"], json!(1));
    assert_eq!(first_json, second_json);
}

/// Verifies persisted payloads written before the V1 envelope remain readable.
#[test]
fn test_config_wire_deserializes_unversioned_payload() {
    let mut config = Config::new();
    config
        .set("server.port", 8080_u16)
        .expect("setting the property should succeed");

    let mut legacy = to_value(&config).expect("serializing the legacy-shaped config should succeed");
    legacy
        .as_object_mut()
        .expect("config wire should be a JSON object")
        .remove("version");

    let restored: Config = from_value(legacy).expect("legacy config wire should remain readable");

    assert_eq!(
        restored
            .get::<u16>("server.port")
            .expect("legacy property should retain its value"),
        8080,
    );
}

#[test]
fn test_frozen_property_wire_decodes_through_both_entries() {
    let expected_v1: Value = from_slice(V1_PROPERTY_WIRE).expect("the fixed V1 fixture should be valid JSON");

    for bytes in [LEGACY_PROPERTY_WIRE, V1_PROPERTY_WIRE] {
        let ordinary: Config = from_slice(bytes).expect("the ordinary Serde entry should decode the fixture");
        let bounded = Config::decode_json_slice(bytes).expect("the bounded entry should decode the fixture");

        for config in [ordinary, bounded] {
            assert_eq!(config.description(), Some("Frozen config"));
            assert_eq!(config.get::<i32>("server.port").unwrap(), 8080);
            assert_eq!(config.get::<Vec<String>>("server.tags").unwrap(), ["blue", "绿"]);

            let port = config.get_property("server.port").unwrap().unwrap();
            assert!(port.is_final());
            assert_eq!(port.description(), Some("Port"));
            assert_eq!(port.value(), &ValueContainer::Scalar(ScalarValue::Int32(8080)));
            assert_eq!(
                config.get_property("server.tags").unwrap().unwrap().value(),
                &ValueContainer::Collection(MultiValues::String(vec!["blue".to_owned(), "绿".to_owned()])),
            );

            let actual: Value = from_slice(&config.encode_json_vec().unwrap()).unwrap();
            assert_eq!(actual, expected_v1);
        }
    }
}

#[test]
fn test_independently_constructed_config_encodes_complete_v1_wire() {
    let mut config = Config::builder().description("Frozen config").build();
    config.set("server.port", 8080_i32).unwrap();
    config.set("server.tags", vec!["blue", "绿"]).unwrap();
    config
        .get_property_mut("server.port")
        .unwrap()
        .unwrap()
        .set_description(Some("Port".to_owned()))
        .unwrap();
    config.set_final("server.port", true).unwrap();

    assert_eq!(
        config.get_property("server.port").unwrap().unwrap().value(),
        &ValueContainer::Scalar(ScalarValue::Int32(8080)),
    );
    assert_eq!(
        config.get_property("server.tags").unwrap().unwrap().value(),
        &ValueContainer::Collection(MultiValues::String(vec!["blue".to_owned(), "绿".to_owned()])),
    );

    let actual: Value = from_slice(&config.encode_json_vec().unwrap()).unwrap();
    let expected: Value = from_slice(V1_PROPERTY_WIRE).unwrap();
    assert_eq!(actual, expected);
}

// Frozen from the RSC-003 design's documented V1 payloads, not a historical
// serializer run or test-time output.
#[cfg(all(feature = "bigdecimal", feature = "time", feature = "num-bigint", feature = "url"))]
#[test]
fn test_frozen_rich_wire_preserves_exact_values() {
    use time::UtcDateTime;

    let legacy = include_bytes!("../fixtures/config-wire-legacy-rich.json").as_slice();
    let v1 = include_bytes!("../fixtures/config-wire-v1-rich.json").as_slice();

    for bytes in [legacy, v1] {
        let ordinary: Config = from_slice(bytes).expect("the ordinary Serde entry should decode the rich fixture");
        let bounded = Config::decode_json_slice(bytes).expect("the bounded entry should decode the rich fixture");

        for config in [ordinary, bounded] {
            assert_eq!(
                config.get::<bigdecimal::BigDecimal>("rich.decimal").unwrap(),
                "123.45".parse::<bigdecimal::BigDecimal>().unwrap(),
            );
            assert_eq!(
                config.get::<num_bigint::BigInt>("rich.integer").unwrap(),
                "18446744073709551616".parse::<num_bigint::BigInt>().unwrap(),
            );
            assert_eq!(
                config.get::<UtcDateTime>("rich.instant").unwrap(),
                UtcDateTime::parse("2026-01-02T03:04:05Z", &time::format_description::well_known::Rfc3339).unwrap(),
            );
            assert_eq!(
                config.get::<url::Url>("rich.url").unwrap(),
                url::Url::parse("https://example.test/path").unwrap(),
            );
            assert_eq!(
                from_slice::<Value>(&config.encode_json_vec().unwrap()).unwrap(),
                from_slice::<Value>(v1).unwrap(),
            );
        }
    }
}

// The historical fixture records the fractional spelling produced by
// rs-value@709fb740044d326f77a58b2db4b9ccaf77910ff4's AutoSi formatter.
#[cfg(feature = "time")]
#[test]
fn test_historical_fractional_instant_config_migrates_to_canonical_v1() {
    let historical = include_bytes!("../fixtures/config-wire-legacy-fractional-instant.json").as_slice();
    let short = include_bytes!("../fixtures/config-wire-short-fractional-instant.json").as_slice();
    let expected_v1 = include_bytes!("../fixtures/config-wire-v1-fractional-instant.json").as_slice();
    let expected_value: Value = from_slice(expected_v1).expect("the expected V1 fixture should be valid JSON");
    let expected_instant = UtcDateTime::parse(
        "2026-01-02T03:04:05.120Z",
        &time::format_description::well_known::Rfc3339,
    )
    .expect("the historical instant should be valid");

    for bytes in [historical, short] {
        let ordinary: Config = from_slice(bytes).expect("ordinary Config deserialization should accept the instant");
        let bounded = Config::decode_json_slice(bytes).expect("bounded Config decoding should accept the instant");

        for config in [ordinary, bounded] {
            assert_eq!(config.get::<UtcDateTime>("service.started").unwrap(), expected_instant);
            let encoded = config
                .encode_json_vec()
                .expect("the migrated config should encode as V1");
            let actual: Value = from_slice(&encoded).expect("the encoded config should be valid JSON");
            assert_eq!(actual, expected_value);
            assert!(
                encoded.windows(b".120Z".len()).any(|window| window == b".120Z"),
                "canonical V1 output should retain the historical three-digit fraction"
            );
        }
    }
}

#[cfg(feature = "time")]
#[test]
fn test_config_wire_writes_each_historical_fraction_precision_for_all_time_shapes() {
    use time::Date;
    use time::Month;
    use time::PrimitiveDateTime;
    use time::Time;
    use time::UtcDateTime;

    let date = Date::from_calendar_date(2026, Month::January, 2).unwrap();
    let cases = [
        (0, "01:02:03", "2026-01-02T01:02:03", "2026-01-02T01:02:03Z"),
        (
            120_000_000,
            "01:02:03.120",
            "2026-01-02T01:02:03.120",
            "2026-01-02T01:02:03.120Z",
        ),
        (
            123_000_000,
            "01:02:03.123",
            "2026-01-02T01:02:03.123",
            "2026-01-02T01:02:03.123Z",
        ),
        (
            123_456_000,
            "01:02:03.123456",
            "2026-01-02T01:02:03.123456",
            "2026-01-02T01:02:03.123456Z",
        ),
        (
            123_450_000,
            "01:02:03.123450",
            "2026-01-02T01:02:03.123450",
            "2026-01-02T01:02:03.123450Z",
        ),
        (
            123_456_789,
            "01:02:03.123456789",
            "2026-01-02T01:02:03.123456789",
            "2026-01-02T01:02:03.123456789Z",
        ),
        (
            123_456_780,
            "01:02:03.123456780",
            "2026-01-02T01:02:03.123456780",
            "2026-01-02T01:02:03.123456780Z",
        ),
    ];

    for (nanos, expected_time, expected_datetime, expected_instant) in cases {
        let time = Time::from_hms_nano(1, 2, 3, nanos).unwrap();
        let datetime = PrimitiveDateTime::new(date, time);
        let instant: UtcDateTime = datetime.assume_utc().into();
        let mut config = Config::new();
        config.set("wire.time", time).unwrap();
        config.set("wire.times", vec![time]).unwrap();
        config.set("wire.datetime", datetime).unwrap();
        config.set("wire.datetimes", vec![datetime]).unwrap();
        config.set("wire.instant", instant).unwrap();
        config.set("wire.instants", vec![instant]).unwrap();

        let v1: Value = to_value(&config).unwrap();
        assert_eq!(
            v1["properties"]["wire.time"]["value"]["value"]["scalar"]["time"],
            expected_time
        );
        assert_eq!(
            v1["properties"]["wire.times"]["value"]["value"]["collection"]["time"][0],
            expected_time
        );
        assert_eq!(
            v1["properties"]["wire.datetime"]["value"]["value"]["scalar"]["datetime"],
            expected_datetime
        );
        assert_eq!(
            v1["properties"]["wire.datetimes"]["value"]["value"]["collection"]["datetime"][0],
            expected_datetime
        );
        assert_eq!(
            v1["properties"]["wire.instant"]["value"]["value"]["scalar"]["instant"],
            expected_instant
        );
        assert_eq!(
            v1["properties"]["wire.instants"]["value"]["value"]["collection"]["instant"][0],
            expected_instant
        );

        let mut legacy = v1.clone();
        legacy.as_object_mut().unwrap().remove("version");
        for wire in [v1, legacy] {
            let bytes = to_vec(&wire).unwrap();
            let ordinary = from_slice::<Config>(&bytes).expect("ordinary Serde should read canonical time values");
            let bounded = Config::decode_json_slice(&bytes).expect("bounded JSON should read canonical time values");
            for decoded in [ordinary, bounded] {
                assert_eq!(decoded.get::<Time>("wire.time").unwrap(), time);
                assert_eq!(decoded.get::<Vec<Time>>("wire.times").unwrap(), [time]);
                assert_eq!(decoded.get::<PrimitiveDateTime>("wire.datetime").unwrap(), datetime);
                assert_eq!(
                    decoded.get::<Vec<PrimitiveDateTime>>("wire.datetimes").unwrap(),
                    [datetime]
                );
                assert_eq!(decoded.get::<UtcDateTime>("wire.instant").unwrap(), instant);
                assert_eq!(decoded.get::<Vec<UtcDateTime>>("wire.instants").unwrap(), [instant]);
            }
        }
    }
}

#[cfg(feature = "time")]
#[test]
fn test_frozen_historical_time_wire_fixtures_decode_through_both_config_entries() {
    use time::Date;
    use time::Month;
    use time::PrimitiveDateTime;
    use time::Time;
    use time::UtcDateTime;

    let time = Time::from_hms_milli(1, 2, 3, 120).unwrap();
    let datetime = PrimitiveDateTime::new(Date::from_calendar_date(2026, Month::January, 2).unwrap(), time);
    let instant: UtcDateTime = datetime.assume_utc().into();

    for bytes in [LEGACY_TIME_WIRE, V1_TIME_WIRE] {
        let ordinary = from_slice::<Config>(bytes).expect("ordinary Serde should decode historical fixture");
        let bounded = Config::decode_json_slice(bytes).expect("bounded JSON should decode historical fixture");
        for config in [ordinary, bounded] {
            assert_eq!(config.get::<Time>("wire.time").unwrap(), time);
            assert_eq!(config.get::<Vec<Time>>("wire.times").unwrap(), [time]);
            assert_eq!(config.get::<PrimitiveDateTime>("wire.datetime").unwrap(), datetime);
            assert_eq!(
                config.get::<Vec<PrimitiveDateTime>>("wire.datetimes").unwrap(),
                [datetime]
            );
            assert_eq!(config.get::<UtcDateTime>("wire.instant").unwrap(), instant);
            assert_eq!(config.get::<Vec<UtcDateTime>>("wire.instants").unwrap(), [instant]);
        }
    }

    let mut malformed: Value = from_slice(V1_TIME_WIRE).unwrap();
    malformed["properties"]["wire.time"]["value"]["value"]["scalar"]["time"] = json!("01:02:03.1200");
    let malformed = to_vec(&malformed).unwrap();
    let ordinary_error =
        from_slice::<Config>(&malformed).expect_err("ordinary Serde must reject excess fractional precision");
    assert_eq!(ordinary_error.classify(), Category::Data);
    let bounded_error =
        Config::decode_json_slice(&malformed).expect_err("bounded decode should reject excess fractional precision");
    assert!(
        matches!(
            &bounded_error,
            ConfigWireDecodeError::Representation {
                path,
                reason: ConfigWireRepresentationErrorKind::InvalidValue,
            } if path == "/properties/wire.time/value/value/scalar/time"
        ),
        "unexpected bounded error: {bounded_error:?}"
    );

    for (type_name, invalid) in [
        ("time", "01:02:60"),
        ("time", "23:59:60"),
        ("datetime", "2026-01-02T01:02:60"),
        ("datetime", "2026-01-02T23:59:60"),
        ("datetime", "10000-01-02T01:02:03"),
        ("datetime", "+10000-01-02T01:02:03"),
        ("instant", "2026-01-02T01:02:60Z"),
        ("instant", "2026-01-02T23:59:60Z"),
        ("instant", "10000-01-02T01:02:03Z"),
        ("instant", "+10000-01-02T01:02:03Z"),
        ("date", "10000-01-02"),
        ("date", "+10000-01-02"),
    ] {
        let mut invalid_wire: Value = if type_name == "date" {
            let mut config = Config::new();
            config
                .set("wire.date", Date::from_calendar_date(2026, Month::January, 2).unwrap())
                .unwrap();
            to_value(&config).unwrap()
        } else {
            from_slice(V1_TIME_WIRE).unwrap()
        };
        let property = format!("wire.{type_name}");
        invalid_wire["properties"][property.as_str()]["value"]["value"]["scalar"][type_name] = json!(invalid);
        let invalid_bytes = to_vec(&invalid_wire).unwrap();
        let ordinary_error =
            from_slice::<Config>(&invalid_bytes).expect_err("ordinary Serde must reject invalid temporal data");
        assert_eq!(ordinary_error.classify(), Category::Data, "{type_name}: {invalid}");
        let bounded_error =
            Config::decode_json_slice(&invalid_bytes).expect_err("bounded decode must reject invalid temporal data");
        let expected_path = format!("/properties/wire.{type_name}/value/value/scalar/{type_name}");
        assert!(
            matches!(
                &bounded_error,
                ConfigWireDecodeError::Representation {
                    path,
                    reason: ConfigWireRepresentationErrorKind::InvalidValue,
                } if path == &expected_path
            ),
            "{type_name}: {invalid}: unexpected bounded error: {bounded_error:?}"
        );
    }
}

#[test]
fn test_ordinary_deserialize_enforces_default_property_key_budget() {
    let key = "k".repeat(usize::try_from(ConfigWireLimits::DEFAULT_MAX_PROPERTY_KEY_BYTES).unwrap() + 1);
    let mut config = Config::new();
    config
        .set(&key, "value")
        .expect("the domain model accepts a long canonical key");
    let input = to_vec(&config).expect("the config should serialize");

    let error = from_slice::<Config>(&input).expect_err("ordinary Deserialize should apply default decoded budgets");

    assert!(error.to_string().contains("PropertyKeyBytes"));
}

#[test]
fn test_ordinary_deserialize_does_not_claim_raw_input_accounting() {
    let config = Config::new();
    let mut input = vec![b' '; usize::try_from(ConfigWireLimits::DEFAULT_MAX_INPUT_BYTES).unwrap()];
    input.extend_from_slice(&to_vec(&config).expect("the config should serialize"));

    let _ = from_slice::<Config>(&input).expect("ordinary Deserialize should only enforce decoded-value budgets");
    let error = Config::decode_json_slice(&input).expect_err("the bounded API should reject excessive raw input");
    assert!(matches!(
        error,
        ConfigWireDecodeError::Budget(BudgetError::LimitExceeded {
            resource: JsonResource::InputBytes,
            ..
        }) | ConfigWireDecodeError::Budget(BudgetError::Insufficient {
            resource: JsonResource::InputBytes,
            ..
        })
    ));
}

#[test]
fn test_ordinary_deserialize_enforces_default_decoded_string_budget() {
    let mut config = Config::new();
    config
        .set(
            "value",
            "x".repeat(usize::try_from(ConfigWireLimits::DEFAULT_MAX_STRING_BYTES).unwrap() + 1),
        )
        .expect("the domain model accepts the long string");
    let input = to_vec(&config).expect("the config should serialize");

    let error = from_slice::<Config>(&input).expect_err("ordinary Deserialize should enforce decoded string limits");

    assert!(error.to_string().contains("StringBytes"));
}

#[test]
fn test_ordinary_deserialize_enforces_default_depth_budget() {
    let mut nested = json!(true);
    for _ in 0..ConfigWireLimits::DEFAULT_MAX_DEPTH {
        nested = json!({"nested": nested});
    }
    let mut config = Config::new();
    config
        .set("nested", nested)
        .expect("the nested JSON value should be accepted by the domain model");
    let input = to_vec(&config).expect("the config should serialize");

    let error = from_slice::<Config>(&input).expect_err("ordinary Deserialize should enforce depth limits");
    assert!(error.to_string().contains("Depth"), "unexpected error: {error}");
}

#[test]
fn test_ordinary_deserialize_enforces_default_node_budget_incrementally() {
    let mut config = Config::new();
    for index in 0..ConfigWireLimits::DEFAULT_MAX_PROPERTIES {
        config
            .set(format!("values{index}"), vec![0.0_f64; 25])
            .expect("the large collection should be accepted by the domain model");
    }
    let input = to_vec(&config).expect("the config should serialize");

    let error = from_slice::<Config>(&input).expect_err("ordinary Deserialize should enforce node limits");
    assert!(error.to_string().contains("Nodes"), "unexpected error: {error}");
}

#[test]
fn test_ordinary_deserialize_reads_native_float_roles_without_collapsing_json_objects() {
    let mut config = Config::new();
    config.set("ratio32", f32::MAX).unwrap();
    config.set("ratio64", f64::MAX).unwrap();
    config
        .set("ratios32", vec![0.0_f32, -0.0_f32, f32::MIN_POSITIVE])
        .unwrap();
    config
        .set("ratios64", vec![0.0_f64, -0.0_f64, f64::MIN_POSITIVE])
        .unwrap();
    config
        .set("payload", json!({"$serde_json::private::Number": "1.25"}))
        .unwrap();
    config.set_null("null-ratio", DataType::Float64).unwrap();
    config.set_null("null-ratio32", DataType::Float32).unwrap();

    let bytes = to_vec(&config).expect("the config should serialize");
    let decoded: Config = from_slice(&bytes).expect("native float wire values should deserialize");

    assert_eq!(decoded.get::<f32>("ratio32").unwrap(), f32::MAX);
    assert_eq!(decoded.get::<f64>("ratio64").unwrap(), f64::MAX);
    let values = decoded.get::<Vec<f32>>("ratios32").unwrap();
    assert_eq!(values[0].to_bits(), 0.0_f32.to_bits());
    assert_eq!(values[1].to_bits(), (-0.0_f32).to_bits());
    assert_eq!(values[2], f32::MIN_POSITIVE);
    let values = decoded.get::<Vec<f64>>("ratios64").unwrap();
    assert_eq!(values[0].to_bits(), 0.0_f64.to_bits());
    assert_eq!(values[1].to_bits(), (-0.0_f64).to_bits());
    assert_eq!(values[2], f64::MIN_POSITIVE);
    assert_eq!(
        decoded.get::<Value>("payload").unwrap(),
        json!({"$serde_json::private::Number": "1.25"}),
    );
    assert!(decoded.is_unset("null-ratio").unwrap());
    assert!(decoded.is_unset("null-ratio32").unwrap());
}

#[test]
fn test_ordinary_deserialize_rejects_non_numeric_native_float_shapes() {
    for invalid in [json!("1.25"), json!(true), json!({"value": 1.25}), json!([1.25])] {
        let mut config = Config::new();
        config.set("ratio", 1.25_f64).unwrap();
        let mut wire = to_value(&config).unwrap();
        wire["properties"]["ratio"]["value"]["value"]["scalar"]["float64"] = invalid;
        let bytes = to_vec(&wire).unwrap();

        assert!(
            from_slice::<Config>(&bytes).is_err(),
            "invalid float shapes must remain rejected: {wire}"
        );
    }
}

#[test]
fn test_ordinary_deserialize_redacts_early_native_float_errors() {
    fn replace_float_leaf(value: &mut Value, field: &str) -> bool {
        match value {
            Value::Object(object) => {
                if let Some(number) = object.get_mut(field) {
                    *number = json!("secret-marker-7fc3");
                    return true;
                }
                object.values_mut().any(|child| replace_float_leaf(child, field))
            }
            Value::Array(values) => values.iter_mut().any(|child| replace_float_leaf(child, field)),
            _ => false,
        }
    }

    fn assert_redacted(config: Config, field: &str) {
        let mut wire = to_value(&config).expect("the config should serialize");
        assert!(replace_float_leaf(&mut wire, field), "missing {field} in {wire}");
        let mut legacy_wire = wire.clone();
        legacy_wire
            .as_object_mut()
            .expect("the serialized config should be an object")
            .remove("version");

        for invalid_wire in [wire, legacy_wire] {
            let bytes = to_vec(&invalid_wire).expect("the modified wire should serialize");
            let error = from_slice::<Config>(&bytes).expect_err("a string is not a native float");

            assert!(!error.to_string().contains("secret-marker-7fc3"));
            assert!(!format!("{error:?}").contains("secret-marker-7fc3"));
            let mut cause = std::error::Error::source(&error);
            while let Some(current) = cause {
                assert!(!current.to_string().contains("secret-marker-7fc3"));
                assert!(!format!("{current:?}").contains("secret-marker-7fc3"));
                cause = current.source();
            }
        }
    }

    let mut ratio32 = Config::new();
    ratio32.set("ratio32", 1.25_f32).unwrap();
    assert_redacted(ratio32, "float32");

    let mut ratio64 = Config::new();
    ratio64.set("ratio64", 1.25_f64).unwrap();
    assert_redacted(ratio64, "float64");

    let mut ratios32 = Config::new();
    ratios32.set("ratios32", vec![1.25_f32]).unwrap();
    assert_redacted(ratios32, "float32");

    let mut ratios64 = Config::new();
    ratios64.set("ratios64", vec![1.25_f64]).unwrap();
    assert_redacted(ratios64, "float64");

    let mut scalar = Config::new();
    scalar.set("ratio", 1.25_f64).unwrap();
    let mut invalid_wire = to_value(&scalar).unwrap();
    invalid_wire["properties"]["ratio"]["value"]["value"]["scalar"]["float64"] = json!("secret-marker-7fc3");
    let bytes = to_vec(&invalid_wire).unwrap();
    let bounded_error = Config::decode_json_slice(&bytes).expect_err("bounded decoding should reject a string float");
    assert!(
        matches!(
            bounded_error,
            ConfigWireDecodeError::Representation {
                ref path,
                ..
            } if path == "/properties/ratio/value/value/scalar/float64"
        ),
        "unexpected bounded error: {bounded_error:?}"
    );
}

#[test]
fn test_ordinary_float_roles_forward_128_bit_integer_events() {
    for replacement in [WireEvent::I128(125), WireEvent::U128(125)] {
        let mut config = Config::new();
        config.set("ratio", 125.0_f64).unwrap();
        let wire = to_value(&config).unwrap();
        let mut counts = WireEventCounts::default();
        let mut events = into_wire_events(wire, &mut counts);
        assert!(replace_wire_field_event(&mut events, "float64", &mut Some(replacement),));

        let restored = <Config as Deserialize>::deserialize(events)
            .expect("typed float role should preserve supported 128-bit numeric events");
        assert_eq!(restored.get::<f64>("ratio").unwrap(), 125.0);
    }
}

#[test]
fn test_ordinary_deserialize_reads_float_wire_independently_of_field_order() {
    let input = br#"{"properties":{"ratio":{"is_final":false,"description":null,"value":{"value":{"scalar":{"float64":1.25}},"version":1},"name":"ratio"}},"description":null,"version":1}"#;
    let decoded: Config = from_slice(input).expect("reordered wire fields should deserialize");
    assert_eq!(decoded.get::<f64>("ratio").unwrap(), 1.25);
}

#[test]
fn test_config_wire_numeric_budget_accepts_exact_node_and_number_byte_limits() {
    // JSON values each cost one node; object keys do not cost Nodes.
    // Scalar: root + 3 root values + property + 4 property values
    // + 2 value-envelope members + scalar object + int32 value = 13.
    // Collection: the array replaces the final scalar and adds 2 items = 15.
    let scalar: &[u8] = br#"{"version":1,"description":null,"properties":{"count":{"name":"count","value":{"version":1,"value":{"scalar":{"int32":125}}},"description":null,"is_final":false}}}"#;
    let collection: &[u8] = br#"{"version":1,"description":null,"properties":{"count":{"name":"count","value":{"version":1,"value":{"collection":{"int32":[125,126]}}},"description":null,"is_final":false}}}"#;

    let exact_number_bytes = ConfigWireLimits::builder_from(&ConfigWireLimits::default())
        .json_decode(JsonDecodeLimits::builder().max_number_bytes(3).build())
        .build();
    let decoded = Config::decode_json_slice_with_limits(scalar, exact_number_bytes)
        .expect("the exact integer number byte limit should be accepted");
    assert_eq!(decoded.get::<i32>("count").unwrap(), 125);

    let short_number_bytes = ConfigWireLimits::builder_from(&ConfigWireLimits::default())
        .json_decode(JsonDecodeLimits::builder().max_number_bytes(2).build())
        .build();
    assert!(matches!(
        Config::decode_json_slice_with_limits(scalar, short_number_bytes),
        Err(ConfigWireDecodeError::Budget(BudgetError::LimitExceeded {
            resource: JsonResource::NumberBytes,
            observed: Observation::Exact(3),
            maximum: 2,
        }))
    ));

    for (input, expected_nodes, expected_values) in [
        (scalar, 13_u64, vec![125_i32]),
        (collection, 15_u64, vec![125_i32, 126_i32]),
    ] {
        let exact = ConfigWireLimits::builder_from(&ConfigWireLimits::default())
            .json_decode(JsonDecodeLimits::builder().max_nodes(expected_nodes).build())
            .build();
        let decoded = Config::decode_json_slice_with_limits(input, exact)
            .expect("the independently counted JSON node limit should be accepted");
        assert_eq!(decoded.get_list::<i32>("count").unwrap(), expected_values);

        let short = ConfigWireLimits::builder_from(&ConfigWireLimits::default())
            .json_decode(JsonDecodeLimits::builder().max_nodes(expected_nodes - 1).build())
            .build();
        let result = Config::decode_json_slice_with_limits(input, short);
        assert!(
            matches!(
                &result,
                Err(ConfigWireDecodeError::Budget(BudgetError::Insufficient {
                    resource: JsonResource::Nodes,
                    limit,
                    remaining: 0,
                    requested: 1,
                    ..
                })) if *limit == expected_nodes - 1
            ),
            "unexpected node-budget result: {result:?}"
        );
    }
}

#[test]
fn test_ordinary_deserialize_accounts_array_values_and_missing_properties() {
    let mut config = Config::new();
    config
        .set("values", vec![1_i32, 2_i32])
        .expect("the collection should be set");
    let wire = to_value(&config).expect("the config should serialize");

    let restored: Config = from_value(wire).expect("ordinary Deserialize should admit arrays");
    assert_eq!(restored.get::<Vec<i32>>("values").unwrap(), vec![1, 2]);

    let empty: Config =
        from_value(json!({"version": 1})).expect("a versioned wire value may omit its defaulted property map");
    assert!(empty.is_empty());
}

#[test]
fn test_ordinary_deserialize_accepts_equivalent_serde_value_events() {
    let mut expected = Config::builder().description("Serde event coverage").build();
    expected
        .set("numbers.first", i64::MIN)
        .expect("the first signed value should be set");
    expected
        .set("numbers.second", -9_i64)
        .expect("the second signed value should be set");
    expected
        .set("maximum", u64::MAX)
        .expect("the maximum unsigned value should be set");
    expected
        .set("numbers.ratio", 1.5_f64)
        .expect("the floating-point value should be set");
    expected
        .set("flags", vec![true, false])
        .expect("the Boolean sequence should be set");
    expected
        .set("labels", vec!["alpha", "beta"])
        .expect("the string sequence should be set");

    let wire = to_value(&expected).expect("the configuration should serialize");
    let mut counts = WireEventCounts::default();
    let events = into_wire_events(wire, &mut counts);

    assert!(
        counts.negative_numbers >= 2,
        "the fixture should exercise i128 and i64 events"
    );
    assert!(
        counts.positive_numbers >= 2,
        "the fixture should exercise u128 and u64 events"
    );
    assert!(
        counts.strings >= 2,
        "the fixture should exercise borrowed and owned string events"
    );
    assert!(counts.nulls >= 2, "the fixture should exercise none and unit events");

    let restored = <Config as Deserialize>::deserialize(events).expect("equivalent Serde events should decode");
    assert_eq!(restored, expected);
}

#[test]
fn test_ordinary_deserialize_rejects_unrepresentable_serde_value_events() {
    let cases = [
        (
            WireEvent::I128(i128::MAX),
            "JSON integer is outside the supported 64-bit range",
        ),
        (
            WireEvent::U128(u128::MAX),
            "JSON integer is outside the supported 64-bit range",
        ),
        (
            WireEvent::I128(i128::from(i64::MIN) - 1),
            "JSON integer is outside the supported 64-bit range",
        ),
        (
            WireEvent::I128(i128::from(u64::MAX) + 1),
            "JSON integer is outside the supported 64-bit range",
        ),
        (
            WireEvent::U128(u128::from(u64::MAX) + 1),
            "JSON integer is outside the supported 64-bit range",
        ),
        (
            WireEvent::F64(f64::NAN),
            "non-finite float is not representable as JSON",
        ),
        (
            WireEvent::Bytes(b"not a wire value"),
            "a JSON value with unique object keys",
        ),
    ];

    for (events, expected_message) in cases {
        let error =
            <Config as Deserialize>::deserialize(events).expect_err("the unsupported Serde event must be rejected");
        assert!(
            error.to_string().contains(expected_message),
            "unexpected event error: {error}",
        );
    }
}

#[test]
fn test_json_decoder_round_trips_float_and_json_domain_values() {
    let mut expected = Config::new();
    expected.set("ratio", 1.5_f64).expect("the float should be set");
    expected
        .set(
            "payload",
            qubit_value::Value::Json(json!({"ratio": 1.25, "nested": [2.5, -3.75]})),
        )
        .expect("the JSON domain value should be set");
    let input = expected.encode_json_vec().expect("the configuration should encode");
    let restored = Config::decode_json_slice(&input).expect("the JSON decoder should preserve floating values");
    assert_eq!(restored, expected);
}

#[test]
fn test_bounded_decode_uses_custom_config_wire_domain_budget() {
    let mut config = Config::new();
    config.set("value", "x").expect("the property should be set");
    let input = to_vec(&config).expect("the config should serialize");
    let limits = ConfigWireLimits::builder().max_properties(0).build();

    assert!(matches!(
        Config::decode_json_slice_with_limits(&input, limits),
        Err(ConfigWireDecodeError::LimitExceeded {
            kind: ConfigWireLimitKind::Properties,
            value: 1,
            maximum: 0,
        })
    ));
}

#[test]
fn test_bounded_decode_uses_custom_property_key_budget() {
    let mut config = Config::new();
    config.set("long-key", "value").unwrap();
    let input = to_vec(&config).expect("the config should serialize");
    let limits = ConfigWireLimits::builder().max_property_key_bytes(3).build();

    assert!(matches!(
        Config::decode_json_slice_with_limits(&input, limits),
        Err(ConfigWireDecodeError::LimitExceeded {
            kind: ConfigWireLimitKind::PropertyKeyBytes,
            value: 8,
            maximum: 3,
        })
    ));
}

#[test]
fn test_domain_count_limit_precedes_invalid_property_decode() {
    let input = br#"{"version":1,"properties":{"x":null}}"#;
    let limits = ConfigWireLimits::builder().max_properties(0).build();

    assert!(matches!(
        Config::decode_json_slice_with_limits(input, limits),
        Err(ConfigWireDecodeError::LimitExceeded {
            kind: ConfigWireLimitKind::Properties,
            value: 1,
            maximum: 0,
        })
    ));
}

#[test]
fn test_domain_key_limit_precedes_invalid_property_decode() {
    let input = br#"{"version":1,"properties":{"long-key":null}}"#;
    let limits = ConfigWireLimits::builder().max_property_key_bytes(3).build();

    assert!(matches!(
        Config::decode_json_slice_with_limits(input, limits),
        Err(ConfigWireDecodeError::LimitExceeded {
            kind: ConfigWireLimitKind::PropertyKeyBytes,
            value: 8,
            maximum: 3,
        })
    ));
}

#[test]
fn test_domain_count_limit_precedes_invalid_legacy_property_decode() {
    let input = br#"{"properties":{"x":null}}"#;
    let limits = ConfigWireLimits::builder().max_properties(0).build();

    assert!(matches!(
        Config::decode_json_slice_with_limits(input, limits),
        Err(ConfigWireDecodeError::LimitExceeded {
            kind: ConfigWireLimitKind::Properties,
            value: 1,
            maximum: 0,
        })
    ));
}

#[test]
fn test_domain_key_limit_precedes_invalid_legacy_property_decode() {
    let input = br#"{"properties":{"long-key":null}}"#;
    let limits = ConfigWireLimits::builder().max_property_key_bytes(3).build();

    assert!(matches!(
        Config::decode_json_slice_with_limits(input, limits),
        Err(ConfigWireDecodeError::LimitExceeded {
            kind: ConfigWireLimitKind::PropertyKeyBytes,
            value: 8,
            maximum: 3,
        })
    ));
}

#[test]
fn test_domain_property_limits_accept_exact_count_and_utf8_key_byte_bounds() {
    let mut config = Config::new();
    config.set("é", "value").expect("the property should be set");
    let input = to_vec(&config).expect("the config should serialize");
    let limits = ConfigWireLimits::builder()
        .max_properties(1)
        .max_property_key_bytes(2)
        .build();

    let _restored = Config::decode_json_slice_with_limits(&input, limits)
        .expect("count and UTF-8 key byte limits should accept exact bounds");

    let limits = ConfigWireLimits::builder().max_property_key_bytes(1).build();
    assert!(matches!(
        Config::decode_json_slice_with_limits(&input, limits),
        Err(ConfigWireDecodeError::LimitExceeded {
            kind: ConfigWireLimitKind::PropertyKeyBytes,
            value: 2,
            maximum: 1,
        })
    ));
}

#[test]
fn test_domain_limits_allow_invalid_property_decode_when_within_bounds() {
    let input = br#"{"version":1,"properties":{"x":null}}"#;

    assert!(matches!(
        Config::decode_json_slice(input),
        Err(ConfigWireDecodeError::Representation {
            ref path,
            reason: ConfigWireRepresentationErrorKind::InvalidType,
        }) if path == "/properties/x"
    ));
}

#[test]
fn test_ordinary_deserialize_enforces_default_property_count_budget() {
    let mut config = Config::new();
    for index in 0..=ConfigWireLimits::DEFAULT_MAX_PROPERTIES {
        config.set(format!("item{index}"), index).unwrap();
    }
    let input = to_vec(&config).expect("the large config should serialize");

    let error = from_slice::<Config>(&input)
        .expect_err("ordinary Deserialize should reject a map beyond the shared entry budget");

    assert!(
        error.to_string().contains("MapEntries"),
        "unexpected budget error: {error}"
    );
}

/// Verifies legacy runtime policy data is accepted but never applied.
#[test]
fn test_config_wire_ignores_unversioned_read_options() {
    let mut config = Config::new();
    config
        .set("server.port", "8080")
        .expect("setting the property should succeed");

    let mut legacy = to_value(&config).expect("serializing config should succeed");
    let object = legacy.as_object_mut().expect("config wire should be a JSON object");
    object.remove("version");
    object.insert(
        "read_options".to_owned(),
        json!({
            "conversion": {"collection": {"split_scalar_strings": true}},
            "environment_fallback_enabled": true,
        }),
    );

    let restored: Config = from_value(legacy).expect("legacy wire with runtime data should load");

    assert_eq!(restored.default_read_policy(), &ReadPolicy::default());
}

/// Verifies readers reject a wire revision they do not implement.
#[test]
fn test_config_wire_rejects_unknown_version() {
    let mut config = Config::new();
    config
        .set("server.port", 8080_u16)
        .expect("setting the property should succeed");

    let mut wire = to_value(&config).expect("serializing config should succeed");
    wire["version"] = json!(2);

    let error = from_value::<Config>(wire).expect_err("unsupported config wire versions must be rejected");

    assert!(error.to_string().contains("unsupported config wire version"));
}

#[test]
fn test_config_wire_limits_apply_to_nested_values() {
    let mut config = Config::new();
    config
        .set("values", vec![1_i32, 2])
        .expect("setting the collection should succeed");
    let input = to_vec(&config).expect("config should serialize");
    let limits = ConfigWireLimits::default();
    let structure = StructureLimits::builder()
        .sequence_items_limit(ResourceLimit::new(JsonResource::SequenceItems, 1))
        .build();
    let value = JsonValueLimits::builder().structure_limits(structure).build();
    let decode = JsonDecodeLimits::builder()
        .input_bytes_limit(ResourceLimit::new(
            JsonResource::InputBytes,
            u64::try_from(input.len()).expect("input length must fit"),
        ))
        .value_limits(value)
        .build();
    let limits = ConfigWireLimits::builder_from(&limits).json_decode(decode).build();

    assert!(matches!(
        Config::decode_json_slice_with_limits(&input, limits),
        Err(ConfigWireDecodeError::Budget(BudgetError::LimitExceeded {
            resource: JsonResource::SequenceItems,
            observed: Observation::Exact(2),
            maximum: 1,
        }))
    ));
}

fn assert_decode_rejects_resource(input: &[u8], decode: JsonDecodeLimits<JsonResource, u64>, resource: JsonResource) {
    let limits = ConfigWireLimits::builder_from(&ConfigWireLimits::default())
        .json_decode(decode)
        .build();
    let error = Config::decode_json_slice_with_limits(input, limits)
        .expect_err("the configured JSON budget must reject this input");
    let ConfigWireDecodeError::Budget(error) = error else {
        panic!("expected a budget error, got {error:?}");
    };
    assert_eq!(error.resource(), &resource);
}

#[test]
fn test_config_wire_decode_enforces_each_json_budget_dimension() {
    let empty = to_vec(&Config::new()).expect("the empty config should serialize");
    assert_decode_rejects_resource(
        &empty,
        JsonDecodeLimits::builder().max_input_bytes(0).build(),
        JsonResource::InputBytes,
    );
    assert_decode_rejects_resource(
        &empty,
        JsonDecodeLimits::builder().max_depth(0).build(),
        JsonResource::Depth,
    );
    assert_decode_rejects_resource(
        &empty,
        JsonDecodeLimits::builder().max_nodes(0).build(),
        JsonResource::Nodes,
    );
    assert_decode_rejects_resource(
        &empty,
        JsonDecodeLimits::builder().max_map_entries(0).build(),
        JsonResource::MapEntries,
    );
    assert_decode_rejects_resource(
        &empty,
        JsonDecodeLimits::builder().max_key_bytes(0).build(),
        JsonResource::KeyBytes,
    );
    assert_decode_rejects_resource(
        &empty,
        JsonDecodeLimits::builder().max_number_bytes(0).build(),
        JsonResource::NumberBytes,
    );
    assert_decode_rejects_resource(
        &empty,
        JsonDecodeLimits::builder().max_payload_bytes(0).build(),
        JsonResource::PayloadBytes,
    );

    let mut config = Config::builder().description("description").build();
    config
        .set("values", vec![1_i32, 2])
        .expect("setting the collection should succeed");
    let input = to_vec(&config).expect("the config should serialize");
    assert_decode_rejects_resource(
        &input,
        JsonDecodeLimits::builder().max_sequence_items(1).build(),
        JsonResource::SequenceItems,
    );
    assert_decode_rejects_resource(
        &input,
        JsonDecodeLimits::builder().max_string_bytes(0).build(),
        JsonResource::StringBytes,
    );
}

#[test]
fn test_config_wire_decode_rejects_nested_values_over_depth_limit() {
    let mut config = Config::new();
    config
        .set("values", vec![1_i32, 2])
        .expect("setting the collection should succeed");
    let input = to_vec(&config).expect("the config should serialize");

    assert_decode_rejects_resource(
        &input,
        JsonDecodeLimits::builder().max_depth(3).build(),
        JsonResource::Depth,
    );
}

/// Verifies bounded encoding round-trips with the default limits.
#[test]
fn test_config_wire_bounded_encode_round_trips_with_default_limits() {
    let mut config = Config::builder().description("bounded wire round trip").build();
    config
        .set("server.port", 8080_u16)
        .expect("setting the property should succeed");

    let encoded = config
        .encode_json_vec()
        .expect("default limits should encode the configuration");
    let restored = Config::decode_json_slice(&encoded).expect("the bounded encoding should decode");

    assert_eq!(restored, config);
}

/// Verifies bounded encoding remains byte-compatible with ordinary Serde.
#[test]
fn test_config_wire_bounded_encode_matches_ordinary_serde_bytes() {
    let empty = Config::new();

    let mut config = Config::builder().description("prepared wire view").build();
    config
        .set("z-last", 9_i32)
        .expect("setting the later-sorted property should succeed");
    config
        .set("a-first", vec![7_i16])
        .expect("setting the single-item collection should succeed");
    config
        .set("json", json!({"enabled": true, "values": [1, 2, 3]}))
        .expect("setting the JSON property should succeed");
    config
        .set_null("unset", DataType::String)
        .expect("setting the unset property should succeed");
    config
        .get_property_mut("json")
        .expect("the JSON property should be present")
        .expect("the JSON property should be mutable")
        .set_description(Some("JSON payload".to_owned()))
        .expect("setting the property description should succeed");
    config
        .set_final("z-last", true)
        .expect("marking the property final should succeed");

    for config in [empty, config] {
        let serde_bytes = to_vec(&config).expect("ordinary Serde should encode the configuration");
        let bounded_bytes = config
            .encode_json_vec()
            .expect("bounded encoding should encode the configuration");
        assert_eq!(bounded_bytes, serde_bytes);

        let decoded = Config::decode_json_slice(&bounded_bytes).expect("the bounded encoding should decode again");
        assert_eq!(decoded, config);
    }
}

/// Verifies bounded encoding preserves per-property validation order.
#[test]
fn test_config_wire_bounded_encode_preserves_mixed_error_order() {
    let mut budget_before_representation = Config::new();
    budget_before_representation
        .set("a-values", vec![1_i32; 4_097])
        .expect("setting the over-limit collection should succeed");
    budget_before_representation
        .set("z-non-finite", f64::NAN)
        .expect("setting the non-finite value should succeed");

    assert!(matches!(
        budget_before_representation.encode_json_vec(),
        Err(ConfigWireEncodeError::Value(ValueWireEncodeError::Budget(
            BudgetError::LimitExceeded {
                resource: JsonResource::SequenceItems,
                ..
            }
        )))
    ));

    let mut representation_before_budget = Config::new();
    representation_before_budget
        .set("a-non-finite", f64::NAN)
        .expect("setting the non-finite value should succeed");
    representation_before_budget
        .set("z-values", vec![1_i32; 4_097])
        .expect("setting the over-limit collection should succeed");

    assert!(matches!(
        representation_before_budget.encode_json_vec(),
        Err(ConfigWireEncodeError::Value(
            ValueWireEncodeError::NonFiniteFloat { .. }
        ))
    ));

    let mut healthy = Config::new();
    healthy
        .set("value", 42_i32)
        .expect("setting the valid value should succeed");
    assert!(healthy.encode_json_vec().is_ok());
}

/// Verifies bounded encoding rejects an excessive property count.
#[test]
fn test_config_wire_bounded_encode_rejects_property_count() {
    let mut config = Config::new();
    config
        .set("server.port", 8080_u16)
        .expect("setting the property should succeed");
    let limits = ConfigWireLimits::builder().max_properties(0).build();

    assert!(matches!(
        config.encode_json_vec_with_limits(limits),
        Err(ConfigWireEncodeError::LimitExceeded {
            kind: ConfigWireLimitKind::Properties,
            value: 1,
            maximum: 0,
        })
    ));
}

/// Verifies bounded encoding rejects an excessive property-key length.
#[test]
fn test_config_wire_bounded_encode_rejects_property_key_bytes() {
    let mut config = Config::new();
    config
        .set("server.port", 8080_u16)
        .expect("setting the property should succeed");
    let limits = ConfigWireLimits::builder().max_property_key_bytes(5).build();

    assert!(matches!(
        config.encode_json_vec_with_limits(limits),
        Err(ConfigWireEncodeError::LimitExceeded {
            kind: ConfigWireLimitKind::PropertyKeyBytes,
            value: 11,
            maximum: 5,
        })
    ));
}

/// Verifies bounded encoding rejects an excessive final output size.
#[test]
fn test_config_wire_bounded_encode_rejects_final_output_bytes() {
    let mut config = Config::new();
    config
        .set("server.port", 8080_u16)
        .expect("setting the property should succeed");
    let encoded = config
        .encode_json_vec()
        .expect("default limits should encode the configuration");
    let maximum = u64::try_from(encoded.len() - 1).expect("output length must fit");
    let limits = ConfigWireLimits::default();
    let encode = JsonEncodeLimits::builder()
        .output_bytes_limit(ResourceLimit::new(JsonResource::OutputBytes, maximum))
        .build();
    let limits = ConfigWireLimits::builder_from(&limits).json_encode(encode).build();

    let result = config.encode_json_vec_with_limits(limits);
    assert!(
        matches!(
            &result,
            Err(ConfigWireEncodeError::Budget(BudgetError::Insufficient {
                resource: JsonResource::OutputBytes,
                limit,
                remaining,
                requested,
            })) if *limit == maximum
                && *remaining == maximum
                && *requested == maximum + 1
        ),
        "unexpected encoding result: {result:?}"
    );
}

/// Verifies bounded encoding rejects unsupported value representations.
#[test]
fn test_config_wire_bounded_encode_preflights_value_representation() {
    let mut config = Config::new();
    config
        .set("ratio", f64::NAN)
        .expect("setting the non-finite value should succeed");

    assert!(matches!(
        config.encode_json_vec(),
        Err(ConfigWireEncodeError::Value(
            ValueWireEncodeError::NonFiniteFloat { .. }
        ))
    ));
}

/// Verifies bounded encoding rejects non-finite floats in scalar and collection
/// values.
#[test]
fn test_config_wire_bounded_encode_rejects_non_finite_float_scalars_and_collections() {
    for value in [f64::NAN, f64::INFINITY] {
        let mut scalar = Config::new();
        scalar
            .set("value", value)
            .expect("setting the non-finite scalar should succeed");
        assert!(matches!(
            scalar.encode_json_vec(),
            Err(ConfigWireEncodeError::Value(
                ValueWireEncodeError::NonFiniteFloat { .. }
            ))
        ));

        let mut config = Config::new();
        config
            .set("values", vec![1.0_f64, value])
            .expect("setting the non-finite collection should succeed");

        assert!(matches!(
            config.encode_json_vec(),
            Err(ConfigWireEncodeError::Value(
                ValueWireEncodeError::NonFiniteFloat { .. }
            ))
        ));
    }
}

/// Verifies bounded encoding keeps unified arbitrary-precision JSON rejection.
#[test]
fn test_config_wire_bounded_encode_rejects_unroundtrippable_json_number() {
    let number: Value =
        from_str("0.12345678901234567890123").expect("arbitrary-precision JSON should preserve the input number");
    let mut config = Config::new();
    config
        .set("payload", number)
        .expect("setting the JSON number should succeed");

    assert!(matches!(
        config.encode_json_vec(),
        Err(ConfigWireEncodeError::Value(
            ValueWireEncodeError::JsonNumberNotRoundTrippable
        ))
    ));
}

/// Verifies the UInt128 wire string is not charged as a JSON number.
#[test]
fn test_config_wire_bounded_encode_accepts_uint128_string_with_small_number_budget() {
    let mut config = Config::new();
    config
        .set("value", 123_u128)
        .expect("setting the UInt128 value should succeed");
    let limits = ConfigWireLimits::builder_from(&ConfigWireLimits::default())
        .json_encode(JsonEncodeLimits::builder().max_number_bytes(2).build())
        .build();

    let encoded = config
        .encode_json_vec_with_limits(limits)
        .expect("the UInt128 wire string should fit a two-byte number budget");
    let wire: Value = from_slice(&encoded).expect("encoded config should be valid JSON");
    assert_eq!(wire["version"], json!(1));
    assert_eq!(
        wire["properties"]["value"]["value"]["value"]["scalar"]["uint128"],
        json!("123")
    );
}

/// Verifies compact float formatting is measured at its actual wire length.
#[test]
fn test_config_wire_bounded_encode_accepts_compact_float_with_ten_byte_number_budget() {
    let mut config = Config::new();
    config
        .set("value", 1e100_f64)
        .expect("setting the Float64 value should succeed");
    let limits = ConfigWireLimits::builder_from(&ConfigWireLimits::default())
        .json_encode(JsonEncodeLimits::builder().max_number_bytes(10).build())
        .build();

    let encoded = config
        .encode_json_vec_with_limits(limits)
        .expect("the compact Float64 wire number should fit a ten-byte budget");
    let wire: Value = from_slice(&encoded).expect("encoded config should be valid JSON");
    assert_eq!(wire["version"], json!(1));
    assert_eq!(
        wire["properties"]["value"]["value"]["value"]["scalar"]["float64"],
        json!(1e100)
    );
}

/// Verifies bounded decoding rejects malformed JSON during preflight.
#[test]
fn test_config_wire_bounded_decode_preflights_json_syntax() {
    let input = br#"{"version":1,"properties":{}"#;

    let result = Config::decode_json_slice(input);
    assert!(
        matches!(
            &result,
            Err(ConfigWireDecodeError::Syntax(error))
                if error.reason() == JsonSyntaxErrorReason::UnexpectedEnd
                    && error.offset() == 28
                    && error.line() == 1
                    && error.column() == 29
        ),
        "unexpected decoding result: {result:?}"
    );
}

/// Verifies bounded decoding classifies an invalid envelope type at its path.
#[test]
fn test_config_wire_reports_invalid_version_type_without_value() {
    let error = Config::decode_json_slice(br#"{"version":true,"properties":{}}"#)
        .expect_err("an invalid wire version type must be rejected");

    assert!(matches!(
        error,
        ConfigWireDecodeError::Representation {
            ref path,
            reason: ConfigWireRepresentationErrorKind::InvalidType,
        } if path == "/version"
    ));
}

#[test]
fn test_ordinary_deserialize_reports_safe_wire_path() {
    let error = from_value::<Config>(json!({"version": true, "properties": {}}))
        .expect_err("ordinary deserialization must retain the safe wire path");

    assert!(error.to_string().contains("/version"));
    assert!(!error.to_string().contains("true"));
}

#[test]
fn test_config_wire_reports_missing_property_value() {
    let error = Config::decode_json_slice(
        br#"{"version":1,"properties":{"service.port":{"name":"service.port","is_final":false}}}"#,
    )
    .expect_err("a missing property value must be rejected");

    assert!(matches!(
        error,
        ConfigWireDecodeError::Representation {
            ref path,
            reason: ConfigWireRepresentationErrorKind::MissingField,
        } if path == "/properties/service.port/value"
    ));
}

#[test]
fn test_config_wire_reports_invalid_property_metadata_type() {
    let error = Config::decode_json_slice(
        br#"{"version":1,"properties":{"service.port":{"name":"service.port","value":{},"is_final":"false"}}}"#,
    )
    .expect_err("a property metadata type mismatch must be rejected");

    assert!(matches!(
        error,
        ConfigWireDecodeError::Representation {
            ref path,
            reason: ConfigWireRepresentationErrorKind::InvalidType,
        } if path == "/properties/service.port/is_final"
    ));
}

#[test]
fn test_config_wire_reports_unknown_property_metadata_field() {
    let error = Config::decode_json_slice(
        br#"{"version":1,"properties":{"service.port":{"name":"service.port","value":{},"is_final":false,"future":1}}}"#,
    )
    .expect_err("an unknown property field must be rejected");

    assert!(matches!(
        error,
        ConfigWireDecodeError::Representation {
            ref path,
            reason: ConfigWireRepresentationErrorKind::UnknownField,
        } if path == "/properties/service.port"
    ));
}

#[test]
fn test_config_wire_pointer_escapes_property_key_segments() {
    let error = Config::decode_json_slice(br#"{"version":1,"properties":{"a~/b":{"name":"a~/b","is_final":false}}}"#)
        .expect_err("a missing field under an escaped property key must be rejected");

    assert!(matches!(
        error,
        ConfigWireDecodeError::Representation {
            ref path,
            reason: ConfigWireRepresentationErrorKind::MissingField,
        } if path == "/properties/a~0~1b/value"
    ));
}

#[test]
fn test_config_wire_redacts_nested_invalid_value_from_error_chain() {
    let secret = "wire-secret-marker-7fc3";
    let input = format!(
        r#"{{"version":1,"properties":{{"secret.key":{{"name":"secret.key","value":{{"{secret}":"{secret}"}},"is_final":false}}}}}}"#
    );
    let error = Config::decode_json_slice(input.as_bytes())
        .expect_err("an invalid nested value representation must be rejected");

    assert!(!error.to_string().contains(secret));
    assert!(!format!("{error:?}").contains(secret));
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        assert!(!cause.to_string().contains(secret));
        assert!(!format!("{cause:?}").contains(secret));
        source = cause.source();
    }
}

/// Verifies configuration invariants are reported after runtime decoding.
#[test]
fn test_config_wire_reports_configuration_invariant_after_decoding() {
    let mut config = Config::new();
    for index in 0..20 {
        config
            .set(format!("server.item{index}"), index as u64)
            .expect("setting the property should succeed");
    }

    let mut wire = to_value(&config).expect("serializing config should succeed");
    wire["properties"]["server.item0"]["name"] = json!("bad.name");
    let input = to_vec(&wire).expect("serializing the wire object should succeed");
    let limits = ConfigWireLimits::default();
    let decode = JsonDecodeLimits::builder()
        .input_bytes_limit(ResourceLimit::new(
            JsonResource::InputBytes,
            u64::try_from(input.len()).expect("input length must fit"),
        ))
        .build();
    let limits = ConfigWireLimits::builder_from(&limits).json_decode(decode).build();

    let result = Config::decode_json_slice_with_limits(&input, limits);
    assert!(matches!(
        result,
        Err(ConfigWireDecodeError::InvalidConfig(error))
            if error.contains("does not match property name")
    ));
}

/// Verifies V1 rejects fields that are outside its published wire contract.
#[test]
fn test_config_wire_rejects_unknown_v1_fields() {
    let mut config = Config::new();
    config
        .set("server.port", 8080_u16)
        .expect("setting the property should succeed");

    let mut wire = to_value(&config).expect("serializing config should succeed");
    wire["future_field"] = json!(true);

    from_value::<Config>(wire).expect_err("unknown V1 fields must not silently deserialize as legacy");
}

/// Verifies legacy runtime policy data is not part of the versioned contract.
#[test]
fn test_config_wire_rejects_read_options_in_v1_payload() {
    let mut config = Config::new();
    config
        .set("server.port", 8080_u16)
        .expect("setting the property should succeed");

    let mut wire = to_value(&config).expect("serializing config should succeed");
    wire["read_options"] = json!({"environment_fallback_enabled": true});

    from_value::<Config>(wire).expect_err("versioned config wire must not contain runtime policies");
}

/// Verifies persisted map keys cannot disagree with their embedded property
/// name.
#[test]
fn test_config_wire_rejects_property_name_mismatch() {
    let mut config = Config::new();
    config
        .set("server.port", 8080_u16)
        .expect("setting the property should succeed");

    let mut wire = to_value(&config).expect("serializing config should succeed");
    wire["properties"]["server.port"]["name"] = json!("wrong.name");

    let error = from_value::<Config>(wire).expect_err("property name mismatches must be rejected");

    assert!(error.to_string().contains("does not match property name"));
}

#[test]
fn test_config_wire_rejects_duplicate_property_map_keys() {
    let input = br#"{"version":1,"properties":{"server.port":{"name":"server.port","value":{"version":1,"value":{"scalar":{"int32":1}}},"description":null,"is_final":false},"server.port":{"name":"server.port","value":{"version":1,"value":{"scalar":{"int32":2}}},"description":null,"is_final":false}}}"#;

    assert!(
        Config::decode_json_slice(input).is_err(),
        "duplicate persisted property keys must not be silently overwritten"
    );
}

#[test]
fn test_ordinary_deserialize_rejects_duplicate_property_map_keys() {
    let input = br#"{"version":1,"properties":{"server.port":{"name":"server.port","value":{"version":1,"value":{"scalar":{"int32":1}}},"description":null,"is_final":false},"server.port":{"name":"server.port","value":{"version":1,"value":{"scalar":{"int32":2}}},"description":null,"is_final":false}}}"#;

    let error = from_slice::<Config>(input)
        .expect_err("ordinary Deserialize must not silently overwrite duplicate property keys");
    assert!(
        error.to_string().contains("duplicate JSON object key"),
        "unexpected duplicate-key error: {error}"
    );
}

#[test]
fn test_ordinary_duplicate_key_is_rejected_before_its_value() {
    let input = r#"{"description":null,"description":[}"#;
    let error = from_str::<Config>(input).unwrap_err();
    assert!(error.to_string().contains("duplicate JSON object key"));
}

#[test]
fn test_nested_duplicate_key_is_rejected_and_sibling_keys_are_independent() {
    let input = r#"{"properties":{},"read_options":{"k":1,"k":[}}"#;
    let error = from_str::<Config>(input).unwrap_err();
    assert!(error.to_string().contains("duplicate JSON object key"));

    let input = r#"{"properties":{},"read_options":{"a":{"k":1},"b":{"k":2}}}"#;
    drop(from_str::<Config>(input).expect("same key in separate objects is valid"));
}

#[test]
fn test_key_budget_error_precedes_unread_value_syntax_error() {
    let length = usize::try_from(ConfigWireLimits::DEFAULT_MAX_KEY_BYTES).unwrap() + 1;
    let key = "x".repeat(length);
    let input = format!(r#"{{"properties":{{}},"read_options":{{"{key}":[}}"#);
    let error = from_str::<Config>(&input).unwrap_err();
    assert!(error.to_string().contains("KeyBytes"));
}

#[test]
fn test_config_wire_reports_the_first_malformed_map_key_with_valid_property_names() {
    let mut config = Config::new();
    config
        .set("server.port", 8080_u16)
        .expect("setting the property should succeed");

    let mut wire = to_value(&config).expect("serializing config should succeed");
    let properties = wire["properties"]
        .as_object_mut()
        .expect("properties should be an object");
    let property = properties
        .remove("server.port")
        .expect("the serialized property should exist");
    properties.insert("z..port".to_owned(), property.clone());
    properties.insert("a..port".to_owned(), property);

    let input = to_vec(&wire).expect("serializing the wire object should succeed");
    let error = Config::decode_json_slice(&input).expect_err("malformed config wire keys must be rejected");

    assert!(
        matches!(&error, ConfigWireDecodeError::InvalidConfig(message)
            if message.contains("a..port") && message.contains("empty segment")),
        "unexpected deserialization error: {error}"
    );
}

/// Verifies both public decoding paths distinguish a missing legacy field from
/// every explicitly supplied V1 value.
#[test]
fn test_config_wire_read_options_presence_matrix() {
    let cases = [
        (r#"{"version":1}"#, true),
        (r#"{"version":1,"read_options":null}"#, false),
        (r#"{"version":1,"read_options":{}}"#, false),
        (r#"{"version":1,"read_options":0}"#, false),
        (r#"{}"#, true),
        (r#"{"read_options":null}"#, true),
        (r#"{"read_options":{}}"#, true),
    ];

    for (input, accepted) in cases {
        let value: Value = from_str(input).expect("test wire input should be valid JSON");
        if accepted {
            let config = from_value::<Config>(value).expect("accepted wire input should deserialize through Serde");
            assert!(
                config.is_empty(),
                "accepted Serde input must decode as an empty config: {input}"
            );

            let config = Config::decode_json_slice(input.as_bytes())
                .expect("accepted wire input should decode through the bounded API");
            assert!(
                config.is_empty(),
                "accepted bounded input must decode as an empty config: {input}"
            );
        } else {
            let error = from_value::<Config>(value).expect_err("explicit V1 read_options must be rejected by Serde");
            assert!(
                error.to_string().contains("read_options"),
                "unexpected field error: {error}"
            );

            let error = Config::decode_json_slice(input.as_bytes())
                .expect_err("explicit V1 read_options must be rejected by bounded decoding");
            assert!(
                matches!(&error, ConfigWireDecodeError::InvalidConfig(message) if message.contains("read_options")),
                "unexpected wire error: {error}"
            );
        }
    }
}

/// Verifies control characters are escaped only when representation paths are
/// displayed.
#[test]
fn test_wire_representation_display_escapes_property_pointer_segments() {
    for name in [
        "line\nfeed",
        "carriage\rreturn",
        "escape\u{1b}char",
        "雪",
        "tilde~slash/",
    ] {
        let v1 = json!({"version": 1, "properties": {name: {"name": name, "is_final": false}}});
        let mut legacy = v1.clone();
        legacy.as_object_mut().expect("wire object").remove("version");
        let escaped_name = name.replace('~', "~0").replace('/', "~1");
        let expected_path = format!("/properties/{escaped_name}/value");

        for wire in [legacy, v1] {
            let ordinary_error =
                from_value::<Config>(wire.clone()).expect_err("malformed property attributes must fail ordinary Serde");
            assert!(!ordinary_error.to_string().chars().any(char::is_control));

            let error = Config::decode_json_slice(wire.to_string().as_bytes())
                .expect_err("malformed property wire data must be rejected");
            match &error {
                ConfigWireDecodeError::Representation { path, reason } => {
                    assert_eq!(path, &expected_path);
                    assert_eq!(*reason, ConfigWireRepresentationErrorKind::MissingField);
                }
                other => panic!("unexpected error variant: {other:?}"),
            }
            let display = error.to_string();
            assert!(!display.chars().any(char::is_control), "raw control in {display:?}");
            assert!(display.contains("/properties/"));
            assert!(display.contains("line\\nfeed") || !name.contains('\n'));
        }
    }
}

/// Verifies ordinary Serde and bounded decoding escape mismatched embedded
/// names.
#[test]
fn test_wire_name_mismatch_displays_escape_controls_for_legacy_and_v1() {
    for name in [
        "line\nfeed",
        "carriage\rreturn",
        "escape\u{1b}char",
        "雪",
        "tilde~slash/",
    ] {
        let mut config = Config::new();
        config.set("safe.key", 1_u16).expect("valid property should be set");
        let mut v1 = to_value(&config).expect("config should serialize");
        v1["properties"]["safe.key"]["name"] = json!(name);
        let mut legacy = v1.clone();
        legacy.as_object_mut().expect("wire object").remove("version");

        for wire in [legacy, v1] {
            let serde_error = from_value::<Config>(wire.clone()).expect_err("mismatch must fail Serde");
            let serde_display = serde_error.to_string();
            assert!(
                !serde_display.chars().any(char::is_control),
                "raw control in {serde_display:?}"
            );
            assert!(serde_display.contains("does not match property name"));
            assert!(serde_display.contains("\\n") || !name.contains('\n'));

            let decode_error = Config::decode_json_slice(wire.to_string().as_bytes())
                .expect_err("mismatch must fail bounded decoding");
            match &decode_error {
                ConfigWireDecodeError::InvalidConfig(message) => {
                    assert!(message.contains("does not match property name"));
                    assert!(message.contains(name));
                }
                other => panic!("unexpected bounded error variant: {other:?}"),
            }
            let display = decode_error.to_string();
            assert!(!display.chars().any(char::is_control), "raw control in {display:?}");
            assert!(display.contains("\\n") || !name.contains('\n'));
        }
    }
}
