// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================

// Tests for configurable read parsing behavior.

use std::cell::Cell;
use std::hint::black_box;

use qubit_config::Config;
use qubit_config::ConfigError;
use qubit_config::ConfigErrorKind;
use qubit_config::ConfigReader;
use qubit_config::ConfigResult;
use qubit_config::Property;
use qubit_config::conversion::ConfigParseContext;
use qubit_config::conversion::FromConfig;
use qubit_config::options::InterpolationSources;
use qubit_config::options::ReadPolicy;
use qubit_config::options::ReadPolicyBuilder;
use qubit_datatype::BlankStringPolicy;
use qubit_datatype::BooleanConversionPolicy;
use qubit_datatype::CollectionConversionPolicy;
use qubit_datatype::ConversionLimits;
use qubit_datatype::ConversionOperationLimits;
use qubit_datatype::ConversionPolicy;
use qubit_datatype::ConversionResource;
use qubit_datatype::DurationConversionLimits;
use qubit_datatype::DurationConversionPolicy;
use qubit_datatype::DurationUnit;
use qubit_datatype::EmptyItemPolicy;
use qubit_datatype::NumericConversionLimits;
use qubit_datatype::NumericConversionPolicy;
use qubit_datatype::StringConversionPolicy;
use qubit_datatype::SuffixlessDurationPolicy;
use qubit_value::ValueError;

#[test]
fn test_conversion_traits_preserve_conversion_policy() {
    let policy = ReadPolicy::default();
    let conversion_policy: &ConversionPolicy = policy.as_ref();
    assert_eq!(conversion_policy, policy.conversion_policy());
    let conversion_limits: &ConversionLimits = policy.as_ref();
    assert_eq!(conversion_limits, policy.conversion_limits());

    let converted = ReadPolicy::from(ConversionPolicy::env_friendly());
    assert_eq!(converted.conversion_policy(), &ConversionPolicy::env_friendly());

    let defaults = ReadPolicy::default();
    assert_eq!(converted.conversion_limits(), defaults.conversion_limits());
    assert_eq!(converted.interpolation_sources(), defaults.interpolation_sources());
    assert_eq!(converted.max_interpolation_depth(), defaults.max_interpolation_depth());
    assert_eq!(
        converted.max_interpolation_expansions(),
        defaults.max_interpolation_expansions()
    );
    assert_eq!(
        converted.max_interpolation_output_bytes(),
        defaults.max_interpolation_output_bytes()
    );
}

thread_local! {
    /// Counts target conversions in the RSC204 blank-value regression tests.
    static RSC204_CONVERSION_CALLS: Cell<usize> = const { Cell::new(0) };
}

/// Conversion target that records each call to verify blank inputs are skipped.
#[derive(Debug)]
struct Rsc204CountedString;

impl FromConfig for Rsc204CountedString {
    fn from_config(property: &Property, context: &ConfigParseContext<'_>) -> ConfigResult<Self> {
        RSC204_CONVERSION_CALLS.with(|calls| calls.set(calls.get() + 1));
        String::from_config(property, context).map(|_| Self)
    }
}

/// Resets the per-thread conversion counter before an assertion scenario.
fn reset_rsc204_conversion_calls() {
    RSC204_CONVERSION_CALLS.with(|calls| calls.set(0));
}

/// Returns the number of conversions observed in the current thread.
fn rsc204_conversion_calls() -> usize {
    RSC204_CONVERSION_CALLS.with(Cell::get)
}

/// Builds a policy with blank strings treated as missing and a byte budget.
fn rsc204_policy(input_limit: u64) -> ReadPolicy {
    ReadPolicy::builder()
        .blank_string_policy(BlankStringPolicy::TreatAsMissing)
        .conversion_limits(
            ConversionLimits::builder()
                .operation_limits(
                    ConversionOperationLimits::builder()
                        .max_input_bytes(input_limit)
                        .build(),
                )
                .build(),
        )
        .build()
}

