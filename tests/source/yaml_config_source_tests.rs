// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
#![cfg(feature = "yaml")]

// # `YamlConfigSource` tests

use std::path::PathBuf;

use qubit_config::Config;
use qubit_config::ConfigError;
use qubit_config::ConfigErrorKind;
use qubit_config::ConfigResult;
use qubit_config::Property;
use qubit_config::source::ConfigSource;
use qubit_config::source::SourceLimitKind;
use qubit_config::source::SourceLimits;
use qubit_config::source::YamlConfigSource;
use qubit_config::source::YamlConfigSourceBuilder;
use qubit_value::MultiValues;
use yaml_rust2::scanner::Scanner;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn merge_source(config: &mut Config, source: &dyn ConfigSource) -> ConfigResult<()> {
    config.merge_properties_from_source(source)
}

#[test]
fn test_yaml_label_applies_to_success_and_parse_errors() {
    let source = YamlConfigSource::builder().content("value: 1").label("service").build();
    assert_eq!(source.source_id(), "service");
    assert_eq!(source.load().unwrap().get::<i64>("value").unwrap(), 1);

    let source = YamlConfigSource::builder().label("service").content("value: [").build();
    let error = source.load().expect_err("malformed YAML should fail");
    assert_eq!(error.source_id(), Some("service"));
}

#[test]
fn test_yaml_anchor_reports_structured_location_without_exposing_name() {
    let source = YamlConfigSource::builder()
        .label("named-yaml")
        .content("value: &hidden 1\n")
        .build();
    let error = source.load().expect_err("anchor must be rejected");
    assert_eq!(error.source_id(), Some("named-yaml"));
    let location = error.source_location().expect("anchor token location");
    assert_eq!((location.line(), location.column()), (1, Some(8)));
    assert!(!error.to_string().contains("hidden"));
    assert!(!format!("{error:?}").contains("hidden"));
}

#[test]
fn test_yaml_alias_reports_structured_token_location() {
    let error = YamlConfigSource::from_content("value: *hidden\n")
        .load()
        .expect_err("alias must be rejected");
    assert_eq!(
        error
            .source_location()
            .map(|location| (location.line(), location.column())),
        Some((1, Some(8)))
    );
    assert!(!error.to_string().contains("hidden"));
    assert!(!format!("{error:?}").contains("hidden"));
}

#[test]
fn test_yaml_marker_locations_follow_unicode_columns_and_physical_lines() {
    for (content, expected) in [
        ("é:\t&hidden 1", (1, Some(4))),
        ("first: 1\nsecond: &hidden 2", (2, Some(9))),
        ("first: 1\r\nsecond: &hidden 2", (2, Some(9))),
        ("first: 1\rsecond: &hidden 2", (2, Some(9))),
        ("text: |\n  é\nnext: &hidden 1", (3, Some(7))),
    ] {
        let error = YamlConfigSource::from_content(content)
            .load()
            .expect_err("anchors must be rejected by the admission guard");
        assert_eq!(
            error
                .source_location()
                .map(|location| (location.line(), location.column())),
            Some(expected),
            "content: {content:?}"
        );
        assert!(!error.to_string().contains("hidden"));
        assert!(!format!("{error:?}").contains("hidden"));
    }
}

#[test]
fn test_yaml_unclosed_quote_reports_scanner_location_without_source_text() {
    let content = "value: \"secret";
    let error = YamlConfigSource::from_content(content)
        .load()
        .expect_err("unclosed quote must fail in the scanner guard");
    assert_eq!(
        error
            .source_location()
            .map(|location| (location.line(), location.column())),
        Some((1, Some(8)))
    );
    assert!(!error.to_string().contains("secret"));
    assert!(!format!("{error:?}").contains("secret"));
}

#[test]
fn test_yaml_invalid_collection_closers_report_sanitized_locations_transactionally() {
    for (content, expected) in [
        ("value: }", (1, Some(8))),
        ("value: {secret: hidden]", (1, Some(23))),
        ("value: [\r\n  é, }", (2, Some(6))),
    ] {
        let source = YamlConfigSource::builder().label("named-yaml").content(content).build();
        let mut target = Config::new();
        target.set("existing", "kept").unwrap();
        let before = target.clone();

        let error = target
            .merge_properties_from_source(&source)
            .expect_err("invalid collection closing tokens must fail");

        assert!(matches!(error, ConfigError::SourceParseError { .. }));
        assert_eq!(error.source_id(), Some("named-yaml"));
        assert_eq!(
            error
                .source_location()
                .map(|location| (location.line(), location.column())),
            Some(expected),
            "content: {content:?}"
        );
        assert!(!error.to_string().contains("hidden"));
        assert!(!format!("{error:?}").contains("hidden"));
        assert_eq!(target, before);
    }
}

#[test]
fn test_yaml_file_collection_closer_preserves_source_identity_and_location() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("invalid.yaml");
    std::fs::write(&path, "ready: true\nvalue: [secret, }\n").unwrap();
    let source = YamlConfigSource::from_file(&path);
    let mut target = Config::new();
    target.set("existing", "kept").unwrap();
    let before = target.clone();

    let error = target
        .merge_properties_from_source(&source)
        .expect_err("an invalid file collection closer must fail");

    assert!(matches!(error, ConfigError::SourceParseError { .. }));
    let source_id = source.source_id();
    assert_eq!(error.source_id(), Some(source_id.as_str()));
    assert_eq!(
        error
            .source_location()
            .map(|location| (location.line(), location.column())),
        Some((2, Some(17)))
    );
    assert!(!error.to_string().contains("secret"));
    assert!(!format!("{error:?}").contains("secret"));
    assert_eq!(target, before);
}

