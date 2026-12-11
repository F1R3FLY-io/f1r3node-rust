//! Matching for the native spaces (P4 design B.5).
//!
//! A space binds with the injected matcher of its host (`SpaceStoreHandle::matcher`): the same
//! `Match` implementation that host play and replay use, never a hard-wired one. It calls `get`,
//! as the host does. Matching is synchronous, so a space job awaits between `begin` and `commit`
//! only to take the stripes of phase B.
//!
//! The search of a space tests only the `where` guard of a continuation, with `guard_holds`
//! (cost mapping C1.2, base edit E8). On `ca-canary`, `Match::check_commit` also takes the meter
//! hold of the COMM in play under the v6 meter, and no code releases a hold. A space plan can drop
//! a fire that it chose and stage again, so a hold in its search could outlive its fire. The
//! commit of the transaction takes the holds of its COMMs instead, all or nothing. The search
//! charge of each row is the charge of its host operation (C1.5).
//!
//! A datum is matched without its envelope (`record::unwrap_datum`), with its random state and
//! its seal.

use std::sync::Arc;

use models::rhoapi::{BindPattern, ListParWithRandom, TaggedContinuation};
use rspace_plus_plus::rspace::r#match::Match;

use super::agent::SpaceEnv;
use crate::rust::interpreter::matcher::r#match::guard_holds;

/// The injected matcher of a host store.
pub type ParMatcher = Arc<Box<dyn Match<BindPattern, ListParWithRandom, TaggedContinuation>>>;

/// The matcher of one space job.
pub struct SpaceMatcher {
    matcher: ParMatcher,
}

impl SpaceMatcher {
    /// The injected matcher of the host of `env`.
    pub fn new(env: &SpaceEnv) -> Self {
        Self {
            matcher: env.store.matcher(),
        }
    }

    /// The spatial match of `pattern` against `data`: the bound values in binder order with the
    /// random state and the seal of `data`, or `None`.
    pub fn bind(
        &self,
        pattern: &BindPattern,
        data: &ListParWithRandom,
    ) -> Option<ListParWithRandom> {
        self.matcher.get(pattern, data)
    }

    /// The `where` guard of `continuation` over the bound values `matched` of its one bind, as
    /// `check_commit` tests it, without the meter hold (C1.2). A continuation without a guard
    /// admits every match. The check reads `matched` in place.
    pub fn admits(&self, continuation: &TaggedContinuation, matched: &ListParWithRandom) -> bool {
        guard_holds(continuation, std::slice::from_ref(matched))
    }

    /// The `where` guard of `continuation` over the bound values `matched` of all its binds, in
    /// the bind order of its receive (decision 37: one check, after every bind matched), without
    /// the meter hold (C1.2). A continuation without a guard admits every match. The check reads
    /// `matched` as the host reads the matches of a join.
    pub fn admits_all(
        &self,
        continuation: &TaggedContinuation,
        matched: &[ListParWithRandom],
    ) -> bool {
        guard_holds(continuation, matched)
    }

