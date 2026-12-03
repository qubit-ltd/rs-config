// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
// # `CompositeConfigSource` tests

#[cfg(feature = "toml")]
use std::path::PathBuf;
#[cfg(feature = "toml")]
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use qubit_config::Config;
use qubit_config::ConfigError;
use qubit_config::ConfigErrorKind;
use qubit_config::ConfigResult;
use qubit_config::source::CompositeConfigSource;
use qubit_config::source::CompositeConfigSourceBuilder;
use qubit_config::source::ConfigSource;
#[cfg(feature = "toml")]
use qubit_config::source::EnvConfigSource;
use qubit_config::source::PropertiesConfigSource;
use qubit_config::source::SourceLimitKind;
use qubit_config::source::SourceLimits;
use qubit_config::source::SourceLoadContext;
#[cfg(feature = "toml")]
use qubit_config::source::TomlConfigSource;
#[cfg(feature = "yaml")]
use qubit_config::source::YamlConfigSource;

#[cfg(feature = "toml")]
fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn load_source(config: &mut Config, source: &dyn ConfigSource) -> ConfigResult<()> {
    config.merge_properties_from_source(source)
}

#[test]
fn test_composite_label_propagates_to_nested_budget_attribution() {
    let cases = [(4, 8, 3, "inner"), (8, 5, 3, "outer"), (8, 8, 2, "leaf-b")];
    for (inner_bytes, outer_bytes, leaf_bytes, expected_budget) in cases {
        let leaf_limits = SourceLimits::builder().max_input_bytes(leaf_bytes).build();
        let inner = CompositeConfigSource::builder()
            .label("inner")
            .limits(SourceLimits::builder().max_input_bytes(inner_bytes).build())
            .add_source(PropertiesConfigSource::builder().label("leaf-a").content("a=1").build())
            .add_source(
                PropertiesConfigSource::builder()
                    .label("leaf-b")
                    .content("b=2")
                    .limits(leaf_limits)
                    .build(),
            )
            .build();
        let outer = CompositeConfigSource::builder()
            .label("outer")
            .limits(SourceLimits::builder().max_input_bytes(outer_bytes).build())
            .add_source(inner)
            .build();
        let error = outer
            .load()
            .expect_err("one active input-byte budget should reject leaf-b");
        assert_eq!(error.kind(), ConfigErrorKind::SourceLimitExceeded);
        assert_eq!(error.source_id(), Some("leaf-b"));
        assert_eq!(error.source_budget_id(), Some(expected_budget));
    }
}

#[test]
fn test_flattening_removes_inner_cumulative_byte_budget() {
    let leaf_a = PropertiesConfigSource::builder().content("a=1").build();
    let leaf_b = PropertiesConfigSource::builder().content("b=2").build();
    let inner = CompositeConfigSource::builder()
        .label("inner")
        .limits(SourceLimits::builder().max_input_bytes(3).build())
        .add_source(leaf_a.clone())
        .add_source(leaf_b.clone())
        .build();
    let outer = CompositeConfigSource::builder()
        .label("outer")
        .limits(SourceLimits::builder().max_input_bytes(6).build())
        .add_source(inner)
        .build();

    let error = outer
        .load()
        .expect_err("inner cumulative budget must reject the second leaf");
    assert_eq!(error.kind(), ConfigErrorKind::SourceLimitExceeded);
    assert_eq!(error.source_budget_id(), Some("inner"));
    assert_eq!(*error.budget_error().unwrap().resource(), SourceLimitKind::InputBytes);

    // Flattening removes the inner limit boundary while the outer budget still
    // admits both leaves.
    let flattened = CompositeConfigSource::builder()
        .label("outer")
        .limits(SourceLimits::builder().max_input_bytes(6).build())
        .add_source(leaf_a)
        .add_source(leaf_b)
        .build();
    let config = flattened.load().expect("the outer cumulative budget admits six bytes");
    assert_eq!(config.get::<u16>("a").unwrap(), 1);
    assert_eq!(config.get::<u16>("b").unwrap(), 2);
}

