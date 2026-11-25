use super::durable_rspace_authority::{
    Profile, fixture, poll_checkpoint_with, publication_limits, store_files,
};
use super::owner_cross_base_checkpoint::{Contents, Step, apply_all, view_limits};
use super::preimage_publication::owner_over;
use super::transfer_import_adoption::{exported_states, recovered_state, sealed, staged};
use crate::rspace::persistence::durable::{
    AdoptionModeV1, DurableIoError, DurableIoOperation, DurableRSpaceTransactionError,
    DurableStateRootV1, IncrementalPublicationErrorV1, arm_catalog_sync_loss,
    take_catalog_sync_loss,
};
use crate::rspace::persistence::{SemanticValidationLimits, StateVersionV1};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Recovery {
    SameOwner,
    NextOwner,
    Adoption,
}

fn root_and_generation(state: StateVersionV1) -> (DurableStateRootV1, u64) {
    (DurableStateRootV1::of_manifest(state.manifest()), state.generation())
}

#[test]
fn a_recovery_rewrites_the_selected_catalog_slot_before_adopting_it() {
    let journal = [Step::put("c", "v1"), Step::install(&["c", "a", "b"], "k1")];
    let sources = exported_states(&[vec![Step::put("c", "v1"), Step::install(&["a"], "k0")]]);
    let recoveries = [Recovery::SameOwner, Recovery::NextOwner, Recovery::Adoption];
    let mut outcomes = Vec::with_capacity(recoveries.len());
    for recovery in recoveries {
        let (scratch, hot, gate, mut owner) = fixture();
        let mut contents = Contents::default();
        apply_all(&hot, &mut contents, &[Step::put("a", "v0"), Step::install(&["a", "b"], "k0")]);
        let predecessor = poll_checkpoint_with(&mut owner, &gate, &hot, publication_limits())
            .map(root_and_generation)
            .expect("the owner publishes the first state");
        let failed = match recovery {
            Recovery::SameOwner | Recovery::NextOwner => {
                apply_all(&hot, &mut contents, &journal);
                arm_catalog_sync_loss();
                poll_checkpoint_with(&mut owner, &gate, &hot, publication_limits()).map(|_| ())
            }
            Recovery::Adoption => {
                let import = sealed(
                    staged::<Profile>(scratch.path(), &sources[0])
                        .seal(SemanticValidationLimits::unbounded()),
                );
                arm_catalog_sync_loss();
                owner
                    .adopt_import(import, AdoptionModeV1::PreserveCurrent, view_limits())
                    .map(|_| ())
            }
        };
        let refusal = match failed {
            Err(DurableRSpaceTransactionError::Publication(
                IncrementalPublicationErrorV1::CatalogCommitIndeterminate(DurableIoError::Io {
                    operation: DurableIoOperation::SyncFile,
                    ..
                }),
            )) => Ok(()),
            other => Err(format!("{other:?}")),
        };
        let expected = owner
            .pending_terminal()
            .map(|slot| root_and_generation(slot.state()));
        let acknowledged = match recovery {
            Recovery::SameOwner | Recovery::Adoption => owner.reconcile(publication_limits()),
            Recovery::NextOwner => {
                drop(owner);
                let (next_hot, next) = owner_over(scratch.path());
                next.state(&next_hot)
            }
        }
        .map(root_and_generation)
        .map_err(|refused| format!("{refused:?}"));
        let mut files = store_files(scratch.path());
        let catalog = files
            .get_mut("catalog.v1")
            .expect("the store holds catalog.v1");
        for (offset, durable) in take_catalog_sync_loss() {
            let offset = usize::try_from(offset).expect("a catalog offset fits usize");
            catalog[offset..offset + durable.len()].copy_from_slice(&durable);
        }
        let selected = recovered_state(&files);
        let selected_acknowledged = acknowledged
            .as_ref()
            .is_ok_and(|reached| *reached == selected);
        outcomes.push((
            recovery,
            refusal,
            expected.is_some_and(|reached| reached != predecessor),
            acknowledged.map(|reached| Some(reached) == expected),
            selected_acknowledged,
            selected == predecessor,
        ));
    }
    assert_eq!(
        outcomes,
        recoveries.map(|recovery| (recovery, Ok(()), true, Ok(true), true, false)),
        "after a failed catalog sync, the recovery that acknowledges the successor must rewrite \
         and sync its catalog slot first, so that the store recovered after a crash selects the \
         acknowledged state and not its predecessor, whichever recovery acknowledges it"
    );
}
