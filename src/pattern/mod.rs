//! Byte patterns for [`BufInput::peek_pattern`](crate::BufInput::peek_pattern).

pub mod automation;

use bufinput_pattern_core::{RuleKind, RuleNode};

pub use automation::{Pattern, Transition};
pub use bufinput_pattern_core::Quantifier;

/// A rule tree that can be compiled into a [`Pattern`].
pub enum Rule {
    /// Matches one specific byte.
    Byte(u8),
    /// Matches one byte accepted by a predicate.
    Class(fn(u8) -> bool),
    /// Matches each rule in order. An empty sequence matches zero bytes.
    Sequence(Vec<Rule>),
    /// Matches any alternative. An empty list never matches.
    Either(Vec<Rule>),
    /// Matches the same rule according to a quantifier.
    Repeat(Box<Rule>, Quantifier),
}

impl RuleNode for Rule {
    type Predicate = fn(u8) -> bool;

    fn kind(&self) -> RuleKind<'_, Self, Self::Predicate> {
        match self {
            Self::Byte(byte) => RuleKind::Byte(*byte),
            Self::Class(accepts) => RuleKind::Class(accepts),
            Self::Sequence(rules) => RuleKind::Sequence(rules),
            Self::Either(rules) => RuleKind::Either(rules),
            Self::Repeat(rule, quantifier) => RuleKind::Repeat(rule, quantifier),
        }
    }
}
