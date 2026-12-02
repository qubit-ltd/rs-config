// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Tracks physical-line state while removing dotenv inline comments.

use super::dotenv_line_state::DotenvLineState;

/// Tracks the scanner state needed to resume comment normalization.
#[derive(Debug, Clone, Copy)]
pub(in crate::source) struct DotenvCommentState {
    /// Quote and escape state used to find logical-line boundaries.
    pub(in crate::source) line: DotenvLineState,
    /// Whether the current physical line is inside an inline comment.
    pub(in crate::source) in_comment: bool,
    /// Whether the first assignment delimiter has been consumed.
    pub(in crate::source) assignment_seen: bool,
    /// Whether the assignment has no value characters yet.
    pub(in crate::source) empty_rhs: bool,
    /// Byte offset of the current physical line start.
    pub(in crate::source) physical_line_start: usize,
}

impl Default for DotenvCommentState {
    /// Creates an initial scanner state at the start of an input.
    ///
    /// # Returns
    ///
    /// A scanner with no comment, assignment, or value in progress.
    fn default() -> Self {
        Self {
            line: DotenvLineState::Complete,
            in_comment: false,
            assignment_seen: false,
            empty_rhs: false,
            physical_line_start: 0,
        }
    }
}