#[test]
fn test_deep_shallow_and_flat_composites_preserve_distinct_budget_scopes() {
    let leaves = || {
        (
            PropertiesConfigSource::builder().label("leaf-a").content("a=1").build(),
            PropertiesConfigSource::builder().label("leaf-b").content("b=2").build(),
        )
    };
    let (leaf_a, leaf_b) = leaves();
    let inner = CompositeConfigSource::builder()
        .label("inner")
        .limits(SourceLimits::builder().max_input_bytes(3).build())
        .add_source(leaf_a.clone())
        .add_source(leaf_b.clone())
        .build();
    let redundant = CompositeConfigSource::builder()
        .label("redundant")
        .add_source(inner)
        .build();
    let deep = CompositeConfigSource::builder()
        .label("outer")
        .limits(SourceLimits::builder().max_input_bytes(6).build())
        .add_source(redundant)
        .build();
    let deep_error = deep.load().unwrap_err();
    assert_eq!(deep_error.kind(), ConfigErrorKind::SourceLimitExceeded);
    assert_eq!(deep_error.source_id(), Some("leaf-b"));
    assert_eq!(deep_error.source_budget_id(), Some("inner"));

    let (leaf_a, leaf_b) = leaves();
    let necessary_group = CompositeConfigSource::builder()
        .label("inner")
        .limits(SourceLimits::builder().max_input_bytes(3).build())
        .add_source(leaf_a)
        .add_source(leaf_b)
        .build();
    let shallow = CompositeConfigSource::builder()
        .label("outer")
        .limits(SourceLimits::builder().max_input_bytes(6).build())
        .add_source(necessary_group)
        .build();
    let shallow_error = shallow.load().unwrap_err();
    assert_eq!(shallow_error.kind(), deep_error.kind());
    assert_eq!(shallow_error.source_id(), deep_error.source_id());
    assert_eq!(shallow_error.source_budget_id(), deep_error.source_budget_id());

    let (leaf_a, leaf_b) = leaves();
    let flattened = CompositeConfigSource::builder()
        .label("outer")
        .limits(SourceLimits::builder().max_input_bytes(6).build())
        .add_source(leaf_a)
        .add_source(leaf_b)
        .build();
    let config = flattened.load().expect("outer budget admits both leaves");
    assert_eq!(config.get::<u16>("a").unwrap(), 1);
    assert_eq!(config.get::<u16>("b").unwrap(), 2);
}

#[test]
fn test_shallow_group_keeps_final_conflict_ahead_of_later_bad_leaf() {
    let conflicting_group = || {
        CompositeConfigSource::builder()
            .label("inner")
            .add_source(FinalSource)
            .add_source(PropertiesConfigSource::from_content("locked=2\n"))
            .build()
    };
    let bad_leaf = || PropertiesConfigSource::from_content("invalid..key=value\n");

    let deep = CompositeConfigSource::builder()
        .label("outer")
        .add_source(
            CompositeConfigSource::builder()
                .label("redundant")
                .add_source(conflicting_group())
                .build(),
        )
        .add_source(bad_leaf())
        .build();
    let deep_error = deep.load().unwrap_err();

    let shallow = CompositeConfigSource::builder()
        .label("outer")
        .add_source(conflicting_group())
        .add_source(bad_leaf())
        .build();
    let shallow_error = shallow.load().unwrap_err();

    assert_eq!(deep_error.kind(), ConfigErrorKind::PropertyIsFinal);
    assert_eq!(shallow_error.kind(), deep_error.kind());
    assert_eq!(shallow_error.path(), Some("locked"));
    assert_eq!(shallow_error.path(), deep_error.path());
}

#[test]
fn test_nested_composite_preserves_leaf_parse_location_and_label() {
    let leaf = PropertiesConfigSource::builder()
        .label("broken-leaf")
        .content("# header\n\ninvalid..key=secret")
        .build();
    let nested = CompositeConfigSource::builder().label("inner").add_source(leaf).build();
    let outer = CompositeConfigSource::builder()
        .label("outer")
        .add_source(nested)
        .build();

    let error = outer.load().unwrap_err();
    assert_eq!(error.source_id(), Some("broken-leaf"));
    assert_eq!(error.path(), Some("invalid..key"));
    assert_eq!(
        error
            .source_location()
            .map(|location| (location.line(), location.column())),
        Some((3, None))
    );
    assert!(!error.to_string().contains("secret"));
}