#[test]
fn test_rsc204_blank_scalar_precheck_skips_target_conversion_and_budget() {
    for value in ["", "                ", "\u{2003}"] {
        for input_limit in [0, 1, value.len() as u64] {
            let mut config = Config::new();
            config.set("value", value).unwrap();
            let policy = rsc204_policy(input_limit);
            let reader = config.read_with(&policy);
            reset_rsc204_conversion_calls();
            assert!(reader.get_optional::<Rsc204CountedString>("value").unwrap().is_none());
            assert_eq!(rsc204_conversion_calls(), 0);
            reset_rsc204_conversion_calls();
            let error = reader.get::<Rsc204CountedString>("value").unwrap_err();
            assert_eq!(error.kind(), ConfigErrorKind::PropertyHasNoValue);
            assert_eq!(error.path(), Some("value"));
            assert_eq!(rsc204_conversion_calls(), 0);
            assert_eq!(reader.get_or::<String>("value", "fallback").unwrap(), "fallback");
        }
    }

    let mut config = Config::new();
    config.set("value", "x").unwrap();
    let policy = rsc204_policy(0);
    let reader = config.read_with(&policy);
    reset_rsc204_conversion_calls();
    let error = reader
        .get_optional::<Rsc204CountedString>("value")
        .expect_err("non-empty input must be admitted before conversion");
    assert_eq!(rsc204_conversion_calls(), 1);
    assert_eq!(error.kind(), ConfigErrorKind::Conversion);
    assert!(matches!(
        error,
        ConfigError::ConversionError { key, source, .. }
            if key == "value"
                && source.resource() == Some(ConversionResource::InputBytes)
    ));

    let policy = rsc204_policy(1);
    let reader = config.read_with(&policy);
    reset_rsc204_conversion_calls();
    assert!(reader.get_optional::<Rsc204CountedString>("value").is_ok());
    assert_eq!(rsc204_conversion_calls(), 1);
}

#[test]
fn test_rsc204_blank_alias_is_skipped_before_nonempty_candidate_conversion() {
    for (input_limit, should_succeed) in [(0, false), (1, true)] {
        let mut config = Config::new();
        config.set("primary", " \t").unwrap();
        config.set("secondary", "x").unwrap();
        let policy = rsc204_policy(input_limit);
        let reader = config.read_with(&policy);
        reset_rsc204_conversion_calls();
        let result = reader.get_optional_any::<Rsc204CountedString>(["primary", "secondary"]);
        if should_succeed {
            assert!(result.unwrap().is_some());
        } else {
            let error = result.expect_err("secondary input exceeds the conversion budget");
            assert_eq!(error.kind(), ConfigErrorKind::Conversion);
            assert_eq!(error.path(), Some("secondary"));
            assert!(matches!(
                error,
                ConfigError::ConversionError {
                    key,
                    source_index: None,
                    source,
                } if key == "secondary"
                    && source.resource() == Some(ConversionResource::InputBytes)
            ));
        }
        assert_eq!(
            rsc204_conversion_calls(),
            1,
            "only the non-empty candidate should enter FromConfig",
        );
        let result = reader.get_any_or::<String>(["primary", "secondary"], "fallback");
        if should_succeed {
            assert_eq!(result.unwrap(), "x");
        } else {
            let error = result.expect_err("secondary input exceeds the conversion budget");
            assert_eq!(error.kind(), ConfigErrorKind::Conversion);
            assert_eq!(error.path(), Some("secondary"));
            assert!(matches!(
                error,
                ConfigError::ConversionError {
                    key,
                    source_index: None,
                    source,
                } if key == "secondary"
                    && source.resource() == Some(ConversionResource::InputBytes)
            ));
        }
    }

    let mut config = Config::new();
    config.set("items", vec![" "]).unwrap();
    for input_limit in [0, 1] {
        let policy = rsc204_policy(input_limit);
        let reader = config.read_with(&policy);
        let error = reader.get_optional::<Vec<String>>("items").unwrap_err();
        assert_eq!(error.path(), Some("items"));
        if input_limit == 0 {
            assert_eq!(error.kind(), ConfigErrorKind::Conversion);
            assert!(matches!(
                error,
                ConfigError::ConversionError {
                    key,
                    source_index: Some(0),
                    source,
                } if key == "items"
                    && source.resource() == Some(ConversionResource::InputBytes)
            ));
        } else {
            assert_eq!(error.kind(), ConfigErrorKind::Value);
            assert!(matches!(
                error,
                ConfigError::ValueError {
                    key,
                    source: ValueError::Missing(missing),
                } if key == "items" && missing.source_index() == Some(0)
            ));
        }
    }
    let mut config = Config::new();
    config.set("items", Vec::<String>::new()).unwrap();
    let policy = rsc204_policy(0);
    let reader = config.read_with(&policy);
    assert_eq!(reader.get_optional::<Vec<String>>("items").unwrap(), Some(Vec::new()));
}

