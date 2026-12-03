// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
// [`qubit_config::ConfigReader`] tests.

use std::error::Error;

use qubit_config::Config;
use qubit_config::ConfigError;
use qubit_config::ConfigReader;
use qubit_config::ConfigResult;
use qubit_config::ConfigSection;
use qubit_config::Property;
use qubit_config::conversion::ConfigParseContext;
use qubit_config::conversion::FromConfig;
use qubit_config::options::ReadPolicy;
use qubit_datatype::BlankStringPolicy;
use qubit_datatype::ConversionLimits;
use qubit_datatype::ConversionOperationLimits;
use qubit_datatype::DataConversionError;
use qubit_datatype::DataConversionTarget;
use qubit_datatype::DataType;
use qubit_datatype::InvalidValueReason;

fn create_test_config() -> Config {
    let mut config = Config::new();
    config.set("string_value", "test").unwrap();
    config.set("int_value", 42).unwrap();
    config.set("bool_value", true).unwrap();
    config.set("float_value", 3.5).unwrap();
    config
}

#[cfg(test)]
mod test_config_reader_smoke {

    use super::ConfigReader;
    use super::create_test_config;

    #[test]
    fn test_config_exposes_config_reader_string_api() {
        let c = create_test_config();
        assert_eq!(ConfigReader::get::<String>(&c, "string_value").unwrap(), "test");
    }
}

#[cfg(test)]
mod test_config_reader {

    use super::Config;
    use super::ConfigError;
    use super::ConfigReader;
    use super::ConfigResult;
    use super::ConfigSection;
    use super::DataConversionTarget;

    fn read_host(reader: &impl ConfigReader) -> String {
        reader.get::<String>("host").unwrap()
    }

    fn read_http_host_via_section(reader: &impl ConfigReader) -> String {
        reader.section("http").unwrap().get::<String>("host").unwrap()
    }

    fn read_converted_list<T>(reader: &impl ConfigReader, key: &str) -> ConfigResult<Vec<T>>
    where
        T: DataConversionTarget,
    {
        reader.get_list(key)
    }

    #[test]
    fn test_config_reader_conversion_bound_is_target_side() {
        let mut config = Config::new();
        config.set("ports", vec![8080_i32, 8081]).unwrap();
        assert_eq!(read_converted_list::<u16>(&config, "ports").unwrap(), vec![8080, 8081]);
    }

    #[test]
    fn test_config_implements_config_reader() {
        let mut config = Config::new();
        config.set("host", "localhost").unwrap();
        assert_eq!(read_host(&config), "localhost");
    }

    #[test]
    fn test_config_reader_section_on_config_and_nested_view() {
        let mut config = Config::new();
        config.set("http.host", "localhost").unwrap();
        config.set("http.proxy.addr", "127.0.0.1").unwrap();
        assert_eq!(read_http_host_via_section(&config), "localhost");
        let http = ConfigReader::section(&config, "http").unwrap();
        let addr: String = ConfigReader::section(&http, "proxy")
            .unwrap()
            .get::<String>("addr")
            .unwrap();
        assert_eq!(addr, "127.0.0.1");
    }

    #[test]
    fn test_section_if_present_distinguishes_descendants_from_scalars() {
        let mut config = Config::new();
        config.set("http.host", "localhost").unwrap();
        config.set("scalar", "value").unwrap();

        let http = config.section_if_present("http").unwrap().unwrap();
        assert_eq!(http.get::<String>("host").unwrap(), "localhost");
        assert!(config.section_if_present("scalar").unwrap().is_none());
        assert!(config.section_if_present("missing").unwrap().is_none());
    }

    #[test]
    fn test_section_if_present_validates_paths_and_nests_relatively() {
        let mut config = Config::new();
        config.set("http.proxy.host", "localhost").unwrap();

        let http = ConfigReader::section_if_present(&config, "http").unwrap().unwrap();
        let proxy = http.section_if_present("proxy").unwrap().unwrap();
        assert_eq!(proxy.path(), "http.proxy");
        assert_eq!(proxy.get::<String>("host").unwrap(), "localhost");

        assert!(matches!(
            config.section_if_present(".http"),
            Err(ConfigError::InvalidPath { .. })
        ));
    }
    #[test]
    fn test_trait_default_methods_preserve_placeholders() {
        let mut config = Config::new();
        config.set("name", "${who}").unwrap();
        config.set("names", vec!["${a}", "${b}"]).unwrap();

        let name = <Config as ConfigReader>::get::<String>(&config, "name").unwrap();
        let names = <Config as ConfigReader>::get::<Vec<String>>(&config, "names").unwrap();
        assert_eq!(name, "${who}");
        assert_eq!(names, vec!["${a}".to_string(), "${b}".to_string()]);
    }

    #[test]
    fn test_trait_default_methods_on_config_reader() {
        let mut config = Config::new();
        config.set("name", "alice").unwrap();
        config.set("names", vec!["alice", "bob"]).unwrap();
        config.set("url", "http://${name}").unwrap();

        let reader = &config;
        assert_eq!(
            <Config as ConfigReader>::get_interpolated_or::<String>(reader, "missing", "fallback").unwrap(),
            "fallback"
        );
        assert_eq!(
            <Config as ConfigReader>::get_or::<Vec<String>>(reader, "missing.list", &["x", "y"]).unwrap(),
            vec!["x".to_string(), "y".to_string()]
        );
        assert_eq!(
            <Config as ConfigReader>::get_optional::<String>(reader, "name").unwrap(),
            Some("alice".to_string())
        );
        assert_eq!(
            <Config as ConfigReader>::get_optional::<String>(reader, "missing").unwrap(),
            None
        );
        assert_eq!(
            <Config as ConfigReader>::get_optional::<Vec<String>>(reader, "names").unwrap(),
            Some(vec!["alice".to_string(), "bob".to_string()])
        );
        assert_eq!(
            <Config as ConfigReader>::get_optional::<Vec<String>>(reader, "missing.names").unwrap(),
            None
        );
        assert_eq!(
            <Config as ConfigReader>::get_interpolated_or::<String>(reader, "url", "fallback").unwrap(),
            "http://alice"
        );
    }