#[cfg(feature = "yaml")]
#[test]
fn test_nested_composite_preserves_yaml_guard_location_transactionally() {
    let leaf = YamlConfigSource::builder()
        .label("yaml-leaf")
        .content("ready: true\nvalue: &hidden 1\n")
        .build();
    let inner = CompositeConfigSource::builder().label("inner").add_source(leaf).build();
    let outer = CompositeConfigSource::builder()
        .label("outer")
        .add_source(inner)
        .build();
    let mut target = Config::new();
    target.set("existing", "kept").unwrap();
    let before = target.clone();

    let error = target
        .merge_properties_from_source(&outer)
        .expect_err("the nested YAML guard error must abort the merge");
    assert_eq!(error.source_id(), Some("yaml-leaf"));
    assert_eq!(
        error
            .source_location()
            .map(|location| (location.line(), location.column())),
        Some((2, Some(8)))
    );
    assert!(!error.to_string().contains("hidden"));
    assert_eq!(target, before);
}

#[cfg(feature = "yaml")]
#[test]
fn test_nested_composite_preserves_yaml_closer_location_and_leaf_identity() {
    let leaf = YamlConfigSource::builder()
        .label("yaml-leaf")
        .content("ready: true\nvalue: [secret, }\n")
        .build();
    let inner = CompositeConfigSource::builder().label("inner").add_source(leaf).build();
    let outer = CompositeConfigSource::builder()
        .label("outer")
        .add_source(inner)
        .build();
    let mut target = Config::new();
    target.set("existing", "kept").unwrap();
    let before = target.clone();

    let error = target
        .merge_properties_from_source(&outer)
        .expect_err("the nested YAML closer error must abort the merge");
    assert!(matches!(error, ConfigError::SourceParseError { .. }));
    assert_eq!(error.source_id(), Some("yaml-leaf"));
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

fn nested_chain(edges: usize, limits: SourceLimits) -> CompositeConfigSource {
    let mut source = CompositeConfigSource::builder()
        .limits(limits)
        .add_source(
            PropertiesConfigSource::builder()
                .label("leaf")
                .content("leaf=1")
                .build(),
        )
        .build();
    for index in 0..edges {
        source = CompositeConfigSource::builder()
            .label(format!("layer-{index}"))
            .limits(limits)
            .add_source(source)
            .build();
    }
    source
}

#[test]
fn test_fixed_source_nesting_limit_and_resource_error_metadata() {
    for (edges, expected) in [(254, true), (255, true), (256, false)] {
        let source = nested_chain(edges, SourceLimits::unbounded());
        let result = source.load();
        assert_eq!(result.is_ok(), expected, "edges={edges}");
    }
    for limits in [
        SourceLimits::builder().max_sources(10_000).build(),
        SourceLimits::unbounded(),
    ] {
        let source = nested_chain(256, limits);
        let error = source.load().expect_err("257th edge must hit fixed guard");
        assert!(matches!(
            error,
            ConfigError::SourceLimitExceeded {
                kind: SourceLimitKind::SourceNestingDepth,
                limit: 256,
                observed_at_least: 257,
                ..
            }
        ));
        assert_eq!(error.source_id(), Some("leaf"));
        assert_eq!(error.source_budget_id(), Some("layer-255"));
        assert_eq!(
            error.budget_error().map(|error| *error.resource()),
            Some(SourceLimitKind::SourceNestingDepth)
        );
    }
}

#[test]
fn test_source_count_error_precedes_fixed_nesting_guard() {
    let source = nested_chain(256, SourceLimits::default());
    let error = source
        .load()
        .expect_err("default source count rejects the 257th admission first");
    assert!(matches!(
        error,
        ConfigError::SourceLimitExceeded {
            kind: SourceLimitKind::SourceCount,
            limit: 256,
            ..
        }
    ));
}

#[test]
fn test_wide_composite_is_not_rejected_by_source_nesting_guard() {
    let limits = SourceLimits::builder().max_sources(2_000).build();
    let mut builder = CompositeConfigSource::builder().limits(limits);
    for index in 0..1_025 {
        builder = builder.add_source(
            PropertiesConfigSource::builder()
                .label(format!("leaf-{index}"))
                .content(format!("key{index}=value"))
                .build(),
        );
    }
    let config = builder.build().load().expect("wide source graph has nesting depth one");
    assert_eq!(config.len(), 1_025);
}

#[test]
fn test_named_composite_final_conflict_reports_incoming_source_and_keeps_target() {
    let mut target = Config::new();
    target.set("port", 1_u16).unwrap();
    target.set_final("port", true).unwrap();
    let before = target.clone();
    let source = CompositeConfigSource::builder()
        .label("deployment")
        .add_source(
            PropertiesConfigSource::builder()
                .label("leaf")
                .content("port=2")
                .build(),
        )
        .build();
    let error = target.merge_properties_from_source(&source).unwrap_err();
    assert_eq!(error.kind(), ConfigErrorKind::PropertyIsFinal);
    assert_eq!(error.source_id(), Some("deployment"));
    assert_eq!(error.path(), Some("port"));
    assert_eq!(target, before);
}

struct CountingSource {
    calls: Arc<AtomicUsize>,
    fail: bool,
    value: u16,
}

struct FinalSource;

struct CountingFinalSource {
    calls: Arc<AtomicUsize>,
}

impl ConfigSource for FinalSource {
    fn source_id(&self) -> String {
        "final:<memory>".to_owned()
    }
    fn limits(&self) -> SourceLimits {
        SourceLimits::default()
    }
    fn load_into(&self, context: &mut SourceLoadContext<'_>) -> ConfigResult<()> {
        context.set("locked", 1_u16)?;
        context.set_final("locked", true)
    }
}

impl ConfigSource for CountingFinalSource {
    fn source_id(&self) -> String {
        "test:counting-final-source".to_owned()
    }

    fn limits(&self) -> SourceLimits {
        SourceLimits::default()
    }

    fn load_into(&self, context: &mut SourceLoadContext<'_>) -> ConfigResult<()> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        context.set("locked", 2_u16)
    }
}

impl ConfigSource for CountingSource {
    fn source_id(&self) -> String {
        "test:counting-source".to_owned()
    }

    fn limits(&self) -> SourceLimits {
        SourceLimits::default()
    }

    fn load_into(&self, context: &mut SourceLoadContext<'_>) -> ConfigResult<()> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail {
            return Err(ConfigError::PropertyNotFound("counting-source-failure".to_owned()));
        }
        context.set("value", self.value)
    }
}

