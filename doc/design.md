# qubit-config Design

[Simplified Chinese](design.zh_CN.md) | English

This document describes the implemented architecture of `qubit-config` `0.16`.
Public API documentation and tests remain authoritative for individual calls and
edge cases.

## Stable Core

The compatibility center is `Config`, `ConfigReader`, `ConfigSection`,
`ReadPolicy`, and `ConfigSerdeExt`:

- `Config` owns canonical dotted-key properties and the default runtime read
  policy.
- `ConfigReader` supplies typed, optional, defaulted, multi-key, list, strict,
  and interpolated reads for `Config` and `ConfigSection`.
- `ConfigSection` is a borrowed view whose keys are strictly relative to its
  dotted path; the scalar stored at the section path is not one of its children.
- `ReadPolicy` groups conversion semantics, conversion limits, interpolation
  sources, and interpolation limits.
- `ConfigSerdeExt` projects an exact property or subtree into a Serde-owned type.

`ConfigReader` is sealed because its default methods depend on crate-owned
invariants. Its generic methods also make it non-object-safe. Downstream code
should use bounds such as `R: ConfigReader + ?Sized` or `&impl ConfigReader`, not
third-party implementations or `dyn ConfigReader`.

Single-key arguments use `AsRef<str>`, including borrowed/owned strings and
`ConfigKey`. Key validation stays in the configuration boundary; the argument
trait does not certify validity. Multi-candidate `ConfigNames` remains separate.
Default arguments use `qubit_value::IntoValueDefault` directly, converting the
default only when fallback is needed. Neither `ConfigName` nor
`IntoConfigDefault` remains a public compatibility alias.

## Source Pipeline

Library-managed source entry points use the crate-owned executor. It creates a
fresh `SourceLoadContext`, calls `load_into`, and returns the context-owned independent
`Config` layer only after loading succeeds, bypassing any override of `load`.
The default `ConfigSource::load` uses this executor; direct calls to an overridden
`load` are the implementation's responsibility. Custom sources write assignments
through `SourceLoadContext::set` or `set_null` and report input bytes, parser
nodes, and child sources before consuming those resources. Work not reported by
a custom source cannot be inferred from its final layer.
`ConfigSource` does not require `Send` or `Sync`, so `CompositeConfigSource` and
its builder do not promise those thread traits. A worker can construct and load
the composite inside the worker to avoid moving the composite itself across the
thread boundary; captured inputs and returned values must still meet that
boundary's requirements.
Invalid assignment keys returned by these context methods use
`ConfigError::SourceInvalidKey`; `kind()` remains `InvalidKey`, `path()` keeps
the rejected key, and `source_id()` identifies the assigning source (including
the leaf source in nested composites). Direct `Config::set` continues to return
`InvalidKey` without source context. Budget checks and charges occur before
assignment validation.

The five text and composite source builders accept an optional `label`. A
nonempty label is used verbatim as the diagnostic source identifier; an empty
label restores the prior default, and the last call wins regardless of
`file`/`content` call order. Labels need not be unique and must not contain
secrets. They are diagnostic metadata only: they are not persisted and do not
change Wire V1, source order, final protection, or budget accounting. For a
cumulative data charge in a nested load, `source_id()` identifies the source
doing the work (for example, `leaf-b`), while `source_budget_id()` identifies
the local or aggregate scope that rejected it (for example, `inner`, `outer`,
or `leaf-b`). In `test_composite_label_propagates_to_nested_budget_attribution`,
the input-byte cases report `source_id() == "leaf-b"` and respectively report
`source_budget_id() == "inner"`, `"outer"`, and `"leaf-b"`.

