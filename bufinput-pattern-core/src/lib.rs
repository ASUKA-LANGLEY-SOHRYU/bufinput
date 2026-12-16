//! Shared compiler for byte-pattern automata.

/// A node in a rule tree that the compiler can inspect.
///
/// A runtime rule can carry a function pointer for a class, while a code
/// generator can carry the expression for a predicate.
pub trait RuleNode: Sized {
    type Predicate: Clone;

    fn kind(&self) -> RuleKind<'_, Self, Self::Predicate>;
}

/// A borrowed view of a node without requiring a specific rule tree type.
pub enum RuleKind<'a, R, P> {
    /// Matches one specific byte.
    Byte(u8),
    /// Matches one byte accepted by a predicate.
    Class(&'a P),
    /// Matches each rule in order. An empty sequence matches zero bytes.
    Sequence(&'a [R]),
    /// Matches any alternative. An empty list never matches.
    Either(&'a [R]),
    /// Matches the same rule according to a quantifier.
    Repeat(&'a R, &'a Quantifier),
}

/// How many times a rule may match.
pub enum Quantifier {
    /// Zero or one match (`?`).
    Optional,
    /// One or more matches (`+`).
    OneOrMore,
    /// Zero or more matches (`*`).
    ZeroOrMore,
}

/// An outgoing edge of a state in a byte-pattern automaton.
pub enum Transition<P = fn(u8) -> bool> {
    /// Moves to `to` without consuming a byte.
    Epsilon { to: usize },
    /// Moves to `to` by consuming `byte`.
    Byte { byte: u8, to: usize },
    /// Moves to `to` by consuming a byte accepted by `accepts`.
    Class { accepts: P, to: usize },
}

impl<P> Transition<P> {
    /// Returns the index of the destination state.
    pub const fn target(&self) -> usize {
        match self {
            Self::Epsilon { to } | Self::Byte { to, .. } | Self::Class { to, .. } => *to,
        }
    }
}

/// An automaton whose states are indexed by their position in `states`.
pub struct Automaton<P> {
    pub states: Vec<Vec<Transition<P>>>,
    pub start: usize,
    pub accept: usize,
}

impl<P: Clone> Automaton<P> {
    /// Compiles a rule into an automaton without evaluating its predicates.
    pub fn compile(rule: &impl RuleNode<Predicate = P>) -> Self {
        let mut automaton = Self {
            states: vec![Vec::new(), Vec::new()],
            start: 0,
            accept: 1,
        };
        automaton.emit(rule, automaton.start, automaton.accept);
        automaton.remove_dead_transitions();
        automaton
    }

    fn remove_dead_transitions(&mut self) {
        let mut predecessors = vec![Vec::new(); self.states.len()];
        for (from, transitions) in self.states.iter().enumerate() {
            for transition in transitions {
                predecessors[transition.target()].push(from);
            }
        }

        // A transition can continue a match only if its destination can reach acceptance.
        let mut can_reach_accept = vec![false; self.states.len()];
        can_reach_accept[self.accept] = true;
        let mut pending = vec![self.accept];
        while let Some(state) = pending.pop() {
            for &from in &predecessors[state] {
                if !can_reach_accept[from] {
                    can_reach_accept[from] = true;
                    pending.push(from);
                }
            }
        }

        for transitions in &mut self.states {
            transitions.retain(|transition| can_reach_accept[transition.target()]);
        }
    }

    fn new_state(&mut self) -> usize {
        let state = self.states.len();
        self.states.push(Vec::new());
        state
    }

    fn connect(&mut self, from: usize, to: usize) {
        self.states[from].push(Transition::Epsilon { to });
    }

    fn emit(&mut self, rule: &impl RuleNode<Predicate = P>, from: usize, to: usize) {
        match rule.kind() {
            RuleKind::Byte(byte) => self.states[from].push(Transition::Byte { byte, to }),
            RuleKind::Class(accepts) => self.states[from].push(Transition::Class {
                accepts: accepts.clone(),
                to,
            }),
            RuleKind::Sequence(rules) => {
                let Some((last, prefix)) = rules.split_last() else {
                    self.connect(from, to);
                    return;
                };
                let mut current = from;
                for child in prefix {
                    let next = self.new_state();
                    self.emit(child, current, next);
                    current = next;
                }
                self.emit(last, current, to);
            }
            RuleKind::Either(rules) => {
                for child in rules {
                    self.emit(child, from, to);
                }
            }
            RuleKind::Repeat(child, quantifier) => {
                // Keep the loop inside the repetition, away from adjacent rules.
                let entry = self.new_state();
                let exit = self.new_state();
                self.connect(from, entry);
                self.emit(child, entry, exit);
                self.connect(exit, to);

                if matches!(quantifier, Quantifier::Optional | Quantifier::ZeroOrMore) {
                    self.connect(from, to);
                }
                if matches!(quantifier, Quantifier::OneOrMore | Quantifier::ZeroOrMore) {
                    self.connect(exit, entry);
                }
            }
        }
    }
}