#[cfg(feature = "toml")]
fn run_with_env(name: &str, key: &str, value: &str) -> bool {
    const CHILD: &str = "RS_CONFIG_COMPOSITE_ENV_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return true;
    }
    let mut command = Command::new(std::env::current_exe().expect("test executable path"));
    command
        .arg("--exact")
        .arg(name)
        .arg("--nocapture")
        .env_clear()
        .env(CHILD, "1")
        .env(key, value);
    if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    let output = command.output().expect("child test process should start");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("running 1 test"), "{stdout}\n{stderr}");
    assert!(output.status.success(), "{stdout}\n{stderr}");
    false
}

#[test]
fn test_composite_builder_default_and_consuming_add_source_preserve_order() {
    let default_builder: fn() -> CompositeConfigSourceBuilder = Default::default;
    let builder = std::hint::black_box(default_builder)();
    let composite = std::hint::black_box(CompositeConfigSourceBuilder::add_source::<PropertiesConfigSource>)(
        builder,
        PropertiesConfigSource::from_content("answer=42\n"),
    )
    .build();

    assert_eq!(composite.len(), 1);
    assert_eq!(composite.load().unwrap().get::<u8>("answer").unwrap(), 42);
}

// ============================================================================
// CompositeConfigSource Tests
// ============================================================================

#[cfg(test)]
mod test_composite_config_source {
    use qubit_budget::BudgetError;
    use qubit_config::options::ReadPolicy;

    use super::Arc;
    use super::AtomicUsize;
    use super::CompositeConfigSource;
    use super::Config;
    use super::ConfigError;
    use super::ConfigSource;
    use super::CountingFinalSource;
    use super::CountingSource;
    #[cfg(feature = "toml")]
    use super::EnvConfigSource;
    use super::FinalSource;
    use super::Ordering;
    use super::PropertiesConfigSource;
    use super::SourceLimitKind;
    use super::SourceLimits;
    #[cfg(feature = "toml")]
    use super::TomlConfigSource;
    #[cfg(feature = "toml")]
    use super::fixture;
    use super::load_source;
    #[cfg(feature = "toml")]
    use super::run_with_env;

    #[test]
    fn test_new_composite_is_empty() {
        let composite = CompositeConfigSource::new();
        assert!(composite.is_empty());
        assert_eq!(composite.len(), 0);
    }

    #[cfg(feature = "toml")]
    #[test]
    fn test_add_source_increases_len() {
        let mut composite = CompositeConfigSource::new();
        composite.add(TomlConfigSource::from_file(fixture("basic.toml")));
        assert_eq!(composite.len(), 1);
        assert!(!composite.is_empty());
    }

    #[cfg(feature = "toml")]
    #[test]
    fn test_add_multiple_sources() {
        let mut composite = CompositeConfigSource::new();
        composite.add(TomlConfigSource::from_file(fixture("basic.toml")));
        composite.add(PropertiesConfigSource::from_file(fixture("basic.properties")));
        assert_eq!(composite.len(), 2);
    }

