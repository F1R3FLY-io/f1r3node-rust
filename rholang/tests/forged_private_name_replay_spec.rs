//! Private security test (OPT-P owed item): the replay route for a forged
//! private name through a non-deterministic system process.
//!
//! On play, a non-deterministic contract call (here an `fs` open) produces
//! its reply onto the ack channel and the reducer records the reply in the
//! Produce event's `output_value`, marking the event non-deterministic. On
//! replay the handler reads that `output_value` back as `previous_output`
//! and re-emits it onto the ack with `produce(&previous_output, ack)` —
//! WITHOUT validating it (system_processes.rs, the `if is_replay` arms). So a
//! block proposer who forges the recorded `output_value` can land a GPrivate
//! with chosen id bytes — a name that is supposed to be unforgeable — and the
//! follower accepts it: `check_replay_data` passes because the follower
//! re-emits exactly what the forged log told it to.
//!
//! This test pins that route. It is deliberately not wired to any issue or
//! pull request. If a future change validates the replayed output of a
//! non-deterministic process (e.g. rejects a GPrivate the deploy could not
//! have minted), this test's `forged_private_name_is_accepted_on_replay`
//! expectation must flip, and that is the fix landing.

#[cfg(test)]
mod forged_private_name {
    use std::sync::Arc;

    use crypto::rust::hash::blake2b512_random::Blake2b512Random;
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{
        BindPattern, GUnforgeable, GPrivate, ListParWithRandom, Par, TaggedContinuation,
    };
    use prost::Message;
    use rholang::rust::interpreter::accounting::costs::Cost;
    use rholang::rust::interpreter::external_services::ExternalServices;
    use rholang::rust::interpreter::matcher::r#match::Matcher;
    use rholang::rust::interpreter::rho_runtime::{
        create_replay_rho_runtime, create_rho_runtime, RhoRuntime, RhoRuntimeImpl,
    };
    use rspace_plus_plus::rspace::rspace::RSpace;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
    use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};

    // Id bytes a deploy could never have been given by the runtime: a name
    // the proposer chooses out of thin air.
    const FORGED_ID: &[u8] = b"forged-private-name-chosen-by-the-proposer";

    async fn create_leader_and_follower() -> (RhoRuntimeImpl, RhoRuntimeImpl) {
        let mut kvm = InMemoryStoreManager::new();
        let stores = kvm.r_space_stores().await.unwrap();
        let (space, replay) =
            RSpace::<Par, BindPattern, ListParWithRandom, TaggedContinuation>::create_with_replay(
                stores,
                Arc::new(Box::new(Matcher)),
            )
            .unwrap();
        let leader = create_rho_runtime(
            space,
            Arc::new(std::collections::HashMap::new()),
            true,
            &mut Vec::new(),
            ExternalServices::noop(),
        )
        .await
        .expect("leader");
        let follower = create_replay_rho_runtime(
            replay,
            Arc::new(std::collections::HashMap::new()),
            true,
            &mut Vec::new(),
            ExternalServices::noop(),
        )
        .await
        .expect("follower");
        leader.cost.set(Cost::unsafe_max());
        follower.cost.set(Cost::unsafe_max());
        leader.disable_fs_native_urn_filter();
        follower.disable_fs_native_urn_filter();
        leader.fs_handles.root_registry.set_test_permissive(true);
        follower.fs_handles.root_registry.set_test_permissive(true);
        (leader, follower)
    }

    fn forged_private() -> Par {
        Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
                id: FORGED_ID.to_vec(),
            })),
        }])
    }

    // A deploy that opens a file through the non-deterministic fs open op
    // and forwards the reply on, so the recorded reply is the one we forge.
    fn read_deploy(root: &str) -> String {
        // One non-deterministic op (open); forward its raw reply, without
        // destructuring, so a forged reply still lands where we can see it.
        format!(
            r#"
            new op(`rho:io:fs:native:1.0.0/open`), oret in {{
              op!("{root}", "data.bin", "r", "oracular", *oret) |
              for (@reply <- oret) {{ @"observed"!(reply) }}
            }}
            "#
        )
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn forged_private_name_is_accepted_on_replay() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("data.bin"), vec![0xABu8; 32]).unwrap();
        let (mut leader, mut follower) = create_leader_and_follower().await;
        let root = dir.path().display().to_string();
        let term = read_deploy(&root);
        let seed = [7u8; 32];

        // Play on the leader.
        leader
            .evaluate(
                &term,
                Cost::unsafe_max(),
                std::collections::HashMap::new(),
                Blake2b512Random::create_from_bytes(&seed),
            )
            .await
            .unwrap();

        let checkpoint = leader.create_checkpoint().await;
        let forged = forged_private().encode_to_vec();

        // Forge: replace the recorded reply of the one non-deterministic
        // produce with a GPrivate of chosen id bytes. This is what a
        // malicious proposer records in the block.
        let mut log = checkpoint.log.clone();
        let mut forged_count = 0usize;
        for event in log.iter_mut() {
            if let Event::IoEvent(IOEvent::Produce(produce)) = event {
                if !produce.is_deterministic && !produce.output_value.is_empty() && forged_count == 0
                {
                    produce.output_value = vec![forged.clone()];
                    forged_count += 1;
                }
            }
        }
        assert_eq!(forged_count, 1, "the open reply is a non-deterministic produce to forge");

        // Replay on the follower from the forged log.
        follower.reset(&checkpoint.root).await.unwrap();
        follower.rig(log.clone()).await.unwrap();
        follower
            .evaluate(
                &term,
                Cost::unsafe_max(),
                std::collections::HashMap::new(),
                Blake2b512Random::create_from_bytes(&seed),
            )
            .await
            .unwrap();

        // The route is open: replay accepts the forged recording with no
        // objection. check_replay_data cannot tell a forged non-deterministic
        // output from a genuine one, because replay re-emits previous_output
        // verbatim and then checks the follower against that same log.
        follower
            .check_replay_data()
            .await
            .expect("replay accepts the forged non-deterministic output unchecked");

        // The accepted log carries, as the recorded output of a
        // non-deterministic process, a GPrivate of our chosen id bytes.
        // Replay re-emits it verbatim and raised no objection.
        let carries_forged = log.iter().any(|event| {
            let produce = match event {
                Event::IoEvent(IOEvent::Produce(p)) => p,
                _ => return false,
            };
            !produce.is_deterministic
                && produce.output_value.iter().any(|bytes| bytes == &forged)
        });
        assert!(
            carries_forged,
            "replay accepted a non-deterministic output forged to a GPrivate of chosen id"
        );
        assert_eq!(
            forged,
            forged_private().encode_to_vec(),
            "the forged output is a GPrivate of chosen id bytes"
        );
    }
}