Source-count charges have a different active source: `source_id()` identifies
the source whose `load_into` reported the admission charge. Built-in composites
report their own descendant admissions; a custom source may report admissions
through the public `SourceLoadContext::consume_sources` method. The identifier
is therefore not necessarily a composite. `source_budget_id()` identifies the
scope that rejected the charge. In
`test_nested_composite_source_count_is_cumulative_per_scope`, an inner limit
failure reports `source_id() == "inner"` and `source_budget_id() == "inner"`;
an outer limit of 2 rejects a later descendant admission with
`source_id() == "inner"` and `source_budget_id() == "outer"`; an outer limit of
0 rejects entering the inner composite with both IDs as `"outer"`. A fixed
nesting-depth rejection instead identifies the child that
would cross the bound: `test_fixed_source_nesting_limit_and_resource_error_metadata`
reports `source_id() == "leaf"`, `source_budget_id() == "layer-255"`, and an
observed depth of 257. Source-count admission runs first, so its error can take
precedence over the depth rejection.

`PropertiesConfigSource`, `EnvConfigSource`, and `CompositeConfigSource` are
always available. TOML, YAML, and `.env` adapters are feature-gated. A composite
loads children in insertion order and merges each completed child layer into its
own layer. Later values override earlier values unless an existing property is
final. Loading and merging are transactional at the public boundary: an error
does not expose a partial source layer or partially mutate the caller's target.
Each nested composite keeps its local limits while all enclosing scopes accrue
charges for that composite and its descendants. Adding a nesting layer cannot
reset an ancestor's cumulative budgets. Every child is loaded completely before
its layer is merged: an earlier internal final conflict stops later children,
while a parse error in a later child can surface before a final conflict with
the caller's target is checked. Flattening is safe only when the shallower
layout preserves required source order, merge boundaries, final checks, and
local budget groups needed to retain intended admission limits. Removing a
redundant wrapper may change ancestor source-admission counts, so flattening
does not promise to preserve every ancestor's prior count.
`test_deep_shallow_and_flat_composites_preserve_distinct_budget_scopes` compares
a deep tree, a shallower tree that retains the necessary `inner` budget group,
and a fully flattened layout. Two three-byte leaves fail under the `inner`
limit of 3 in the first two layouts, attributed to `leaf-b`; the fully flat
layout passes its outer limit of 6. Removing only a redundant wrapper preserves
the inner budget boundary. `test_shallow_group_keeps_final_conflict_ahead_of_later_bad_leaf`
also confirms that removing a redundant wrapper keeps the same inner final
conflict ahead of a later invalid leaf.
TOML and YAML admit parser-token and parser-depth work before constructing the
backend AST, then retain the existing node, assignment, and semantic output-depth
checks during flattening. Parser depth is per input and separate from the
post-flatten depth limit. This bounds work admitted to the backend but does not
provide a strict RSS or CPU ceiling.
AST roots have depth zero; each mapping value and sequence element adds one
level, while an empty sequence adds no element depth. Custom sources may mark an
existing property final through `SourceLoadContext::set_final`; this updates
metadata without charging assignment budgets again and preserves the existing
one-way final-property rule during later merges.
TOML and YAML reject empty or otherwise invalid mapping member keys before
recursing into their values. Valid empty tables and mappings parse
successfully but produce no property and preserve no section presence: YAML
`server: {}` and TOML `[server]` both leave `contains_section("server")`
false and make `section_if_present("server")` return `None`. The ordinary
`section("server")` call can still create an empty read-only view. Empty
sequences remain explicit properties. Merging an empty mapping or table does
not clear existing descendants, and callers requiring the `server` subtree
still treat a source containing only an empty object as missing. Use an empty
sequence to clear a collection.
Properties physical lines use LF, CRLF, or CR terminators. Only ASCII space,
tab, and form feed are formatting whitespace; Unicode whitespace in keys and
values is preserved. Comment-only and otherwise value-free single YAML
documents load as empty layers, while explicit root null values remain invalid.
Source parsers attach reliable physical coordinates to `SourceParseError`,
which callers read with `ConfigError::source_location()`. The accessor returns
`None` when no reliable location is available. Lines and columns are one-based;
columns count Unicode scalar values, with TAB counting as one column. LF, CRLF,
and standalone CR delimit physical lines. TOML and YAML parser offsets are
normalized to this contract. Properties invalid-key errors carry the first
physical line of the logical assignment and no column; continued assignments
retain their first line even when continuation consumes blank lines.
`source_index()` remains the collection element index and is not a line number.
Composite loading propagates the leaf parse error and location unchanged.
TOML parser-guard spans and YAML scanner or anchor/alias markers carry
structured locations when their coordinates can be mapped reliably. Other
early scanner or guard failures with no trustworthy source coordinate remain
unlocated. Budget and I/O errors also have no source location. The
location is structured metadata only: the source text is not retained, and
parser input fragments are not added to diagnostic messages or Debug output.
Built-in text-source file reads retry `Interrupted` without charging bytes;
other I/O failures retain their source path and error kind.
Environment normalization conflicts are checked in sorted order, selecting the
group with the smallest normalized key and then its two smallest original names.
That diagnostic is deterministic for valid inputs that fit the source budget.