    #[cfg(feature = "toml")]
    #[test]
    fn test_load_merges_sources_in_order() {
        // basic.toml sets host=localhost, override.toml sets
        // host=production-server
        let mut composite = CompositeConfigSource::new();
        composite.add(TomlConfigSource::from_file(fixture("basic.toml")));
        composite.add(TomlConfigSource::from_file(fixture("override.toml")));

        let mut config = Config::new();
        load_source(&mut config, &composite).unwrap();

        // Later source wins
        assert_eq!(config.get::<String>("host").unwrap(), "production-server");
        // Integer values are stored as i64 (type-faithful)
        assert_eq!(config.get::<i64>("port").unwrap(), 443);
        // Keys only in first source are still present
        assert_eq!(config.get::<String>("app.name").unwrap(), "MyApp");
    }

    #[test]
    fn test_load_empty_composite_does_nothing() {
        let composite = CompositeConfigSource::new();
        let mut config = Config::new();
        load_source(&mut config, &composite).unwrap();
        assert!(config.is_empty());
    }

    #[test]
    fn test_load_stops_on_first_error() {
        let calls = [
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
        ];
        let mut composite = CompositeConfigSource::new();
        composite.add(CountingSource {
            calls: Arc::clone(&calls[0]),
            fail: true,
            value: 1,
        });
        composite.add(CountingSource {
            calls: Arc::clone(&calls[1]),
            fail: false,
            value: 2,
        });
        composite.add(CountingSource {
            calls: Arc::clone(&calls[2]),
            fail: false,
            value: 3,
        });

        let error = composite.load().expect_err("the first source should fail");
        assert!(matches!(error, ConfigError::PropertyNotFound(ref path) if path == "counting-source-failure"));
        assert_eq!(error.path(), Some("counting-source-failure"));
        assert_eq!(calls.map(|count| count.load(Ordering::SeqCst)), [1, 0, 0]);
    }

    #[test]
    fn test_default_creates_empty_composite() {
        let composite = CompositeConfigSource::default();
        assert!(composite.is_empty());
    }

    #[cfg(feature = "toml")]
    #[test]
    fn test_composite_with_env_override() {
        if !run_with_env(
            "test_composite_config_source::test_composite_with_env_override",
            "CTEST_HOST",
            "env-host",
        ) {
            return;
        }

        let mut composite = CompositeConfigSource::new();
        composite.add(TomlConfigSource::from_file(fixture("basic.toml")));
        composite.add(EnvConfigSource::from_prefix("CTEST_"));

        let mut config = Config::new();
        load_source(&mut config, &composite).unwrap();

        // env source overrides toml
        assert_eq!(config.get::<String>("host").unwrap(), "env-host");
        // toml-only keys still present
        assert_eq!(config.get::<String>("app.name").unwrap(), "MyApp");
    }

    #[cfg(feature = "toml")]
    #[test]
    fn test_merge_from_composite_config_source() {
        let mut composite = CompositeConfigSource::new();
        composite.add(TomlConfigSource::from_file(fixture("basic.toml")));
        composite.add(TomlConfigSource::from_file(fixture("override.toml")));

        let mut config = Config::new();
        config.merge_properties_from_source(&composite).unwrap();

        assert_eq!(config.get::<String>("host").unwrap(), "production-server");
    }

    #[cfg(feature = "toml")]
    #[test]
    fn test_add_returns_mutable_ref_for_chaining() {
        // Verify the builder-style chaining works
        let mut composite = CompositeConfigSource::new();
        composite
            .add(TomlConfigSource::from_file(fixture("basic.toml")))
            .add(TomlConfigSource::from_file(fixture("override.toml")));

        assert_eq!(composite.len(), 2);
    }

    #[cfg(feature = "toml")]
    #[test]
    fn test_composite_load_is_transactional_when_later_source_fails() {
        let dir = tempfile::tempdir().unwrap();
        let defaults = dir.path().join("defaults.toml");
        let overrides = dir.path().join("overrides.toml");
        std::fs::write(&defaults, "new_key = \"new\"\n").unwrap();
        std::fs::write(&overrides, "locked = \"attempted\"\n").unwrap();

        let mut composite = CompositeConfigSource::new();
        composite.add(TomlConfigSource::from_file(&defaults));
        composite.add(TomlConfigSource::from_file(&overrides));

        let mut config = Config::new();
        config.set("locked", "old").unwrap();
        config.set_final("locked", true).unwrap();

        let result = config.merge_properties_from_source(&composite);

        assert!(
            matches!(result, Err(ConfigError::SourcePropertyIsFinal { source_id, .. }) if source_id == composite.source_id())
        );
        assert_eq!(config.get::<String>("locked").unwrap(), "old");
        assert!(!config.contains("new_key").unwrap());
    }