#[test]
fn test_global_env_friendly_options_parse_comma_separated_list() {
    let mut config = Config::new();
    config
        .set_default_read_policy(ReadPolicy::env_friendly())
        .set("PORTS", "8080, 8081,,8082")
        .expect("setting test config should succeed");

    let ports = config
        .get::<Vec<u16>>("PORTS")
        .expect("comma-separated scalar string should parse as list");

    assert_eq!(ports, vec![8080, 8081, 8082]);
}

#[test]
fn test_read_with_policy_can_add_custom_boolean_literals() {
    let mut config = Config::new();
    config
        .set("feature.flag", "enabled")
        .expect("setting test config should succeed");

    let options = ReadPolicy::builder()
        .boolean_policy(
            BooleanConversionPolicy::builder()
                .true_literal("enabled")
                .false_literal("disabled")
                .build()
                .expect("custom boolean literals should be distinct"),
        )
        .build();
    let enabled = config
        .read_with(&options)
        .get::<bool>("feature.flag")
        .expect("custom boolean literal should parse");

    assert!(enabled);
}

#[test]
fn test_read_with_policy_can_treat_blank_string_as_missing() {
    let mut config = Config::new();
    config
        .set("primary.name", "   ")
        .expect("setting blank config should succeed");
    config
        .set("legacy.name", "fallback")
        .expect("setting fallback config should succeed");

    let options = ReadPolicy::builder()
        .blank_string_policy(BlankStringPolicy::TreatAsMissing)
        .build();
    let name = config
        .read_with(&options)
        .get_any::<String>(["primary.name", "legacy.name"])
        .expect("blank string should be skipped and alias should be read");

    assert_eq!(name, "fallback");
}

#[test]
fn test_collection_options_can_reject_empty_items() {
    let mut config = Config::new();
    config
        .set_default_read_policy(
            ReadPolicy::builder_from(&ReadPolicy::env_friendly())
                .empty_item_policy(EmptyItemPolicy::Reject)
                .build(),
        )
        .set("PORTS", "8080,,8082")
        .expect("setting test config should succeed");

    let result = config.get::<Vec<u16>>("PORTS");

    assert!(matches!(result, Err(ConfigError::ConversionError { key, .. }) if key == "PORTS"));
}

#[test]
fn test_interpolation_sources_are_explicit_and_env_friendly_is_conversion_only() {
    let default_policy = ReadPolicy::default();
    let enabled_policy = ReadPolicy::builder_from(&default_policy)
        .interpolation_sources(InterpolationSources::ConfigThenEnv)
        .build();

    assert_eq!(default_policy.interpolation_sources(), InterpolationSources::ConfigOnly);
    assert_eq!(
        enabled_policy.interpolation_sources(),
        InterpolationSources::ConfigThenEnv
    );
    assert_eq!(
        ReadPolicy::env_friendly().interpolation_sources(),
        InterpolationSources::ConfigOnly
    );
    assert_eq!(default_policy.max_interpolation_depth(), 64);
    assert_eq!(default_policy.max_interpolation_expansions(), 4_096);
    assert_eq!(default_policy.max_interpolation_output_bytes(), 1_048_576,);
}

#[test]
fn test_config_only_options_disable_environment_fallback() {
    let options = ReadPolicy::config_only();

    assert_eq!(options.interpolation_sources(), InterpolationSources::ConfigOnly);
    assert_eq!(options.conversion_policy(), ReadPolicy::default().conversion_policy());
    assert_eq!(options.max_interpolation_depth(), 64);
    assert_eq!(options.max_interpolation_expansions(), 4_096);
    assert_eq!(options.max_interpolation_output_bytes(), 1_048_576);
}