## Read Policy and Sections

The default `ReadPolicy` belongs to a `Config` at runtime. `read_with` creates a
borrowed view with a temporary policy, and nested sections inherit that override.
Runtime policy is not part of persisted equality or the V1 wire representation.

Defaults apply when a property is absent or effectively missing under the
active string policy, or when a custom conversion returns a `ValueMissing`
marked defaultable for conversion. Optional reads treat that conversion result
as `None`; default reads use the supplied default; candidate reads continue to
the next key. Required single-key reads preserve the original error. Ordinary
conversion errors, interpolation errors, and non-defaultable collection-item
missing errors stop the read. An explicit empty collection remains present.
Candidate groups are fully validated in input order before any lookup, then
values are selected in that order. An invalid-key error's `path()` is the
original invalid key and `candidate_paths()` is `None`; a required read whose
valid candidates are all missing reports their root-relative paths in lookup
order. Section reads resolve only relative keys beneath the section path.

With `BlankStringPolicy::TreatAsMissing`, ordinary scalar blank prechecks may
return a missing/default result before `FromConfig` starts; conversion
`max_input_bytes` does not account for that precheck. Nonblank values enter the
conversion operation and are subject to its byte limit. Structured deserialization
has a separate full-input admission check before the target visitor, including
blank members of the selected JSON value or subtree. The checks cover distinct
resource domains; conversion input limits do not claim a strict CPU-time bound.

`Config::get` remains a policy-controlled converting read. Missing errors from
the value layer preserve `ValueMissing`, the original conversion source, and
the collection index. An invalid or policy-missing collection item stops both
fallback and candidate-key search. For built-in scalar target conversion, a
concrete empty collection has no defaultable first item and therefore cannot
advance candidate lookup. This rule does not constrain custom conversions:
their defaultable `ValueMissing` may continue lookup even when the stored
collection is empty. `PropertyHasNoValue` remains only for configuration
reader policy prechecks, not as a lossy replacement for value errors.

Only conversion-missing errors whose `ValueMissing::is_defaultable_for_conversion()`
is true participate in optional/default behavior or let candidate lookup
continue. A required single-key read returns the missing conversion error;
optional and defaulted reads classify it as missing, and multi-candidate reads
may try the next key. Conversion failures, interpolation failures, and
non-defaultable collection-element missing errors stop immediately.

`ConfigReader::ensure_known_keys` is an explicit, opt-in schema check. Declared
field and open-section names are relative to the reader; reported unknown paths
are resolved to root-relative dotted configuration paths. It does not change
the permissive behavior of other reads or inspect value conversions. `usize`
implements scalar `FromConfig` by delegating to `u128` and applying a checked
platform conversion. It is a read target only; storage types and Wire V1 do not
change, and collection conversion is not added.

Each ordinary typed read has its own conversion operation. One structured Serde
materialization instead shares one `ConversionSession` across all fields, maps,
sequences, enum variants, and nested values, so its operation limits accumulate
across the complete result.

## Interpolation

Ordinary `get` and `deserialize` calls preserve `${name}` literally.
Interpolation occurs only through ordinary `*_interpolated` APIs or the
`interpolate` option of `deserialize_with`. A scoped read resolves
the current reader first, then the root configuration. The process environment
is consulted only when the policy explicitly selects
`InterpolationSources::ConfigThenEnv`; `ReadPolicy::env_friendly()` changes
conversion behavior but does not enable that fallback.

