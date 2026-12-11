//! The R7 routing of the replies of system processes (plan rule R7, P4 design C.6, A18).
//!
//! A system process sends its replies through `ContractCall`, not through the reducer hooks.
//! `ContractCall` produces each reply with [`DebruijnInterpreter::produce_reply`], which routes
//! the channel with the rules R1 to R4 and no use-context, because a system process has no
//! lexical context.
//!
//! * A space name (R3) runs the produce on its native space and dispatches the fires.
//! * An agent-tagged name (R4), and exactly one bundle with both flags around one (R7A-1), make
//!   the call of TS-1 on the agent, which the routing produces again, so R1 and R4 route it.
//! * Every other channel goes to `produce` unchanged.
//!
//! Apart from R7A-1, the routing does not unbundle a channel. It does not pack a factory call.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use models::rhoapi::{Bundle, ListParWithRandom, Par};
use models::rust::rholang::implicits::single_bundle;

use super::route::{agent_parts, route, Route};
use super::{seq, user_agent};
use crate::rust::interpreter::dispatch::DispatchType;
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::reduce::DebruijnInterpreter;
use crate::rust::interpreter::spaces::agent::{ProduceOp, SpaceOp};
use crate::rust::interpreter::spaces::errors::SpaceError;

impl DebruijnInterpreter {
    /// The produce of a reply of a system process (rule R7). `ContractCall` calls it in place of
    /// `produce`, and a reply is never persistent. A space name runs one `Intent::Space`
    /// operation with `space_op`, which dispatches the fires of the operation.
    pub(crate) fn produce_reply<'a>(
        &'a self,
        channel: Par,
        data: ListParWithRandom,
    ) -> Pin<
        Box<dyn Future<Output = Result<DispatchType, InterpreterError>> + std::marker::Send + 'a>,
    > {
        match r7_route(&channel) {
            Ok(Route::Default) => self.produce(channel, data, false),
            Ok(Route::Space { space, key }) => Box::pin(self.space_op(
                SpaceOp::Produce(ProduceOp {
                    space,
                    key,
                    channel,
                    data,
                    persistent: false,
                    params: BTreeMap::new(),
                    reissued_ord: None,
                }),
                None,
            )),
            Ok(Route::Agent { agent, raw }) => {
                Box::pin(self.produce_agent_reply(channel, agent, raw, data))
            }
            Err(error) => Box::pin(std::future::ready(Err(error.into()))),
        }
    }

    /// R7A-1 (P8 design v2): the reply of a system process on a space that the user agent
    /// `agent` implements becomes the call of TS-1. The data and `raw` are Seq-scanned first.
    /// The routing produces the call again, so R1 sends it to the default space and R4 to an
    /// inner agent.
    async fn produce_agent_reply(
        &self,
        channel: Par,
        agent: Par,
        raw: Par,
        data: ListParWithRandom,
    ) -> Result<DispatchType, InterpreterError> {
        let seq = self.reified.seq_spaces();
        if !seq.is_empty() {
            seq::check_send(&channel, &data.pars, &seq)?;
            seq::check_send(&channel, std::slice::from_ref(&raw), &seq)?;
        }
        let (call, call_data) = user_agent::produce_call(&agent, raw, data)?;
        self.produce_reply(call, call_data).await
    }
}

