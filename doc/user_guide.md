# qubit-config User Guide

[简体中文](user_guide.zh_CN.md) | English

This guide describes `qubit-config` 0.18. It is for Rust application developers who need to load configuration from more than one place, read it as typed values, and diagnose invalid input without coupling application code to a particular file format.

## Migrating from qubit-config 0.15 to 0.18

This is the direct upgrade path for applications already using 0.15. Keep the 0.14 migration below as a separate, older path; its API removals do not describe the 0.15 to 0.18 change.

### Update dependencies

Change the application dependency to `qubit-config = "^0.18"`. The 0.18 manifest requires `qubit-value` `^0.15` and `qubit-datatype` `^0.16`. Check the resolved graph before passing public config or value types between libraries:

```sh
cargo tree -d
cargo tree -i qubit-config@0.15
cargo tree -i qubit-config@0.18
```

The six direct downstream projects that need their `qubit-config` constraint aligned to `^0.18` and their sibling path checked are: `rs-ioc` (optional normal dependency), `rs-http` (normal dependency), `rs-web` (optional normal dependency), `rs-websocket` (optional normal dependency), `rs-mime` (normal dependency), and `rs-magika` (development dependency). This identifies the local source projects affected by the version change; it does not describe each project's published release status. Align an application with the versions it actually resolves; `^0.15` does not select 0.18, and types from two crate versions cannot cross their version boundary.

For source development, keep `rs-config` and `rs-value` side by side so `rs-config/Cargo.toml` resolves `../rs-value`. The public `ConversionPolicy` used with `ReadPolicy` comes from the registry package `qubit-datatype` `^0.16`, with default features disabled and the `converter` feature enabled. Keep `qubit-config` on its source path while using that registry dependency. The earlier three-sibling setup (`rs-config`, `rs-value`, and `rs-datatype` at revisions `125e9f13371e995f5bc79e32f21764f3b68ccbb8`, `8969c5d1f44597929ae1564ac29afeb2163ff447`, and `d536eca31db43939bde8ce0ec3503fcb5daa237f`) is historical; do not use it for this integration.

### Replace Chrono types with `time`

The old `chrono` feature is replaced by `time`. Enable `time` on `qubit-config` and use its native value types:

| Chrono type | `time` type |
| --- | --- |
| `chrono::NaiveDate` | `time::Date` |
| `chrono::NaiveTime` | `time::Time` |
| `chrono::NaiveDateTime` | `time::PrimitiveDateTime` |
| `chrono::DateTime<chrono::Utc>` | `time::UtcDateTime` |

<!-- consumer-dependencies: time_migration -->
```toml
[dependencies]
qubit-config = { version = "^0.18", features = ["time"] }
serde = { version = "^1.0", features = ["derive"] }
time = { version = "^0.3", features = ["serde", "parsing", "formatting", "macros"] }
```

The `time` feature enables config conversion support. The application declares `serde` directly for `derive`, and `time` directly because it names these types and their parsing APIs. The example below is one complete consumer: it reads native values with `ConfigReader`, adapts temporal strings for a derived business struct, and checks invalid input through both paths.

<!-- example: config_time_migration -->
```rust
use qubit_config::Config;
use serde::Deserialize;
use time::Date;
use time::PrimitiveDateTime;
use time::Time;
use time::UtcDateTime;

mod temporal_text {
    use serde::Deserialize;
    use serde::Deserializer;
    use serde::de::Error;
    use time::Date;
    use time::PrimitiveDateTime;
    use time::Time;
    use time::UtcDateTime;

    pub fn date<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Date, D::Error> {
        Date::parse(
            &String::deserialize(deserializer)?,
            &time::format_description::well_known::Iso8601::DEFAULT,
        )
        .map_err(D::Error::custom)
    }

    pub fn time<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Time, D::Error> {
        Time::parse(
            &String::deserialize(deserializer)?,
            &time::format_description::well_known::Iso8601::DEFAULT,
        )
        .map_err(D::Error::custom)
    }

    pub fn datetime<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PrimitiveDateTime, D::Error> {
        PrimitiveDateTime::parse(
            &String::deserialize(deserializer)?,
            &time::format_description::well_known::Iso8601::DEFAULT,
        )
        .map_err(D::Error::custom)
    }

    pub fn instant<'de, D: Deserializer<'de>>(deserializer: D) -> Result<UtcDateTime, D::Error> {
        UtcDateTime::parse(
            &String::deserialize(deserializer)?,
            &time::format_description::well_known::Rfc3339,
        )
        .map_err(D::Error::custom)
    }
}

#[derive(Deserialize)]
struct Schedule {
    #[serde(deserialize_with = "temporal_text::date")]
    date: Date,
    #[serde(deserialize_with = "temporal_text::time")]
    time: Time,
    #[serde(deserialize_with = "temporal_text::datetime")]
    starts_at: PrimitiveDateTime,
    #[serde(deserialize_with = "temporal_text::instant")]
    published_at: UtcDateTime,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config::new();
    config.set("schedule.date", "2026-04-09")?;
    config.set("schedule.time", "12:34:56")?;
    config.set("schedule.starts_at", "2026-04-09T12:34:56")?;
    config.set("schedule.published_at", "2026-04-09T12:34:56Z")?;

    let date: Date = config.get("schedule.date")?;
    let time: Time = config.get("schedule.time")?;
    let starts_at: PrimitiveDateTime = config.get("schedule.starts_at")?;
    let published_at: UtcDateTime = config.get("schedule.published_at")?;
    assert_eq!((date.year(), date.month() as u8, date.day()), (2026, 4, 9));
    assert_eq!((time.hour(), time.minute(), time.second()), (12, 34, 56));
    assert_eq!(starts_at.date(), date);
    assert_eq!(starts_at.time(), time);
    assert_eq!(published_at.date(), date);
    assert_eq!(published_at.time(), time);

    let schedule: Schedule = config.deserialize("schedule")?;
    assert_eq!(schedule.date, date);
    assert_eq!(schedule.time, time);
    assert_eq!(schedule.starts_at, starts_at);
    assert_eq!(schedule.published_at, published_at);

    config.set("schedule.date", "not-a-date")?;
    assert!(config.get::<Date>("schedule.date").is_err());
    assert!(config.deserialize::<Schedule>("schedule").is_err());
    Ok(())
}
```

The assertions check the calendar date, clock time, local date-time, and UTC instant after both reads. Replacing the date with invalid text makes the native getter and structured deserialization return errors.

### Preserve and migrate stored Wire data

Wire V1 keeps its schema and historical canonical fractional-second widths. The decoder also accepts the valid shorter spellings written by the transition encoder and normalizes them when re-encoding. Malformed temporal text remains an error.

Some old Chrono values may be outside the range or precision representable by `time`, including leap-second values. Before upgrading the reader that owns persisted legacy data, use the old application/library version to decode it and convert it according to the domain rule (for example, reject the record, preserve a textual audit value, or apply an explicitly approved rounding policy). Do not silently clamp or normalize such values. Then write the converted value with the new version and verify it can be read back.

## Migrating from qubit-config 0.14

Update single-key arguments to values implementing `AsRef<str>` (usually `&str` or `String`). Replace the removed `ConfigName` type with the string key itself; keep `ConfigNames` for APIs that search multiple candidate keys. Replace `IntoConfigDefault` with `qubit_value::IntoValueDefault`. The old trait is no longer re-exported by this crate. If application code names the replacement trait explicitly, add a direct `qubit-value` dependency compatible with the crate's `^0.15` requirement. This older migration path is independent of the Chrono-to-`time` changes described above.

Check the dependency graph before passing config types across crate boundaries:

```sh
cargo tree -d
cargo tree -i qubit-config@0.14
cargo tree -i qubit-config@0.18
```

## Purpose and Audience

Use this guide when an application has a configuration lifecycle such as:

1. load a checked-in or generated baseline;
2. apply deployment-specific values from a file or process environment;
3. read the resulting values inside application components; and
4. report missing, malformed, conflicting, or oversized input with useful paths.

The guide covers the public `qubit_config` API. It does not describe private modules or promise behavior that is not stated by the public API and tests.

## Conceptual Model

`qubit-config` separates storage, reading, conversion, and loading:

| Concept | Role |
| --- | --- |
| `Config` | Owns configuration properties, mutation methods, source merging, serialization, and the root reader scope. |
| `Property` | Stores one canonical key, its scalar-or-collection value container, optional description, and final flag. |
| `ValueContainer` | Preserves whether a source supplied a scalar or an explicit collection; collection elements are converted individually. |
| `ConfigReader` | Sealed read-only interface implemented by `Config` and `ConfigSection`; provides typed, optional, defaulted, multi-key, list, and strict reads. |
| `ConfigSection` | Borrowed reader view with strictly relative keys below a dotted path. |
| `ReadPolicy` | Controls string, boolean, collection, numeric, duration, and interpolation behavior for reads. |
| `ConfigSource` | Produces an independent `Config` layer that can be inspected or merged into a target configuration. |
| `CompositeConfigSource` | Loads several sources in insertion order; later layers override earlier layers for the same key unless a property is final. |