#[test]
fn test_yaml_unicode_whitespace_root_scalars_are_rejected() {
    for scalar in ["\u{00a0}", "\u{2003}"] {
        for input in [
            scalar.to_owned(),
            format!("---\n{scalar}\n"),
            format!("---\n{scalar}\n...\n"),
        ] {
            let source = YamlConfigSource::builder().content(input).label("unicode-root").build();
            let error = source.load().expect_err("scalar root must fail");
            assert_eq!(error.kind(), ConfigErrorKind::Parse);
            assert_eq!(error.source_id(), Some("unicode-root"));
            assert_eq!(error.path(), Some(""));
            let mut target = Config::new();
            target.set("existing", "kept").unwrap();
            let before = target.clone();
            assert!(target.merge_properties_from_source(&source).is_err());
            assert_eq!(target, before);
        }
    }
}

#[test]
fn test_yaml_mapping_preserves_unicode_whitespace_values() {
    for value in ["\u{00a0}", "\u{2003}"] {
        let source = YamlConfigSource::builder()
            .content(format!("value: \"{value}\""))
            .build();
        assert_eq!(source.load().unwrap().get::<String>("value").unwrap(), value);
    }
}

#[test]
fn test_yaml_numeric_sequence_reports_first_incompatible_item() {
    for content in [
        "values: [1, -1, 2.5]",
        "values: [-1, 1, 2.5]",
        "values: [1, -1, 18446744073709551615]",
        "values: [1, 18446744073709551615, -1]",
    ] {
        let source = YamlConfigSource::from_content(content);
        let mut target = Config::new();
        target.set("existing", "kept").unwrap();
        let before = target.clone();
        let error = target.merge_properties_from_source(&source).unwrap_err();
        assert_eq!(error.path(), Some("values"));
        assert_eq!(error.source_id(), Some("YAML:<memory>"));
        assert_eq!(error.source_index(), Some(2), "{content}");
        assert!(matches!(error, ConfigError::SourceParseError { .. }));
        assert_eq!(target, before);
    }
}

#[test]
fn test_yaml_numeric_sequences_keep_valid_signed_and_unsigned_prefixes() {
    let source = YamlConfigSource::from_content("signed: [1, -1]\nunsigned: [1, 18446744073709551615]");
    let mut config = Config::new();
    config.merge_properties_from_source(&source).unwrap();
    assert_eq!(config.get_list::<i64>("signed").unwrap(), [1, -1]);
    assert_eq!(config.get_list::<u64>("unsigned").unwrap(), [1, u64::MAX]);
}

#[test]
fn test_yaml_mapping_members_are_validated_before_recursion() {
    let cases = [
        ("\"\": {port: 8080}", ""),
        ("\"\": {}", ""),
        ("\"bad..key\": {}", "bad..key"),
        ("server: {\"\": {port: 8080}}", "server."),
    ];

    for (content, expected_path) in cases {
        let mut target = Config::new();
        target.set("existing", "old").unwrap();
        let before = target.clone();
        let source = YamlConfigSource::from_content(content);
        let error = target
            .merge_properties_from_source(&source)
            .expect_err("invalid mapping member must be rejected");

        assert!(matches!(error, ConfigError::SourceParseError { .. }));
        assert_eq!(error.source_id(), Some("YAML:<memory>"));
        assert_eq!(error.path(), Some(expected_path));
        assert_eq!(target, before, "failed merge must leave target unchanged");
    }
}

#[test]
fn test_yaml_empty_mappings_remain_valid() {
    let root = YamlConfigSource::from_content("{}")
        .load()
        .expect("empty YAML mapping should load");
    assert!(root.is_empty());

    let nested = YamlConfigSource::from_content("server: {}")
        .load()
        .expect("empty nested YAML mapping should load");
    assert!(nested.is_empty());
}

#[test]
fn test_yaml_quoted_dotted_member_remains_valid() {
    let config = YamlConfigSource::from_content("\"server.port\": 8080")
        .load()
        .expect("quoted dotted member should preserve flattening behavior");

    assert_eq!(config.get::<i64>("server.port").unwrap(), 8080);
}

#[test]
fn test_yaml_double_quoted_marker_characters_remain_scalar_text() {
    let text = "* & # : \" ' marker text";
    let quoted = serde_json::to_string(text).expect("marker text should serialize");
    let safe = YamlConfigSource::from_content(format!("message: {quoted}\n"))
        .load()
        .expect("double-quoted marker text should load as a scalar");
    assert_eq!(safe.get::<String>("message").unwrap(), text);
}

#[test]
fn test_yaml_builder_default_loads_configured_content() {
    let builder_default: fn() -> YamlConfigSourceBuilder = Default::default;
    let source = std::hint::black_box(builder_default)()
        .content("covered: value\n")
        .build();

    assert_eq!(source.load().unwrap().get::<String>("covered").unwrap(), "value");
}

#[test]
fn test_yaml_null_sequences_report_unsupported_elements() {
    for content in ["values: [null]", "values: [null, null]", "values: [~, ~]"] {
        let source = YamlConfigSource::from_content(content);
        let mut target = Config::new();
        target.set("existing", "kept").unwrap();
        let before = target.clone();
        let error = target.merge_properties_from_source(&source).unwrap_err();
        assert!(matches!(&error, ConfigError::SourceParseError { .. }));
        assert_eq!(error.source_id(), Some("YAML:<memory>"));
        assert_eq!(error.path(), Some("values"));
        assert_eq!(error.source_index(), Some(0));
        assert!(
            error
                .to_string()
                .contains("null YAML sequence elements are unsupported")
        );
        assert!(!error.to_string().contains("heterogeneous"));
        assert_eq!(target, before);
    }
}

#[test]
fn test_yaml_sequence_rejection_and_empty_string_boundaries() {
    for (content, expected_index) in [("values: [null, 1]", 1), ("values: [1, null]", 1)] {
        let source = YamlConfigSource::from_content(content);
        let error = source.load().unwrap_err();
        assert!(matches!(error, ConfigError::SourceParseError { .. }));
        assert_eq!(error.source_id(), Some("YAML:<memory>"));
        assert_eq!(error.path(), Some("values"));
        assert_eq!(error.source_index(), Some(expected_index));
        assert!(error.to_string().contains("heterogeneous"));
    }

    let empty = YamlConfigSource::from_content("values: []")
        .load()
        .expect("an empty sequence should remain a valid empty list");
    assert!(empty.get_list::<String>("values").unwrap().is_empty());

    let strings = YamlConfigSource::from_content("values: [\"null\", \"~\"]")
        .load()
        .expect("quoted null spellings should remain strings");
    assert_eq!(strings.get_list::<String>("values").unwrap(), ["null", "~"]);
}