The default limits are a reference-chain depth of 64, 4,096 placeholder
expansions per read, and 1 MiB of UTF-8 output. Cycles and each exhausted resource
have structured `ConfigError` categories. Configuration allowed to choose
environment-variable names is a trust boundary. `.env` loading preserves `$NAME`
and `${NAME}` literals rather than reading the process environment implicitly,
including when comments contain quote characters. YAML anchors and aliases are
rejected from the scanner token stream before AST construction; scanner errors
fail closed, while quoted, commented, and block-scalar text is not treated as
anchor or alias tokens.

Interpolation follows references with explicit heap-backed frames instead of
one Rust call frame per reference. Frame storage grows with the active
reference chain. The existing depth, expansion, and output-byte limits still
apply; they do not promise strict process-memory or CPU ceilings.

Expansion counts accumulate across one logical read, including candidate-key
search and fields later ignored by a structured visitor. Depth is measured along
the current reference chain, and the output-byte limit applies to each expanded
value. These limits are not reset for each candidate or field.
Configuration property references are converted to text with the active
`ReadPolicy`; each such conversion is an independent operation and uses its
conversion limits. Environment fallback values are read through the process
environment API and do not enter that per-reference conversion operation.
They remain subject to interpolation output and expansion limits, and the
final requested-type conversion still uses the active conversion limits.
Interpolated string collections are expanded and converted in source order with
one shared conversion session. This returns the first substitution or
conversion error with its original source index while keeping at most one
expanded item in flight. Collection values are not split; scalar list text
continues to follow the configured splitting policy. Existing valid inputs and
public calls do not require migration.
Saved overlays are admitted against cumulative aggregate budgets, while one
parsed text input still has its own single-value limit. With cumulative
admission, a budget error may take precedence over a later parse error.

## Structured Serde

`ConfigSerdeExt` selects an exact property when one exists; otherwise it builds a
JSON-like object from descendants below the requested prefix. An exact property
and descendants at the same prefix are a `KeyConflict`. The empty prefix selects
all properties visible to the reader.

`UnknownFieldPolicy::Reject` reports sorted, root-relative paths for fields exposed when the source deserializer receives an ignored-value request, as `ConfigError::UnknownProperties`. This is not complete schema validation: flatten structs, untagged enums, and custom deserializers can buffer fields without issuing such requests, while flatten maps can consume arbitrary keys. Closed ordinary structs can use `#[serde(deny_unknown_fields)]` (including each struct payload of an untagged enum); Serde returns a sanitized deserialization error, not necessarily `UnknownProperties`. Since the attribute cannot be combined with `flatten`, applications needing a closed schema should use a closed nested struct or validate keys against their schema before deserializing. `deserialize(prefix)` defaults to no interpolation and rejected observable unknown fields;
`deserialize_with(prefix, ConfigDeserializeOptions)` allows `interpolate` and
`unknown_fields: UnknownFieldPolicy::{Reject, Ignore}`. These are the only two
structured-read entry points. Lookup,
interpolation, and conversion errors preserve configuration context, while
shape mismatches raised only by Serde become sanitized `DeserializeError` values.
The projection follows Serde's JSON-like data model and does not promise every
native rich-value conversion shape supported by `ConfigReader::get`.
Object member names are exposed to Serde's key deserializer as strings; numeric
map keys require explicit parsing by the application.
Targets requesting `deserialize_bytes` or `deserialize_byte_buf` convert the
selected value to `String` under the configured conversion rules and receive
its UTF-8 bytes. Ordinary `Vec<u8>` requests a numeric sequence instead; no
Base64 or hexadecimal decoding is implied, and third-party bytes wrappers
follow the bytes interface rather than the sequence interface.