#[test]
fn test_interpolation_limit_builders_replace_defaults() {
    let options = ReadPolicy::builder()
        .max_interpolation_depth(8)
        .max_interpolation_expansions(16)
        .max_interpolation_output_bytes(32)
        .build();

    assert_eq!(options.max_interpolation_depth(), 8);
    assert_eq!(options.max_interpolation_expansions(), 16);
    assert_eq!(options.max_interpolation_output_bytes(), 32);
}

#[test]
fn test_read_policy_serde_uses_direct_interpolation_fields() {
    let options = ReadPolicy::builder()
        .interpolation_sources(InterpolationSources::ConfigThenEnv)
        .max_interpolation_depth(8)
        .max_interpolation_expansions(16)
        .max_interpolation_output_bytes(32)
        .build();

    let json = serde_json::to_value(&options).expect("serialize read policy");

    assert_eq!(json["interpolation_sources"], "ConfigThenEnv");
    assert_eq!(json["max_interpolation_depth"], 8);
    assert_eq!(json["max_interpolation_expansions"], 16);
    assert_eq!(json["max_interpolation_output_bytes"], 32);
    assert!(json.get("enabled").is_none());
    assert!(json.get("substitution").is_none());
    let restored: ReadPolicy = serde_json::from_value(json).expect("deserialize read policy");
    assert_eq!(restored, options);
}

#[test]
fn test_string_and_duration_policies_are_delegated_to_conversion_policy() {
    let string_options = StringConversionPolicy::builder().trim(true).build();
    let duration_options = DurationConversionPolicy::builder()
        .numeric_input_unit(DurationUnit::Milliseconds)
        .build();
    let options = ReadPolicy::builder()
        .string_policy(string_options.clone())
        .duration_policy(duration_options.clone())
        .build();

    assert_eq!(options.conversion_policy().string(), &string_options);
    assert_eq!(options.conversion_policy().duration(), &duration_options);
}

#[test]
fn test_collection_options_builder_is_exposed_directly() {
    let collection_options = CollectionConversionPolicy::builder().split_scalar_strings(true).build();
    let options = ReadPolicy::builder()
        .collection_policy(collection_options.clone())
        .build();

    assert_eq!(options.conversion_policy().collection(), &collection_options,);
}

#[test]
fn test_string_policy_preserves_its_own_blank_string_policy() {
    let string_policy = StringConversionPolicy::builder()
        .blank_string_policy(BlankStringPolicy::Reject)
        .build();

    let policy = ReadPolicy::builder()
        .blank_string_policy(BlankStringPolicy::TreatAsMissing)
        .string_policy(string_policy.clone())
        .build();

    assert_eq!(policy.conversion_policy().string(), &string_policy);
    assert_eq!(
        policy.conversion_policy().string().blank_string_policy(),
        BlankStringPolicy::Reject,
    );
}

#[test]
fn test_collection_policy_preserves_its_own_empty_item_policy() {
    let collection_policy = CollectionConversionPolicy::builder()
        .empty_item_policy(EmptyItemPolicy::Reject)
        .build();

    let policy = ReadPolicy::builder()
        .empty_item_policy(EmptyItemPolicy::Skip)
        .collection_policy(collection_policy.clone())
        .build();

    assert_eq!(policy.conversion_policy().collection(), &collection_policy,);
    assert_eq!(
        policy.conversion_policy().collection().empty_item_policy(),
        EmptyItemPolicy::Reject,
    );
}

#[test]
fn test_from_and_as_ref_preserve_conversion_policy_and_limits() {
    let conversion = ConversionPolicy::env_friendly();

    let options = ReadPolicy::from(conversion.clone());
    let as_ref: &ConversionPolicy = options.as_ref();

    assert_eq!(options.conversion_policy(), &conversion);
    assert_eq!(as_ref, &conversion);

    let limits = ConversionLimits::default();
    let options = ReadPolicy::builder().conversion_limits(limits.clone()).build();
    let as_ref: &ConversionLimits = options.as_ref();
    assert_eq!(options.conversion_limits(), &limits);
    assert_eq!(as_ref, &limits);
}

