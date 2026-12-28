# qubit-config

[![Rust CI](https://github.com/qubit-ltd/rs-config/actions/workflows/ci.yml/badge.svg)](https://github.com/qubit-ltd/rs-config/actions/workflows/ci.yml)
[![Coverage](https://img.shields.io/endpoint?url=https://qubit-ltd.github.io/rs-config/coverage-badge.json)](https://qubit-ltd.github.io/rs-config/coverage/)
[![Crates.io](https://img.shields.io/crates/v/qubit-config.svg?color=blue)](https://crates.io/crates/qubit-config)
[![Rust](https://img.shields.io/badge/rust-1.100.1+-blue.svg?logo=rust)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/license-Apache%202.0-blue.svg)](LICENSE)
[![中文文档](https://img.shields.io/badge/文档-中文版-blue.svg)](README.zh_CN.md)

`qubit-config` is a type-safe configuration library for Rust applications that need to combine defaults, files, and environment variables without scattering string parsing throughout the application. It keeps configuration reads generic and explicit, while preserving source-layer, conversion, interpolation, and error context.

## Installation

```toml
[dependencies]
qubit-config = "^0.17"
```

The default feature set is empty, so the core API does not enable optional file formats or rich value types. Enable only what the application needs, or use `full` for the complete optional surface:

```toml
qubit-config = { version = "^0.17", features = ["toml", "env-file"] }
```

Or use the complete optional surface:

```toml
qubit-config = { version = "^0.17", features = ["full"] }
```

| Feature | Adds |
| --- | --- |
| `bigdecimal` | `BigDecimal` values and conversion support |
| `time` | time date/time values and conversion support |
| `num-bigint` | `BigInt` values and conversion support |
| `url` | URL values and conversion support |
| `env-file` | `.env` loading through `EnvFileConfigSource` and `Config::from_env_file` |
| `toml` | TOML loading through `TomlConfigSource` and `Config::from_toml_file` |
| `yaml` | YAML loading through `YamlConfigSource` and `Config::from_yaml_file` |
| `rich-types` | `bigdecimal`, `time`, `num-bigint`, and `url` |
| `formats` | `env-file`, `toml`, and `yaml` |
| `full` | `rich-types` and `formats` |

## Quick Start

The core workflow is a mutable `Config` with typed reads. The same generic API can read primitive values, collections, and types supported by `FromConfig`.

<!-- example: config_quickstart -->
```rust
//! Shows basic configuration writes and typed reads with a default value.

use qubit_config::Config;

/// Reads required server fields and supplies a fallback timeout.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config::new();
    config.set("server.host", "localhost")?;
    config.set("server.port", 8080)?;
    config.set("server.debug", true)?;

    let host: String = config.get("server.host")?;
    let port: u16 = config.get("server.port")?;
    let timeout: u64 = config.get_or("server.timeout", 30)?;

    assert_eq!(host, "localhost");
    assert_eq!(port, 8080);
    assert_eq!(timeout, 30);
    Ok(())
}
```

## A Real Configuration Scenario

An application can load a checked-in baseline and then apply a higher-priority environment layer. Sources are added in order; a later source overrides an earlier value for the same key unless the existing property is final.

<!-- example: config_sources -->
```rust
//! Demonstrates merging property and environment configuration sources.

use qubit_config::Config;
use qubit_config::ConfigReader;
use qubit_config::source::CompositeConfigSource;
use qubit_config::source::EnvConfigSource;
use qubit_config::source::PropertiesConfigSource;

/// Loads and prints a server endpoint from layered configuration sources.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (host, port) = load_server_config()?;
    println!("server listening at {host}:{port}");
    Ok(())
}

/// Merges property defaults with environment overrides and reads server fields.
fn load_server_config() -> Result<(String, u16), Box<dyn std::error::Error>> {
    let mut sources = CompositeConfigSource::new();
    sources.add(PropertiesConfigSource::from_content(
        "server.host=localhost\nserver.port=8080\n",
    ));
    sources.add(EnvConfigSource::from_prefix("APP_"));

    let mut config = Config::new();
    config.merge_properties_from_source(&sources)?;
    let server = config.section("server")?;

    Ok((server.get("host")?, server.get("port")?))
}
```

With `APP_SERVER__HOST` and `APP_SERVER__PORT` set, the environment layer supplies the final values after prefix removal, lowercasing, and double-underscore-to-dot conversion. A single underscore remains part of a key segment. If normalization makes distinct environment names map to one key, loading returns `ConfigError::KeyConflict` and reports the conflicting names in lexicographic order; it never selects a winner based on process-environment iteration order. The same composition pattern can use `TomlConfigSource`, `YamlConfigSource`, or `EnvFileConfigSource` when their features are enabled.

For stable source diagnostics, the properties, TOML, YAML, `.env`, and
composite source builders accept an optional `label`. `EnvConfigSource` keeps
its fixed `process environment` identifier. Labels are diagnostic metadata
only, must not contain secrets, and do not change source order or Wire V1. See
the [user guide](doc/user_guide.md#load-and-merge-sources) for nested budget
attribution and resetting to the default label.

Source parse errors expose reliable physical coordinates through
`ConfigError::source_location()`; locations may be absent when a parser cannot
provide them safely. See [Errors and Diagnostics](doc/user_guide.md#errors-and-diagnostics)
in the [user guide](doc/user_guide.md) and the [design notes](doc/design.md#source-pipeline)
for coordinate semantics and migration details.

## Structured Reads and Custom Policies

Use `Config::deserialize` when a subtree maps naturally to a Serde type:

<!-- example: config_structured -->
```rust
//! Demonstrates bounded structured reads and unknown-field policy choices.

use qubit_config::Config;
use qubit_config::ConfigDeserializeOptions;
use qubit_config::ConfigError;
use qubit_config::ReadPolicy;
use qubit_config::UnknownFieldPolicy;
use qubit_datatype::ConversionLimits;
use qubit_datatype::ConversionOperationLimits;
use serde::Deserialize;

/// Fields selected from the database section in this structured-read example.
#[derive(Debug, Deserialize, PartialEq)]
struct Database {
    /// Database host name.
    host: String,
    /// Database service port.
    port: u16,
}

/// Compares strict and lenient reads under a conversion input budget.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let operation = ConversionOperationLimits::builder().max_input_bytes(128).build();
    let conversion = ConversionLimits::builder().operation_limits(operation).build();
    let policy = ReadPolicy::builder().conversion_limits(conversion).build();
    let mut config = Config::builder().default_read_policy(policy).build();
    config.set("db.host", "localhost")?;
    config.set("db.port", "5432")?;
    config.set("db.pool_size", 16)?;

    let error = config
        .deserialize::<Database>("db")
        .expect_err("strict reads reject unknown fields");
    assert!(matches!(error, ConfigError::UnknownProperties { .. }));

    let database = config.deserialize_with::<Database>(
        "db",
        ConfigDeserializeOptions {
            unknown_fields: UnknownFieldPolicy::Ignore,
            ..Default::default()
        },
    )?;
    assert_eq!(
        database,
        Database {
            host: "localhost".to_owned(),
            port: 5432,
        },
    );
    Ok(())
}
```

One `ConfigSerdeExt::deserialize::<T>` call constructs one
`ConversionSession` and threads it through every field, nested map, sequence,
enum, and variant in that materialization. The operation limits above therefore
accumulate across both fields. Separate ordinary `get` calls create fresh
sessions and do not share consumption. A failed field conversion keeps charges
accepted earlier in the same materialization; the rejected charge itself is
atomic.

Structured reads reject fields exposed when the source deserializer receives an
ignored-value request and report their root-relative paths through
`ConfigError::UnknownProperties`. Some `flatten`, untagged-enum, and custom
`Deserialize` implementations buffer or consume keys without issuing such a
request. For a closed schema,
use `#[serde(deny_unknown_fields)]` on ordinary struct targets (including each
untagged payload struct); this produces a sanitized Serde deserialization error.
Serde does not allow combining `deny_unknown_fields` with `flatten`, so replace
that shape with a closed nested struct or validate keys against the application
schema before deserializing. Choose `UnknownFieldPolicy::Ignore` only for
intentionally open sections. `deserialize(prefix)` uses default options: no
interpolation and unknown fields rejected. `deserialize_with(prefix, options)`
also accepts `interpolate: true`; these are the only two structured-read methods.
An empty prefix selects the complete visible scope.

Complete selected input, including ignored fields, is admitted before the
target visitor runs. Interpolation checks both the original and expanded input
with independent admission budgets. Leaf conversions then share one separate
`ConversionSession`. Native values and collections stay borrowed internally;
the result is still `DeserializeOwned`.

Add the direct Serde dependencies when using structured or JSON examples:

```toml
serde = { version = "^1.0", features = ["derive"] }
serde_json = "^1.0"
```

For direct customization of conversion options, depend on the owning `qubit-datatype` crate:

```toml
qubit-datatype = { version = "0.16", default-features = false, features = ["converter"] }
```

## Why This Project Exists

Configuration often arrives as strings, but application code needs typed values, defaults, lists, nested sections, and useful failure context. `qubit-config` keeps those concerns in one library:

- Sources produce independent configuration layers that can be inspected or merged transactionally.
- `ConfigReader` provides typed, optional, defaulted, multi-key, list, and strict reads for both `Config` and `ConfigSection`.
- Conversion rules are explicit through `ReadPolicy`; `read_with` applies a temporary borrowed policy.
- Interpolation is opt-in through ordinary `*_interpolated` reads or structured-read options. Environment fallback requires `InterpolationSources::ConfigThenEnv` explicitly.
- `ConfigError::kind()`, `path()`, `source_id()`, and `candidate_paths()` expose stable diagnostic context without requiring exhaustive matching on error variants.
- `ConfigReader::ensure_known_keys` provides opt-in schema validation, and `usize` is a checked typed-read target with platform-range errors.
- Bounded wire decoding reports safe JSON Pointer paths, distinct from dotted configuration paths.

## What It Provides—and What It Does Not

The stable core is `Config`, `ConfigReader`, `ConfigSection`, `ReadPolicy`,
and `ConfigSerdeExt`. Source adapters, persistence and wire decoding, and
low-level `Property` operations are separate layers for applications that need
those capabilities. The library provides generic type conversion, multi-value
properties, strict relative sections, source composition, optional TOML/YAML/
`.env` loaders, JSON persistence decoding, and redacted `Debug` output.
Persistence uses independent `JsonDecodeLimits`/`JsonDecodeSession` and
`JsonEncodeLimits`/`JsonEncodeSession` profiles, so input admission and output
limits cannot consume the wrong directional byte resource.
Ordinary `Deserialize` for `Config` applies the default decoded structure,
payload, property-count, and property-key limits. Because a general Serde
deserializer does not expose original bytes or lexical JSON tokens, untrusted
JSON must use `Config::decode_json_slice` for raw-input admission as well.
Known-key validation remains explicit, and `usize` is a read target rather than a stored value type. Wire representation failures use `ConfigWireDecodeError::Representation`; unclassified nested failures use `InvalidValue`.
Business representation failures previously reported as `Json(Data)` now use
`Representation`, while syntax and budget failures keep their categories.
Ordinary Serde decoding reads native Float32/Float64 wire fields through their
schema roles, including when `serde_json/arbitrary_precision` is unified.
Arbitrary JSON-domain numbers still follow generic Serde event behavior; use
the dedicated JSON helpers when their JSON number semantics must be preserved.

Built-in sources use the controlled loading context and apply local and aggregate resource limits.
Custom sources must report external work before doing it, since the framework cannot infer it from
the finished layer. Composite loading also enforces a fixed maximum of 256 active child-source
edges (root depth zero), independent of `max_sources`; `SourceLimits::unbounded()` cannot disable
this executor guard. Remove redundant wrappers from deeper compositions while retaining
required local budget groups, source order, merge boundaries, and final checks. A retained
group keeps its local budget; fully flattening moves its leaves under the outer budget. This
protects built-in composite dispatch only;
custom recursion remains the custom source's responsibility. TOML and YAML apply parser admission checks before AST construction; YAML
rejects anchor and alias tokens. `.env` loading preserves variable placeholders literally, final
properties cannot be overridden, and library-managed loading calls `load_into`. Source limits do
not promise a strict RSS or CPU ceiling. Nested scopes keep local limits and accumulate charges in
every ancestor; splitting sources cannot reset an outer budget. Simplify deep
trees only when the resulting layout preserves source order, necessary local
budget groups, merge boundaries, and final checks. Retaining a group keeps its
local budget; fully flattening moves its leaves under the outer budget. For
example, two 3-byte leaves fail under a local 3-byte group budget but pass under
a 6-byte outer budget after flattening. A later child parse error can
surface before a conflict with a final property in the caller's target because the composite loads
before the public merge. See the [source loading guide](doc/user_guide.md#load-and-merge-sources),
[source limit guide](doc/user_guide.md#configure-source-limits), and [design details](doc/design.md#source-pipeline).

It does not silently interpolate values during ordinary reads, expand process-environment placeholders while loading `.env` files, use defaults to hide a present but invalid value, permit third-party `ConfigReader` implementations, or support `dyn ConfigReader`: the trait is sealed and its generic methods make it non-object-safe. Detailed path rules, source failure behavior, structured deserialization, custom conversion, and troubleshooting are covered in the user guide; current component boundaries and compatibility commitments are recorded in the design document.

## Learn More

`Config` still implements `serde::Serialize` and provides `encode_json_vec()`
for configuration persistence. Those encode the configuration envelope;
`deserialize` reads a business type from configuration. This release does not
add a reverse business-struct-to-configuration serializer. Wire V1 is unchanged.

- [English user guide](doc/user_guide.md)
- [Migrating from qubit-config 0.15 to 0.17](doc/user_guide.md#migrating-from-qubit-config-015-to-017)
- [从 qubit-config 0.15 升级到 0.17](doc/user_guide.zh_CN.md#从-qubit-config-015-升级到-017)
- [Migrating from qubit-config 0.14](doc/user_guide.md#migrating-from-qubit-config-014)
- [Custom target types](doc/user_guide.md#custom-target-types)
- [中文用户手册](doc/user_guide.zh_CN.md)
- [从 qubit-config 0.14 迁移](doc/user_guide.zh_CN.md#从-qubit-config-014-迁移)
- [自定义目标类型](doc/user_guide.zh_CN.md#custom-target-types)
- [English design document](doc/design.md)
- [中文设计说明](doc/design.zh_CN.md)
- [API documentation on docs.rs](https://docs.rs/qubit-config)
- [中文 README](README.zh_CN.md)
- [Repository](https://github.com/qubit-ltd/rs-config)

## Testing

The generated `.infra/bootstrap.sh`, `.infra/bin/prepare-local-path-dependencies.sh`,
`update-infra.sh`, and `.infra/bootstrap-source.json` come from the `assets/project-bootstrap`
package in `rs-infra-tools`; the snapshot records its exact source revision,
package digest, shared configuration digests, managed-file digests, and
executable bits. Cargo metadata declares the `../rs-value` repository and
`dev-starfish` branch in
`[workspace.metadata.rs-infra.path-dependencies."../rs-value"]` in
`Cargo.toml`. The generated `.infra/bin/prepare-local-path-dependencies.sh`
wrapper delegates through `.infra/bootstrap.sh` to the shared
`.infra/lib/prepare-local-path-dependencies.sh` helper in the selected
`rs-infra-tools` source. The helper scans Cargo manifests and uses workspace
metadata to prepare or validate the sibling checkout.

Normal infrastructure commands need no source overrides. Bootstrap resolves
the current `rs-infra-tools` `main` revision and uses its cached checkout and
manager binary. The manager also resolves each infrastructure tool
repository's current `main`, so a complete reproducible validation records
and fixes the actual source revisions used for every tool and helper. For a
fixed validation run, inject the matching source checkout and manager
executable together:

```bash
RS_INFRA_SHARED_ROOT=/path/to/rs-infra-tools \
RS_INFRA_TOOLS_BIN=/path/to/rs-infra-tools/target/release/rs-infra-tools \
  ./.infra/bin/prepare-local-path-dependencies.sh
```

Use the same two variables with `./.infra/bin/ci-check.sh` and
`./scripts/check-project-coverage.sh` when they must use that fixed manager.
The historical T1 acceptance record used the manager built from
`rs-infra-tools` revision `d0eb06071356d921e7ceca1148779ab25467221e` and the
shared helper from that same checkout. It describes that earlier run only and
does not establish the current candidate's result. Use a manager built and verified from
the registered worktree for the source revision under review. Do not rely on
executables with unknown or stale origins, or ones previously affected by a
substitute compiler or wrapper.

The workflow's consumer checks can also be run from the repository root:

```bash
cargo test --locked --manifest-path tests/fixtures/standard_json/Cargo.toml
cargo test --locked --manifest-path tests/fixtures/arbitrary_precision/Cargo.toml
cargo run --locked --manifest-path tests/fixtures/doc_consumer/Cargo.toml
cargo run --locked --features time --example config_time_migration
python3 -B scripts/check-package-resources.py
```

### Recovering from an existing local checkout

The candidate's `Cargo.toml` declares the `../rs-value` repository and
`dev-starfish` branch. For the isolated layout, this path resolves to the
sibling `rs-value` checkout. Infrastructure tooling is resolved by bootstrap
as described above. For a missing checkout, the helper clones the configured
branch. An existing checkout must have the expected GitHub origin and a commit
contained in `origin/dev-starfish`, with branch consistency validated by the
helper. This is branch-based preparation, not a fixed-SHA lock. Record the
actual checkout commit used for each validation. GitHub origins may use HTTPS
(`https://github.com/qubit-ltd/<repository>.git`), SCP SSH
(`git@github.com:qubit-ltd/<repository>.git`), or SSH URI
(`ssh://git@github.com/qubit-ltd/<repository>.git`) forms.

If an existing local checkout does not meet those requirements, first create
an isolated rs-config checkout. Place a clean `rs-value` checkout at the
configured sibling path, or leave it missing for the prepare helper to clone
the configured branch. For this layout the positions are:

```text
<isolation-root>/rust-common/{rs-config,rs-value}
<isolation-root>/rust-infra-tools (optional source for fixed validation)
```

The prepare helper validates an existing checkout against the configured
branch and repository. From the isolated rs-config root, prepare the dependency
and run later CI, coverage, and alignment commands:

```bash
# Set this to the directory containing rust-common/ and rust-infra/.
ISOLATION_ROOT=/path/to/isolated-root
cd "$ISOLATION_ROOT/rust-common/rs-config"
./.infra/bin/prepare-local-path-dependencies.sh
```

The normal local commands below continue to run from that rs-config root.

```bash
# Run tests with the default feature set
cargo test

# Run tests with all declared features
cargo test --all-features

# Project CI checks
./.infra/bin/ci-check.sh

# Generate shared coverage output and enforce this crate's per-file thresholds
./scripts/check-project-coverage.sh
```

## License

Copyright (c) 2025 - 2026. Haixing Hu. All rights reserved.

Licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE) for the
full license text.

## Contributing

Contributions are welcome. Please follow the Rust API guidelines, keep public
API documentation and tests current, and run `./.infra/bin/align-ci.sh` to format code and
`./.infra/bin/ci-check.sh` to satisfy CI requirements before submitting a pull request.
Before running either local infrastructure command, prepare dependencies from
the repository root with `./.infra/bin/prepare-local-path-dependencies.sh` as
described above.

## Author

**Haixing Hu** - *Qubit Co. Ltd.*

Repository: [https://github.com/qubit-ltd/rs-config](https://github.com/qubit-ltd/rs-config)