Structured-read diagnostic paths keep ordinary member names in dotted form.
Names containing `.`, `[`, `]`, `"`, `\\`, or control characters use a
JSON-quoted bracket segment: a literal `a.b` member is `payload["a.b"]`, while
nested members remain `payload.a.b`; array positions remain `[index]`. The same
encoding applies to special segments in the selected configuration root. These
strings are diagnostic representations only and must not be passed to
`Config::get` or section lookup. Ordinary reader paths and Wire JSON Pointers
retain their existing formats. Consumers that compare special-key structured
diagnostic strings should update those comparisons; configuration keys and
query behavior do not change.

Native `HashMap<String, String>` members are visited in ascending raw-key
order during structured reads. This stabilizes errors within each such map
across independent instances. It preserves stage precedence and array order,
and does not promise the globally smallest path when multiple nested
preparation errors exist.

Interpolation scope follows the selected storage shape. Dotted descendants use
the selected subtree as the initial lookup scope. An exact structured property,
such as a JSON object, uses the calling reader's scope; object member names do
not become configuration keys. Existing root and permitted environment
fallback remains unchanged.

The prepared tree stores borrowed values, collection slices, JSON nodes, and
synthetic object indices. Node IDs index the arena and its per-node origin table;
property indexes address a separate table of borrowed source properties. A source
location identifies one original property plus typed nested key segments, so
literal dots in JSON keys remain distinct from dotted configuration paths. The
canonical requested prefix stays in `root_path` for lookup and byte offsets; a
separate encoded root is derived for structured diagnostics. The tree never
clones a complete intermediate JSON payload.
Object/object contributions with distinct leaves merge; duplicate leaves and
scalar/object conflicts fail. Interpolation overlays use typed source locations,
so literal dots in JSON keys cannot collide with nested paths. Only actual string
leaves are expanded, once per leaf; formatted URLs and other rich values do not
become interpolation input. Unchanged text stays borrowed.

Before visitors run, the complete selected input is admitted, including fields
the target ignores. Interpolated reads admit original and expanded input
independently. These passes use the reader's conversion limits but independent
counters from the shared leaf `ConversionSession`. Known numeric targets convert
from the original runtime type; `deserialize_any` uses Natural JSON categories,
including decimal text for wide integers. Scalar list splitting uses already
admitted items, and strings inside actual collections are not split again.
JSON integer literals remain exact through the signed and unsigned 128-bit
ranges. Out-of-range integer literals and non-finite floating-point values
return conversion errors; finite floats retain the existing binary
floating-point semantics. In the generic wire deserializer, schema-aware
Float32/Float64 fields use typed reads even when `serde_json/arbitrary_precision`
is unified. Arbitrary JSON-domain numbers still follow generic Serde event
semantics and may require the dedicated JSON helpers.
Policy-missing exact scalars can deserialize as `None`; missing subtree scalar
strings are omitted, while missing collection items remain errors. The public
result still requires `DeserializeOwned`.

## Wire Persistence

Serde serialization emits a deterministic V1 JSON envelope with an explicit
`version` field and lexically ordered property keys. Decoding accepts V1 and the
legacy unversioned top-level representation, validates canonical map keys and
embedded property names, and rejects unsupported versions. An absent `version`
selects the legacy unversioned path; an absent `properties` field means an empty
configuration (so both `{}` and `{"version":1}` decode as empty configs).
Runtime read policy is deliberately absent from the V1 persisted contract.
Legacy `read_options` is accepted and ignored, while V1 rejects any explicit
`read_options` field, including `null`; producers that construct a V1 envelope
manually must omit it.

Envelope `description` is optional and may be a string or `null`; the config
description is restored when present. The precheck validates present envelope
fields, including the version and description types, before typed decoding.
Property entries have their own required fields: only when `properties` is
present must every entry contain `name`, `value`, and `is_final`. Property
`description` remains optional and may be a string or `null`. The
`test_config_wire_read_options_presence_matrix` assertions cover the two minimal
accepted envelopes, `{}` and `{"version":1}`; the legacy option cases are also
accepted and ignored.

`Config::encode_json_vec` and `Config::decode_json_slice` apply the default
bounded wire profile. Their `*_with_limits` variants accept a custom
`ConfigWireLimits`. Ordinary Serde `Deserialize` bounds the decoded value but
cannot admit the original raw byte stream or lexical JSON tokens; callers must
use `decode_json_slice` for complete untrusted JSON input.