#[test]
fn test_conversion_traits_preserve_policy_values() {
    let policy = ReadPolicy::default();
    let conversion_policy: &ConversionPolicy = policy.as_ref();
    assert_eq!(conversion_policy, policy.conversion_policy());
    let conversion_limits: &ConversionLimits = policy.as_ref();
    assert_eq!(conversion_limits, policy.conversion_limits());

    let converted = ReadPolicy::from(ConversionPolicy::env_friendly());
    assert_eq!(converted.conversion_policy(), &ConversionPolicy::env_friendly());
}

#[test]
fn test_config_serialization_excludes_read_policy() {
    let mut config = Config::new();
    config
        .set_default_read_policy(
            ReadPolicy::builder_from(&ReadPolicy::env_friendly())
                .empty_item_policy(EmptyItemPolicy::Reject)
                .build(),
        )
        .set("PORTS", "8080,,8081")
        .expect("setting test config should succeed");

    let json = serde_json::to_string(&config).expect("serializing config should succeed");
    assert!(!json.contains("interpolation_sources"));
    let restored: Config = serde_json::from_str(&json).expect("deserializing config should succeed");

    assert_ne!(restored.default_read_policy(), config.default_read_policy());
    assert_eq!(restored.default_read_policy(), &ReadPolicy::default());
    assert!(restored.get::<Vec<u16>>("PORTS").is_err());
}

#[test]
fn test_read_policy_serde_defaults_are_readable() {
    let default_options: ReadPolicy = serde_json::from_str("{}").expect("empty options should use defaults");
    let nested_defaults: ReadPolicy = serde_json::from_value(serde_json::json!({
        "conversion_policy": {
            "string": {},
            "boolean": {},
            "collection": {},
            "duration": {}
        }
    }))
    .expect("nested empty options should use defaults");
    let missing_boolean_defaults: ReadPolicy = serde_json::from_value(serde_json::json!({
        "conversion_policy": {
            "string": {},
            "collection": {},
            "duration": {}
        }
    }))
    .expect("omitted boolean options should use defaults");

    assert_eq!(default_options, ReadPolicy::default());
    assert_eq!(nested_defaults, ReadPolicy::default());
    assert_eq!(missing_boolean_defaults, ReadPolicy::default());
}

#[test]
fn test_read_policy_serde_round_trips_all_policy_variants() {
    for policy in [
        BlankStringPolicy::Preserve,
        BlankStringPolicy::TreatAsMissing,
        BlankStringPolicy::Reject,
    ] {
        let options = ReadPolicy::builder().blank_string_policy(policy).build();
        let restored: ReadPolicy = serde_json::from_str(&serde_json::to_string(&options).unwrap()).unwrap();
        assert_eq!(restored.conversion_policy().string().blank_string_policy(), policy);
    }

    for policy in [EmptyItemPolicy::Keep, EmptyItemPolicy::Skip, EmptyItemPolicy::Reject] {
        let options = ReadPolicy::builder().empty_item_policy(policy).build();
        let restored: ReadPolicy = serde_json::from_str(&serde_json::to_string(&options).unwrap()).unwrap();
        assert_eq!(restored.conversion_policy().collection().empty_item_policy(), policy);
    }

    for unit in [
        DurationUnit::Nanoseconds,
        DurationUnit::Microseconds,
        DurationUnit::Milliseconds,
        DurationUnit::Seconds,
        DurationUnit::Minutes,
        DurationUnit::Hours,
        DurationUnit::Days,
    ] {
        let duration = DurationConversionPolicy::builder()
            .numeric_input_unit(unit)
            .suffixless_string_policy(SuffixlessDurationPolicy::Assume(unit))
            .output_unit(unit)
            .append_unit_suffix(false)
            .build();
        let options = ReadPolicy::builder().duration_policy(duration).build();
        let restored: ReadPolicy = serde_json::from_str(&serde_json::to_string(&options).unwrap()).unwrap();
        assert_eq!(restored.conversion_policy().duration().numeric_input_unit(), unit,);
        assert_eq!(
            restored.conversion_policy().duration().suffixless_string_policy(),
            SuffixlessDurationPolicy::Assume(unit),
        );
        assert_eq!(restored.conversion_policy().duration().output_unit(), unit,);
        assert!(!restored.conversion_policy().duration().append_unit_suffix());
    }
}