    #[test]
    fn test_composite_preserves_final_and_rejects_later_override_transactionally() {
        let composite = CompositeConfigSource::builder()
            .add_source(FinalSource)
            .add_source(PropertiesConfigSource::from_content("locked=2\n"))
            .build();

        let mut target = Config::new();
        target.set("kept", 7_u16).unwrap();
        let before = target.clone();
        let error = target
            .merge_properties_from_source(&composite)
            .expect_err("later source must not override a final property");
        assert!(matches!(error, ConfigError::SourcePropertyIsFinal { ref key, .. } if key == "locked"));
        assert_eq!(target, before);

        let only_final = CompositeConfigSource::builder().add_source(FinalSource).build();
        let mut loaded = only_final.load().expect("final source should load");
        assert!(loaded.get_property("locked").unwrap().unwrap().is_final());
        let error = loaded
            .set("locked", 3_u16)
            .expect_err("the final marker must survive composite loading");
        assert!(matches!(error, ConfigError::PropertyIsFinal(ref key) if key == "locked"));
    }

    #[test]
    fn test_final_merge_reports_incoming_leaf_source() {
        let incoming = PropertiesConfigSource::from_content("locked=2\n");
        let expected_source = incoming.source_id();
        let composite = CompositeConfigSource::builder()
            .add_source(FinalSource)
            .add_source(incoming)
            .build();
        let mut target = Config::new();
        target.set("kept", "existing-secret-canary").unwrap();
        let before = target.clone();
        let error = target.merge_properties_from_source(&composite).unwrap_err();
        assert_eq!(error.kind(), qubit_config::ConfigErrorKind::PropertyIsFinal);
        assert_eq!(error.path(), Some("locked"));
        assert_eq!(error.source_id(), Some(expected_source.as_str()));
        assert_eq!(target, before);
        assert!(!error.to_string().contains("existing-secret-canary"));
        assert!(!format!("{error:?}").contains("existing-secret-canary"));
    }

    #[test]
    fn test_nested_final_merge_keeps_inner_source() {
        let incoming = PropertiesConfigSource::from_content("locked=incoming-secret-canary\n");
        let expected_source = incoming.source_id();
        let inner = CompositeConfigSource::builder()
            .add_source(FinalSource)
            .add_source(incoming)
            .build();
        let outer = CompositeConfigSource::builder().add_source(inner).build();
        let error = outer.load().unwrap_err();
        assert_eq!(error.kind(), qubit_config::ConfigErrorKind::PropertyIsFinal);
        assert_eq!(error.path(), Some("locked"));
        assert_eq!(error.source_id(), Some(expected_source.as_str()));
        assert!(!error.to_string().contains("incoming-secret-canary"));
        assert!(!format!("{error:?}").contains("incoming-secret-canary"));
    }

    #[test]
    fn test_final_merge_reports_incoming_composite_boundary() {
        let incoming = CompositeConfigSource::builder()
            .add_source(PropertiesConfigSource::from_content("locked=2\n"))
            .build();
        let expected_source = incoming.source_id();
        let composite = CompositeConfigSource::builder()
            .add_source(FinalSource)
            .add_source(incoming)
            .build();

        let error = composite.load().unwrap_err();

        assert_eq!(error.kind(), qubit_config::ConfigErrorKind::PropertyIsFinal);
        assert_eq!(error.path(), Some("locked"));
        assert_eq!(error.source_id(), Some(expected_source.as_str()));
    }