Schema-aware Float32/Float64 wire fields retain typed decoding when
`serde_json/arbitrary_precision` is unified. Arbitrary JSON-domain numbers
still follow generic Serde event semantics; use the dedicated JSON helpers
when their JSON number semantics must be preserved.

Both wire paths reject duplicate object keys before applying configuration
property-count and UTF-8 key-byte limits, and apply those domain limits before
constructing typed `Property` values. The bounded JSON entry point first
materializes a unique-key JSON tree under its JSON profile, so these domain
checks do not prevent that upstream tree from being allocated. When a property
also has an invalid value, an exceeded domain limit is reported first; with
limits satisfied, the existing Serde property error is preserved.

Bounded representation failures use
`ConfigWireDecodeError::Representation { path, reason }`. Paths are JSON
Pointers relative to the wire document, so `/properties/server.port/value`
contains a single property name with a dot; this is distinct from dotted
configuration paths. A path may include a key from the input `properties`
map before that key has passed configuration-domain validation. Pointer
segments escape `~` as `~0` and `/` as `~1`. Unknown field names and unsafe nested
segments may be omitted, so a path can stop at the document root or a parent
object. Unknown envelope fields and invalid types for present envelope fields
are identified by precheck; required property fields are checked only for
entries under a present `properties` object. A missing property `value` remains
`Representation { reason: MissingField }` at
`/properties/<property-name>/value`, as asserted by
`test_config_wire_reports_missing_property_value`. Other nested failures are
safely classified as `InvalidValue`; rejected values and underlying Serde
messages remain redacted, and paths do not claim original source coordinates.
This changes the observable business-error category from `Json(Data)` to
`Representation`; syntax, budget, and domain errors retain their separate
handling.

This persistence serialization is distinct from reading a business struct with
`ConfigSerdeExt`. No inverse business-struct flattening serializer is introduced,
and the existing Wire V1 representation is unchanged.

## Resource Budgets

The crate has separate resource domains rather than one shared counter:

| Domain | Default limits | Boundary |
| --- | --- | --- |
| Typed conversion | `qubit-datatype` `ConversionLimits::default()` | One ordinary read, or one complete structured materialization |
| Structured input admission | Reader conversion operation and structured-value limits | Complete selected input; independent original/expanded passes for interpolation |
| Interpolation | depth 64; 4,096 expansions; 1 MiB output | One interpolated read |
| Source loading | 8 MiB input; 65,536 assignments; 262,144 nodes; 1,048,576 parser tokens; parser depth 128; 256 cumulative descendant-source admissions per scope; semantic depth 64; fixed composite-dispatch depth of 256 edges | Tokens aggregate across a source and its enclosing composites; parser depth is checked per input; other cumulative dimensions use local and enclosing scopes; the fixed dispatch guard uses root depth zero and is independent of `SourceLimits` |
| JSON wire | 1 MiB input/output; depth 64; 100,000 nodes; 4,096 sequence items/map entries/properties; 256 KiB strings/object keys; 4 KiB numbers; 1 MiB payload; 256-byte property keys | One encode or decode operation |

The source-count limit is the cumulative number of descendant-source
admissions within a composite scope; the scope root itself is not counted.
Entering a nested composite costs one admission in its parent, and the nested
composite's descendants are also charged to every enclosing scope. For
`outer -> inner -> leaf-a, leaf-b`, `outer` needs a limit of 3 and `inner`
needs 2. Counting is by admission, including empty or later-overridden
sources, rather than by unique objects or final properties. A new load gets
fresh budgets. Custom sources remain responsible for reporting their own descendant-source
admissions through `SourceLoadContext::consume_sources`; such a rejection
identifies that custom source through `source_id()` and the rejecting budget
scope through `source_budget_id()`. This count is by reported admission, not
inferred from a custom source's final output layer. It limits admitted sources,
not composite nesting depth.

