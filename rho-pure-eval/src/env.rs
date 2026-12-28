//! De Bruijn lookup environment.
//!
//! `Env<A>` is a persistent stack of bindings indexed by absolute position.
//! `put` pushes at the next level; `get` resolves a de Bruijn index `k` to
//! position `(level + shift) - k - 1`, so the most recently pushed binding is
//! `k = 0`. `shift` lets a sub-evaluator see all prior bindings without
//! rebinding indices. Clones share structure, so handing an environment to a
//! sub-evaluation does not copy its bindings.

use std::sync::Arc;

use imbl::Vector;

#[derive(Clone, Debug)]
pub struct Env<A: Clone> {
    bindings: Vector<Arc<A>>,
    pub shift: i32,
}

impl<A: Clone> Default for Env<A> {
    fn default() -> Self { Self::new() }
}

impl<A: Clone> Env<A> {
    pub fn new() -> Env<A> {
        Env {
            bindings: Vector::new(),
            shift: 0,
        }
    }

    /// The number of bindings pushed so far.
    pub fn level(&self) -> i32 {
        i32::try_from(self.bindings.len()).expect("environment depth fits in i32")
    }

    pub fn put(mut self, a: A) -> Env<A> {
        self.bindings.push_back(Arc::new(a));
        self
    }

    /// Push every `a` from `bindings` as if `put` had been called in order.
    /// Avoids the per-step accumulator rewrap that a `fold(env.clone(), ..)`
    /// pays for large match free-counts or long `new` lists.
    pub fn extended<I: IntoIterator<Item = A>>(&self, bindings: I) -> Env<A> {
        let mut out = self.clone();
        out.bindings.extend(bindings.into_iter().map(Arc::new));
        out
    }

    pub fn get(&self, k: &i32) -> Option<A> {
        let position = self.level() + self.shift - k - 1;
        usize::try_from(position)
            .ok()
            .and_then(|position| self.bindings.get(position))
            .map(|binding| A::clone(binding))
    }

    pub fn shift(&self, j: i32) -> Env<A> {
        Env {
            bindings: self.bindings.clone(),
            shift: self.shift + j,
        }
    }
}

#[cfg(test)]
mod tests {
    use imbl::Vector;
    use proptest::prelude::*;

    use super::Env;

    #[derive(Clone, Debug)]
    struct OldEnv<A: Clone> {
        bindings: Vector<A>,
        shift: i32,
    }

    impl<A: Clone> OldEnv<A> {
        fn new() -> OldEnv<A> {
            OldEnv {
                bindings: Vector::new(),
                shift: 0,
            }
        }

        fn level(&self) -> i32 {
            i32::try_from(self.bindings.len()).expect("environment depth fits in i32")
        }

        fn put(mut self, a: A) -> OldEnv<A> {
            self.bindings.push_back(a);
            self
        }

        fn extended<I: IntoIterator<Item = A>>(&self, bindings: I) -> OldEnv<A> {
            let mut out = self.clone();
            out.bindings.extend(bindings);
            out
        }

        fn get(&self, k: &i32) -> Option<A> {
            let position = self.level() + self.shift - k - 1;
            usize::try_from(position)
                .ok()
                .and_then(|position| self.bindings.get(position))
                .cloned()
        }

        fn shift(&self, j: i32) -> OldEnv<A> {
            OldEnv {
                bindings: self.bindings.clone(),
                shift: self.shift + j,
            }
        }
    }

    #[derive(Clone, Debug)]
    enum Step {
        Put(String),
        Extended(Vec<String>),
        Shift(i32),
        Fork(usize),
        Default,
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            4 => "[a-z]{0,6}".prop_map(Step::Put),
            2 => prop::collection::vec("[a-z]{0,6}", 0..80).prop_map(Step::Extended),
            2 => (-70i32..70).prop_map(Step::Shift),
            2 => (0usize..8).prop_map(Step::Fork),
            1 => Just(Step::Default),
        ]
    }

    fn same(new: &Env<String>, old: &OldEnv<String>) -> Result<(), TestCaseError> {
        prop_assert_eq!(new.level(), old.level());
        prop_assert_eq!(new.shift, old.shift);
        let reach = old.level() + old.shift.abs() + 3;
        for k in -reach..=reach {
            prop_assert_eq!(new.get(&k), old.get(&k));
        }
        prop_assert_eq!(
            format!("{:?}", new),
            format!("{:?}", old).replacen("OldEnv", "Env", 1)
        );
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 512,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn every_method_agrees_with_the_old_implementation(
            steps in prop::collection::vec(step(), 0..60)
        ) {
            let mut kept: Vec<(Env<String>, OldEnv<String>)> =
                vec![(Env::new(), OldEnv::new())];
            let mut new = Env::<String>::new();
            let mut old = OldEnv::<String>::new();
            for step in steps {
                match step {
                    Step::Put(a) => {
                        new = new.put(a.clone());
                        old = old.put(a);
                    }
                    Step::Extended(items) => {
                        new = new.extended(items.clone());
                        old = old.extended(items);
                    }
                    Step::Shift(j) => {
                        new = new.shift(j);
                        old = old.shift(j);
                    }
                    Step::Fork(at) => {
                        kept.push((new.clone(), old.clone()));
                        let (kept_new, kept_old) = &kept[at % kept.len()];
                        new = kept_new.clone();
                        old = kept_old.clone();
                    }
                    Step::Default => {
                        new = Env::default();
                        old = OldEnv::new();
                    }
                }
                same(&new, &old)?;
                for (kept_new, kept_old) in &kept {
                    same(kept_new, kept_old)?;
                }
            }
        }
    }

    #[test]
    fn a_push_to_a_shared_environment_shares_the_terms() {
        let base = Env::<String>::new().extended((0..100).map(|i| i.to_string()));
        let pushed = base.clone().put("x".to_string());
        for (before, after) in base.bindings.iter().zip(pushed.bindings.iter()) {
            assert!(std::sync::Arc::ptr_eq(before, after));
        }
        assert_eq!(base.level(), 100);
        assert_eq!(pushed.level(), 101);
        assert_eq!(pushed.get(&0), Some("x".to_string()));
        assert_eq!(base.get(&0), Some("99".to_string()));
    }
}