    #[test]
    fn test_incoming_composite_conflict_keeps_target_metadata_and_properties() {
        let incoming = CompositeConfigSource::builder()
            .add_source(PropertiesConfigSource::from_content("locked=2\nnew_key=added\n"))
            .build();
        let expected_source = incoming.source_id();
        let mut target = Config::builder().description("existing description").build();
        target.set_default_read_policy(ReadPolicy::env_friendly());
        target.set("locked", "old").unwrap();
        target.set_final("locked", true).unwrap();
        target.set("kept", "existing").unwrap();
        let original_policy = target.default_read_policy().clone();

        let error = target.merge_properties_from_source(&incoming).unwrap_err();

        assert_eq!(error.kind(), qubit_config::ConfigErrorKind::PropertyIsFinal);
        assert_eq!(error.path(), Some("locked"));
        assert_eq!(error.source_id(), Some(expected_source.as_str()));
        assert_eq!(target.get::<String>("locked").unwrap(), "old");
        assert_eq!(target.get::<String>("kept").unwrap(), "existing");
        assert!(!target.contains("new_key").unwrap());
        assert_eq!(target.description(), Some("existing description"));
        assert_eq!(target.default_read_policy(), &original_policy);
    }

    #[test]
    fn test_file_source_final_error_redacts_value_and_preserves_target() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("incoming.properties");
        std::fs::write(&path, "locked=incoming-secret-canary\n").unwrap();
        let incoming = PropertiesConfigSource::from_file(&path);
        let expected_source = incoming.source_id();
        let composite = CompositeConfigSource::builder()
            .add_source(FinalSource)
            .add_source(incoming)
            .build();
        let mut target = Config::new();
        target.set("kept", "old").unwrap();
        let before = target.clone();

        let error = target.merge_properties_from_source(&composite).unwrap_err();

        assert_eq!(error.kind(), qubit_config::ConfigErrorKind::PropertyIsFinal);
        assert_eq!(error.path(), Some("locked"));
        assert_eq!(error.source_id(), Some(expected_source.as_str()));
        assert_eq!(target, before);
        assert!(!error.to_string().contains("incoming-secret-canary"));
        assert!(!format!("{error:?}").contains("incoming-secret-canary"));
    }

    #[test]
    fn test_composite_enforces_aggregate_property_budget() {
        let mut composite = CompositeConfigSource::builder()
            .limits(SourceLimits::builder().max_properties(1).build())
            .build();
        composite.add(PropertiesConfigSource::from_content("first=1\n"));
        composite.add(PropertiesConfigSource::from_content("second=2\n"));

        let error = composite
            .load()
            .expect_err("the second property should exceed the aggregate budget");

        assert_eq!(error.source_budget_id(), Some("composite configuration source"));
        assert!(matches!(
            error.budget_error(),
            Some(BudgetError::Insufficient {
                resource: SourceLimitKind::PropertyCount,
                limit: 1,
                remaining: 0,
                requested: 1,
            })
        ));
    }

    #[test]
    fn test_composite_rejects_source_before_loading_it() {
        let calls = [
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
        ];
        let mut composite = CompositeConfigSource::builder()
            .limits(SourceLimits::builder().max_sources(1).build())
            .build();
        for (index, call_count) in calls.iter().enumerate() {
            composite.add(CountingSource {
                calls: Arc::clone(call_count),
                fail: false,
                value: index as u16 + 1,
            });
        }

        let error = composite
            .load()
            .expect_err("the aggregate source count should fail first");

        assert!(matches!(
            error.budget_error(),
            Some(BudgetError::Insufficient {
                resource: SourceLimitKind::SourceCount,
                limit: 1,
                remaining: 0,
                requested: 1,
            })
        ));
        assert_eq!(calls.map(|count| count.load(Ordering::SeqCst)), [1, 0, 0]);
    }

    #[test]
    fn test_composite_zero_source_limit_rejects_before_loading_any_source() {
        let calls = [
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
        ];
        let mut composite = CompositeConfigSource::builder()
            .limits(SourceLimits::builder().max_sources(0).build())
            .build();
        for (index, call_count) in calls.iter().enumerate() {
            composite.add(CountingSource {
                calls: Arc::clone(call_count),
                fail: false,
                value: index as u16 + 1,
            });
        }

        let error = composite
            .load()
            .expect_err("zero allowed sources should reject the first source");
        assert!(matches!(
            error.budget_error(),
            Some(BudgetError::Insufficient {
                resource: SourceLimitKind::SourceCount,
                limit: 0,
                remaining: 0,
                requested: 1,
            })
        ));
        assert_eq!(calls.map(|count| count.load(Ordering::SeqCst)), [0, 0, 0]);
    }

    #[test]
    fn test_nested_composite_source_count_is_cumulative_per_scope() {
        for (outer_limit, inner_limit, expected_budget) in [
            (3, 2, None),
            (2, 2, Some("outer")),
            (3, 1, Some("inner")),
            (0, 2, Some("outer")),
        ] {
            let calls = [Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0))];
            let inner = CompositeConfigSource::builder()
                .label("inner")
                .limits(SourceLimits::builder().max_sources(inner_limit).build())
                .add_source(CountingSource {
                    calls: Arc::clone(&calls[0]),
                    fail: false,
                    value: 1,
                })
                .add_source(CountingSource {
                    calls: Arc::clone(&calls[1]),
                    fail: false,
                    value: 2,
                })
                .build();
            let outer = CompositeConfigSource::builder()
                .label("outer")
                .limits(SourceLimits::builder().max_sources(outer_limit).build())
                .add_source(inner)
                .build();

            match expected_budget {
                None => {
                    for _ in 0..2 {
                        assert_eq!(outer.load().unwrap().get::<u16>("value").unwrap(), 2);
                    }
                    assert_eq!(calls.map(|count| count.load(Ordering::SeqCst)), [2, 2]);
                }
                Some(expected_budget) => {
                    let error = outer.load().unwrap_err();
                    assert_eq!(error.source_budget_id(), Some(expected_budget));
                    let expected_source = if outer_limit == 0 { "outer" } else { "inner" };
                    assert_eq!(error.source_id(), Some(expected_source));
                    let expected_calls = if outer_limit == 0 { [0, 0] } else { [1, 0] };
                    assert_eq!(calls.map(|count| count.load(Ordering::SeqCst)), expected_calls);
                }
            }
        }
    }

    #[test]
    fn test_composite_loads_every_successful_source_once_in_order() {
        let calls = [
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
        ];
        let mut composite = CompositeConfigSource::new();
        for (index, call_count) in calls.iter().enumerate() {
            composite.add(CountingSource {
                calls: Arc::clone(call_count),
                fail: false,
                value: index as u16 + 1,
            });
        }

        let config = composite.load().expect("all counting sources should succeed");
        assert_eq!(calls.map(|count| count.load(Ordering::SeqCst)), [1, 1, 1]);
        assert_eq!(config.get::<u16>("value").unwrap(), 3);
    }

    #[test]
    fn test_composite_loads_final_conflicting_source_once() {
        let calls = Arc::new(AtomicUsize::new(0));
        let source = CountingFinalSource {
            calls: Arc::clone(&calls),
        };
        let expected_source = source.source_id();
        let composite = CompositeConfigSource::builder()
            .add_source(FinalSource)
            .add_source(source)
            .build();
        let mut target = Config::new();
        target.set("retained", "value").unwrap();
        let before = target.clone();

        let error = target.merge_properties_from_source(&composite).unwrap_err();

        assert_eq!(error.kind(), qubit_config::ConfigErrorKind::PropertyIsFinal);
        assert_eq!(error.path(), Some("locked"));
        assert_eq!(error.source_id(), Some(expected_source.as_str()));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(target, before);
    }
}