    /// The match of one bind: the spatial match of `pattern` against `data`, then the guard of
    /// `continuation`. `None` when either refuses.
    pub fn matches(
        &self,
        pattern: &BindPattern,
        data: &ListParWithRandom,
        continuation: &TaggedContinuation,
    ) -> Option<ListParWithRandom> {
        let matched = self.bind(pattern, data)?;
        match self.admits(continuation, &matched) {
            true => Some(matched),
            false => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use models::rhoapi::tagged_continuation::TaggedCont;
    use models::rhoapi::{Par, ParWithRandom};
    use models::rust::utils::{new_freevar_par, new_gbool_par, new_gint_par};
    use rspace_plus_plus::rspace::rspace::RSpace;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
    use rspace_plus_plus::rspace::space_store_handle::SpaceStoreHandle;

    use super::*;
    use crate::rust::interpreter::accounting::costs::Cost;
    use crate::rust::interpreter::accounting::CostManager;
    use crate::rust::interpreter::matcher::r#match::Matcher;
    use crate::rust::interpreter::reified::charges::JobCharges;

    async fn env() -> SpaceEnv {
        let mut stores = InMemoryStoreManager::new();
        let host = RSpace::<Par, BindPattern, ListParWithRandom, TaggedContinuation>::create(
            stores.r_space_stores().await.expect("in-memory stores"),
            Arc::new(Box::new(Matcher)),
        )
        .expect("an in-memory space");
        SpaceEnv {
            store: SpaceStoreHandle::new(host),
            cost: CostManager::new(Cost::create(1_000, "space matching test")),
            charges: JobCharges::new(),
            volatile: Default::default(),
            origin: Default::default(),
        }
    }

    fn any() -> BindPattern {
        BindPattern {
            patterns: vec![new_freevar_par(0, Vec::new())],
            remainder: None,
            free_count: 1,
        }
    }

    fn exactly(value: i64) -> BindPattern {
        BindPattern {
            patterns: vec![new_gint_par(value, Vec::new(), false)],
            remainder: None,
            free_count: 0,
        }
    }

    fn datum(value: i64) -> ListParWithRandom {
        ListParWithRandom {
            pars: vec![new_gint_par(value, Vec::new(), false)],
            random_state: vec![value as u8],
            seal: None,
        }
    }

    fn continuation(guard: Option<Par>) -> TaggedContinuation {
        TaggedContinuation {
            tagged_cont: Some(TaggedCont::ParBody(ParWithRandom {
                body: Some(Par::default()),
                random_state: Vec::new(),
            })),
            guard,
            seal: None,
        }
    }

    #[tokio::test]
    async fn space_matching_binds_with_the_injected_matcher() {
        let env = env().await;
        let matcher = SpaceMatcher::new(&env);
        let bound = matcher.bind(&any(), &datum(5));
        assert_eq!(bound, Matcher.get(&any(), &datum(5)));
        let bound = bound.expect("a free variable binds the datum");
        assert_eq!(bound.pars, datum(5).pars);
        assert_eq!(bound.random_state, datum(5).random_state);
        assert_eq!(
            matcher.bind(&exactly(6), &datum(5)),
            None,
            "a mismatch binds nothing"
        );
        assert_eq!(
            matcher.matches(&exactly(5), &datum(5), &continuation(None)),
            Some(ListParWithRandom {
                pars: Vec::new(),
                ..datum(5)
            })
        );
    }

    #[tokio::test]
    async fn space_matching_guard_vetoes_a_spatial_match() {
        let env = env().await;
        let matcher = SpaceMatcher::new(&env);
        let refusing = continuation(Some(new_gbool_par(false, Vec::new(), false)));
        let admitting = continuation(Some(new_gbool_par(true, Vec::new(), false)));
        assert!(matcher.bind(&any(), &datum(1)).is_some());
        assert!(!matcher.admits(&refusing, &datum(1)));
        assert_eq!(matcher.matches(&any(), &datum(1), &refusing), None);
        assert!(matcher.matches(&any(), &datum(1), &admitting).is_some());
        assert!(matcher
            .matches(&any(), &datum(1), &continuation(None))
            .is_some());
    }

    /// The guard `x < y` over the values of two binds: the bound values form one environment in
    /// bind order, so the value of the second bind is the bound variable 0.
    fn ascending() -> Par {
        use models::rhoapi::expr::ExprInstance;
        use models::rhoapi::{ELt, Expr};
        use models::rust::utils::new_boundvar_par;
        Par {
            exprs: vec![Expr {
                expr_instance: Some(ExprInstance::ELtBody(ELt {
                    p1: Some(new_boundvar_par(1, Vec::new(), false)),
                    p2: Some(new_boundvar_par(0, Vec::new(), false)),
                })),
            }],
            ..Par::default()
        }
    }

    /// The guard of a join reads the matches of every bind in bind order. Outside a meter, the
    /// guard test of a space equals `check_commit` of the host, which then takes no hold (C1.2).
    #[tokio::test]
    async fn space_matching_join_guard_reads_every_bind_in_bind_order() {
        let guarded = continuation(Some(ascending()));
        let ordered = [datum(1), datum(2)];
        let reversed = [datum(2), datum(1)];
        let env = env().await;
        let matcher = SpaceMatcher::new(&env);
        assert!(matcher.admits_all(&guarded, &ordered));
        assert!(!matcher.admits_all(&guarded, &reversed));
        assert!(matcher.admits_all(&continuation(None), &reversed));
        // The host checks the guard of a join once, over the matches of every bind.
        assert_eq!(
            matcher.admits_all(&guarded, &ordered),
            Matcher.check_commit(&guarded, &ordered)
        );
        assert_eq!(
            matcher.admits_all(&guarded, &reversed),
            Matcher.check_commit(&guarded, &reversed)
        );
    }
}
