//! Compiled byte patterns.

use bufinput_pattern_core::Automaton;

use super::Rule;
use crate::Error;

/// An outgoing edge in a [`Pattern`] that can be used in a static table.
pub type Transition = bufinput_pattern_core::Transition;

/// A compiled byte pattern that can be reused across inputs.
pub struct Pattern {
    states: States,
    start: usize,
    accept: usize,
}

enum States {
    Owned(Vec<Vec<Transition>>),
    Static(&'static [&'static [Transition]]),
}

impl States {
    fn len(&self) -> usize {
        match self {
            Self::Owned(states) => states.len(),
            Self::Static(states) => states.len(),
        }
    }

    fn transitions(&self, state: usize) -> &[Transition] {
        match self {
            Self::Owned(states) => &states[state],
            Self::Static(states) => states[state],
        }
    }
}

impl Pattern {
    /// Compiles a rule into an automaton. The result does not borrow the rule.
    pub fn compile(rule: &Rule) -> Self {
        let Automaton {
            states,
            start,
            accept,
        } = Automaton::compile(rule);
        Self {
            states: States::Owned(states),
            start,
            accept,
        }
    }

    /// Creates a pattern from a precompiled transition table without allocating.
    ///
    /// The table has one row per state. It is borrowed for the life of the
    /// program and never copied. Use a constant or static declaration to
    /// validate the table at compile time.
    ///
    /// # Panics
    ///
    /// Panics if `start`, `accept`, or any transition destination is out of bounds.
    ///
    /// # Examples
    ///
    /// ```
    /// use bufinput::{BufInput, pattern::{Pattern, Transition}};
    ///
    /// static A: Pattern = Pattern::from_static(
    ///     &[&[Transition::Byte { byte: b'A', to: 1 }], &[]],
    ///     0,
    ///     1,
    /// );
    /// let mut input = BufInput::new(&b"A!"[..]);
    /// assert_eq!(input.peek_pattern(&A, 1).unwrap().unwrap(), b"A");
    /// ```
    pub const fn from_static(
        states: &'static [&'static [Transition]],
        start: usize,
        accept: usize,
    ) -> Self {
        assert!(start < states.len(), "pattern start state is out of bounds");
        assert!(
            accept < states.len(),
            "pattern accept state is out of bounds"
        );
        let mut state = 0;
        while state < states.len() {
            let transitions = states[state];
            let mut index = 0;
            while index < transitions.len() {
                assert!(
                    transitions[index].target() < states.len(),
                    "pattern transition target is out of bounds"
                );
                index += 1;
            }
            state += 1;
        }
        Self {
            states: States::Static(states),
            start,
            accept,
        }
    }

    pub(crate) fn match_len(
        &self,
        mut peek: impl FnMut(usize) -> Result<Option<u8>, Error>,
        max_len: usize,
    ) -> Result<Option<usize>, Error> {
        let mut active = Vec::new();
        let mut next = Vec::new();
        let mut visited = vec![false; self.states.len()];
        self.add_closure(self.start, &mut active, &mut visited);

        let mut offset = 0;
        loop {
            let matched = visited[self.accept].then_some(offset);

            active.retain(|&state| {
                self.states
                    .transitions(state)
                    .iter()
                    .any(|edge| !matches!(edge, Transition::Epsilon { .. }))
            });
            if active.is_empty() {
                return Ok(matched);
            }
            let Some(byte) = peek(offset)? else {
                return Ok(matched);
            };

            next.clear();
            visited.fill(false);
            for &state in &active {
                for edge in self.states.transitions(state) {
                    let to = match *edge {
                        Transition::Byte { byte: expected, to } if byte == expected => to,
                        Transition::Class { accepts, to } if accepts(byte) => to,
                        _ => continue,
                    };
                    self.add_closure(to, &mut next, &mut visited);
                }
            }
            if next.is_empty() {
                return Ok(matched);
            }
            if offset == max_len {
                return Err(Error::OutputTooSmall);
            }
            std::mem::swap(&mut active, &mut next);
            offset += 1;
        }
    }

    // Adds the seed and all states reachable without consuming a byte.
    // The active list doubles as the queue, and `visited` breaks epsilon cycles.
    fn add_closure(&self, seed: usize, active: &mut Vec<usize>, visited: &mut [bool]) {
        if visited[seed] {
            return;
        }
        let mut index = active.len();
        visited[seed] = true;
        active.push(seed);

        while let Some(&state) = active.get(index) {
            for edge in self.states.transitions(state) {
                if let Transition::Epsilon { to } = *edge
                    && !visited[to]
                {
                    visited[to] = true;
                    active.push(to);
                }
            }
            index += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Pattern, Transition};

    #[test]
    #[should_panic(expected = "pattern transition target is out of bounds")]
    fn from_static_rejects_invalid_transitions() {
        Pattern::from_static(&[&[Transition::Epsilon { to: 1 }]], 0, 0);
    }
}