/// Test serde round-trips the shared conversion options without a mirror DTO.
#[test]
fn test_read_policy_serde_round_trips_numeric_options() {
    let options = ReadPolicy::builder()
        .numeric_policy(NumericConversionPolicy::lossy())
        .numeric_limits(
            NumericConversionLimits::builder()
                .max_text_bytes(128)
                .max_big_integer_digits(64)
                .build(),
        )
        .build();
    let json = serde_json::to_value(&options).expect("serialize options");
    assert_eq!(
        json["conversion_policy"]["numeric"]["fractional_to_integer"],
        "truncate",
    );
    assert_eq!(json["conversion_limits"]["numeric"]["max_text_bytes"], 128,);

    let restored: ReadPolicy = serde_json::from_value(json).expect("deserialize options");
    assert_eq!(restored, options);
}

#[test]
fn test_read_policy_serde_boolean_literals_and_errors() {
    let options = ReadPolicy::builder()
        .boolean_policy(
            BooleanConversionPolicy::builder()
                .true_literal("enabled")
                .false_literal("disabled")
                .case_sensitive(true)
                .build()
                .expect("custom boolean literals should be distinct"),
        )
        .build();
    let restored: ReadPolicy = serde_json::from_str(&serde_json::to_string(&options).unwrap()).unwrap();

    assert!(
        restored
            .conversion_policy()
            .boolean()
            .true_literals()
            .iter()
            .any(|value| value == "enabled")
    );
    assert!(
        restored
            .conversion_policy()
            .boolean()
            .false_literals()
            .iter()
            .any(|value| value == "disabled")
    );
    assert!(restored.conversion_policy().boolean().case_sensitive());

    let bad_true = serde_json::json!({
        "conversion_policy": {
            "boolean": {
                "true_literals": ["yes"],
                "false_literals": ["yes"]
            }
        }
    });
    let bad_false = serde_json::json!({
        "conversion_policy": {
            "boolean": {
                "true_literals": ["NO"],
                "false_literals": ["no"]
            }
        }
    });

    assert!(serde_json::from_value::<ReadPolicy>(bad_true).is_err());
    assert!(serde_json::from_value::<ReadPolicy>(bad_false).is_err());
}

#[test]
fn test_read_policy_override_combines_conversion_and_interpolation_limits() {
    let mut config = Config::new();
    config.set("part", "ok").unwrap();
    config.set("service.value", "${part}").unwrap();
    config.set("service.port", "8080").unwrap();

    let policy = ReadPolicy::builder()
        .blank_string_policy(BlankStringPolicy::TreatAsMissing)
        .max_interpolation_expansions(0)
        .build();
    let service = config.section("service").unwrap().read_with(&policy);

    assert!(matches!(
        service.get_interpolated::<String>("value"),
        Err(ConfigError::SubstitutionExpansionLimitExceeded {
            path,
            max_expansions: 0,
        }) if path == "service.value"
    ));
    assert_eq!(service.get::<u16>("port").unwrap(), 8080);
    assert_eq!(config.get_interpolated::<String>("service.value").unwrap(), "ok");
}

#[test]
fn test_read_policy_defaults_limits_and_borrowed_limits_are_callable_as_functions() {
    let interpolation_default: fn() -> InterpolationSources = Default::default;
    assert_eq!(black_box(interpolation_default)(), InterpolationSources::ConfigOnly,);

    let builder_default: fn() -> ReadPolicyBuilder = Default::default;
    let duration_limits = DurationConversionLimits::default();
    let policy = black_box(builder_default)().duration_limits(duration_limits).build();
    assert_eq!(policy.conversion_limits().duration(), &duration_limits);

    let as_limits: for<'a> fn(&'a ReadPolicy) -> &'a ConversionLimits = <ReadPolicy as AsRef<ConversionLimits>>::as_ref;
    assert_eq!(black_box(as_limits)(&policy), policy.conversion_limits());
    assert_eq!(
        <ReadPolicy as AsRef<ConversionPolicy>>::as_ref(&policy),
        policy.conversion_policy(),
    );
}