The [composite resource probe record](composite-resource-probe-20261106T065653653Z-81411945.md)
contains the historical RSC-R03 matrix. Its raised and unbounded 1,025-edge
chain overflow motivated a separate fixed executor guard: built-in composite
dispatch now rejects a 257th active child edge with
`SourceLimitKind::SourceNestingDepth`, even when source limits are raised or
unbounded. The root is depth zero; the guard runs after source-count admission,
so an earlier `SourceCount` error retains precedence. New supervised probes
covered 255/256/257 and 1,025-edge chains and a wide 1,025-child source across
debug/release, 2/8 MiB stacks, and default/raised/unbounded policies; tested
chains completed or returned a structured error and reached destruction.
These single-machine results do not guarantee stack safety on every platform or
for custom recursion and arbitrary source-tree destruction. Simplify deep
built-in compositions only when the resulting layout preserves source order,
necessary local budget groups, merge boundaries, and final checks. Retaining a
group keeps its local budget; fully flattening moves its leaves under the outer
budget. For example, two 3-byte leaves fail under a local 3-byte group budget
but pass under a 6-byte outer budget after flattening. This changes budget
attribution and can change which error occurs first. Keep source-count limits
finite and conservative.

Source byte, assignment, node, parser-token, and child-source charges are
cumulative and are committed to local and aggregate scopes only when every
applicable scope accepts the charge. Semantic depth and parser depth are point
limits. TOML lexer tokens (including whitespace, comments, newlines, and EOF)
and YAML scanner tokens are charged before the AST backend runs. YAML depth is
collection nesting from root zero; TOML depth is a conservative upper bound
that counts each dotted key segment as up to two levels and adds array/inline
container nesting. The parser-depth value is not equivalent to semantic
`max_nesting_depth`. Existing node, assignment, and semantic-depth budgets
still apply during flattening. Older serialized `SourceLimits` values that
omit parser fields receive the new defaults; `SourceLimits::unbounded()`
disables them. Wire budgets are independent of `SourceLimits` and read
conversion limits.
`ConfigWireLimitsBuilder::max_input_bytes` changes only the input-byte dimension
and preserves the other decode limits; `json_decode` replaces the whole profile.

### TOML/YAML parser resource limits