There are two different kinds of conversion to keep separate:

- `ConfigReader` methods such as `get::<T>` convert one stored property to a target type through `FromConfig`.
- `ConfigSerdeExt` and `Config::deserialize` project one exact property or subtree into a Serde-owned type.

The root `Config` and a section share the same read methods, but their key scopes differ. A section created at `server` resolves `host` to `server.host`; it does not expose the exact scalar property `server` as a child.

### Public API layers

The intended stable core is `Config`, `ConfigReader`, `ConfigSection`,
`ReadPolicy`, and `ConfigSerdeExt`. These types cover configuration ownership,
typed reads, scoped views, conversion policy, and structured deserialization.

Source adapters such as `PropertiesConfigSource`, `EnvConfigSource`,
`TomlConfigSource`, and `YamlConfigSource` form a separate loading layer and
can be enabled or selected according to the application's input formats.
Persistence and wire decoding, together with low-level `Property` operations,
are peripheral APIs for applications that need those specific capabilities.
The crate does not imply a reload framework, asynchronous source API,
object-safe reader, or schema DSL as part of the stable core.

## Scenario: Baseline Plus Deployment Overrides

Suppose a service has a local baseline:

```properties
server.host=localhost
server.port=8080
server.timeout=30
```

The deployment may set `APP_SERVER__HOST` and `APP_SERVER__PORT`. The success criteria are:

- local values remain available when no override exists;
- environment values override only matching keys;
- the application reads `server` through a relative section;
- a malformed value returns an error instead of silently selecting a default.

The following uses an in-memory `.properties` layer so the example is deterministic, then adds the process environment layer. `EnvConfigSource::from_prefix` selects `APP_`, strips it, lowercases the remainder, and converts double underscores to dots while preserving single underscores.

```rust
use qubit_config::{Config, ConfigReader};
use qubit_config::source::{
    CompositeConfigSource, EnvConfigSource, PropertiesConfigSource,
};

fn load_server() -> Result<(String, u16, u64), Box<dyn std::error::Error>> {
    let mut sources = CompositeConfigSource::new();
    sources.add(PropertiesConfigSource::from_content(
        "server.host=localhost\nserver.port=8080\nserver.timeout=30\n",
    ));
    sources.add(EnvConfigSource::from_prefix("APP_"));

    let mut config = Config::new();
    config.merge_properties_from_source(&sources)?;
    let server = config.section("server")?;

    Ok((
        server.get("host")?,
        server.get("port")?,
        server.get_or("timeout", 30)?,
    ))
}
```

Run the application with `APP_SERVER__PORT=9090` to observe the environment override. Keys that exist only in the properties layer remain visible. If `APP_SERVER__PORT=not-a-number`, `server.get::<u16>("port")` returns a conversion error; `get_or` does not hide an invalid present value.

## Installation and Minimal Configuration

The crate requires Rust `1.94` or newer and uses edition `2024`.

```toml
[dependencies]
qubit-config = { version = "^0.18" }
```

<!-- consumer-dependencies: diagnostics -->
```toml
[dependencies]
qubit-config = { version = "^0.18", path = "../rs-config" }
qubit-datatype = { version = "^0.16", default-features = false, features = ["converter"] }
```

The diagnostics example uses `qubit-datatype` directly. Keep its registry version compatible with `qubit-config` and declare every crate used by application code:

The default feature set is empty. Add optional capabilities explicitly:

```toml
# TOML and .env sources
qubit-config = { version = "^0.18", features = ["toml", "env-file"] }
```

```toml
# time and URL values
qubit-config = { version = "^0.18", features = ["time", "url"] }
```

```toml
# All optional value types and format sources
qubit-config = { version = "^0.18", features = ["full"] }
```

The atomic optional features are `bigdecimal`, `time`, `num-bigint`, `url`, `env-file`, `toml`, and `yaml`. `rich-types` groups the four rich-value features; `formats` groups the three format features; `full` enables both groups.

The structured deserialization and JSON persistence examples also require direct Serde dependencies:

```toml
serde = { version = "^1.0", features = ["derive"] }
serde_json = "^1.0"
```

For a small in-memory configuration, the minimum setup is:

<!-- example: config_guide_quickstart -->
```rust
//! Shows the smallest Config write and typed-read workflow.

use qubit_config::Config;

/// Writes a server port and reads it back as an unsigned integer.
fn main() -> Result<(), qubit_config::ConfigError> {
    let mut config = Config::new();
    config.set("server.port", 8080)?;
    let port: u16 = config.get("server.port")?;
    assert_eq!(port, 8080);
    Ok(())
}
```

## Core Workflow

### Write and read values

Keys are canonical non-empty dotted names. `server` and `server.port` are valid. `.server`, `server.`, and `server..port` are rejected without trimming or normalization.

```rust
use qubit_config::{Config, ConfigError};

fn main() -> Result<(), ConfigError> {
    let mut config = Config::new();
    config.set("worker.threads", 4u16)?;
    config.set("worker.labels", ["api", "critical"])?;

    let threads: u16 = config.get("worker.threads")?;
    let labels: Vec<String> = config.get_list("worker.labels")?;
    let missing: u16 = config.get_or("worker.timeout", 30)?;

    assert_eq!(threads, 4);
    assert_eq!(labels, ["api", "critical"]);
    assert_eq!(missing, 30);

    config.set("worker.invalid", "abc")?;
    let error = config.get_or::<u16>("worker.invalid", 30).unwrap_err();
    assert_eq!(error.kind(), qubit_config::ConfigErrorKind::Conversion);
    assert!(matches!(error, ConfigError::ConversionError { .. }));
    Ok(())
}
```

The important missing-value rules are:

- a missing key is handled by `get_optional`, `get_or`, and their multi-key variants;
- an unset property or a scalar blank string can be effectively missing under the active `ReadPolicy`;
- an explicit empty collection is present, so `get_optional_list` returns `Some(Vec::new())`;
- an ordinary conversion failure or a non-defaultable collection-item missing
  error returns immediately.

A custom `FromConfig` may report a `ValueMissing` that is defaultable for
conversion. Optional reads treat it as missing, defaulted reads use the
fallback, and multi-candidate reads continue to the next key. A required
single-key read returns the original error. Non-defaultable collection-element
missing errors, ordinary conversion failures, and interpolation failures stop
immediately; none are hidden by a default or fallback key. For interpolated
scalar strings, the reader expands the text before applying the blank-string
policy, so text that expands to whitespace can be treated as missing. Built-in
collection conversions expand string elements one at a time. An empty `Vec<T>`
is a successful value, while an empty collection read as a built-in scalar is a
conversion error. A failed collection element is a hard error. A custom
`FromConfig` receives the original `Property` and the reader-provided
`ConfigParseContext`, so it can apply its own conversion and missing-value
rules.

For candidate names, use `get_any`, `get_optional_any`, or `get_any_or` and their
interpolated variants. Candidate reads have two ordered phases: the reader
validates every supplied key in input order before looking up any value, then
checks candidates in priority order. Therefore
`get_any(["preferred", "invalid..fallback"])` returns `ConfigError::InvalidKey`
even when `preferred` exists. During lookup, an absent value, an unset value,
or a value treated as missing by the active read policy is skipped. For
ordinary scalar reads, a blank string is policy-missing only when
`BlankStringPolicy::TreatAsMissing` is active. A candidate is selected only
after its conversion succeeds. A defaultable `ValueMissing` from a custom
conversion counts as missing and lookup continues; other conversion errors
stop immediately. For interpolated scalar strings, blankness is checked on the
expanded text. Built-in collection conversions expand and convert string
elements one at a time. Custom `FromConfig` implementations receive the
original `Property` and reader-provided parse context, rather than a property
converted in advance. They can apply their own conversion and decide whether a
missing result is defaultable. This also lets a custom target reject an
otherwise present empty collection as defaultably missing.