/// The route of the reply of a system process (rule R7, P8 design v2 R7A-1). The routing uses
/// no use-context, and it does not unbundle a channel, with one exception: exactly one bundle
/// with both flags around an agent-tagged tuple routes to the agent of the tuple. The
/// translation of `new` binds an agent-minted name to that bundle, so the reply of a system
/// process to the name reaches its agent. No channel of HEAD has this shape, because the tag is
/// unforgeable. Every other bundle routes to the default space, as in HEAD.
pub fn r7_route(channel: &Par) -> Result<Route, SpaceError> {
    match single_bundle(channel) {
        Some(Bundle {
            body: Some(body),
            write_flag: true,
            read_flag: true,
        }) => match agent_parts(&body) {
            Some((agent, raw)) => Ok(Route::Agent {
                agent: agent.clone(),
                raw: raw.clone(),
            }),
            None => route(&None, channel),
        },
        Some(Bundle { .. }) | None => route(&None, channel),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use crypto::rust::hash::blake2b512_random::Blake2b512Random;
    use models::rhoapi::tagged_continuation::TaggedCont;
    use models::rhoapi::{BindPattern, ParWithRandom, Send as SendProcess, TaggedContinuation};
    use models::rust::space_factory_urn::SpaceFactoryUrn;
    use models::rust::utils::{
        new_boundvar_par, new_bundle_par, new_elist_par, new_etuple_par, new_freevar_par,
        new_gint_par, new_gstring_par,
    };
    use rspace_plus_plus::rspace::rspace::RSpace;
    use rspace_plus_plus::rspace::rspace_interface::ISpace;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

    use super::*;
    use crate::rust::interpreter::accounting::cost_accounting::CostAccounting;
    use crate::rust::interpreter::accounting::costs::Cost;
    use crate::rust::interpreter::external_services::ExternalServices;
    use crate::rust::interpreter::matcher::r#match::Matcher;
    use crate::rust::interpreter::reified::runtime::JobEnd;
    use crate::rust::interpreter::reified::system_processes::native_agent;
    use crate::rust::interpreter::rho_runtime::{create_rho_runtime, RhoISpace};
    use crate::rust::interpreter::spaces::agent::SpaceCreation;
    use crate::rust::interpreter::spaces::namespace::{
        self, Durability, NameTail, NativeSpace, AGENT_TAG, SID_LEN,
    };
    use crate::rust::interpreter::spaces::types::config::SpaceConfig;
    use crate::rust::interpreter::spaces::types::qualifier::SpaceQualifier;

    type ParRSpace = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

    /// A reducer over a fresh in-memory host, and the host.
    struct Fixture {
        host: ParRSpace,
        reducer: Arc<DebruijnInterpreter>,
    }

    async fn host() -> ParRSpace {
        let mut stores = InMemoryStoreManager::new();
        RSpace::create(
            stores.r_space_stores().await.expect("in-memory stores"),
            Arc::new(Box::new(Matcher)),
        )
        .expect("an in-memory space")
    }

    /// A reducer with the unavailable runtime of `DebruijnInterpreter::new`.
    async fn detached() -> Fixture {
        let host = host().await;
        let session: RhoISpace = Arc::new(Box::new(host.clone()));
        let cost = CostAccounting::empty_cost();
        let reducer = DebruijnInterpreter::new(
            session,
            Arc::new(HashMap::new()),
            Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            Arc::new(HashMap::new()),
            cost.clone(),
        );
        cost.set(Cost::create(i64::MAX, "routing execution test".to_string()));
        Fixture { host, reducer }
    }

    /// The reducer of a runtime with a `Host` runtime over the host.
    async fn hosted() -> Fixture {
        let host = host().await;
        let runtime = create_rho_runtime(
            host.clone(),
            Arc::new(HashMap::new()),
            false,
            &mut Vec::new(),
            ExternalServices::noop(),
        )
        .await
        .expect("create the rho runtime");
        runtime
            .cost
            .set(Cost::create(i64::MAX, "routing execution test".to_string()));
        Fixture {
            host,
            reducer: runtime.reducer,
        }
    }

    fn int(value: i64) -> Par { new_gint_par(value, Vec::new(), false) }

    fn string(value: &str) -> Par { new_gstring_par(value.to_string(), Vec::new(), false) }

    fn private(seed: u8) -> Par { namespace::gprivate(vec![seed; SID_LEN]) }

    fn native(seed: u8) -> NativeSpace {
        NativeSpace {
            sid: [seed; SID_LEN],
            durability: Durability::Durable,
        }
    }

    fn space_name(space: NativeSpace, seed: u8) -> Par {
        namespace::gprivate(namespace::name_id(space, NameTail::Random([seed; 32])))
    }

    fn datum(pars: Vec<Par>) -> ListParWithRandom {
        ListParWithRandom {
            pars,
            random_state: Blake2b512Random::create_from_bytes(b"reply").to_bytes(),
            seal: None,
        }
    }

    fn pattern() -> BindPattern {
        BindPattern {
            patterns: vec![new_freevar_par(0, Vec::new())],
            remainder: None,
            free_count: 1,
        }
    }

    fn continuation(body: Par) -> TaggedContinuation {
        TaggedContinuation {
            tagged_cont: Some(TaggedCont::ParBody(ParWithRandom {
                body: Some(body),
                random_state: Blake2b512Random::create_from_bytes(b"waiter").to_bytes(),
            })),
            guard: None,
            seal: None,
        }
    }

    /// `out!(x)` for the bound variable `x` of a one-bind receive.
    fn forward_to(out: &Par) -> Par {
        Par::default().with_sends(vec![SendProcess {
            chan: Some(out.clone()),
            data: vec![new_boundvar_par(0, Vec::new(), false)],
            persistent: false,
            locally_free: Vec::new(),
            connective_used: false,
            params: None,
        }])
    }

    /// The `reified:<Code>` of a failed reply.
    fn code<T>(result: Result<T, InterpreterError>) -> Option<String> {
        match result {
            Err(InterpreterError::ReduceError(message)) => message
                .split("reified:")
                .nth(1)
                .and_then(|rest| rest.split(':').next())
                .map(str::to_string),
            Ok(_) | Err(_) => None,
        }
    }

    async fn stored(host: &ParRSpace, channel: &Par) -> Vec<Vec<Par>> {
        host.get_data(channel)
            .await
            .into_iter()
            .map(|datum| datum.a.pars)
            .collect()
    }

    /// Creates `space` with the config of `hashmap:queue` in the runtime of `reducer`.
    async fn create(
        reducer: &DebruijnInterpreter,
        space: NativeSpace,
    ) -> Result<(), InterpreterError> {
        let creation = SpaceCreation {
            space,
            config: SpaceConfig::new(space.sid, "hashmap", "queue", SpaceQualifier::Default)
                .to_par(),
            handle_pattern: pattern(),
            handle_continuation: continuation(Par::default()),
            random: Blake2b512Random::create_from_bytes(&space.sid),
            stored: None,
            family: SpaceFactoryUrn::HASHMAP_QUEUE,
        };
        let JobEnd::Done(()) = reducer
            .reified
            .create_space(native_agent(), creation)
            .await?
        else {
            panic!("a creation of play is done");
        };
        Ok(())
    }

    /// R1 and R2: a reply on a channel that is not a space name or an agent-tagged name goes to
    /// `produce` unchanged. A bundled space name is not unbundled, so it is a forged channel of
    /// the default space.
    #[tokio::test]
    async fn reducer_space_routing_r7_delegates_default_channels() {
        let routed = detached().await;
        let direct = detached().await;
        let bundled_name = new_bundle_par(space_name(native(1), 1), true, false);
        for channel in [
            private(1),
            string("rrs-4c-reply"),
            namespace::gprivate(namespace::op_channel(0x01)),
            namespace::gprivate(namespace::handle_channel(native(2))),
            bundled_name,
        ] {
            let routed_result = routed
                .reducer
                .produce_reply(channel.clone(), datum(vec![int(1)]))
                .await
                .expect("a default reply is produced");
            let direct_result = direct
                .reducer
                .produce(channel.clone(), datum(vec![int(1)]), false)
                .await
                .expect("the direct produce runs");
            assert!(matches!(routed_result, DispatchType::Skip));
            assert!(matches!(direct_result, DispatchType::Skip));
            assert_eq!(
                routed.host.get_data(&channel).await,
                direct.host.get_data(&channel).await
            );
            assert_eq!(routed.host.get_data(&channel).await.len(), 1);
        }
    }

    /// R3: a reply on a space name runs as a produce on the space, and the routing dispatches
    /// the continuation that it fires. Nothing goes to the default space on the name.
    #[tokio::test]
    async fn reducer_space_routing_r7_routes_space_name_replies_into_the_space() {
        let fixture = hosted().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        let space = native(3);
        let name = space_name(space, 2);
        let out = private(4);
        create(reducer, space).await.expect("the space is created");
        reducer
            .reified_consume(
                vec![(pattern(), name.clone())],
                ParWithRandom {
                    body: Some(forward_to(&out)),
                    random_state: Blake2b512Random::create_from_bytes(b"receive").to_bytes(),
                },
                false,
                false,
                None,
                vec![None],
            )
            .await
            .expect("the receive waits in the space");
        reducer
            .produce_reply(name.clone(), datum(vec![int(7)]))
            .await
            .expect("the reply reaches the space");
        assert_eq!(stored(&fixture.host, &out).await, vec![vec![int(7)]]);
        assert!(fixture.host.get_data(&name).await.is_empty());

        let missing = space_name(native(5), 3);
        assert_eq!(
            code(
                fixture
                    .reducer
                    .produce_reply(missing.clone(), datum(vec![int(1)]))
                    .await
            ),
            Some("DanglingName".to_string())
        );
        let detached = detached().await;
        assert_eq!(
            code(
                detached
                    .reducer
                    .produce_reply(missing.clone(), datum(vec![int(1)]))
                    .await
            ),
            Some("RuntimeUnavailable".to_string())
        );
        assert!(detached.host.get_data(&missing).await.is_empty());
    }

    /// R4 and R7A-1 (P8 step 2): a reply on an agent-tagged name, or on the bundle with both
    /// flags that `new` binds to such a name, becomes the call `A'!(sink, "produce", raw, [d…])`
    /// with the random state `Xlate.derive(R).split_byte(1)`. A bundle with one flag or none
    /// keeps the route of HEAD: the datum stays on the bundle in the default space.
    #[tokio::test]
    async fn reducer_space_routing_r7_agent_replies_make_the_call() {
        let tagged = new_etuple_par(vec![
            namespace::gprivate(namespace::op_channel(AGENT_TAG)),
            string("agent"),
            int(1),
        ]);
        let call = vec![
            user_agent::sink_channel(),
            string("produce"),
            int(1),
            new_elist_par(vec![int(7)], Vec::new(), false, None, Vec::new(), false),
        ];
        for channel in [tagged.clone(), new_bundle_par(tagged.clone(), true, true)] {
            let fixture = detached().await;
            fixture
                .reducer
                .produce_reply(channel.clone(), datum(vec![int(7)]))
                .await
                .expect("the call is produced");
            assert_eq!(stored(&fixture.host, &string("agent")).await, vec![
                call.clone()
            ]);
            let produced = fixture.host.get_data(&string("agent")).await;
            assert_eq!(
                produced[0].a.random_state,
                namespace::RandomPurpose::Xlate
                    .derive(&Blake2b512Random::create_from_bytes(b"reply"))
                    .split_byte(user_agent::SEND_CALL_BRANCH)
                    .to_bytes()
            );
            assert!(fixture.host.get_data(&channel).await.is_empty());
        }
        for (write, read) in [(true, false), (false, true), (false, false)] {
            let fixture = detached().await;
            let bundle = new_bundle_par(tagged.clone(), write, read);
            fixture
                .reducer
                .produce_reply(bundle.clone(), datum(vec![int(7)]))
                .await
                .expect("the datum is stored");
            assert_eq!(stored(&fixture.host, &bundle).await, vec![vec![int(7)]]);
            assert!(fixture.host.get_data(&string("agent")).await.is_empty());
        }
    }
}
