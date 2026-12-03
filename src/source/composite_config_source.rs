// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Implementation of a source that combines multiple configuration layers.

use super::ConfigSource;
use super::SourceLimits;
use super::SourceLoadContext;
use crate::ConfigResult;

// Defines CompositeConfigSource construction without exposing its stored
// fields.
#[path = "composite_config_source_builder.rs"]
mod composite_config_source_builder;
pub use composite_config_source_builder::CompositeConfigSourceBuilder;

/// Loads configuration layers in insertion order and merges them into one
/// result.
///
/// Sources are loaded in the order supplied through
/// [`CompositeConfigSourceBuilder::add_source`]. Later values override earlier
/// values for the same key, except that a value marked as final cannot be
/// overridden. If any source fails to load or the merge fails,
/// [`ConfigSource::load`] returns an error and does not return a partially
/// merged configuration.
///
/// Each child source's local limits and the composite's aggregate
/// [`SourceLimits`] apply during loading. Property limits count assignments
/// cumulatively across the composite, including assignments later overridden
/// by another source; they do not count only the distinct keys in the final
/// configuration. Configure aggregate limits with
/// [`CompositeConfigSourceBuilder::limits`].
/// Nested composites retain each inner scope's local budget while every
/// enclosing scope also accumulates charges for the nested composite and its
/// descendants. Splitting sources into another composite therefore does not
/// reset an ancestor's byte, assignment, node, parser-token, or source-count
/// budget. The merge boundary also matters: each child is loaded completely
/// before its layer is merged, so a later child-load error can occur before a
/// conflict with a final property in the caller's target is checked. Flatten
/// deep compositions only when the resulting layout preserves the required
/// source order, necessary local budget groups, merge boundaries, and
/// final-property checks. Removing a group changes which inputs are charged
/// together and can change budget attribution and which child error is observed
/// first. For example, two 3-byte leaves fail under a retained local 3-byte
/// budget but pass when flattened under an outer 6-byte budget.
/// Source-count limits count cumulative descendant-source admissions within
/// each scope. The scope root itself is not counted, but a nested composite
/// and each source it admits are counted by the outer scope. A custom source
/// that performs source admissions must report them through
/// [`SourceLoadContext::consume_sources`].
/// The executor also limits active nested composite dispatch to 256 child
/// edges, with the root source at depth zero. This fixed guard reports
/// [`crate::ConfigError::SourceLimitExceeded`] with
/// [`crate::source::SourceLimitKind::SourceNestingDepth`] and cannot be
/// disabled by raising `max_sources` or using [`SourceLimits::unbounded`].
/// Remove redundant wrappers from deep source chains when they exceed this
/// bound, while retaining required local budget groups, source order, merge
/// boundaries, and final checks. A retained group keeps its local budget;
/// fully flattening moves its leaves under the outer budget. The guard does
/// not control recursion performed by custom sources outside this executor.
///
/// # Examples
///
/// ```rust
/// use qubit_config::ConfigError;
/// use qubit_config::source::{
///     CompositeConfigSource, ConfigSource, PropertiesConfigSource, SourceLimits,
/// };
///
/// let source = CompositeConfigSource::builder()
///     .add_source(PropertiesConfigSource::from_content("port=8080"))
///     .add_source(PropertiesConfigSource::from_content("port=9090"))
///     .build();
/// let config = source.load()?;
/// assert_eq!(config.get::<u16>("port")?, 9090);
///
/// let limited = CompositeConfigSource::builder()
///     .limits(SourceLimits::builder().max_properties(1).build())
///     .add_source(PropertiesConfigSource::from_content("a=1"))
///     .add_source(PropertiesConfigSource::from_content("b=2"))
///     .build();
/// assert!(matches!(
///     limited.load(),
///     Err(ConfigError::SourceLimitExceeded { .. })
/// ));
/// # Ok::<(), ConfigError>(())
/// ```
#[must_use = "use the returned value"]
pub struct CompositeConfigSource {
    /// Sources applied in insertion order.
    sources: Vec<Box<dyn ConfigSource>>,
    /// Aggregate limits applied to the composite load.
    limits: SourceLimits,
    /// Optional diagnostic label for this composite.
    label: Option<String>,
}

impl CompositeConfigSource {
    /// Creates a builder initialized with an empty composite source.
    ///
    /// # Returns
    ///
    /// A builder with no sources and default aggregate limits.
    #[inline]
    pub fn builder() -> CompositeConfigSourceBuilder {
        CompositeConfigSourceBuilder::new()
    }

    /// Creates a new empty `CompositeConfigSource`.
    ///
    /// # Returns
    ///
    /// An empty composite with no inner sources.
    #[inline]
    pub fn new() -> Self {
        Self::builder().build()
    }

    /// Returns the number of sources in this composite.
    ///
    /// # Returns
    ///
    /// The length of the internal source list.
    #[inline(always)]
    #[must_use = "use the returned value"]
    pub fn len(&self) -> usize {
        self.sources.len()
    }

    /// Returns `true` if this composite has no sources.
    ///
    /// # Returns
    ///
    /// `true` when [`Self::len`] is zero.
    #[inline(always)]
    #[must_use = "use the returned value"]
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    /// Adds a configuration source.
    ///
    /// Sources are applied in the order they are added. Later sources override
    /// earlier sources for the same key.
    ///
    /// # Type Parameters
    ///
    /// * `S` - Source type whose configuration data is loaded.
    ///
    /// # Parameters
    ///
    /// * `source` - The configuration source to add.
    ///
    /// # Returns
    ///
    /// `self` for method chaining.
    #[inline]
    pub fn add<S: ConfigSource + 'static>(&mut self, source: S) -> &mut Self {
        self.sources.push(Box::new(source));
        self
    }
}

impl Default for CompositeConfigSource {
    /// Creates the default value for this type.
    ///
    /// # Returns
    ///
    /// An empty composite source with default aggregate limits.
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl ConfigSource for CompositeConfigSource {
    /// Returns the stable identifier used to report this source during loading.
    ///
    /// # Returns
    ///
    /// The configured label, or the default composite-source identifier.
    fn source_id(&self) -> String {
        self.label
            .clone()
            .unwrap_or_else(|| "composite configuration source".to_string())
    }

    /// Returns the resource limits applied to one load of this source.
    ///
    /// # Returns
    ///
    /// The aggregate limits configured for this composite.
    fn limits(&self) -> SourceLimits {
        self.limits
    }

    /// Loads source data into the executor-provided context.
    ///
    /// # Parameters
    ///
    /// * `context` - Context for charging resource use and writing the source
    ///   layer.
    ///
    /// # Returns
    ///
    /// `Ok(())` after all child layers have been merged into the context.
    ///
    /// # Errors
    ///
    /// Returns the first error from source accounting, child loading, or layer
    /// merging. A failed child layer is not merged into the context.
    fn load_into(&self, context: &mut SourceLoadContext<'_>) -> ConfigResult<()> {
        for source in &self.sources {
            context.consume_sources(1)?;
            let source_id = source.source_id();
            context.check_next_source_nesting(&source_id)?;
            let layer = {
                let mut child = context.child(source_id.clone(), source.limits());
                source.load_into(&mut child)?;
                child.finish()
            };
            context.merge_layer(layer, &source_id)?;
        }
        Ok(())
    }
}