Other conversion failures, interpolation failures, resource-limit failures,
and non-defaultable collection-element missing errors stop immediately. They
do not advance to a later key or get hidden by a default. In particular, an
empty stored collection converted to a built-in scalar target is an error and
does not fall through to another candidate; reading it as a collection keeps
the empty collection as a successful value. See [`ConfigNames`](../src/key/config_names.rs)
and the [`ConfigError` reference](https://docs.rs/qubit-config/latest/qubit_config/error/enum.ConfigError.html#method.candidate_paths).
For an invalid candidate, `path()` identifies the rejected key and
`candidate_paths()` is `None`. When every legal candidate is missing, only a
required candidate read reports the keys in lookup order through
`candidate_paths()`. Exhaustion includes absent or policy-missing values and
custom conversions that return defaultable missing errors. Optional candidate
reads return `None`, and defaulted candidate reads return the supplied default.
`path()` is not the candidate-list accessor. These rules hold for root readers
and relative `ConfigSection` readers, including interpolated candidate reads.

### Use read-only readers and sections

Code that only consumes settings can accept `&impl ConfigReader`:

```rust
use qubit_config::{Config, ConfigReader, ConfigResult};

fn read_endpoint(reader: &impl ConfigReader) -> ConfigResult<(String, u16)> {
    let server = reader.section("server")?;
    Ok((server.get("host")?, server.get("port")?))
}

fn main() -> Result<(), qubit_config::ConfigError> {
    let mut config = Config::new();
    config.set("server.host", "localhost")?;
    config.set("server.port", 8080i32)?;
    assert_eq!(read_endpoint(&config)?, ("localhost".to_owned(), 8080));
    Ok(())
}
```

`ConfigSection` is strictly relative and can be nested:

Call `ensure_known_keys` when a component owns a closed set of names plus
explicitly open subsections. It checks names only; it does not convert values
or change the reader's default permissive behavior. Section declarations are
relative to that reader:

```rust
reader.ensure_known_keys(&["port", "max_connections"], &["proxy"])?;
```

The same API can validate the root reader. Unknown paths are reported as
root-relative dotted configuration paths.

<!-- example: config_sections -->
```rust
//! Demonstrates navigating nested configuration sections with readers.

use qubit_config::Config;
use qubit_config::ConfigError;
use qubit_config::ConfigReader;

/// Reads a nested TLS setting through successive section views.
fn main() -> Result<(), ConfigError> {
    let mut config = Config::new();
    config.set("server.tls.enabled", true)?;
    let server = config.section("server")?;
    let tls = server.section("tls")?;
    assert!(tls.get::<bool>("enabled")?);
    Ok(())
}
```

Use `contains_section("server.tls")` for dotted section membership. Use `contains_key_prefix("server")` only when raw character-prefix matching is intended; it can also match a sibling such as `server2`.

Path-sensitive methods such as `section`, `contains`, `get_property`, `is_unset`, `remove`, and `ConfigReader::resolve_key` return `ConfigResult` because invalid paths are observable errors.

### Load and merge sources

The default `ConfigSource::load` and every library-managed loading request create an
independent layer. Custom sources implement
`load_into(&mut SourceLoadContext)` and must use that context as their only output path.
The default `ConfigSource::load` method executes the source through the standard budget
and transactional layer executor. Library-managed entry points such as
`Config::from_source`, `merge_properties_from_source`, and composite loading always
use that executor and call `load_into`, even when a source overrides `load`. Direct
calls to an overridden `load` remain the implementation's responsibility. Move custom
behavior needed by managed entry points into `load_into`. Call `context.set(...)` for
assignments and report
external input/parser work with the corresponding accounting methods before doing it.
The framework cannot infer omitted external I/O or parser work from the finished layer.
`set` and `set_null` already charge one node and one property assignment; call
`consume_nodes` only for additional parser work. Each charge is atomic across
local and aggregate budgets, but charges accepted earlier in a failed load are
not rolled back. The failing layer is discarded and the error should be
propagated. The `ConfigSource` API documentation includes a complete in-memory
source example.

A custom source can mark a property it has already written as final with
`context.set_final("service.mode", true)`. This changes property metadata only,
so it does not charge the source budget again. Repeating the current final state
is allowed; a final property cannot be unlocked. Missing properties and invalid
keys return errors. Use this when a source owns a value that later precedence
layers must not replace:

```rust
use qubit_config::source::{ConfigSource, SourceLimits, SourceLoadContext};
use qubit_config::{ConfigError, ConfigResult};

struct FinalSource;
impl ConfigSource for FinalSource {
    fn source_id(&self) -> String { "managed-defaults".to_owned() }
    fn limits(&self) -> SourceLimits { SourceLimits::default() }
    fn load_into(&self, context: &mut SourceLoadContext<'_>) -> ConfigResult<()> {
        context.set("service.mode", "managed")?;
        context.set_final("service.mode", true)
    }
}

let source = qubit_config::source::CompositeConfigSource::builder()
    .add_source(FinalSource)
    .add_source(qubit_config::source::PropertiesConfigSource::from_content(
        "service.mode=override\n",
    ))
    .build();
assert!(matches!(source.load(), Err(ConfigError::SourcePropertyIsFinal { .. })));
```

Built-in sources include:

- `PropertiesConfigSource`, always available, from `.properties` files or in-memory content;
- `EnvConfigSource`, always available, from process environment variables;
- `TomlConfigSource`, behind `toml`;
- `YamlConfigSource`, behind `yaml`;
- `EnvFileConfigSource`, behind `env-file`;
- `CompositeConfigSource`, which merges other sources in order.

In `.env` input, one or more whitespace characters may separate an assignment
value from an inline `#` comment. Quotes, escapes, or placeholders in that
comment do not affect the next assignment; `$NAME` and `${NAME}` remain literal.

Use `label` on a properties, TOML, YAML, `.env`, or composite builder when
diagnostics need a stable source name. The label becomes the source identifier
as written; it is diagnostic metadata and is not stored in configuration or
Wire V1. Labels need not be unique, so give nested sources distinct names when
you need to identify the rejecting budget scope. Do not include credentials or
other secrets. An unset label preserves the existing identifier, and
`.label("")` restores that default. The last `label` call wins, regardless of
whether it appears before or after `file`/`content`.

```rust
use qubit_config::source::{CompositeConfigSource, PropertiesConfigSource};

let defaults = PropertiesConfigSource::builder()
    .label("defaults")
    .content("service.port=8080")
    .build();
let sources = CompositeConfigSource::builder()
    .label("service-config")
    .add_source(defaults)
    .build();
```

<a id="source-data-budget-attribution"></a>
For an ordinary data-budget rejection, `source_id()` identifies the source
doing the work and `source_budget_id()` identifies the local source or
composite scope whose limit rejected the charge. For example, a `leaf-b`
assignment rejected by the `outer` composite reports `leaf-b` as the source
and `outer` as the budget scope. Labels do not change source order,
final-property checks, or budget accounting.

<a id="source-count-attribution"></a>
For a source-count rejection, `source_id()` identifies the source that
reported the admission charge. Built-in composites report their own
descendant admissions, and a custom source can report admissions through
`SourceLoadContext::consume_sources`; `source_budget_id()` identifies the
scope whose source-count budget rejected the charge.

<a id="composite-depth-attribution"></a>
The fixed 256-edge composite-depth guard is a separate case:
`source_id()` identifies the child that was not entered, and
`source_budget_id()` carries the root label to help locate the execution tree.
This root label is diagnostic context, not an adjustable budget threshold.
Remove redundant wrappers from a deeper composition only while preserving
source order, required local-budget groups, merge boundaries, and final-property
checks. A retained group keeps its local limits; fully flattening places its
leaves under the outer budget. Every nested scope
keeps its local limits, and each enclosing scope accumulates charges for the
nested composite and all descendants. Splitting a source therefore cannot
reset an ancestor's cumulative budget. Each child is fully loaded before its
layer is merged, so a later child parse error can surface before a conflict
with a final property in the caller's target is checked.

The properties parser follows the Java properties escape dialect. It decodes
`\t`, `\n`, `\r`, `\f`, escaped separators and spaces, valid `\uXXXX` UTF-16
code units, and valid surrogate pairs. Malformed or incomplete Unicode escapes
such as `\u12G4` are preserved verbatim; unknown non-Unicode escapes drop the
leading backslash, matching Java properties behavior.

Physical properties lines may end with LF, CRLF, or CR. Formatting whitespace
is limited to ASCII space, tab, and form feed; other Unicode whitespace in keys
and values is preserved. A literal carriage return in a value can be written
with the `\r` escape.

`EnvFileConfigSource` preserves `$NAME` and `${NAME}` placeholders as literal
values, including values following comments; it never reads process-environment
values implicitly. Resolve placeholders later through an explicit
`*_interpolated` read policy. YAML anchors and aliases are rejected by a token
scanner before the YAML backend builds its AST. Quoted strings, comments, and
block scalar text remain ordinary scalar content; malformed YAML scanner input
also fails closed rather than bypassing the guard. Every built-in source loads
through `SourceLoadContext`; a
composite checks each charge against both the child's local policy and its
shared aggregate policy before committing either budget. TOML and YAML charge
parser tokens and check parser nesting before calling their AST backends. Their
existing node, property-count, and semantic output-depth checks still run while
flattening the resulting AST. Parser admission limits do not promise a strict
RSS or CPU ceiling: a scanner may allocate one large token before it can be
charged, and admitted input still incurs AST cost.
Comment-only and otherwise value-free single YAML documents load as empty
layers. Explicit root `null` and `~` remain invalid configuration roots.
TOML and YAML also reject empty or invalid dotted mapping member keys before
recursing; valid empty tables and mappings parse successfully but produce no
property and do not preserve section presence. For example, YAML `server: {}`
and TOML `[server]` both load without properties: `contains_section("server")`
is false and `section_if_present("server")` returns `None`. Calling
`section("server")` still creates an empty read-only view. An empty sequence,
by contrast, remains an explicit property. Merging an empty mapping or table
does not clear existing descendants, and a caller requiring the `server`
subtree still sees a source containing only an empty object as missing. Use an
empty sequence to clear a collection. When environment normalization produces
conflicts, diagnostics select the group with the smallest normalized key and
then the two smallest original names, provided the input is valid and fits the
source budget.
The following canonical example loads a baseline, applies explicit deployment overrides,
and checks an invalid override. It uses an isolated prefix in subprocesses for self-validation;
production applications can choose a prefix that fits their environment:

<!-- example: config_guide_sources -->
```rust
//! Demonstrates layered configuration sources with isolated environment
//! overrides.

use std::process::Command;

use qubit_config::Config;
use qubit_config::ConfigErrorKind;
use qubit_config::ConfigReader;
use qubit_config::ConfigResult;
use qubit_config::source::CompositeConfigSource;
use qubit_config::source::EnvConfigSource;
use qubit_config::source::PropertiesConfigSource;

/// Loads a baseline and an explicit deployment environment layer.
fn load_server() -> ConfigResult<(String, u16, u64)> {
    let sources = CompositeConfigSource::builder()
        .add_source(PropertiesConfigSource::from_content(
            "server.host=localhost\nserver.port=8080\n",
        ))
        .add_source(EnvConfigSource::from_prefix("QUBIT_CONFIG_GUIDE_APP_"))
        .build();
    let config = Config::from_source(&sources)?;
    let server = config.section("server")?;
    Ok((server.get("host")?, server.get("port")?, server.get_or("timeout", 30)?))
}

/// Checks one deployment state inside its own environment.
fn check_child(mode: &str) -> Result<(), Box<dyn std::error::Error>> {
    match mode {
        "baseline" => assert_eq!(load_server()?, ("localhost".to_owned(), 8080, 30)),
        "override" => assert_eq!(load_server()?, ("deployed.test".to_owned(), 9090, 30)),
        "invalid" => {
            let error = load_server().expect_err("invalid port must fail");
            assert_eq!(error.kind(), ConfigErrorKind::Conversion);
            assert_eq!(error.path(), Some("server.port"));
        }
        _ => return Err("unexpected example child mode".into()),
    }
    Ok(())
}

/// Runs baseline, deployment override, and invalid environment scenarios.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(mode) = std::env::args().nth(1) {
        return check_child(&mode);
    }
    for mode in ["baseline", "override", "invalid"] {
        let mut command = Command::new(std::env::current_exe()?);
        command.env_clear().arg(mode);
        if mode == "override" {
            command.env("QUBIT_CONFIG_GUIDE_APP_SERVER__HOST", "deployed.test");
            command.env("QUBIT_CONFIG_GUIDE_APP_SERVER__PORT", "9090");
        } else if mode == "invalid" {
            command.env("QUBIT_CONFIG_GUIDE_APP_SERVER__PORT", "not-a-number");
        }
        assert!(command.status()?.success(), "example child failed: {mode}");
    }
    Ok(())
}
```

Use a convenience constructor when no target customization is needed:

```rust,no_run
use qubit_config::Config;

fn main() -> Result<(), qubit_config::ConfigError> {
    let config = Config::from_properties_file("config.properties")?;
    assert!(config.contains("port")?);
    Ok(())
}
```

Use `merge_properties_from_source` when the target already has values or a read policy:

```rust
use qubit_config::source::{
    CompositeConfigSource, PropertiesConfigSource,
};
use qubit_config::Config;

fn main() -> Result<(), qubit_config::ConfigError> {
    let mut source = CompositeConfigSource::new();
    source.add(PropertiesConfigSource::from_content("port=8080\n"));
    source.add(PropertiesConfigSource::from_content("port=9090\n"));

    let mut config = Config::new();
    config.merge_properties_from_source(&source)?;
    assert_eq!(config.get::<i64>("port")?, 9090);
    Ok(())
}
```

Source loading and merging are transactional at the public boundary: a source is loaded into an independent layer, the incoming layer is validated, and a failed merge leaves the target unchanged. A final conflict at an incoming source merge boundary uses `SourcePropertyIsFinal`, with the incoming source ID and key; its stable kind remains `PropertyIsFinal`. Nested composites retain the source ID at the inner merge boundary. For an aggregate source that loads several leaves as one incoming layer, the diagnostic identifies that aggregate layer rather than claiming a leaf source. Ordinary in-memory mutations and a source's direct same-layer assignment keep `PropertyIsFinal`.

### Deserialize structured values

`Config::deserialize` maps an exact property or dotted subtree to a Serde-owned type. The empty prefix selects the root map.

<!-- example: config_structured_guide -->
```rust
//! Demonstrates structured object, collection, and byte deserialization.

use qubit_config::Config;
use serde::Deserialize;
use serde::de;
use serde::de::Deserializer;
use serde::de::Visitor;

/// Server settings selected from a structured configuration section.
#[derive(Debug, Deserialize, PartialEq)]
struct Server {
    /// Server host name.
    host: String,
    /// TCP service port.
    port: u16,
}

/// Byte sequence deserialized from a string value using serde bytes.
#[derive(Debug, PartialEq)]
struct Bytes(Vec<u8>);

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        /// Accepts byte buffers produced by the configured deserializer.
        struct BytesVisitor;

        impl Visitor<'_> for BytesVisitor {
            type Value = Bytes;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("bytes")
            }

            fn visit_byte_buf<E>(self, value: Vec<u8>) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(Bytes(value))
            }
        }

        deserializer.deserialize_bytes(BytesVisitor)
    }
}

/// Reads a server object, numeric vector, and text as bytes.
fn main() -> Result<(), qubit_config::ConfigError> {
    let mut config = Config::new();
    config.set("server.host", "localhost")?;
    config.set("server.port", 8080)?;
    config.set("numbers", vec![65_u8, 66_u8])?;
    config.set("text", "AB")?;

    let server: Server = config.deserialize("server")?;
    assert_eq!(server.host, "localhost");
    assert_eq!(server.port, 8080);

    let numbers: Vec<u8> = config.deserialize("numbers")?;
    assert_eq!(numbers, vec![65_u8, 66_u8]);

    let bytes: Bytes = config.deserialize("text")?;
    assert_eq!(bytes.0, b"AB");
    Ok(())
}
```

`Vec<u8>` requests a Serde sequence, so a numeric sequence such as
`[65, 66]` maps to `[65, 66]`. A target requesting `deserialize_bytes` or
`deserialize_byte_buf` follows the configured conversion to `String` and then
receives that string's UTF-8 bytes. This does not imply Base64 or hexadecimal
decoding: the text `"4142"` becomes the UTF-8 bytes for those four characters,
not `[0x41, 0x42]`. A bytes wrapper such as `serde_bytes::ByteBuf` follows the
bytes interface and therefore has a different input contract from `Vec<u8>`.
The compatibility check with `serde_bytes` 0.11 confirmed that `ByteBuf`
accepts the tested strings as UTF-8 bytes and rejects both a stored numeric
sequence and an exact JSON array; use ordinary `Vec<u8>` when numeric sequence
input is intended.

Import `ConfigSerdeExt` when calling `deserialize` or `deserialize_with` through
a generic `ConfigReader` or section. `deserialize(prefix)` is equivalent to
`deserialize_with(prefix, ConfigDeserializeOptions::default())`: interpolation
is off and fields for which the source deserializer receives an ignored-value
request are rejected
with sorted root-relative paths in `ConfigError::UnknownProperties`. This is
not complete schema validation: flatten structs, untagged enums, and custom
deserializers can buffer keys without issuing such requests, while
flatten maps may consume arbitrary keys. For closed ordinary structs, add
`#[serde(deny_unknown_fields)]` to the target and to every struct payload in an
untagged enum. Serde then returns a sanitized deserialization error, not
necessarily `UnknownProperties`. Since Serde forbids combining that attribute
with `flatten`, replace that shape with a closed nested struct or validate keys
against the application's schema before deserializing. To allow extra fields,
set `unknown_fields: UnknownFieldPolicy::Ignore`; to expand placeholders, set
`interpolate: true`. Struct fields, `serde(rename)`, `serde(alias)`,
`serde(default)`, nested structs, maps, and `serde(flatten)` declare the accepted
shape. A mismatch raised only by Serde becomes a sanitized `DeserializeError`.
Standard missing-field errors retain the JSON-escaped schema field name; invalid
type errors use a fixed summary. Input values, Serde `Expected` and `Unexpected`
descriptions, and custom deserializer messages are not retained. Fixed
library-owned summaries may report internal structure names, known complete
lengths, or extra-item information. These human-readable summaries may change;
use `ConfigError::kind()` and `ConfigError::path()` for programmatic handling
instead of matching `Display` text.

For structured-read diagnostics, ordinary member names keep dotted paths.
Names containing `.`, `[`, `]`, `"`, `\\`, or control characters use a
JSON-quoted bracket segment: a literal `a.b` member is `payload["a.b"]`, while
nested members remain `payload.a.b`; array positions remain `[index]`. Special
segments in the selected root use the same encoding. These strings are for
diagnostics only; do not pass them to `Config::get` or section lookup. Ordinary
reader paths and Wire JSON Pointers keep their own formats. Consumers that
compare special-key diagnostic strings should update those comparisons; config
keys and lookup behavior are unchanged.

Map key deserialization failures also identify the failing member. For example,
a rejected key `80` at the root reports `80` rather than an empty path, and a
rejected member under `tree` reports `tree.key` rather than `tree`. Update
assertions that compare these diagnostic paths. This does not add automatic
numeric map key conversion.

Within a native `HashMap<String, String>`, structured reads visit members in
ascending raw-key order. This makes errors from that map repeatable across
independent map instances. It does not reorder arrays or configuration sources,
change which read stage takes precedence, or promise the globally smallest path
when several nested preparation errors exist.

Interpolation scope follows the selected storage shape. When `prefix` selects
dotted child properties, lookup starts in that selected subtree. When it
selects an exact structured property such as a JSON object, lookup starts in
the calling reader's scope; object member names are values, not configuration
keys. Existing root and permitted environment fallback still applies.

Object member names enter Serde as strings. If the application wants numeric
keys, deserialize string keys first and parse them explicitly. The canonical example
rejects distinct strings such as `080` and `80` that normalize to the same key:

<!-- example: config_numeric_map_keys -->
```rust
//! Shows numeric map-key conversion and rejection of normalized duplicates.

use std::collections::BTreeMap;

use qubit_config::Config;

/// Converts string keys while rejecting normalized numeric duplicates.
fn numeric_ports(named: BTreeMap<String, u16>) -> Result<BTreeMap<u16, u16>, Box<dyn std::error::Error>> {
    let mut ports = BTreeMap::new();
    for (name, value) in named {
        let number = name.parse::<u16>()?;
        if ports.insert(number, value).is_some() {
            return Err("duplicate numeric port key".into());
        }
    }
    Ok(ports)
}

/// Reads numeric port keys and verifies that 80 and 080 collide.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config::new();
    config.set("ports.80", 8080_u16)?;
    config.set("ports.443", 8443_u16)?;
    let named: BTreeMap<String, u16> = config.deserialize("ports")?;
    let ports = numeric_ports(named)?;
    assert_eq!(ports.get(&80), Some(&8080));
    assert_eq!(ports.get(&443), Some(&8443));
    config.set("ports.080", 8081_u16)?;
    let duplicate: BTreeMap<String, u16> = config.deserialize("ports")?;
    assert!(numeric_ports(duplicate).is_err());
    Ok(())
}
```

Complete selected input is admitted even when the target ignores some fields.
Interpolation admits original and expanded input separately, then all leaf
conversions share one independent `ConversionSession`. These resource domains
use the reader's conversion limits; ignored fields cannot bypass input limits.
Only actual string leaves are interpolated, not text formatted from rich values.
Unchanged values remain borrowed internally, while the result is owned.

Typed numeric fields convert from their original runtime type. Targets using
`deserialize_any`, such as `serde_json::Value`, receive Natural JSON categories:
wide integers become decimal strings, and rich values use their natural form.
For JSON numbers, integer literals are preserved exactly through the signed or
unsigned 128-bit range. Larger integer literals and non-finite floating-point
values return conversion errors; finite floating-point values keep the existing
binary floating-point semantics. This conversion path is separate from the
generic `Config` wire deserializer, whose handling of a unified
`serde_json/arbitrary_precision` feature is described in the JSON persistence
section.
Not every rich type accepts that Serde shape: `std::time::Duration` expects
`secs` and `nanos` fields rather than a stored scalar Duration. Distinct object
leaves can merge with dotted properties; duplicate leaves and exact-property /
descendant conflicts return `KeyConflict`. Policy-missing subtree scalar strings
are omitted, but missing collection items remain errors.

### Persist and decode configuration

`Config` implements Serde serialization through the stable versioned V1 JSON wire format. It also continues to accept legacy unversioned payloads when decoding. For complete untrusted input, use the bounded decoder:

```rust
use qubit_config::Config;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config::new();
    config.set("server.port", 8080)?;
    let bytes = config.encode_json_vec()?;
    let restored = Config::decode_json_slice(&bytes)?;
    assert_eq!(restored.get::<i64>("server.port")?, 8080);
    Ok(())
}
```

`Config::encode_json_vec_with_limits` and
`Config::decode_json_slice_with_limits` accept `ConfigWireLimits` when the
default profile is not suitable. The profile composes rs-budget's
directional `JsonDecodeLimits` and `JsonEncodeLimits` with configuration-only
property and property-key limits. Decode input is admitted through one
`JsonDecodeSession`; encode structure and output are charged through one
`JsonEncodeSession`. Configuration-specific limits remain local to this crate.
When starting from `ConfigWireLimits::builder_from(&limits)`, `max_input_bytes`
changes only the input-byte limit and preserves other decode dimensions. Use
`json_decode` to replace the complete decode profile.
Ordinary `Deserialize` constructs a budgeted decoded-value visitor with
`ConfigWireLimits::default()`, so decoded structure, payload, property count,
and property keys remain bounded. A general Serde deserializer does not expose
the original byte stream or lexical JSON tokens; ordinary Deserialize therefore
cannot enforce the raw-input limit. Ordinary Serde decoding reads native
Float32/Float64 wire fields through their schema roles, even when
`serde_json/arbitrary_precision` is unified. Arbitrary JSON-domain numbers
still follow generic Serde event behavior; use the dedicated JSON helpers when
their JSON number semantics must be preserved. Use `Config::decode_json_slice`
or its custom-limits variant for untrusted JSON. This wire budget is separate from
`SourceLimits`, which applies while ingesting text sources. V1 rejects an
explicit `read_options` field, including `null`; legacy unversioned input still
accepts and ignores it. Manually constructed V1 envelopes must omit it.

For ordinary Serde decoding, early errors in typed float fields are replaced
with a safe generic message; failures raised by the configuration's numeric
checks retain their safe budget or representation summary. Rebuilding an error
through Serde may change its category or source coordinates. Use the bounded
slice API when stable syntax, budget, representation, and JSON Pointer
diagnostics are required.

Malformed wire representations return
`ConfigWireDecodeError::Representation { path, reason }`. The path is a JSON
Pointer relative to the wire document, such as `/properties/server.port/value`;
the dot in `server.port` is part of one property name. JSON Pointer escapes
`~` as `~0` and `/` as `~1`. This differs from dotted configuration paths such
as `server.port` returned by typed reads. The bounded precheck identifies
missing fields, invalid envelope types, and unknown fields. Unknown-field paths
may point to the document root or a parent object, and a nested path may stop
before a sensitive segment. Other nested decode failures use the safe, general
`InvalidValue` reason. The decoder does not include invalid input values.
Representation paths do not carry source coordinates. Adapter `Json` errors
retain the line and column supplied by the JSON adapter.
Business representation failures that previously surfaced as
`Json(Data)` are now classified as `Representation`; callers matching the
former category should handle this variant. Syntax and budget failures retain
their existing categories.

`usize` is supported by typed scalar reads, including optional and defaulted
reads:

```rust
let maximum = reader.get_optional::<usize>("max_connections")?;
let fallback = reader.get_or("max_connections", 1024_usize)?;
```

Conversion delegates to the existing `u128` policy and then checks the current
target platform's range. Values from zero through `usize::MAX` are accepted;
a larger value returns a conversion error with the resolved key and, for a
collection's first item, its source index. `usize` is not a stored or wire
integer type, and this addition does not define `Vec<usize>` conversion.

Downstream code can replace duplicated unknown-key checks with
`ensure_known_keys` and duplicated platform checks with `get_optional::<usize>`.
For example:

```rust
reader.ensure_known_keys(&["port", "max_connections"], &["proxy"])?;
let maximum = reader.get_optional::<usize>("max_connections")?;
let fallback = reader.get_or("max_connections", 1024_usize)?;
```

These examples use APIs available in `qubit-config` 0.18. Callers still using
0.14 must first align their dependency versions before passing configuration
types across crate boundaries.

Neither V1 nor legacy persistence stores the runtime default `ReadPolicy`.
Both bounded JSON decoding and ordinary Serde deserialization restore
`ReadPolicy::default()`. `Config` equality compares persisted data only, so a
successful data roundtrip does not imply that a custom read policy was
preserved. Restore the policy explicitly or use `read_with` for a temporary
view:

<!-- example: config_policy_restore -->
```rust
//! Demonstrates that read policy is restored separately from serialized config
//! data.

use qubit_config::Config;
use qubit_config::ConfigReader;
use qubit_config::ReadPolicy;

/// Restores a config and reapplies its original read policy explicitly.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let policy = ReadPolicy::builder_from(&ReadPolicy::env_friendly())
        .max_interpolation_depth(7)
        .build();
    let mut original = Config::builder().default_read_policy(policy.clone()).build();
    original.set("enabled", "yes")?;
    assert!(original.get::<bool>("enabled")?);
    let mut restored = Config::decode_json_slice(&original.encode_json_vec()?)?;
    assert_eq!(restored, original);
    assert_eq!(restored.default_read_policy(), &ReadPolicy::default());
    assert!(restored.get::<bool>("enabled").is_err());
    assert!(restored.read_with(&policy).get::<bool>("enabled")?);
    restored.set_default_read_policy(policy.clone());
    assert_eq!(restored.default_read_policy(), &policy);
    assert!(restored.get::<bool>("enabled")?);
    Ok(())
}
```

### Choose a read policy

`Config` owns a default `ReadPolicy` for direct reads. `read_with` creates a borrowed view with a temporary policy without changing the configuration:

<!-- example: config_read_policy -->
```rust
//! Demonstrates per-read environment-friendly parsing without changing
//! defaults.

use qubit_config::Config;
use qubit_config::ConfigReader;
use qubit_config::options::ReadPolicy;

/// Reads environment-style values with a temporary policy.
fn main() -> Result<(), qubit_config::ConfigError> {
    let mut config = Config::new();
    config.set("HTTP_ENABLED", "yes")?;
    config.set("HTTP_PORTS", "8080, 8081,,8082")?;

    let policy = ReadPolicy::env_friendly();
    let reader = config.read_with(&policy);
    let enabled: bool = reader.get("HTTP_ENABLED")?;
    let ports: Vec<u16> = reader.get("HTTP_PORTS")?;
    assert!(enabled);
    assert_eq!(ports, [8080, 8081, 8082]);
    assert_eq!(config.default_read_policy(), &ReadPolicy::default());
    Ok(())
}
```

`ReadPolicy` groups string blank handling, boolean literals, collection splitting, numeric conversion, duration conversion, and interpolation limits. `ConversionPolicy` is a public type from the registry `qubit-datatype` package; pass it to the builder when an application needs a complete conversion policy:

```rust
use qubit_config::ReadPolicy;
use qubit_datatype::ConversionPolicy;

let read_policy = ReadPolicy::builder()
    .conversion_policy(ConversionPolicy::default())
    .build();
```

The builder also supports focused options. Passing a complete `StringConversionPolicy` or `CollectionConversionPolicy` installs that nested policy unchanged; the leaf-level `blank_string_policy` and `empty_item_policy` setters change only their respective nested setting. Applications using any of these public conversion types should declare the registry dependency shown above.

`ConversionOperationLimits::max_input_bytes` limits input admitted to a
conversion operation. With `BlankStringPolicy::TreatAsMissing`, an ordinary
scalar blank-string precheck may return `None` or a default before invoking
`FromConfig`; that precheck is not charged against the conversion input-byte
limit. A nonblank value proceeds to conversion and is subject to that limit.
This does not place a strict time bound on prechecks. Structured reads use a
separate admission boundary: the complete selected JSON value or subtree is
checked before target deserialization, including blank string members. These
are distinct resource domains; a structured input-byte rejection does not
imply that ordinary optional reads reject the same blank scalar.

This boundary also depends on the stored shape. A scalar string collection
such as `[" "]` enters element conversion, so a missing-value policy can
produce an indexed missing/value error; an explicitly empty collection remains
valid. Interpolated reads precheck both the original blank text and text that
becomes blank after expansion, while interpolation expansion limits still
apply. For structured reads, exact JSON properties and dotted subtrees are
both admitted as complete inputs before deserialization; with a sufficient
input budget, an exact `Option<String>` field containing whitespace reports
missing, while the equivalent dotted subtree can yield `None`.

### Interpolate explicitly

Ordinary `get` and `deserialize` calls preserve placeholders such as `${host}`. Use the corresponding interpolated method when substitution is part of the configuration contract:

<!-- example: config_interpolation -->
```rust
//! Shows how interpolated reads expand references while raw reads preserve
//! them.

use qubit_config::Config;

/// Reads one URL both literally and after resolving its host reference.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config::new();
    config.set("host", "localhost")?;
    config.set("url", "http://${host}")?;

    assert_eq!(config.get::<String>("url")?, "http://${host}");
    assert_eq!(config.get_interpolated::<String>("url")?, "http://localhost",);
    Ok(())
}
```

The default interpolation source is `ConfigOnly`. To fall back to process environment variables, configure it explicitly:

```rust
use qubit_config::{Config, ConfigReader};
use qubit_config::options::{InterpolationSources, ReadPolicy};

fn main() {
    let policy = ReadPolicy::builder_from(&ReadPolicy::env_friendly())
        .interpolation_sources(InterpolationSources::ConfigThenEnv)
        .build();
    let config = Config::builder().default_read_policy(policy).build();
    let _ = config;
}
```

Treat configuration that can select environment-variable names as trusted input. The default interpolation limits are a reference-chain depth of 64, 4,096 placeholder expansions per read, and 1 MiB of UTF-8 output. `ReadPolicy::builder()` can change each dimension; failures are reported as structured `ConfigError` categories.
Interpolation follows references with explicit heap-backed frames instead of one Rust call frame per reference. Frame storage grows with the active reference chain. The existing depth, expansion, and output-byte limits still apply; they do not promise strict process-memory or CPU ceilings.
Saved overlays can also be admitted against cumulative aggregate budgets. A single parsed text input still has its own single-value limit; when cumulative admission is enabled, a budget error may take precedence over a later parse error.
Expansion count is shared across a logical read, including candidate-key
search and fields a structured visitor later ignores. Depth applies to the
current reference chain; the output-byte limit applies to each expanded value.
Configuration property references are converted to text with the active
`ReadPolicy`; each such conversion is an independent operation and uses its
conversion limits. Environment fallback values are read through the process
environment API and do not enter that per-reference conversion operation. They
remain subject to interpolation output and expansion limits, and the final
requested-type conversion still uses the active conversion limits.
Interpolated string collections are expanded and converted in source order
with one shared conversion session. The first substitution or conversion error
is returned with its original item index, and only one expanded item is held
while conversion proceeds. Collection elements remain individual values;
scalar text continues to use the configured list-splitting policy. Existing
calls and valid inputs require no migration.

### Custom Target Types

Implement `FromConfig` for an application type by delegating to a built-in
conversion. The reader provides the context, so delegation retains its
conversion policy and resolved key in errors. Interpolation remains explicit:
an ordinary read preserves `${default_port}` and fails conversion, while the
scoped interpolated read resolves it relative to `server`.

<!-- example: config_custom_target -->
```rust
//! Demonstrates custom value conversion with interpolation and error context.

use qubit_config::Config;
use qubit_config::ConfigErrorKind;
use qubit_config::ConfigReader;
use qubit_config::ConfigResult;
use qubit_config::Property;
use qubit_config::conversion::ConfigParseContext;
use qubit_config::conversion::FromConfig;

/// Wraps a service port parsed from a configuration property.
#[derive(Debug, PartialEq)]
struct ServicePort(u16);

impl FromConfig for ServicePort {
    fn from_config(property: &Property, ctx: &ConfigParseContext<'_>) -> ConfigResult<Self> {
        u16::from_config(property, ctx).map(Self)
    }
}

/// Exercises custom conversion for direct, interpolated, and invalid values.
fn main() -> ConfigResult<()> {
    let mut config = Config::new();
    config.set("server.port", "8080")?;
    assert_eq!(config.get::<ServicePort>("server.port")?, ServicePort(8080));

    config.set("server.default_port", "9090")?;
    config.set("server.port", "${default_port}")?;
    let server = config.section("server")?;
    assert_eq!(server.get_interpolated::<ServicePort>("port")?, ServicePort(9090));
    assert!(server.get::<ServicePort>("port").is_err());

    config.set("server.port", "invalid")?;
    let error = config.get::<ServicePort>("server.port").unwrap_err();
    assert_eq!(error.kind(), ConfigErrorKind::Conversion);
    assert_eq!(error.path(), Some("server.port"));
    Ok(())
}
```

These four checks cover an ordinary typed read, explicit scoped interpolation,
placeholder preservation during ordinary reads, and a conversion error that
retains the root key. `ServicePort` is an application example; whether zero is
a valid port is a separate business validation decision.

### Normalize environment keys

`EnvConfigSource::from_prefix("APP_")` applies all of these transformations:

1. select names beginning with `APP_`;
2. remove the prefix;
3. lowercase the remaining name; and
4. convert `__` to `.` while preserving single `_`.

For example, `APP_DATABASE__MAX_CONNECTIONS` becomes `database.max_connections`. Use `EnvConfigOptions` when only some transformations are wanted. If two distinct environment names collapse to the same normalized key, loading returns `KeyConflict` rather than selecting one silently. The error reports the conflicting environment names in lexicographic order, so its diagnostics do not depend on the operating system's environment-variable iteration order. When `strip_prefix` or `double_underscores_to_dots` is enabled, the transformed key is checked for an empty key or empty dotted segment; either shape error returns `KeyConflict`, including an empty segment that was already present before transformation. For example, `Q_BAD..KEY` with only lowercasing enabled fails ordinary key validation as `SourceParseError`, while enabling either structural transformation makes that empty segment a `KeyConflict`. Matching non-Unicode names and values that cannot be read as Unicode return redacted parse errors. Source-limit failures retain their specific limit error category.

Prefix matching remains case-sensitive for Unicode names. On Unix, non-Unicode names are checked against the prefix as raw bytes; on Windows, they are checked as UTF-16 code units. A matching non-Unicode name is rejected with a redacted parse error, while an unrelated one is skipped. Other platforms cannot inspect native name units through the standard library and skip non-Unicode names for prefixed loading. If a Windows deployment has a malformed name under the configured prefix, correct that name or choose a prefix that excludes it.

TOML and YAML sources flatten mappings into dotted properties. They accept scalars,
empty sequences, and homogeneous scalar sequences of strings, booleans, or values
within the same existing numeric category. TOML strings and date/time values may
share an array and are stored as strings; this exception does not change YAML's
homogeneous sequence rules or allow other mixed categories. YAML sequences containing null
elements are unsupported, as are object arrays, nested arrays, and heterogeneous
scalar sequences; these errors include source, path, and index context. Values
are never silently stringified to hide a structural mismatch.

### Configure source limits

The default `SourceLimits` are:

| Limit | Default |
| --- | ---: |
| Input bytes | 8 MiB (`8 * 1024 * 1024`) |
| Emitted assignments | 65,536 |
| Parsed structural nodes | 262,144 |
| Parser tokens | 1,048,576 |
| Parser nesting depth | 128 |
| Cumulative descendant-source admissions within one scope (scope root excluded) | 256 |
| Semantic nesting depth (`max_nesting_depth`) | 64 |

All built-in sources use the same session API for file and in-memory entry
points. `CompositeConfigSource::builder().limits(...).build()` configures a shared aggregate
policy in addition to every child's local policy. Cumulative charges are
committed to all applicable scopes only after every scope accepts them.
`max_sources` limits cumulative descendant-source admissions within its scope;
the scope root is not counted. Entering a nested composite costs one admission,
and each source that composite later enters also costs one in every enclosing
scope. For `outer -> inner -> leaf-a, leaf-b`, `outer` needs a limit of 3 and
`inner` needs a limit of 2. Each load starts with fresh budgets. This count
limits admitted sources, not composite nesting depth. A custom source that
admits descendants must report each charge with
`SourceLoadContext::consume_sources`; the reported source is the source whose
load made that call. Raising the limit or using `SourceLimits::unbounded()`
does not make arbitrarily deep chains safe for the
thread stack. Independently, the executor rejects built-in composite dispatch
beyond 256 active child edges (root depth zero) as `SourceLimitExceeded` with
`SourceLimitKind::SourceNestingDepth`; this fixed guard cannot be raised or
disabled. Remove redundant wrappers from deeper compositions only while
preserving source order, required local-budget groups, override rules, merge
boundaries, and final-property checks. A retained group keeps its local budget;
fully flattening places its leaves under the outer budget. The guard does not
cover custom sources that recurse on their own or guarantee safe destruction
for arbitrary custom source trees.
Keep conservative finite source-count limits as well.
A deep tree can shed redundant wrappers while retaining a subgroup that owns a
required local budget or merge boundary. The regression
`test_deep_shallow_and_flat_composites_preserve_distinct_budget_scopes` shows
two three-byte leaves failing at `inner` and attributed to `leaf-b` in both
grouped layouts, while the fully flat layout fits the outer budget of six.
`test_shallow_group_keeps_final_conflict_ahead_of_later_bad_leaf` verifies that
the same inner final conflict remains ahead of a later invalid leaf after a
redundant wrapper is removed.
The [composite resource probe record](composite-resource-probe-20261106T065653653Z-81411945.md)
describes the measured environment and its limits.
`max_parser_tokens` counts returned scanner/lexer tokens, including stream or
document markers; TOML also counts whitespace, comments, newlines, and EOF.
It is cumulative across the source and all enclosing composite scopes. Parser
nesting depth is checked independently for each input, with its root at zero.
YAML measures nested collections. TOML uses a conservative structural upper
bound (each dotted key segment may count as two levels, with array/inline
containers adding levels), so it is not equivalent to semantic `max_nesting_depth`.
The existing `max_nodes`, `max_properties`, and `max_nesting_depth` checks still
run while flattening the backend AST. Parser limits reduce admitted work but do
not promise a strict allocation or CPU ceiling; one large scanner token and the
accepted AST still have costs.

Use the builder to adjust these dimensions when the input boundary is known:

```rust
use qubit_config::source::SourceLimits;

let limits = SourceLimits::builder()
    .max_parser_tokens(65_536)
    .max_parser_nesting_depth(96)
    .max_nesting_depth(64)
    .build();
assert_eq!(limits.max_parser_tokens(), 65_536);
```

`SourceLimitKind::ParserTokenCount` and `SourceLimitKind::ParserNestingDepth`
identify these `SourceLimitExceeded` errors. Older serialized `SourceLimits`
objects that omit the new fields use the defaults above; `SourceLimits::unbounded()`
disables both new dimensions as well as the existing limits. The new parser
limits can reject input before a later syntax, node, property, or semantic-depth
error, by design. Custom parsers can report work through
`SourceLoadContext::consume_parser_tokens` and
`SourceLoadContext::check_parser_depth` before invoking their own backend.
Use `SourceLimits::unbounded()` only when the application controls the input
boundary.

## Errors and Diagnostics

`ConfigResult<T>` is `Result<T, ConfigError>`. `ConfigError` is non-exhaustive, so downstream code should use stable categories and context accessors:

```rust
use qubit_config::{Config, ConfigErrorKind, ConfigReader};

let config = Config::new();
let error = config.get::<u16>("server.port").unwrap_err();

assert_eq!(error.kind(), ConfigErrorKind::PropertyNotFound);
assert_eq!(error.path(), Some("server.port"));
```

Common categories include `InvalidKey`, `InvalidPath`, `PropertyNotFound`, `PropertyHasNoValue`, `Value`, `TypeMismatch`, `Conversion`, `Substitution`, `SubstitutionCycle`, `SourceLimitExceeded`, `KeyConflict`, `Merge`, `PropertyIsFinal`, `Io`, `Parse`, and `Deserialize`. Source merge conflicts use the `SourcePropertyIsFinal` variant while retaining the `PropertyIsFinal` kind; ordinary in-memory operations and source-internal direct assignments retain `PropertyIsFinal`.

`ConfigError`'s `Display` output escapes control characters in dynamic diagnostic
text (for example, a newline appears as `\n`). Its structured fields and
accessors keep the original text. If an application logs or displays a raw
field such as `path()` or `source_id()` directly, it must escape or otherwise
handle that value for its output format.

For ordinary required reads of built-in scalar targets such as `get::<u16>`,
these cases have distinct outcomes:

| Input and read condition | Error kind | How to identify it and what to do |
| --- | --- | --- |
| The key does not exist | `PropertyNotFound` | Check the configuration sources; decide whether an optional or default read fits the application. |
| A scalar blank string is treated as missing by `BlankStringPolicy::TreatAsMissing` | `PropertyHasNoValue` | The read policy's precheck classified the value as missing; correct the input or select a policy that matches the application. |
| An unset scalar created with `set_null` | `Value` | Check `value_missing()` and use `is_unset()` to confirm; not every `Value` error means a missing value. |
| A non-empty string cannot be converted, such as `not-a-port` | `Conversion` | Correct the input; do not hide a conversion failure with a default. |

`Value` is a value-layer error category. When `value_missing()` returns `Some`,
it provides the missing-value context; an unset scalar is one such case. Other
`Value` errors are not automatically missing values. This helper uses the direct dependencies listed in [Installation](#installation-and-minimal-configuration); keep their versions aligned with `qubit-config`.

<!-- example: config_error_diagnostics -->
```rust
//! Distinguishes missing configuration values from conversion failures.

use qubit_config::Config;
use qubit_config::ConfigError;
use qubit_config::ConfigErrorKind;
use qubit_datatype::DataType;

/// Returns whether an error represents a missing configuration value.
fn is_missing_value(error: &ConfigError) -> bool {
    match error.kind() {
        ConfigErrorKind::PropertyNotFound | ConfigErrorKind::PropertyHasNoValue => true,
        ConfigErrorKind::Value => error.value_missing().is_some(),
        _ => false,
    }
}

fn main() -> Result<(), ConfigError> {
    let mut config = Config::new();
    config.set_null("server.port", DataType::String)?;
    let error = config.get::<u16>("server.port").unwrap_err();
    assert_eq!(error.kind(), ConfigErrorKind::Value);
    assert_eq!(error.path(), Some("server.port"));
    assert!(error.value_missing().unwrap().is_unset());
    assert!(is_missing_value(&error));

    config.set("server.port", "not-a-port")?;
    let error = config.get::<u16>("server.port").unwrap_err();
    assert_eq!(error.kind(), ConfigErrorKind::Conversion);
    assert!(!is_missing_value(&error));
    Ok(())
}
```

This matrix describes ordinary required reads of built-in scalar targets only.
Do not infer the same behavior for strict, collection, structured, or custom
`FromConfig` reads. `get_optional` and `get_or` have different read contracts;
their behavior should be chosen for the application's needs.

`source_id()` returns the path or stable label for source I/O, parse, limit,
invalid-key errors raised by `SourceLoadContext::set` or `set_null`, and final
conflicts attributed to an incoming source merge boundary. Those
assignment errors use the `SourceInvalidKey` variant while retaining the
`InvalidKey` kind and rejected key path. Direct `Config::set` errors remain
`InvalidKey` without a source ID. Other errors return `None` unless their
variant carries source context. Code matching error variants should handle
`SourceInvalidKey`; matching `kind()`, `path()`, and `source_id()` is more
resilient to source-specific diagnostic variants.
For an actual local or aggregate budget-deduction failure,
`source_budget_id()` identifies the scope whose budget rejected the charge,
and `budget_error()` exposes the structured rs-budget failure. The fixed
256-edge composite-depth guard is separate from configurable budgets:
`source_id()` identifies the child source that was not entered, while
`source_budget_id()` identifies the root label used to locate the execution
tree. For details, see the [ordinary data-charge attribution](#source-data-budget-attribution),
[source-count attribution](#source-count-attribution), and
[fixed depth-guard attribution](#composite-depth-attribution) explanations.

For candidate reads, an `InvalidKey` error returns the original invalid key from
`path()` and has no `candidate_paths()`. When all valid candidates are missing,
a required read reports their root-relative paths in lookup order through
`candidate_paths()`. See [candidate-key reads](#write-and-read-values)
for validation and lookup order. `source_index()` identifies an element
position when a collection conversion reports one.

Use `ConfigError::source_location()` to inspect a source parse error's optional
physical location without parsing its display message:

```rust,ignore
if let Some(location) = error.source_location() {
    println!("line {}", location.line());
    if let Some(column) = location.column() {
        println!("column {column}");
    }
}
```

Lines and columns are one-based. Columns count Unicode scalar values, not UTF-8
bytes, grapheme clusters, or rendered screen width; a TAB counts as one column.
LF, CRLF, and standalone CR each delimit physical lines. `PropertiesConfigSource`
reports an invalid-key parse error at the first physical line of its logical
assignment, including continued assignments; blank lines consumed during
continuation still count. Its column is absent because only the line is known
reliably. A location can be absent for other parse errors when the parser does
not provide a reliable coordinate. TOML guard spans and YAML scanner or
anchor/alias markers also provide locations when their coordinates map
reliably; other early guard failures may remain unlocated. `source_index()`
remains the original collection element index and is independent of source line
numbers. Budget and I/O errors do not carry source locations. Use `kind()`, `path()`, `source_id()`,
and `source_location()` for program logic rather than parsing diagnostic text.

Diagnostics should use `kind()`, `path()`, and candidate paths for program logic. `Debug` output for configuration values redacts stored values through `qubit-redact` while retaining property metadata.

## Troubleshooting

### A default was not used

Check whether the key exists and contains a value. Defaults apply to missing
values, including a custom conversion's defaultable `ValueMissing`; ordinary
conversion and interpolation errors still return immediately. See
[Errors and Diagnostics](#errors-and-diagnostics) for candidate error paths and
the distinction between missing values and conversion failures.

### `${...}` remained unchanged

Use `get_interpolated`, `get_interpolated_or`, `get_any_interpolated`, or
`deserialize_with` with `interpolate: true`. Ordinary reads intentionally
preserve the literal placeholder. If the placeholder should come from the
process environment, confirm that the active policy uses `ConfigThenEnv`.

### A section cannot read a key

Check the section scope and relative key. `config.section("server")?.get("port")` resolves `server.port`; a section does not include its exact root scalar. Use `contains_section` for section membership and inspect `keys()` to see visible relative keys.

### A file loader is unavailable

Check the feature in `Cargo.toml`: `toml` enables `TomlConfigSource`, `yaml` enables `YamlConfigSource`, and `env-file` enables `EnvFileConfigSource`. `PropertiesConfigSource` and `EnvConfigSource` do not require these format features.

### A source reports a key conflict

Inspect normalized environment names or flattened structured keys. Environment prefix stripping, lowercasing, and underscore conversion can collapse distinct names. TOML/YAML documents can also contain duplicate flattened keys. Rename the inputs or choose less aggressive normalization.
For environment-name conflicts, the diagnostic consistently selects the
smallest normalized-key group and its two smallest original names when the
input is valid and within budget.
The `KeyConflict` display escapes control characters; structured fields such
as `path()` retain their original values, so inspect `kind()` and `path()`
instead of parsing the display text.

### A source exceeds a limit

Read `budget_error()` for the structured limit kind. For ordinary data charges,
`source_id()` identifies the source doing the work and `source_budget_id()`
identifies the rejecting local or aggregate scope. For source-count failures,
`source_id()` identifies the source that reported the admission charge,
including a custom source using `SourceLoadContext::consume_sources`. The fixed
depth guard reports the child that was not entered and uses the root label as
`source_budget_id()` to locate the execution tree; that label is not an
adjustable threshold. Remove redundant wrappers only while preserving source
order, required local-budget groups, merge boundaries, overrides, and
final-property checks. A retained group keeps its local budget; fully flattening
places its leaves under the outer budget. Splitting a source may
help with a child-local cumulative limit only if every enclosing composite still admits
the total input. It does not reset ancestor budgets or solve every resource
dimension. For an aggregate limit, reduce the total input or adjust that
composite's corresponding limit after evaluating the input boundary. Splitting
also increases the number of child sources. For example, two sources of 4
UTF-8 bytes each still exceed a composite input-byte limit of 6 bytes: the
aggregate charge is 8 bytes regardless of the split. The same cumulative
accounting applies when adding an inner composite: two three-byte leaves fail
an inner three-byte budget while an outer six-byte budget accepts their total
after flattening; source-count limits likewise charge every descendant in each
ancestor scope. A deep tree may shed a redundant wrapper while keeping a
shallower subgroup that owns a required local budget or merge boundary. The
regression `test_deep_shallow_and_flat_composites_preserve_distinct_budget_scopes`
shows two three-byte leaves failing at `inner` with attribution to `leaf-b` in
both grouped layouts, while the fully flat layout passes the outer limit of 6.
Keep the inner boundary when its local limit or merge behavior is required.
Source loading completes before a composite is merged
into the caller's target, so a later parse error during loading takes
precedence over a final-property conflict at that outer merge. Within the
composite, an earlier final conflict stops processing later children.

### A merge changed nothing

Check the source result independently with `Config::from_source(&source)`, then inspect its keys. This uses the same library-managed loading path as merging, even when a custom source overrides `load()`. A failed source load or failed transactional merge leaves the target unchanged. A final target property also rejects a later override.

## Limitations and Best Practices

- The default feature set is empty. Format and rich-value support must be enabled deliberately.
- Configuration keys and section paths are validated; callers should not rely on implicit trimming or normalization of ordinary keys.
- Ordinary reads do not interpolate. Keep interpolation at explicit call sites so the trust boundary is visible.
- Process-environment fallback is disabled unless `InterpolationSources::ConfigThenEnv` is selected.
- Built-in source loads are bounded locally and, for composites, in aggregate.
  TOML/YAML parser tokens and parser depth are checked before AST construction;
  node, property, and semantic depth checks still happen during flattening.
  Parser limits do not cap one scanner token, CPU time, or the AST cost of
  admitted input. JSON wire operations have a separate `ConfigWireLimits`
  profile; use the bounded slice API when raw-input admission is required.
- Source layers are independent and merged transactionally, but `Config` itself is mutable; choose ownership and synchronization in the application that uses it.
- `ConfigReader` is sealed and not object-safe because it has generic methods. Use generic bounds such as `&impl ConfigReader` rather than `dyn ConfigReader`.
- `ConfigSection` is a borrowed view. Keep the originating `Config` alive while using it and use relative keys within the section.
- Treat `Debug` output as a diagnostic view: values are redacted, so it is not a serialization format.

## Further Reading

- [Project README](../README.md)
- [中文 README](../README.zh_CN.md)
- [中文用户手册](user_guide.zh_CN.md)
- [English design document](design.md)
- [中文设计说明](design.zh_CN.md)
- [API documentation on docs.rs](https://docs.rs/qubit-config)
- [Repository](https://github.com/qubit-ltd/rs-config)