#[test]
fn test_yaml_parser_token_limit() {
    // yaml-rust2 emits 12 scanner tokens for this mapping and flow sequence.
    let accepted = YamlConfigSource::builder()
        .content("a: [1, 2]")
        .limits(SourceLimits::builder().max_parser_tokens(12).build())
        .build()
        .load()
        .expect("the exact scanner token boundary should be admitted");
    assert_eq!(accepted.get_list::<i64>("a").unwrap(), [1, 2]);

    let error = YamlConfigSource::builder()
        .content("a: [1, 2]")
        .limits(SourceLimits::builder().max_parser_tokens(11).build())
        .build()
        .load()
        .expect_err("one token below the boundary should be rejected");
    assert!(matches!(
        &error,
        ConfigError::SourceLimitExceeded {
            kind: SourceLimitKind::ParserTokenCount,
            source_id,
            budget_id,
            limit: 11,
            observed_at_least: 12,
            ..
        }
            if source_id == "YAML:<memory>" && budget_id == "YAML:<memory>"
    ));
    assert_eq!(error.source_id(), Some("YAML:<memory>"));

    let error = YamlConfigSource::builder()
        .content("")
        .limits(SourceLimits::builder().max_parser_tokens(0).build())
        .build()
        .load()
        .expect_err("the scanner stream token must be charged for empty input");
    assert!(matches!(
        &error,
        ConfigError::SourceLimitExceeded {
            kind: SourceLimitKind::ParserTokenCount,
            limit: 0,
            ..
        }
    ));
}

#[test]
fn test_yaml_parser_depth_limit() {
    // Root collection depth is zero; its nested flow sequence is depth one.
    for (maximum, succeeds) in [(0, false), (1, true)] {
        let result = YamlConfigSource::builder()
            .content("a: [1, 2]")
            .limits(SourceLimits::builder().max_parser_nesting_depth(maximum).build())
            .build()
            .load();
        assert_eq!(result.is_ok(), succeeds, "depth limit={maximum}");
        if let Err(error) = result {
            assert!(matches!(
                error,
                ConfigError::SourceLimitExceeded {
                    kind: SourceLimitKind::ParserNestingDepth,
                    source_id,
                    budget_id,
                    limit: 0,
                    observed_at_least: 1,
                    ..
                }
                    if source_id == "YAML:<memory>" && budget_id == "YAML:<memory>"
            ));
        }
    }

    let at_depth_two = YamlConfigSource::builder()
        .content("outer: {inner: [value]}")
        .limits(SourceLimits::builder().max_parser_nesting_depth(2).build())
        .build()
        .load();
    assert!(at_depth_two.is_ok(), "collection depth two should be admitted");

    let nested = YamlConfigSource::builder()
        .content("outer: {inner: {deep: [value]}}")
        .limits(SourceLimits::builder().max_parser_nesting_depth(2).build())
        .build()
        .load()
        .expect_err("collection depth three should exceed depth two");
    assert!(matches!(
        nested,
        ConfigError::SourceLimitExceeded {
            kind: SourceLimitKind::ParserNestingDepth,
            limit: 2,
            observed_at_least: 3,
            ..
        }
    ));

    let block = YamlConfigSource::builder()
        .content("outer:\n  inner: value\n")
        .limits(SourceLimits::builder().max_parser_nesting_depth(0).build())
        .build()
        .load()
        .expect_err("nested block mapping should exceed depth zero");
    assert!(matches!(
        block,
        ConfigError::SourceLimitExceeded {
            kind: SourceLimitKind::ParserNestingDepth,
            limit: 0,
            observed_at_least: 1,
            ..
        }
    ));

    let indentless = YamlConfigSource::builder()
        .content("items:\n- one\n- two\n")
        .limits(SourceLimits::builder().max_parser_nesting_depth(1).build())
        .build()
        .load()
        .expect("indentless block sequence remains nested under its mapping");
    assert_eq!(indentless.get_list::<String>("items").unwrap(), ["one", "two"]);
}

#[test]
fn test_yaml_parser_token_budget_matches_scanner_boundaries_for_generated_mappings() {
    for width in 1..=16 {
        let content = (0..width).map(|i| format!("k{i}: 1\n")).collect::<String>();
        let mut scanner = Scanner::new(content.chars());
        let mut token_count = 0;
        while scanner
            .next_token()
            .expect("generated YAML must scan without errors")
            .is_some()
        {
            token_count += 1;
        }

        let accepted = YamlConfigSource::builder()
            .content(content.clone())
            .limits(SourceLimits::builder().max_parser_tokens(token_count).build())
            .build()
            .load()
            .expect("scanner token count should be admitted");
        assert_eq!(accepted.len(), width);
        for i in 0..width {
            assert_eq!(accepted.get::<i64>(&format!("k{i}")).unwrap(), 1);
        }

        let error = YamlConfigSource::builder()
            .content(content)
            .limits(SourceLimits::builder().max_parser_tokens(token_count - 1).build())
            .build()
            .load()
            .expect_err("one fewer parser token should be rejected");
        assert!(
            matches!(
                error,
                ConfigError::SourceLimitExceeded {
                    kind: SourceLimitKind::ParserTokenCount,
                    limit,
                    ..
                } if limit == token_count - 1
            ),
            "width={width}, tokens={token_count}: {error:?}"
        );
    }
}