    #[test]
    fn test_trait_default_methods_on_view_and_forwarding() {
        let mut config = Config::new();
        config.set("http.host", "localhost").unwrap();
        config.set("http.names", vec!["a", "b"]).unwrap();
        config.set("http.timeout", 30).unwrap();
        config.set("http.url", "http://${host}").unwrap();

        let view = config.section("http").unwrap();
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::get_interpolated_or::<String>(&view, "missing", "fallback").unwrap(),
            "fallback"
        );
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::get_or::<Vec<String>>(&view, "missing", &["m"]).unwrap(),
            vec!["m".to_string()]
        );
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::get_optional::<String>(&view, "host").unwrap(),
            Some("localhost".to_string())
        );
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::get_optional::<Vec<String>>(&view, "names").unwrap(),
            Some(vec!["a".to_string(), "b".to_string()])
        );
        let timeout: i32 = <ConfigSection<'_> as ConfigReader>::get(&view, "timeout").unwrap();
        assert_eq!(timeout, 30);
        let timeout_list: Vec<i32> = <ConfigSection<'_> as ConfigReader>::get_list(&view, "timeout").unwrap();
        assert_eq!(timeout_list, vec![30]);
        assert!(<ConfigSection<'_> as ConfigReader>::contains_key_prefix(&view, "na"));
        let keys: Vec<&str> = <ConfigSection<'_> as ConfigReader>::iter_prefix(&view, "h")
            .map(|(k, _)| k)
            .collect();
        assert_eq!(keys, vec!["host"]);
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::get_interpolated_or::<String>(&view, "url", "fallback").unwrap(),
            "http://localhost"
        );
    }

    #[test]
    fn test_config_reader_get_optional_on_config_and_section() {
        let mut config = Config::new();
        config.set("http.ipv4_only", true).unwrap();
        config.set("http.port", 8080i32).unwrap();

        assert_eq!(
            <Config as ConfigReader>::get_optional::<bool>(&config, "missing").unwrap(),
            None
        );
        assert_eq!(
            <Config as ConfigReader>::get_optional::<bool>(&config, "http.ipv4_only").unwrap(),
            Some(true)
        );

        let http = config.section("http").unwrap();
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::get_optional::<bool>(&http, "ipv4_only").unwrap(),
            Some(true)
        );
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::get_optional::<i32>(&http, "port").unwrap(),
            Some(8080)
        );
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::get_optional::<i32>(&http, "nope").unwrap(),
            None
        );
    }

    #[test]
    fn test_config_reader_uses_conversion_and_exposes_strict_reads() {
        let mut config = Config::new();
        config.set("http.enabled", "1").unwrap();
        config.set("http.flags", vec!["true", "0"]).unwrap();

        assert!(<Config as ConfigReader>::get::<bool>(&config, "http.enabled").unwrap());
        assert_eq!(
            <Config as ConfigReader>::get_list::<bool>(&config, "http.flags").unwrap(),
            vec![true, false]
        );
        assert!(<Config as ConfigReader>::get_strict::<bool>(&config, "http.enabled").is_err());
        assert!(<Config as ConfigReader>::get_list_strict::<bool>(&config, "http.flags").is_err());

        let http = config.section("http").unwrap();
        assert!(<ConfigSection<'_> as ConfigReader>::get::<bool>(&http, "enabled").unwrap());
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::get_list::<bool>(&http, "flags").unwrap(),
            vec![true, false]
        );
        assert!(<ConfigSection<'_> as ConfigReader>::get_strict::<bool>(&http, "enabled").is_err());
        assert!(<ConfigSection<'_> as ConfigReader>::get_list_strict::<bool>(&http, "flags").is_err());
    }

    #[test]
    fn test_config_reader_forwarding_for_config_impl() {
        let mut config = Config::new();
        config.set("db.host", "127.0.0.1").unwrap();
        config.set("db.port", 5432).unwrap();

        let reader = &config;
        assert!(<Config as ConfigReader>::contains(reader, "db.host").unwrap());
        assert!(<Config as ConfigReader>::contains_key_prefix(reader, "db."));
        let host: String = <Config as ConfigReader>::get(reader, "db.host").unwrap();
        let port_list: Vec<i32> = <Config as ConfigReader>::get_list(reader, "db.port").unwrap();
        assert_eq!(host, "127.0.0.1");
        assert_eq!(port_list, vec![5432]);
        let keys: Vec<&str> = <Config as ConfigReader>::iter_prefix(reader, "db.")
            .map(|(k, _)| k)
            .collect();
        assert_eq!(keys.len(), 2);
    }
}

/// Exercises [`ConfigReader`] methods added to mirror [`Config`]'s read-only
/// API.
#[cfg(test)]
mod test_config_reader_extended_surface {

    use super::Config;
    use super::ConfigReader;
    use super::ConfigSection;
    use super::DataType;

    #[test]
    fn test_resolve_key_returns_root_relative_paths() {
        let mut config = Config::new();
        config.set("http.proxy.host", "proxy").unwrap();

        assert_eq!(<Config as ConfigReader>::resolve_key(&config, "k").unwrap(), "k");
        assert_eq!(<Config as ConfigReader>::resolve_key(&config, "").unwrap(), "");

        let http = config.section("http").unwrap();
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::resolve_key(&http, "proxy.host").unwrap(),
            "http.proxy.host"
        );
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::resolve_key(&http, "").unwrap(),
            "http"
        );

        let proxy = http.section("proxy").unwrap();
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::resolve_key(&proxy, "host").unwrap(),
            "http.proxy.host"
        );
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::resolve_key(&proxy, "").unwrap(),
            "http.proxy"
        );
    }

    #[test]
    fn test_get_property_len_keys_iter_get_or_is_unset_and_optional_string_empty() {
        let mut config = Config::new();
        config.set("k", 1i32).unwrap();
        config.set_null("nullish", DataType::Int32).unwrap();
        config.set_null("empty.names", DataType::String).unwrap();

        assert!(<Config as ConfigReader>::get_property(&config, "k").unwrap().is_some());
        assert!(
            <Config as ConfigReader>::get_property(&config, "nullish")
                .unwrap()
                .is_some()
        );
        assert!(<Config as ConfigReader>::is_unset(&config, "nullish").unwrap());
        assert!(!<Config as ConfigReader>::is_unset(&config, "k").unwrap());
        assert!(!<Config as ConfigReader>::is_unset(&config, "missing").unwrap());

        assert_eq!(<Config as ConfigReader>::len(&config), 3);
        assert!(!<Config as ConfigReader>::is_empty(&config));

        let mut keys = <Config as ConfigReader>::keys(&config);
        keys.sort();
        assert_eq!(
            keys,
            vec!["empty.names".to_string(), "k".to_string(), "nullish".to_string(),],
        );

        assert_eq!(<Config as ConfigReader>::iter(&config).count(), 3);

        assert_eq!(<Config as ConfigReader>::get_or(&config, "k", 0i32).unwrap(), 1);
        assert_eq!(<Config as ConfigReader>::get_or(&config, "missing", 99i32).unwrap(), 99);

        assert_eq!(
            <Config as ConfigReader>::get_optional::<String>(&config, "nullish").unwrap(),
            None
        );
        assert_eq!(
            <Config as ConfigReader>::get_optional::<Vec<String>>(&config, "empty.names").unwrap(),
            None
        );
    }

    #[test]
    fn test_section_len_keys_iter_get_property_and_is_unset() {
        let mut config = Config::new();
        config.set("a.x", 1i32).unwrap();
        config.set("a.y", 2i32).unwrap();
        config.set("b.z", 3i32).unwrap();
        config.set_null("a.empty", DataType::String).unwrap();

        let view = config.section("a").unwrap();
        assert_eq!(<ConfigSection<'_> as ConfigReader>::len(&view), 3);
        let mut keys = <ConfigSection<'_> as ConfigReader>::keys(&view);
        keys.sort();
        assert_eq!(keys, vec!["empty".to_string(), "x".to_string(), "y".to_string()]);
        assert_eq!(<ConfigSection<'_> as ConfigReader>::iter(&view).count(), 3);

        assert!(
            <ConfigSection<'_> as ConfigReader>::get_property(&view, "x")
                .unwrap()
                .is_some()
        );
        assert!(<ConfigSection<'_> as ConfigReader>::is_unset(&view, "empty").unwrap());
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::get_optional::<String>(&view, "empty").unwrap(),
            None
        );
    }

    #[test]
    fn test_config_reader_config_get_optional_list_forwarding() {
        let mut config = Config::new();
        config.set("svc.ports", vec![8080i32, 8081]).unwrap();
        config.set("other.port", 9090i32).unwrap();

        assert_eq!(
            <Config as ConfigReader>::get_optional_list::<i32>(&config, "svc.ports").unwrap(),
            Some(vec![8080, 8081])
        );
        assert_eq!(
            <Config as ConfigReader>::get_optional_list::<i32>(&config, "missing").unwrap(),
            None
        );
    }

    #[test]
    fn test_config_reader_section_empty_and_optional_list_forwarding() {
        let mut config = Config::new();
        config.set("svc.ports", vec![8080i32, 8081]).unwrap();

        let missing = config.section("missing").unwrap();
        assert!(<ConfigSection<'_> as ConfigReader>::is_empty(&missing));

        let view = config.section("svc").unwrap();
        assert!(!<ConfigSection<'_> as ConfigReader>::is_empty(&view));
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::get_optional_list::<i32>(&view, "ports").unwrap(),
            Some(vec![8080, 8081])
        );
        assert_eq!(
            <ConfigSection<'_> as ConfigReader>::get_optional_list::<i32>(&view, "missing").unwrap(),
            None
        );
    }
}

#[cfg(test)]
mod test_config_reader_alias_reads {
    use super::BlankStringPolicy;
    use super::Config;
    use super::ConfigError;
    use super::ConfigReader;
    use super::DataType;
    use super::InvalidValueReason;
    use super::ReadPolicy;

    #[test]
    fn test_get_any_or_uses_default_only_when_all_names_missing_or_empty() {
        let config = Config::new();

        let value = config
            .get_any_or::<i32>(&["new.port", "old.port"], 8080)
            .expect("missing aliases should use default");

        assert_eq!(value, 8080);
    }

    #[test]
    fn test_get_any_or_accepts_str_array_default_for_string_list() {
        let config = Config::new();

        let value = config
            .get_any_or::<Vec<String>>(["new.paths", "old.paths"], ["bin", "lib"])
            .expect("missing aliases should use string list default");

        assert_eq!(value, vec!["bin".to_string(), "lib".to_string()]);
    }

    #[test]
    fn test_any_reads_accept_convenient_name_lists() {
        let mut config = Config::new();
        config.set("server.port", "8080").expect("setting value should succeed");

        let direct_array = config
            .get_any_or::<u16>(["missing.port", "server.port"], 9000)
            .expect("array names should be accepted directly");
        assert_eq!(direct_array, 8080);

        let array_ref = config
            .get_any_or::<u16>(&["missing.port", "server.port"], 9000)
            .expect("array references should be accepted directly");
        assert_eq!(array_ref, 8080);

        let str_slice_names = ["missing.port", "server.port"];
        let str_slice = config
            .get_any_or::<u16>(str_slice_names.as_slice(), 9000)
            .expect("string slices should be accepted directly");
        assert_eq!(str_slice, 8080);

        let str_vec_names = vec!["missing.port", "server.port"];
        let str_vec = config
            .get_any_or::<u16>(str_vec_names.clone(), 9000)
            .expect("borrowed string vectors should be accepted by value");
        assert_eq!(str_vec, 8080);

        let str_vec_ref = config
            .get_any_or::<u16>(&str_vec_names, 9000)
            .expect("borrowed string vectors should be accepted by reference");
        assert_eq!(str_vec_ref, 8080);

        let owned_vec_names = vec!["missing.port".to_string(), "server.port".to_string()];
        let owned_vec = config
            .get_any_or::<u16>(owned_vec_names.clone(), 9000)
            .expect("owned name vectors should be accepted by value");
        assert_eq!(owned_vec, 8080);

        let owned_vec_ref = config
            .get_any_or::<u16>(&owned_vec_names, 9000)
            .expect("owned name vectors should be accepted by reference");
        assert_eq!(owned_vec_ref, 8080);

        let owned_slice = config
            .get_any_or::<u16>(owned_vec_names.as_slice(), 9000)
            .expect("owned name slices should be accepted directly");
        assert_eq!(owned_slice, 8080);

        let owned_array = ["missing.port".to_string(), "server.port".to_string()];
        let owned_array_value = config
            .get_any_or::<u16>(owned_array.clone(), 9000)
            .expect("owned name arrays should be accepted directly");
        assert_eq!(owned_array_value, 8080);

        let owned_array_ref = config
            .get_any_or::<u16>(&owned_array, 9000)
            .expect("owned name array references should be accepted directly");
        assert_eq!(owned_array_ref, 8080);

        let trait_call = <Config as ConfigReader>::get_any_or::<Vec<String>>(
            &config,
            ["missing.paths", "legacy.paths"],
            ["cache", "tmp"],
        )
        .expect("ConfigReader should accept direct arrays for names and defaults");
        assert_eq!(trait_call, vec!["cache".to_string(), "tmp".to_string()]);
    }

    #[test]
    fn test_get_any_or_accepts_str_slice_default_for_string_list() {
        let config = Config::new();
        let defaults = ["bin", "lib"];

        let value = config
            .get_any_or::<Vec<String>>(&["new.paths", "old.paths"], defaults.as_slice())
            .expect("missing aliases should use string slice default");

        assert_eq!(value, vec!["bin".to_string(), "lib".to_string()]);
    }

    #[test]
    fn test_get_any_and_get_optional_any_use_alias_order() {
        let mut config = Config::new();
        config.set("PORT", "8080").expect("setting alias value should succeed");

        let value = config
            .get_any::<u16>(&["server.port", "PORT"])
            .expect("alias value should parse");
        let optional = config
            .get_optional_any::<u16>(&["server.port", "PORT"])
            .expect("optional alias value should parse");
        let missing = config.get_any::<u16>(&["server.host", "HOST"]);

        assert_eq!(value, 8080);
        assert_eq!(optional, Some(8080));
        assert!(matches!(
            missing,
            Err(ConfigError::PropertyCandidatesNotFound { paths })
                if paths == ["server.host", "HOST"]
        ));
    }

    #[test]
    fn test_get_any_or_returns_error_for_present_invalid_value_before_default() {
        let mut config = Config::new();
        config
            .set("feature.enabled", "maybe")
            .expect("setting test config should succeed");
        config
            .set("FEATURE_ENABLED", "true")
            .expect("setting fallback config should succeed");

        let result = config
            .read_with(&ReadPolicy::env_friendly())
            .get_any_or::<bool>(&["feature.enabled", "FEATURE_ENABLED"], false);

        assert!(matches!(
            result,
            Err(ConfigError::ConversionError { key, .. }) if key == "feature.enabled"
        ));
    }

    #[test]
    fn test_get_any_or_uses_config_read_policy() {
        let mut config = Config::new();
        config
            .set("server.port", "   ")
            .expect("setting blank value should succeed");

        let value = config
            .read_with(
                &ReadPolicy::builder()
                    .blank_string_policy(BlankStringPolicy::TreatAsMissing)
                    .build(),
            )
            .get_any_or::<u16>(&["server.port", "SERVER_PORT"], 8080)
            .expect("blank value should use default with explicit options");

        assert_eq!(value, 8080);
    }

    #[test]
    fn test_get_any_interpolated_or_applies_interpolation() {
        let mut config = Config::new();
        config.set("host", "localhost").expect("setting host should succeed");
        config
            .set("SERVICE_URL", "http://${host}:8080")
            .expect("setting alias should succeed");

        let value = config
            .get_any_interpolated_or::<String>(["service.url", "SERVICE_URL"], "http://fallback")
            .expect("generic alias read should substitute strings");

        assert_eq!(value, "http://localhost:8080");
    }

    #[test]
    fn test_get_reports_missing_for_blank_string_when_policy_treats_missing() {
        let mut config = Config::new();
        config
            .set("server.host", "   ")
            .expect("setting blank value should succeed");

        let result = config
            .read_with(
                &ReadPolicy::builder()
                    .blank_string_policy(BlankStringPolicy::TreatAsMissing)
                    .build(),
            )
            .get::<String>("server.host");

        assert!(matches!(
            result,
            Err(ConfigError::PropertyHasNoValue(key)) if key == "server.host"
        ));
    }

    #[test]
    fn test_get_optional_reports_rejected_blank_string() {
        let mut config = Config::new();
        config
            .set("server.host", "   ")
            .expect("setting blank value should succeed");

        let result = config
            .read_with(
                &ReadPolicy::builder()
                    .blank_string_policy(BlankStringPolicy::Reject)
                    .build(),
            )
            .get_optional::<String>("server.host");

        assert!(matches!(
            result,
            Err(ConfigError::ConversionError {
                key,
                source,
                ..
            }) if key == "server.host"
                && matches!(
                    source.reason(),
                    Some(InvalidValueReason::BlankRejected),
                )
        ));
    }

    #[test]
    fn test_optional_string_uses_same_missing_semantics_as_optional_get() {
        let mut config = Config::new();
        config
            .set_default_read_policy(
                ReadPolicy::builder()
                    .blank_string_policy(BlankStringPolicy::TreatAsMissing)
                    .build(),
            )
            .set("svc.name", "   ")
            .expect("setting blank value should succeed");

        assert_eq!(config.get_optional::<String>("svc.name").unwrap(), None);
        assert_eq!(config.get_optional::<String>("svc.name").unwrap(), None);

        let svc = config.section("svc").unwrap();
        assert_eq!(svc.get_optional::<String>("name").unwrap(), None);
        assert_eq!(svc.get_optional::<String>("name").unwrap(), None);
    }

    #[test]
    fn test_get_or_returns_error_for_present_invalid_value() {
        let mut config = Config::new();
        config
            .set("server.port", "invalid")
            .expect("setting invalid value should succeed");

        let result = config.get_or::<u16>("server.port", 8080);

        assert!(matches!(
            result,
            Err(ConfigError::ConversionError { key, .. }) if key == "server.port"
        ));
    }

    #[test]
    fn test_get_any_interpolated_or_honors_substitution_limits() {
        let mut config = Config::new();
        config.set("host", "localhost").unwrap();
        config.set("url", "http://${host}").unwrap();
        let options = ReadPolicy::builder().max_interpolation_expansions(0).build();

        let result = config
            .read_with(&options)
            .get_any_interpolated_or::<String>(["url"], "fallback");

        assert!(matches!(
            result,
            Err(ConfigError::SubstitutionExpansionLimitExceeded {
                path,
                max_expansions: 0,
            }) if path == "url"
        ));
    }

    #[test]
    fn test_get_string_any_or_applies_alias_order_and_substitution() {
        let mut config = Config::new();
        config.set("host", "localhost").expect("setting host should succeed");
        config
            .set("SERVICE_URL", "http://${host}:8080")
            .expect("setting alias value should succeed");

        let value = config
            .get_any_or::<String>(["service.url", "SERVICE_URL"], "http://fallback")
            .expect("string alias should resolve");
        let fallback = config
            .get_any_or::<String>(["missing.url", "MISSING_URL"], "http://fallback")
            .expect("missing aliases should use fallback");

        assert_eq!(value, "http://${host}:8080");
        assert_eq!(fallback, "http://fallback");
    }

    #[test]
    fn test_get_string_any_and_optional_string_any_use_alias_order() {
        let mut config = Config::new();
        config.set("host", "localhost").expect("setting host should succeed");
        config
            .set("SERVICE_URL", "http://${host}:8080")
            .expect("setting alias value should succeed");

        let value = config
            .get_any::<String>(["service.url", "SERVICE_URL"])
            .expect("string alias should resolve");
        let optional = config
            .get_optional_any::<String>(["service.url", "SERVICE_URL"])
            .expect("optional string alias should resolve");
        let missing = config
            .get_optional_any::<String>(["server.url", "SERVER_URL"])
            .expect("missing optional string aliases should not fail");

        assert_eq!(value, "http://${host}:8080");
        assert_eq!(optional.as_deref(), Some("http://${host}:8080"));
        assert_eq!(missing, None);
    }

    #[test]
    fn test_interpolated_reads_cover_missing_after_substitution() {
        let mut config = Config::new();
        config
            .set_default_read_policy(
                ReadPolicy::builder()
                    .blank_string_policy(BlankStringPolicy::TreatAsMissing)
                    .build(),
            )
            .set("empty.string", "${blank}")
            .expect("setting empty string should succeed");
        config
            .set("empty.list", vec!["${blank}"])
            .expect("setting empty string list should succeed");
        config.set("blank", "").expect("setting blank source should succeed");
        config
            .set("fallback", "value")
            .expect("setting fallback should succeed");

        let missing_string = config
            .get_interpolated::<String>("empty.string")
            .expect_err("blank substitution should be treated as no value");
        let missing_list = config
            .get_interpolated::<Vec<String>>("empty.list")
            .expect_err("blank list substitution should be treated as no value");
        let first_present = config
            .get_any_interpolated::<String>(["missing", "empty.string", "fallback"])
            .expect("alias reader should skip effectively missing values");
        let missing_any = config
            .get_any_interpolated::<String>(["missing", "also.missing"])
            .expect_err("all missing aliases should report not found");

        assert!(matches!(missing_string, ConfigError::PropertyHasNoValue(key) if key == "empty.string"));
        assert_eq!(missing_list.path(), Some("empty.list"));
        assert_eq!(missing_list.source_index(), Some(0));
        assert!(missing_list.value_missing().unwrap().is_conversion());
        assert!(!missing_list.value_missing().unwrap().is_defaultable_for_conversion());
        assert_eq!(first_present, "value");
        assert!(matches!(
            missing_any,
            ConfigError::PropertyCandidatesNotFound { paths }
                if paths == ["missing", "also.missing"]
        ));
    }

    #[test]
    fn test_section_interpolation_reference_error_uses_root_path() {
        let mut config = Config::new();
        config
            .set("service.endpoint", "${payload}")
            .expect("setting interpolated endpoint should succeed");
        config
            .set("service.payload", Vec::<String>::new())
            .expect("setting empty payload should succeed");

        let error = config
            .section("service")
            .unwrap()
            .get_interpolated::<String>("endpoint")
            .expect_err("empty payload should not convert to string");

        assert_eq!(error.path(), Some("service.payload"));
    }

    #[test]
    fn test_get_list_strict_reports_no_value_for_unset_property() {
        let mut config = Config::new();
        config
            .set_null("empty.list", DataType::String)
            .expect("setting null value should succeed");

        let result = config.get_list_strict::<String>("empty.list");

        assert!(matches!(
            result,
            Err(ConfigError::ValueError { key, source }) if key == "empty.list" && source.missing().unwrap().is_unset()
        ));
    }

    #[test]
    fn test_get_list_strict_preserves_concrete_empty_collection() {
        let mut config = Config::new();
        config
            .set("empty.list", Vec::<String>::new())
            .expect("setting an empty collection should succeed");

        let values = config
            .get_list_strict::<String>("empty.list")
            .expect("a concrete empty collection should remain readable");

        assert!(values.is_empty());
    }

    #[test]
    fn test_get_list_strict_reports_missing_key() {
        let config = Config::new();

        let result = config.get_list_strict::<String>("missing.list");

        assert!(matches!(result, Err(ConfigError::PropertyNotFound(key)) if key == "missing.list"));
    }

    #[test]
    fn test_section_optional_error_uses_root_relative_key() {
        let mut config = Config::new();
        config
            .set("db.port", "invalid")
            .expect("setting invalid value should succeed");

        let db = config.section("db").unwrap();
        let result = db.get_optional::<u16>("port");

        assert!(matches!(
            result,
            Err(ConfigError::ConversionError { key, .. }) if key == "db.port"
        ));
    }
}

fn assert_candidate_group_is_validated_before_lookup(reader: &impl ConfigReader) {
    let valid_names = ["preferred", "fallback"];
    assert_eq!(reader.get_any::<i32>(valid_names).unwrap(), 17);
    assert_eq!(reader.get_any_interpolated::<i32>(valid_names).unwrap(), 17);
    assert_eq!(reader.get_optional_any::<i32>(valid_names).unwrap(), Some(17));
    assert_eq!(
        reader.get_optional_any_interpolated::<i32>(valid_names).unwrap(),
        Some(17)
    );
    assert_eq!(reader.get_any_or::<i32>(valid_names, 99).unwrap(), 17);
    assert_eq!(reader.get_any_interpolated_or::<i32>(valid_names, 99).unwrap(), 17);

    let invalid_names = ["preferred", "invalid..fallback"];
    for error in [
        reader.get_any::<i32>(invalid_names).unwrap_err(),
        reader.get_any_interpolated::<i32>(invalid_names).unwrap_err(),
        reader.get_optional_any::<i32>(invalid_names).unwrap_err(),
        reader.get_optional_any_interpolated::<i32>(invalid_names).unwrap_err(),
        reader.get_any_or::<i32>(invalid_names, 99).unwrap_err(),
        reader.get_any_interpolated_or::<i32>(invalid_names, 99).unwrap_err(),
    ] {
        assert!(matches!(
            &error,
            ConfigError::InvalidKey { key, .. } if key == "invalid..fallback"
        ));
        assert_eq!(error.path(), Some("invalid..fallback"));
        assert_eq!(error.candidate_paths(), None);
    }
}

#[test]
fn test_root_and_section_validate_all_candidate_keys_before_lookup() {
    let mut config = Config::new();
    config.set("preferred", "17").unwrap();
    config.set("fallback", "23").unwrap();
    config.set("service.preferred", "17").unwrap();
    config.set("service.fallback", "23").unwrap();

    let invalid = config.get_any::<i32>(["preferred", "invalid..fallback"]).unwrap_err();
    assert_eq!(invalid.path(), Some("invalid..fallback"));
    assert_eq!(invalid.candidate_paths(), None);
    assert_candidate_group_is_validated_before_lookup(&config);
    let section = config.section("service").unwrap();
    assert_candidate_group_is_validated_before_lookup(&section);

    let missing = config.get_any::<i32>(["absent", "also.absent"]).unwrap_err();
    assert_eq!(missing.path(), None);
    assert_eq!(
        missing.candidate_paths(),
        Some(["absent".to_owned(), "also.absent".to_owned()].as_slice())
    );

    fn assert_exhausted_candidates(reader: &impl ConfigReader, keys: [&str; 2], expected_paths: [&str; 2]) {
        assert_eq!(reader.get_optional_any::<i32>(keys).unwrap(), None);
        assert_eq!(reader.get_any_or::<i32>(keys, 99).unwrap(), 99);
        let error = reader.get_any::<i32>(keys).unwrap_err();
        assert_eq!(error.path(), None);
        assert_eq!(
            error.candidate_paths(),
            Some(expected_paths.map(str::to_owned).as_slice())
        );
    }

    assert_exhausted_candidates(&config, ["absent", "also.absent"], ["absent", "also.absent"]);
    assert_exhausted_candidates(
        &config.section("service").unwrap(),
        ["absent", "also.absent"],
        ["service.absent", "service.also.absent"],
    );
}

#[test]
fn test_defaultable_custom_conversion_missing_uses_read_fallbacks() {
    #[derive(Debug, PartialEq)]
    struct InheritablePort(u16);

    impl FromConfig for InheritablePort {
        fn from_config(property: &Property, ctx: &ConfigParseContext<'_>) -> ConfigResult<Self> {
            let text = String::from_config(property, ctx)?;
            if text == "inherit" {
                return Err(ConfigError::from_data_conversion_error(
                    ctx.key(),
                    DataConversionError::missing(DataType::String, DataType::Int32),
                ));
            }
            let replacement = Property::new(ctx.key(), text)?;
            u16::from_config(&replacement, ctx).map(Self)
        }
    }

    fn assert_custom_missing_contract(reader: &impl ConfigReader) {
        assert!(matches!(
            reader.get::<InheritablePort>("preferred"),
            Err(ConfigError::ValueError { .. })
        ));
        assert_eq!(reader.get_optional::<InheritablePort>("preferred").unwrap(), None);
        assert_eq!(
            reader
                .get_or::<InheritablePort>("defaulted", InheritablePort(82))
                .unwrap(),
            InheritablePort(82)
        );
        assert_eq!(
            reader.get_any::<InheritablePort>(["preferred", "fallback"]).unwrap(),
            InheritablePort(81)
        );
        assert_eq!(
            reader
                .get_optional_any::<InheritablePort>(["preferred", "fallback"])
                .unwrap(),
            Some(InheritablePort(81))
        );
        assert_eq!(
            reader
                .get_any_or::<InheritablePort>(["preferred", "fallback"], InheritablePort(82))
                .unwrap(),
            InheritablePort(81)
        );
        assert_eq!(
            reader
                .get_any_interpolated::<InheritablePort>(["interpolated", "fallback"])
                .unwrap(),
            InheritablePort(81)
        );
        assert_eq!(
            reader
                .get_optional_interpolated::<InheritablePort>("interpolated")
                .unwrap(),
            None
        );
        assert_eq!(
            reader
                .get_interpolated_or::<InheritablePort>("interpolated", InheritablePort(82))
                .unwrap(),
            InheritablePort(82)
        );
        assert!(matches!(
            reader.get_or::<InheritablePort>("invalid", InheritablePort(82)),
            Err(ConfigError::ConversionError { .. })
        ));
    }

    let mut config = Config::new();
    config.set("preferred", "inherit").unwrap();
    config.set("fallback", "81").unwrap();
    config.set("defaulted", "inherit").unwrap();
    config.set("invalid", "not-a-port").unwrap();
    config.set("base", "inherit").unwrap();
    config.set("interpolated", "${base}").unwrap();
    config.set("service.preferred", "inherit").unwrap();
    config.set("service.fallback", "81").unwrap();
    config.set("service.defaulted", "inherit").unwrap();
    config.set("service.invalid", "not-a-port").unwrap();
    config.set("service.base", "inherit").unwrap();
    config.set("service.interpolated", "${base}").unwrap();

    assert_custom_missing_contract(&config);
    assert_custom_missing_contract(&config.section("service").unwrap());
}

#[test]
fn test_collection_conversion_missing_element_is_not_defaulted() {
    let mut config = Config::builder()
        .default_read_policy(
            ReadPolicy::builder()
                .blank_string_policy(BlankStringPolicy::TreatAsMissing)
                .build(),
        )
        .build();
    config.set("ports", vec![" ", "81"]).unwrap();

    let error = config
        .get_optional::<Vec<u16>>("ports")
        .expect_err("a missing collection element must keep the collection read failing");
    assert!(matches!(error, ConfigError::ValueError { .. }));
    assert_eq!(error.path(), Some("ports"));
    assert_eq!(error.source_index(), Some(0));
    assert!(!error.value_missing().unwrap().is_defaultable_for_conversion());
}

#[test]
fn test_read_with_policy_applies_to_list_aliases() {
    let mut config = Config::builder()
        .default_read_policy(ReadPolicy::env_friendly())
        .build();
    config
        .set("service.ports", "8080,,8081")
        .expect("list source should be stored");
    let strict = ReadPolicy::default();
    let view = config
        .section("service")
        .expect("service section should exist")
        .read_with(&strict);

    assert!(view.get::<Vec<u16>>("ports").is_err());
    assert!(view.get_list::<u16>("ports").is_err());
    assert!(view.get_optional_list::<u16>("ports").is_err());
}

#[test]
fn test_reader_combines_scoped_policy_alias_interpolation_and_prefix_reads() {
    let mut config = Config::new();
    config.set("global.host", "api.example.test").unwrap();
    config.set("service.primary_url", "   ").unwrap();
    config.set("service.URL", "https://${global.host}/v1").unwrap();
    config.set("service.timeout", "30").unwrap();

    let policy = ReadPolicy::builder()
        .blank_string_policy(BlankStringPolicy::TreatAsMissing)
        .max_interpolation_expansions(1)
        .build();
    let service = config.section("service").unwrap().read_with(&policy);

    assert_eq!(service.get_optional::<String>("primary_url").unwrap(), None);
    assert_eq!(
        service
            .get_any_interpolated_or::<String>(["primary_url", "URL"], "https://fallback")
            .unwrap(),
        "https://api.example.test/v1"
    );
    assert!(service.contains_key_prefix("U"));
    assert_eq!(
        service.iter_prefix("U").map(|(key, _)| key).collect::<Vec<_>>(),
        vec!["URL"]
    );
}

#[test]
fn test_is_unset_distinguishes_missing_unset_empty_and_blank_values() {
    let mut config = Config::new();
    config
        .set_null("unset", DataType::String)
        .expect("unset property should be stored");
    config
        .set("empty", Vec::<String>::new())
        .expect("empty collection should be stored");
    config.set("blank", "").expect("blank string should be stored");

    assert!(config.is_unset("unset").unwrap());
    assert!(!config.is_unset("missing").unwrap());
    assert!(!config.is_unset("empty").unwrap());
    assert!(!config.is_unset("blank").unwrap());
}

#[test]
fn test_independent_gets_do_not_share_conversion_usage() {
    let limits = ConversionLimits::builder()
        .operation_limits(ConversionOperationLimits::builder().max_input_bytes(2).build())
        .build();
    let mut config = Config::new();
    config
        .set_default_read_policy(ReadPolicy::builder().conversion_limits(limits).build())
        .set("first", "aa")
        .expect("first value should be stored");
    config.set("second", "bb").expect("second value should be stored");

    assert_eq!(config.get::<String>("first").unwrap(), "aa");
    assert_eq!(config.get::<String>("second").unwrap(), "bb");
}

#[test]
fn test_empty_collection_first_never_uses_a_default() {
    let mut config = Config::new();
    config.set("ports", Vec::<i32>::new()).unwrap();
    config.set("fallback", vec![8080_i32]).unwrap();
    let error = config.get_or::<i32>("ports", 8080).unwrap_err();
    assert!(matches!(error, ConfigError::ValueError { .. }));
    let error = config.get_any::<i32>(["ports", "fallback"]).unwrap_err();
    assert!(matches!(error, ConfigError::ValueError { .. }));
    assert!(config.get_any::<Vec<i32>>(["ports", "fallback"]).unwrap().is_empty());
    assert!(config.get::<Vec<i32>>("ports").unwrap().is_empty());
}

#[test]
fn test_unset_conversion_keeps_value_error_source() {
    let mut config = Config::new();
    config.set_null("port", DataType::String).unwrap();
    let error = config.get::<i32>("port").unwrap_err();
    assert!(matches!(error, ConfigError::ValueError { .. }));
    let missing = error.value_missing().unwrap();
    assert_eq!(missing.source_type(), Some(DataType::String));
    assert_eq!(missing.target_type(), Some(DataType::Int32));
    assert!(missing.is_unset());
    assert!(missing.conversion_error().is_some());
    assert!(error.source().unwrap().source().unwrap().source().is_some());
    assert_eq!(config.get_or::<i32>("port", 8080).unwrap(), 8080);
}

#[test]
fn test_collection_missing_never_skips_to_default_or_next_candidate() {
    let mut config = Config::new();
    config.set_default_read_policy(
        ReadPolicy::builder()
            .blank_string_policy(BlankStringPolicy::TreatAsMissing)
            .build(),
    );
    config.set("service.ports", vec![" "]).unwrap();
    config.set("service.fallback", 8080_i32).unwrap();
    let section = config.section("service").unwrap();
    for error in [
        config.get_or::<i32>("service.ports", 8080).unwrap_err(),
        section.get_any::<i32>(["ports", "fallback"]).unwrap_err(),
        section.get_optional::<Vec<i32>>("ports").unwrap_err(),
    ] {
        assert_eq!(error.path(), Some("service.ports"));
        assert_eq!(error.source_index(), Some(0));
        assert!(!error.value_missing().unwrap().is_defaultable_for_conversion());
    }
}

#[test]
fn test_optional_reads_classify_custom_conversion_missing() {
    #[derive(Debug)]
    struct Missing;
    impl FromConfig for Missing {
        fn from_config(_: &Property, ctx: &ConfigParseContext<'_>) -> ConfigResult<Self> {
            Err(ConfigError::from_data_conversion_error(
                ctx.key(),
                DataConversionError::missing(DataType::String, DataType::Int32),
            ))
        }
    }
    let mut config = Config::new();
    config.set("custom", "value").unwrap();
    assert!(config.get_optional::<Missing>("custom").unwrap().is_none());
    assert!(
        config
            .get_optional_any::<Missing>(["custom", "absent"])
            .unwrap()
            .is_none()
    );
}

#[test]
fn test_empty_stored_vector_can_be_defaultable_for_custom_conversion() {
    #[derive(Debug, PartialEq)]
    struct NonEmptyInts(Vec<i32>);

    impl FromConfig for NonEmptyInts {
        fn from_config(property: &Property, ctx: &ConfigParseContext<'_>) -> ConfigResult<Self> {
            let values = Vec::<i32>::from_config(property, ctx)?;
            if values.is_empty() {
                return Err(ConfigError::from_data_conversion_error(
                    ctx.key(),
                    DataConversionError::missing(DataType::String, DataType::Int32),
                ));
            }
            Ok(Self(values))
        }
    }

    let mut config = Config::new();
    config.set("empty", Vec::<i32>::new()).unwrap();

    assert_eq!(config.get_optional::<NonEmptyInts>("empty").unwrap(), None);
    assert_eq!(
        config.get_or("empty", NonEmptyInts(vec![7])).unwrap(),
        NonEmptyInts(vec![7])
    );
}

#[test]
fn test_empty_stored_vector_custom_missing_skips_candidate_for_root_and_section() {
    #[derive(Debug, PartialEq)]
    struct NonEmptyInts(Vec<i32>);

    impl FromConfig for NonEmptyInts {
        fn from_config(property: &Property, ctx: &ConfigParseContext<'_>) -> ConfigResult<Self> {
            let values = Vec::<i32>::from_config(property, ctx)?;
            if values.is_empty() {
                return Err(ConfigError::from_data_conversion_error(
                    ctx.key(),
                    DataConversionError::missing(DataType::String, DataType::Int32),
                ));
            }
            Ok(Self(values))
        }
    }

    fn assert_candidate_contract(reader: &impl ConfigReader) {
        assert_eq!(
            reader.get_any::<NonEmptyInts>(["empty", "fallback"]).unwrap(),
            NonEmptyInts(vec![8])
        );
        assert_eq!(
            reader.get_optional_any::<NonEmptyInts>(["empty", "fallback"]).unwrap(),
            Some(NonEmptyInts(vec![8]))
        );
        assert_eq!(
            reader
                .get_any_interpolated::<NonEmptyInts>(["empty", "fallback"])
                .unwrap(),
            NonEmptyInts(vec![8])
        );
        assert_eq!(
            reader
                .get_optional_any_interpolated::<NonEmptyInts>(["empty", "fallback"])
                .unwrap(),
            Some(NonEmptyInts(vec![8]))
        );
        assert_eq!(
            reader.get_optional_any::<NonEmptyInts>(["empty", "absent"]).unwrap(),
            None
        );
        assert_eq!(
            reader
                .get_optional_any_interpolated::<NonEmptyInts>(["empty", "absent"])
                .unwrap(),
            None
        );
        assert_eq!(
            reader
                .get_any_or::<NonEmptyInts>(["empty", "absent"], NonEmptyInts(vec![9]))
                .unwrap(),
            NonEmptyInts(vec![9])
        );
        assert_eq!(
            reader
                .get_any_interpolated_or::<NonEmptyInts>(["empty", "absent"], NonEmptyInts(vec![9]))
                .unwrap(),
            NonEmptyInts(vec![9])
        );
        assert!(matches!(
            reader.get_any::<NonEmptyInts>(["empty", "absent"]),
            Err(ConfigError::PropertyCandidatesNotFound { .. })
        ));
        assert!(matches!(
            reader.get_any_interpolated::<NonEmptyInts>(["empty", "absent"]),
            Err(ConfigError::PropertyCandidatesNotFound { .. })
        ));
    }

    let mut config = Config::new();
    config.set("empty", Vec::<i32>::new()).unwrap();
    config.set("fallback", vec![8_i32]).unwrap();
    config.set("service.empty", Vec::<i32>::new()).unwrap();
    config.set("service.fallback", vec![8_i32]).unwrap();

    assert_candidate_contract(&config);
    assert_candidate_contract(&config.section("service").unwrap());
}

#[test]
fn test_known_keys_are_relative_and_report_root_paths() {
    let mut config = Config::new();
    config.set("server.port", 8080_u16).unwrap();
    config.set("server.proxy.host", "local").unwrap();
    config.set("server.proxy2", true).unwrap();
    config.set("unrelated", true).unwrap();
    let section = config.section("server").unwrap();
    let error = section.ensure_known_keys(&["port"], &["proxy"]).unwrap_err();
    assert_eq!(
        error.unknown_property_paths(),
        Some(["server.proxy2".to_owned()].as_slice())
    );
    section.ensure_known_keys(&["port", "proxy2"], &["proxy"]).unwrap();
}

#[test]
fn test_known_keys_validate_declarations_before_scanning_and_check_names_only() {
    let mut config = Config::new();
    config.set("broken.value", "not-an-integer").unwrap();
    let section = config.section("broken").unwrap();

    assert!(matches!(
        section.ensure_known_keys(&["value"], &["valid", ""]),
        Err(ConfigError::InvalidKey { .. })
    ));
    assert!(matches!(
        section.ensure_known_keys(&["a..b"], &[]),
        Err(ConfigError::InvalidKey { .. })
    ));
    section.ensure_known_keys(&["value"], &[]).unwrap();
}

#[test]
fn test_known_keys_cover_root_nested_and_empty_readers() {
    let mut config = Config::new();
    config.set("a.b.value", "raw").unwrap();
    config.set("a.scalar", "raw").unwrap();
    let nested = config.section("a").unwrap().section("b").unwrap();
    nested.ensure_known_keys(&["value", "value"], &[]).unwrap();

    let error = config.section("a").unwrap().ensure_known_keys(&[], &["b"]).unwrap_err();
    assert_eq!(error.unknown_property_paths(), Some(["a.scalar".to_owned()].as_slice()));
    assert!(config.section("missing").unwrap().ensure_known_keys(&[], &[]).is_ok());
}

#[test]
fn test_known_keys_empty_declarations_reject_visible_keys_in_sorted_order() {
    let mut config = Config::new();
    config.set("zeta", true).unwrap();
    config.set("alpha", true).unwrap();
    let error = config.ensure_known_keys(&[], &[]).unwrap_err();
    assert_eq!(
        error.unknown_property_paths(),
        Some(["alpha".to_owned(), "zeta".to_owned()].as_slice())
    );
    config.ensure_known_keys(&["zeta", "alpha", "alpha"], &[]).unwrap();
}