The [2026-11-01 measurement report](https://github.com/qubit-ltd/rs-config/blob/827e2b8ffbae88238be1aba4fd42c0922f5f86e5/doc/resource-probe-20261101T042738659Z-7be245fc.md)
It is a historical snapshot from before these reports were removed from the default branch.
It contains the complete matrix and raw process records. It reproduced a YAML
allocation abort for an 8 MiB, 4.19-million-element wide sequence under a 1 GiB
address-space cap, with roughly 613 MiB maximum RSS; lowering node/depth limits
did not prevent it. The source call order places this failure inside
`serde_norway::from_str`, before flattening, though the probe cannot identify
the scanner versus parser allocation site. A corresponding TOML sample reached
roughly 640 MiB RSS before flattening returned the configured node-limit error.
These synthetic results were measured before parser-stage admission was added.
They motivated the separate token and parser-depth budgets documented above;
they are not application SLOs and do not establish a general safety threshold.
The new checks do not bound memory allocated for one scanner token, CPU time,
or the AST cost of input that passes admission. They are also disabled when a
caller uses `SourceLimits::unbounded()`.

The [resource probe](../examples/config_source_resource_probe.rs) provides an
optional manual entry point. For `wide`, `SIZE` is the number of array elements;
use the reported `input_bytes` for the generated input size. A `load` run may
exit nonzero when a resource limit rejects the input, while `generate-only`
only generates it and does not load the configuration:

```bash
cargo run --locked --example config_source_resource_probe --features formats -- toml wide 524288 16 8 load
cargo run --locked --example config_source_resource_probe --features formats -- yaml wide 524288 16 8 generate-only
```

The follow-up acceptance record is kept in
[`resource-probe-20261101T124404Z-rsc101.md`](https://github.com/qubit-ltd/rs-config/blob/827e2b8ffbae88238be1aba4fd42c0922f5f86e5/doc/resource-probe-20261101T124404Z-rsc101.md).
The probe reports the actual error dimension and process RSS; a passing result
is specific to the recorded toolchain, machine, input, and limits.

## Feature Boundaries

The default feature set is empty. Core storage, readers, properties,
`.properties`, process-environment, and composite sources remain available
without optional features.

| Feature | Boundary |
| --- | --- |
| `bigdecimal`, `time`, `num-bigint`, `url` | Enable the corresponding rich value and conversion support |
| `env-file`, `toml`, `yaml` | Enable the corresponding format source and convenience constructor |
| `rich-types` | Enables all four rich-value features |
| `formats` | Enables all three optional format sources |
| `full` | Enables both `rich-types` and `formats` |

Applications should enable only the surfaces they use and depend directly on
`serde`, `serde_json`, or `qubit-datatype` when application code imports those
crates' APIs.

## Downstream Compatibility Commitments

Downstream code may rely on the public typed-read combinations, strict relative
section semantics, caller-ordered candidate keys, source ordering and final-value
protection, opt-in interpolation, stable error categories and accessors, declared
feature gates, and V1 wire decoding together with legacy unversioned decoding.

Compatibility does not extend to private module layout, exact error display text,
third-party `ConfigReader` implementations, `dyn ConfigReader`, implicit
environment interpolation, asynchronous loading, reload orchestration, or a
schema DSL. Error enums are non-exhaustive; downstream logic should branch on
`ConfigErrorKind` and context accessors such as `path()`, `candidate_paths()`,
`source_id()`, `source_budget_id()`, and `budget_error()`.

### Migration Notes

For the current upgrade, see the user guide's [qubit-config 0.15 to 0.16 migration](user_guide.md#migrating-from-qubit-config-015-to-016). The separate [0.14 migration](user_guide.md#migrating-from-qubit-config-014) remains for older applications. A dependency graph may contain multiple major/minor crate versions; public `Config` and `ConfigReader` types from different versions cannot cross those boundaries.

The 0.16 time integration replaces the former Chrono feature with `time`. The type mapping is `NaiveDate` → `Date`, `NaiveTime` → `Time`, `NaiveDateTime` → `PrimitiveDateTime`, and `DateTime<Utc>` → `UtcDateTime`. Native getters convert these values directly; structured Serde fields need explicit string parsing adapters because the target types request tuple shapes. Wire V1 retains its schema and historical fractional-second widths, accepts the valid transition-era short forms, and rejects legacy values outside the new type's range rather than truncating them. Source-workspace revision and sibling-path details, together with the current six downstream manifest states, are maintained in the user guide.

Check TOML/YAML mapping member names for empty or invalid dotted keys during
upgrade. Such input is now rejected as a source parse error before recursion;
valid empty objects remain supported. When normalized environment names
conflict, the error remains `KeyConflict`, but now consistently reports the
group with the smallest normalized key and its two smallest original names.
These notes describe the library contract and do not claim validation across
all downstream applications.

Historical pre-0.16 design note: `ConfigError::SourceParseError` gained the public `location` field during the 0.15 development cycle.
This changes the public enum-variant layout compared with the pre-0.15
development baseline and is a source compatibility break for direct
construction and exhaustive field destructuring. Direct construction must
specify `location: None` when no coordinate is known; exhaustive destructuring
should add `..` or bind `location`. A `{ .. }` match needs no change. The
release status and migration target in this note are historical; for the
current supported contract, use the 0.16 API documentation and migration guide.

The rs-http configuration adapter delegates unknown-key checks and `usize`
reads to `ConfigReader`. An integer above the platform `usize` range now
surfaces as `PlatformIntegerOutOfRange` (`Conversion`), mapped to
`HttpConfigErrorKind::TypeError`; this intentionally replaces the former
32-bit helper-specific `DeserializeError` category. Successful values and
helper signatures remain unchanged.

See the [user guide](user_guide.md), [API documentation](https://docs.rs/qubit-config),
and [project README](../README.md) for the supported usage surface.