#[test]
fn test_later_source_parse_error_precedes_target_final_conflict() {
    let mut target = Config::new();
    target.set("locked", "old").unwrap();
    target.set_final("locked", true).unwrap();
    let before = target.clone();

    let conflict_only = CompositeConfigSource::builder()
        .add_source(PropertiesConfigSource::from_content("locked=2\n"))
        .build();
    let conflict = target
        .merge_properties_from_source(&conflict_only)
        .expect_err("a completed source must still conflict with the final target property");
    assert!(matches!(conflict, ConfigError::SourcePropertyIsFinal { ref key, .. } if key == "locked"));

    let conflict_then_parse_error = CompositeConfigSource::builder()
        .add_source(PropertiesConfigSource::from_content("locked=2\n"))
        .add_source(PropertiesConfigSource::from_content("invalid..key=value\n"))
        .build();
    let error = target
        .merge_properties_from_source(&conflict_then_parse_error)
        .expect_err("the full source load must finish before merging into the final target");
    assert!(matches!(error, ConfigError::SourceParseError { .. }));
    assert_eq!(error.path(), Some("invalid..key"));
    assert_eq!(target, before);

    let internal_conflict_then_parse_error = CompositeConfigSource::builder()
        .add_source(FinalSource)
        .add_source(PropertiesConfigSource::from_content("locked=2\n"))
        .add_source(PropertiesConfigSource::from_content("invalid..key=value\n"))
        .build();
    let error = internal_conflict_then_parse_error
        .load()
        .expect_err("an earlier internal merge conflict must stop later children");
    assert!(matches!(error, ConfigError::SourcePropertyIsFinal { ref key, .. } if key == "locked"));
}
