// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================

pub(super) mod cumulative_dimension;
#[cfg(feature = "env-file")]
pub(super) mod dotenv_comment_state;
#[cfg(feature = "env-file")]
pub(super) mod dotenv_line_state;
pub(super) mod properties_syntax;
pub(super) mod source_load_budget;
pub(super) mod text_location;
#[cfg(feature = "toml")]
pub(super) mod toml_parser_depth;
#[cfg(feature = "toml")]
pub(super) mod toml_parser_guard;
#[cfg(feature = "yaml")]
pub(super) mod yaml_alias_guard;