#[test]
fn test_yaml_parser_nesting_budget_matches_generated_mapping_boundaries() {
    for depth in 1..=8 {
        let mut content = "leaf: 1".to_owned();
        for _ in 0..depth {
            content = format!("k: {{{content}}}");
        }
        let path = format!("{}.leaf", vec!["k"; depth].join("."));

        let accepted = YamlConfigSource::builder()
            .content(content.clone())
            .limits(SourceLimits::builder().max_parser_nesting_depth(depth).build())
            .build()
            .load()
            .expect("exact parser nesting depth should be admitted");
        assert_eq!(accepted.get::<i64>(&path).unwrap(), 1);

        let error = YamlConfigSource::builder()
            .content(content)
            .limits(SourceLimits::builder().max_parser_nesting_depth(depth - 1).build())
            .build()
            .load()
            .expect_err("one fewer nesting level should be rejected");
        assert!(
            matches!(
                error,
                ConfigError::SourceLimitExceeded {
                    kind: SourceLimitKind::ParserNestingDepth,
                    limit,
                    ..
                } if limit == depth - 1
            ),
            "depth={depth}: {error:?}"
        );
    }
}

#[test]
fn test_yaml_parser_limit_preserves_target() {
    let source = YamlConfigSource::builder()
        .content("a: [1, 2]")
        .limits(SourceLimits::builder().max_parser_tokens(11).build())
        .build();
    let mut target = Config::new();
    target.set("keep", "value").unwrap();
    let before = target.clone();

    let error = target
        .merge_properties_from_source(&source)
        .expect_err("parser admission failure should abort the merge");

    assert!(matches!(
        error,
        ConfigError::SourceLimitExceeded {
            kind: SourceLimitKind::ParserTokenCount,
            ..
        }
    ));
    assert_eq!(target, before);
}

// ============================================================================
// YamlConfigSource Tests
// ============================================================================

#[cfg(test)]
mod test_yaml_config_source {
    use super::Config;
    use super::ConfigError;
    use super::ConfigErrorKind;
    use super::ConfigSource;
    use super::MultiValues;
    use super::PathBuf;
    use super::Property;
    use super::YamlConfigSource;
    use super::fixture;
    use super::merge_source;

    #[test]
    fn test_load_basic_yaml_file() {
        let source = YamlConfigSource::from_file(fixture("basic.yaml"));
        let mut config = Config::new();
        merge_source(&mut config, &source).unwrap();

        // String values remain strings
        assert_eq!(config.get::<String>("host").unwrap(), "localhost");
        // Integer values are stored as i64 (type-faithful)
        assert_eq!(config.get::<i64>("port").unwrap(), 8080);
        // Boolean values are stored as bool
        assert!(config.get::<bool>("debug").unwrap());
        // Float values are stored as f64
        assert_eq!(config.get::<f64>("timeout").unwrap(), 30.5);
    }

    #[test]
    fn test_load_yaml_u64_scalar_without_precision_loss() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("u64_scalar.yaml");
        std::fs::write(&path, format!("value: {}\n", u64::MAX)).unwrap();
        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();

        merge_source(&mut config, &source).unwrap();

        assert_eq!(config.get::<u64>("value").unwrap(), u64::MAX);
    }

    #[test]
    fn test_load_yaml_u64_sequence_without_precision_loss() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("u64_sequence.yaml");
        std::fs::write(&path, "values: [9223372036854775808, 18446744073709551615]\n").unwrap();
        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();

        merge_source(&mut config, &source).unwrap();

        assert_eq!(
            config.get_list::<u64>("values").unwrap(),
            vec![i64::MAX as u64 + 1, u64::MAX],
        );
    }

    #[test]
    fn test_load_yaml_nested_mapping_flattened() {
        let source = YamlConfigSource::from_file(fixture("basic.yaml"));
        let mut config = Config::new();
        merge_source(&mut config, &source).unwrap();

        assert_eq!(config.get::<String>("app.name").unwrap(), "MyApp");
        assert_eq!(config.get::<String>("app.version").unwrap(), "1.0");
        assert_eq!(config.get::<String>("server.host").unwrap(), "0.0.0.0");
        // Integer values are stored as i64
        assert_eq!(config.get::<i64>("server.port").unwrap(), 9090);
    }

    #[test]
    fn test_load_yaml_sequence_as_multivalue() {
        let source = YamlConfigSource::from_file(fixture("basic.yaml"));
        let mut config = Config::new();
        merge_source(&mut config, &source).unwrap();

        let tags = config.get::<Vec<String>>("tags").unwrap();
        assert_eq!(tags.len(), 3);
        assert!(tags.iter().any(|tag| tag == "web"));
        assert!(tags.iter().any(|tag| tag == "api"));
        assert!(tags.iter().any(|tag| tag == "v2"));
    }

    #[test]
    fn test_load_nonexistent_yaml_file_returns_error() {
        let source = YamlConfigSource::from_file("/nonexistent/path/config.yaml");
        let mut config = Config::new();
        let result = merge_source(&mut config, &source);
        assert!(result.is_err());
        assert!(matches!(result, Err(ConfigError::SourceIoError { .. })));
    }

    #[test]
    fn test_load_invalid_yaml_returns_redacted_parse_error() {
        const SECRET_MARKER: &str = "RS_CONFIG_YAML_PARSER_SECRET_MARKER";
        let dir = tempfile::tempdir().expect("temporary directory should be created");
        let path = dir.path().join("invalid.yaml");
        std::fs::write(&path, format!("password: \"{SECRET_MARKER}\n"))
            .expect("invalid YAML fixture should be written");

        let source = YamlConfigSource::from_file(&path);
        let error = source.load().expect_err("unterminated YAML string should fail");

        assert!(matches!(&error, ConfigError::SourceParseError { .. }));
        let display = error.to_string();
        assert!(display.contains("invalid YAML syntax"));
        assert!(display.contains("line"));
        assert!(display.contains("column"));
        assert!(!display.contains(SECRET_MARKER));
        assert!(!format!("{error:?}").contains(SECRET_MARKER));
    }

    #[test]
    fn test_merge_from_yaml_config_source() {
        let source = YamlConfigSource::from_file(fixture("basic.yaml"));
        let mut config = Config::new();
        config.merge_properties_from_source(&source).unwrap();

        assert!(config.contains("host").unwrap());
        assert!(config.contains("app.name").unwrap());
    }

    #[test]
    fn test_load_yaml_rejects_aliases_before_materializing_values() {
        let source = YamlConfigSource::from_content("base: &base\n  value: 1\ncopy: *base\n");
        let error = source
            .load()
            .expect_err("YAML aliases should be rejected before flattening");

        assert_eq!(error.kind(), ConfigErrorKind::Parse);
        assert_eq!(error.source_id(), Some("YAML:<memory>"));
        assert!(error.to_string().contains("anchors and aliases"));
    }

    #[test]
    fn test_load_yaml_rejects_aliases_after_scalar_text_and_with_dash_names() {
        for input in [
            "note: don't expand\nfirst: &a hello\nsecond: *a\n",
            "first: &-a hello\nsecond: *-a\n",
        ] {
            let error = YamlConfigSource::from_content(input)
                .load()
                .expect_err("YAML anchors and aliases should be rejected");

            assert!(matches!(error, ConfigError::SourceParseError { .. }));
        }
    }

    #[test]
    fn test_load_yaml_scans_tokens_without_rejecting_scalar_text() {
        let input = concat!(
            "note: don't expand # ordinary comment\n",
            "quoted: \"a # *marker &anchor\"\n",
            "single: 'a # *marker &anchor'\n",
            "flow: {one: two, nested: {three: four}}\n",
            "crlf: value\r\n",
            "literal: |2-\n",
            "    keep *marker &anchor\n",
            "folded: >+\n",
            "  keep *marker &anchor\n",
        );
        let config = YamlConfigSource::from_content(input)
            .load()
            .expect("scalar text and YAML containers should not be rejected");

        assert_eq!(config.get::<String>("note").unwrap(), "don't expand");
        assert_eq!(config.get::<String>("quoted").unwrap(), "a # *marker &anchor");
        assert_eq!(config.get::<String>("single").unwrap(), "a # *marker &anchor");
        assert_eq!(config.get::<String>("flow.nested.three").unwrap(), "four");
        assert_eq!(config.get::<String>("crlf").unwrap(), "value");
        assert!(config.get::<String>("literal").unwrap().contains("*marker &anchor"));
        assert!(config.get::<String>("folded").unwrap().contains("*marker &anchor"));
    }

    #[test]
    fn test_load_yaml_rejects_unicode_anchor_name_without_exposing_name() {
        let error = YamlConfigSource::from_content("first: &étoile hello\nsecond: *étoile\n")
            .load()
            .expect_err("YAML anchors should be rejected regardless of their names");
        let display = error.to_string();
        let debug = format!("{error:?}");

        assert!(matches!(error, ConfigError::SourceParseError { .. }));
        assert!(display.contains("anchors and aliases"));
        assert!(!display.contains("étoile"));
        assert!(!debug.contains("étoile"));
    }

    #[test]
    fn test_load_yaml_scanner_error_is_redacted_and_merge_is_transactional() {
        const SECRET: &str = "RS_CONFIG_YAML_SCAN_SECRET";
        let source = YamlConfigSource::from_content(format!("password: \"{SECRET}\n"));
        let mut config = Config::new();
        config.set("kept", "original").unwrap();

        let error = config
            .merge_properties_from_source(&source)
            .expect_err("malformed YAML should fail during scanning");

        assert!(matches!(error, ConfigError::SourceParseError { .. }));
        assert!(!error.to_string().contains(SECRET));
        assert!(!format!("{error:?}").contains(SECRET));
        assert_eq!(config.get::<String>("kept").unwrap(), "original");
        assert!(!config.contains("password").unwrap());
    }

    #[test]
    fn test_load_yaml_allows_anchor_indicators_in_literal_block_scalars() {
        let source = YamlConfigSource::from_content("script: |\n  echo *task\n  echo &name\n");
        let config = source.load().expect("literal block scalar content should be preserved");

        let script = config
            .get::<String>("script")
            .expect("literal block scalar should be readable");
        assert!(script.contains("*task"));
        assert!(script.contains("&name"));
    }

    #[test]
    fn test_load_yaml_allows_anchor_indicators_in_folded_block_scalars() {
        let source = YamlConfigSource::from_content("template: >\n  value: *task\n  marker: &name\n");
        let config = source.load().expect("folded block scalar content should be preserved");

        let template = config
            .get::<String>("template")
            .expect("folded block scalar should be readable");
        assert!(template.contains("*task"));
        assert!(template.contains("&name"));
    }

    #[test]
    fn test_load_inline_yaml_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inline.yaml");
        std::fs::write(
            &path,
            r#"
name: test
value: 42
enabled: false
db:
  url: "postgres://localhost/mydb"
  pool: 5
"#,
        )
        .unwrap();

        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        merge_source(&mut config, &source).unwrap();

        assert_eq!(config.get::<String>("name").unwrap(), "test");
        // Integer values are stored as i64 (type-faithful)
        assert_eq!(config.get::<i64>("value").unwrap(), 42);
        // Boolean values are stored as bool
        assert!(!config.get::<bool>("enabled").unwrap());
        assert_eq!(config.get::<String>("db.url").unwrap(), "postgres://localhost/mydb");
        // Integer values are stored as i64
        assert_eq!(config.get::<i64>("db.pool").unwrap(), 5);
    }

    #[test]
    fn test_load_yaml_null_value() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("null.yaml");
        std::fs::write(&path, "key: ~\nother: value").unwrap();

        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        merge_source(&mut config, &source).unwrap();

        // Null values are preserved as empty properties (is_unset returns true)
        assert!(config.contains("key").unwrap());
        assert!(config.is_unset("key").unwrap());
        // get_optional returns None for null values
        let val: Option<String> = config.get_optional("key").unwrap();
        assert_eq!(val, None);
        assert_eq!(config.get::<String>("other").unwrap(), "value");
    }

    #[test]
    fn test_load_yaml_null_overrides_existing_value() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("null_override.yaml");
        std::fs::write(&path, "key: null\n").unwrap();

        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        config.set("key", "old").unwrap();

        merge_source(&mut config, &source).unwrap();

        assert!(config.contains("key").unwrap());
        assert!(config.is_unset("key").unwrap());
        let value: Option<String> = config.get_optional("key").unwrap();
        assert_eq!(value, None);
    }

    #[test]
    fn test_load_yaml_null_respects_final_property() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("null_final.yaml");
        std::fs::write(&path, "locked: null\n").unwrap();

        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        let mut property = Property::new("locked", MultiValues::String(vec!["old".to_string()])).unwrap();
        property.set_final(true);
        config.insert_property("locked", property).unwrap();

        let result = merge_source(&mut config, &source);

        assert!(
            matches!(result, Err(ConfigError::SourcePropertyIsFinal { source_id, .. }) if source_id == source.source_id())
        );
        assert_eq!(config.get::<String>("locked").unwrap(), "old");
    }

    #[test]
    fn test_load_yaml_empty_sequence_is_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty_sequence.yaml");
        std::fs::write(&path, "empty: []\n").unwrap();

        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        merge_source(&mut config, &source).unwrap();

        assert!(config.contains("empty").unwrap());
        assert_eq!(config.get::<Vec<String>>("empty").unwrap(), Vec::<String>::new());
        assert_eq!(config.get_list::<i64>("empty").unwrap(), Vec::<i64>::new());
    }

    #[test]
    fn test_load_yaml_empty_sequence_overrides_existing_list() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty_override.yaml");
        std::fs::write(&path, "ports: []\n").unwrap();

        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        config.set("ports", vec![8080i64, 8081]).unwrap();

        merge_source(&mut config, &source).unwrap();

        assert_eq!(config.get_list::<i64>("ports").unwrap(), Vec::<i64>::new());
    }

    #[test]
    fn test_load_yaml_non_empty_sequence_overrides_existing_list() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sequence_override.yaml");
        std::fs::write(&path, "ports:\n  - 9000\n  - 9001\n").unwrap();

        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        config.set("ports", vec![8080i64, 8081]).unwrap();

        merge_source(&mut config, &source).unwrap();

        assert_eq!(config.get_list::<i64>("ports").unwrap(), vec![9000, 9001]);
    }

    #[test]
    fn test_load_yaml_empty_sequence_deserializes_as_empty_vec() {
        #[derive(serde::Deserialize)]
        struct Service {
            ports: Vec<i64>,
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty_deserialize.yaml");
        std::fs::write(&path, "service:\n  ports: []\n").unwrap();

        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();

        merge_source(&mut config, &source).unwrap();
        let service: Service = config.deserialize("service").unwrap();

        assert_eq!(service.ports, Vec::<i64>::new());
    }

    #[test]
    fn test_load_yaml_empty_sequence_respects_final_property() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty_final.yaml");
        std::fs::write(&path, "locked: []\n").unwrap();

        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        config.set("locked", vec!["old"]).unwrap();
        config.set_final("locked", true).unwrap();

        let result = merge_source(&mut config, &source);

        assert!(
            matches!(result, Err(ConfigError::SourcePropertyIsFinal { source_id, .. }) if source_id == source.source_id())
        );
        assert_eq!(config.get::<Vec<String>>("locked").unwrap(), vec!["old"]);
    }

    #[test]
    fn test_load_yaml_complex_keys_return_generic_parse_error() {
        const SECRET_MARKER: &str = "RS_CONFIG_YAML_KEY_SECRET_MARKER";
        let dir = tempfile::tempdir().expect("temporary directory should be created");
        let path = dir.path().join("complex_key.yaml");
        std::fs::write(&path, format!("? [{SECRET_MARKER}, b]\n: 1\n"))
            .expect("complex YAML key fixture should be written");

        let source = YamlConfigSource::from_file(&path);
        let error = source.load().expect_err("complex YAML key should fail");

        let display = error.to_string();
        assert!(display.contains("YAML mapping keys must be strings"));
        assert!(!display.contains(SECRET_MARKER));
        assert!(!format!("{error:?}").contains(SECRET_MARKER));
    }

    #[test]
    fn test_from_file_clone_keeps_debug_path() {
        let path = PathBuf::from("config.yaml");
        let source = YamlConfigSource::from_file(&path);
        let cloned = source.clone();

        assert_eq!(format!("{source:?}"), format!("{cloned:?}"));
        assert!(format!("{source:?}").contains("config.yaml"));
    }

    #[test]
    fn test_load_yaml_rejects_flattened_key_collision() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flatten_collision.yaml");
        std::fs::write(
            &path,
            r#"
"server.port": 8080
server:
  port: 9090
"#,
        )
        .unwrap();

        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        config.set("existing", "old").unwrap();
        let result = merge_source(&mut config, &source);

        assert!(matches!(
            result,
            Err(ConfigError::KeyConflict { path, .. }) if path == "server.port"
        ));
        assert_eq!(config.get::<String>("existing").unwrap(), "old");
        assert_eq!(config.len(), 1);
    }

    #[test]
    fn test_load_yaml_rejects_non_string_key_before_collision_check() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("coerced_collision.yaml");
        std::fs::write(
            &path,
            r#"
true: enabled
"true": string
"#,
        )
        .unwrap();

        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        let result = merge_source(&mut config, &source);

        assert!(matches!(result, Err(ConfigError::SourceParseError { .. })));
        assert!(config.is_empty());
    }
}

#[cfg(test)]
mod test_yaml_edge_cases {
    use super::Config;
    use super::ConfigError;
    use super::ConfigErrorKind;
    use super::ConfigSource;
    use super::SourceLimitKind;
    use super::SourceLimits;
    use super::YamlConfigSource;
    use super::merge_source;

    // ---- yaml: number without integer representation ----
    #[test]
    fn test_yaml_large_float_stored_as_f64() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("float.yaml");
        std::fs::write(&path, "val: 1.23e10\n").unwrap();
        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        merge_source(&mut config, &source).unwrap();
        assert!(config.contains("val").unwrap());
        let v: f64 = config.get("val").unwrap();
        assert!(v > 1e9);
    }

    // ---- yaml: complex key (sequence key) ----
    #[test]
    fn test_yaml_sequence_key_returns_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seq_key.yaml");
        std::fs::write(&path, "? [a, b]\n: value\n").unwrap();
        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        let result = merge_source(&mut config, &source);
        assert!(matches!(result, Err(ConfigError::SourceParseError { .. })));
    }

    // ---- yaml: null key ----
    #[test]
    fn test_yaml_null_key_returns_parse_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("null_key.yaml");
        std::fs::write(&path, "~: value\n").unwrap();
        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        let result = merge_source(&mut config, &source);
        assert!(matches!(result, Err(ConfigError::SourceParseError { .. })));
        assert!(config.is_empty());
    }

    // ---- yaml: bool key ----
    #[test]
    fn test_yaml_bool_key_returns_parse_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bool_key.yaml");
        std::fs::write(&path, "true: value\n").unwrap();
        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        let result = merge_source(&mut config, &source);
        assert!(matches!(result, Err(ConfigError::SourceParseError { .. })));
        assert!(config.is_empty());
    }

    // ---- yaml: number key ----
    #[test]
    fn test_yaml_number_key_returns_parse_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("num_key.yaml");
        std::fs::write(&path, "42: value\n").unwrap();
        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        let result = merge_source(&mut config, &source);
        assert!(matches!(result, Err(ConfigError::SourceParseError { .. })));
        assert!(config.is_empty());
    }

    // ---- yaml: yaml_scalar_to_string for null/bool/sequence/mapping ----
    #[test]
    fn test_yaml_mixed_sequence_with_null() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mixed_null.yaml");
        std::fs::write(&path, "vals:\n  - 1\n  - ~\n  - 3\n").unwrap();
        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        let error = merge_source(&mut config, &source).expect_err("heterogeneous YAML sequences should be rejected");
        assert!(matches!(
            &error,
            ConfigError::SourceParseError {
                path: Some(path),
                source_index: Some(1),
                ..
            } if path == "vals"
        ));
    }

    #[test]
    fn test_yaml_homogeneous_scalar_sequences_keep_native_types() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("typed_sequences.yaml");
        std::fs::write(
            &path,
            r#"
ints:
  - 1
  - 2
floats:
  - 1.25
  - 2.5
flags:
  - true
  - false
"#,
        )
        .unwrap();

        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        merge_source(&mut config, &source).unwrap();

        assert_eq!(config.get_list::<i64>("ints").unwrap(), vec![1, 2]);
        assert_eq!(config.get_list::<f64>("floats").unwrap(), vec![1.25, 2.5]);
        assert_eq!(config.get_list::<bool>("flags").unwrap(), vec![true, false]);
    }

    #[test]
    fn test_yaml_nested_sequence_returns_parse_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested_seq.yaml");
        std::fs::write(&path, "matrix:\n  - [1, 2]\n  - [3, 4]\n").unwrap();
        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();
        let result = merge_source(&mut config, &source);
        assert!(matches!(
            result,
            Err(ConfigError::SourceParseError {
                path: Some(path),
                source_index: Some(0),
                ..
            }) if path == "matrix"
        ));
    }

    #[test]
    fn test_yaml_sequence_with_mapping_returns_redacted_parse_error() {
        const SECRET_MARKER: &str = "RS_CONFIG_YAML_NESTED_SECRET_MARKER";
        let dir = tempfile::tempdir().expect("temporary directory should be created");
        let path = dir.path().join("seq_map.yaml");
        std::fs::write(&path, format!("items:\n  - password: {SECRET_MARKER}\n"))
            .expect("nested YAML mapping fixture should be written");

        let source = YamlConfigSource::from_file(&path);
        let error = source.load().expect_err("nested YAML mapping should fail");

        assert!(matches!(
            &error,
            ConfigError::SourceParseError {
                path: Some(path),
                source_index: Some(0),
                ..
            } if path == "items"
        ));
        let display = error.to_string();
        assert!(display.contains("items"));
        assert!(!display.contains(SECRET_MARKER));
        assert!(!format!("{error:?}").contains(SECRET_MARKER));
    }

    #[test]
    fn test_yaml_tagged_value_loads_inner_value() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tagged.yaml");
        std::fs::write(&path, "key: !custom hello\n").unwrap();
        let source = YamlConfigSource::from_file(&path);
        let mut config = Config::new();

        merge_source(&mut config, &source).unwrap();

        assert_eq!(config.get::<String>("key").unwrap(), "hello");
    }

    #[test]
    fn test_yaml_scalar_values_respect_final_property() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scalar_final.yaml");
        std::fs::write(
            &path,
            r#"
locked_null: null
locked_bool: true
locked_int: 1
locked_float: 1.5
locked_string: value
locked_tagged: !custom tagged
"#,
        )
        .unwrap();

        for key in [
            "locked_null",
            "locked_bool",
            "locked_int",
            "locked_float",
            "locked_string",
            "locked_tagged",
        ] {
            let source = YamlConfigSource::from_file(&path);
            let mut config = Config::new();
            config.set(key, "old").unwrap();
            config.set_final(key, true).unwrap();

            let result = merge_source(&mut config, &source);

            assert!(
                matches!(result, Err(ConfigError::SourcePropertyIsFinal { source_id, .. }) if source_id == source.source_id())
            );
            assert_eq!(config.get::<String>(key).unwrap(), "old");
        }
    }

    #[test]
    fn test_yaml_sequences_respect_final_property() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sequence_final.yaml");
        std::fs::write(
            &path,
            r#"
locked_empty: []
locked_ints:
  - 1
  - 2
locked_floats:
  - 1.5
  - 2.5
locked_bools:
  - true
  - false
locked_strings:
  - one
  - two
"#,
        )
        .unwrap();

        for key in [
            "locked_empty",
            "locked_ints",
            "locked_floats",
            "locked_bools",
            "locked_strings",
        ] {
            let source = YamlConfigSource::from_file(&path);
            let mut config = Config::new();
            config.set(key, vec!["old"]).unwrap();
            config.set_final(key, true).unwrap();

            let result = merge_source(&mut config, &source);

            assert!(
                matches!(result, Err(ConfigError::SourcePropertyIsFinal { source_id, .. }) if source_id == source.source_id())
            );
            assert_eq!(config.get::<Vec<String>>(key).unwrap(), vec!["old"]);
        }
    }

    #[test]
    fn test_yaml_empty_document_loads_empty_config() {
        let config = YamlConfigSource::from_content("")
            .load()
            .expect("empty YAML content should load");

        assert_eq!(config.len(), 0);
    }

    #[test]
    fn test_yaml_semantically_empty_single_documents_load_empty_layers() {
        for input in ["", " \n", "# comment\n", "---\n", "---\n# comment\n...\n"] {
            let config = YamlConfigSource::from_content(input)
                .load()
                .unwrap_or_else(|error| panic!("input={input:?}: {error}"));
            assert!(config.is_empty(), "input={input:?}");
        }
    }

    #[test]
    fn test_yaml_empty_documents_preserve_source_entry_and_zero_node_limits() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("comment-only.yaml");
        std::fs::write(&path, "# comment\n").unwrap();
        assert!(YamlConfigSource::from_file(&path).load().unwrap().is_empty());

        let source = YamlConfigSource::builder()
            .content("---\n# comment\n...\n")
            .limits(SourceLimits::builder().max_nodes(0).max_properties(0).build())
            .build();
        assert!(source.load().unwrap().is_empty());
    }

    #[test]
    fn test_yaml_root_null_scalars_and_sequences_remain_rejected() {
        for input in ["null", "~", "'null'", "[]", "!!str null"] {
            let error = YamlConfigSource::from_content(input)
                .load()
                .expect_err("root scalars and sequences are not configuration mappings");

            assert_eq!(error.kind(), ConfigErrorKind::Parse, "input={input:?}");
            assert_eq!(error.source_id(), Some("YAML:<memory>"), "input={input:?}");
            assert_eq!(error.path(), Some(""), "input={input:?}");
        }
    }

    #[test]
    fn test_yaml_multiple_documents_remain_rejected_with_source_context() {
        let error = YamlConfigSource::from_content("---\nfirst: 1\n---\nsecond: 2\n")
            .load()
            .expect_err("multiple YAML documents are not supported");

        assert_eq!(error.kind(), ConfigErrorKind::Parse);
        assert_eq!(error.source_id(), Some("YAML:<memory>"));
    }

    #[test]
    fn test_yaml_input_limit_reports_observed_bytes() {
        let source = YamlConfigSource::builder()
            .content("key: 1\n")
            .limits(SourceLimits::builder().max_input_bytes(6).build())
            .build();

        assert!(matches!(
            source.load(),
            Err(ConfigError::SourceLimitExceeded {
                kind: SourceLimitKind::InputBytes,
                limit: 6,
                observed_at_least: 7,
                ..
            })
        ));
    }

    #[test]
    fn test_yaml_property_limit_counts_flattened_properties() {
        let source = YamlConfigSource::builder()
            .content("first: 1\nsecond: 2\n")
            .limits(SourceLimits::builder().max_properties(1).build())
            .build();

        assert!(matches!(
            source.load(),
            Err(ConfigError::SourceLimitExceeded {
                kind: SourceLimitKind::PropertyCount,
                limit: 1,
                observed_at_least: 2,
                ..
            })
        ));
    }

    #[test]
    fn test_yaml_node_limit_counts_root_and_values() {
        let source = YamlConfigSource::builder()
            .content("first: 1\nsecond: 2\n")
            .limits(SourceLimits::builder().max_nodes(2).build())
            .build();

        assert!(matches!(
            source.load(),
            Err(ConfigError::SourceLimitExceeded {
                kind: SourceLimitKind::NodeCount,
                limit: 2,
                observed_at_least: 3,
                ..
            })
        ));
    }

    #[test]
    fn test_yaml_nesting_limit_rejects_nested_value() {
        let source = YamlConfigSource::builder()
            .content("server:\n  port: 8080\n")
            .limits(SourceLimits::builder().max_nesting_depth(1).build())
            .build();

        assert!(matches!(
            source.load(),
            Err(ConfigError::SourceLimitExceeded {
                kind: SourceLimitKind::NestingDepth,
                limit: 1,
                observed_at_least: 2,
                ..
            })
        ));
    }

    #[test]
    fn test_yaml_directory_path_returns_io_error() {
        let dir = tempfile::tempdir().unwrap();
        let source = YamlConfigSource::from_file(dir.path());

        assert!(matches!(source.load(), Err(ConfigError::SourceIoError { .. })));
    }

    #[test]
    fn test_yaml_invalid_utf8_returns_io_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invalid-utf8.yaml");
        std::fs::write(&path, [0xff]).unwrap();
        let source = YamlConfigSource::from_file(&path);

        assert!(matches!(source.load(), Err(ConfigError::SourceIoError { .. })));
    }

    #[test]
    fn test_yaml_limit_failure_is_transactional() {
        let source = YamlConfigSource::builder()
            .content("first: 1\nsecond: 2\n")
            .limits(SourceLimits::builder().max_properties(1).build())
            .build();
        let mut config = Config::new();
        config.set("existing", "kept").unwrap();

        let result = merge_source(&mut config, &source);

        assert!(matches!(
            result,
            Err(ConfigError::SourceLimitExceeded {
                kind: SourceLimitKind::PropertyCount,
                ..
            })
        ));
        assert_eq!(config.len(), 1);
        assert_eq!(config.get::<String>("existing").unwrap(), "kept");
        assert!(!config.contains("first").unwrap());
    }
}
