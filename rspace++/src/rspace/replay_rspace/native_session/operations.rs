use std::borrow::Borrow;

use super::*;
use crate::rspace::hashing::native_source::{GroupKeys, OperationKeys, StoreKey};
// Changed by D-D5 (DR-107): the produce selection owns the incoming datum.
// use crate::rspace::replay_rspace::native_candidate::metered::CandidateReader;
use crate::rspace::replay_rspace::native_candidate::selection::{
    CandidateReader, ProduceSelection,
};
use crate::rspace::replay_rspace::native_epoch::{
    NativeOperationEpoch, NativeOperationPublication, NativeOperationTicket, NativeReplayDecision,
    NativeReplayOutcome,
};

type Authority<C, P, A, K, E> =
    <<E as NativeOperationEpoch<C, P, A, K>>::Ticket as NativeOperationTicket<C, P, A, K>>::Authority;

fn mismatch() -> RSpaceError {
    RSpaceError::InterpreterError("native session outcome differs from actual execution".to_owned())
}

fn require(
    decision: NativeReplayDecision,
    expected: NativeReplayDecision,
) -> Result<(), RSpaceError> {
    if decision == expected {
        Ok(())
    } else {
        Err(mismatch())
    }
}

impl<C, P, A, K, E> NativeReplaySession<C, P, A, K, E>
where
    C: Clone
        + Debug
        + Default
        + Serialize
        + serde::de::DeserializeOwned
        + ColdStoreDecode
        + Hash
        + Ord
        + Eq
        + 'static
        + Sync
        + Send,
    P: Clone
        + Debug
        + Default
        + Serialize
        + serde::de::DeserializeOwned
        + ColdStoreDecode
        + 'static
        + Sync
        + Send,
    A: Clone
        + Debug
        + Default
        + Serialize
        + serde::de::DeserializeOwned
        + ColdStoreDecode
        + 'static
        + Sync
        + Send,
    K: Clone
        + Debug
        + Default
        + Serialize
        + serde::de::DeserializeOwned
        + ColdStoreDecode
        + 'static
        + Sync
        + Send,
    E: NativeOperationEpoch<C, P, A, K>,
{
    fn publish_denial(
        &self,
        ticket: E::Ticket,
        outcome: NativeReplayOutcome,
    ) -> Result<(), RSpaceError> {
        let mut completion = ticket.prepare(outcome)?;
        let publication =
            PublicationGuard::with_invalidation(&self.unavailable, || self.epoch.invalidate());
        completion.publish();
        publication.complete();
        // Changed by DR-113: the epoch names the error of its denial.
        // Err(RSpaceError::OutOfPhlogistons)
        // Changed by G3 (DR-135, S6): a skipped introduction stores nothing,
        // and the backend maps its error to "nothing stored" (R8).
        // Err(self.epoch.denial())
        match outcome {
            NativeReplayOutcome::SkippedIntroduction => Err(RSpaceError::IntroductionRefused),
            NativeReplayOutcome::Stored |
            NativeReplayOutcome::Matched |
            NativeReplayOutcome::DeniedIntroduction |
            NativeReplayOutcome::DeniedComm => Err(self.epoch.denial()),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5;
            // recording format F6).
            NativeReplayOutcome::NativeStored => Err(self.epoch.denial()),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a,
            // replay step 5a): a row that the recorded limit truncated fails as play did.
            NativeReplayOutcome::LimitRefused => Err(RSpaceError::RecordingLimitExceeded),
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): a deferral row is
            // published after its granted introduction, never as a denial.
            NativeReplayOutcome::Deferred => Err(self.epoch.denial()),
        }
    }

    pub async fn consume(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
        persist: bool,
        peeks: BTreeSet<i32>,
        authority: &Authority<C, P, A, K, E>,
    ) -> Result<MaybeConsumeResult<C, P, A, K>, RSpaceError> {
        self.consume_with_authority(channels, patterns, continuation, persist, peeks, |_| {
            Ok(authority)
        })
        .await
    }

    pub async fn consume_with_authority<F, R>(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
        persist: bool,
        peeks: BTreeSet<i32>,
        resolve: F,
    ) -> Result<MaybeConsumeResult<C, P, A, K>, RSpaceError>
    where
        F: FnOnce(&Consume) -> Result<R, RSpaceError>,
        R: Borrow<Authority<C, P, A, K, E>>,
    {
        if channels.is_empty() || channels.len() != patterns.len() {
            return Err(mismatch());
        }
        // Changed by D-C2c (D-S1, DR-96): the source also returns the keys of
        // the channels.
        // let source = self.consume_source(&channels, &patterns, &continuation,
        // persist)?;
        let (source, channel_keys) =
            self.consume_source(&channels, &patterns, &continuation, persist)?;
        let authority = resolve(&source)?;
        let authority = authority.borrow();
        let hashes = self.channel_hashes(&channels, channels.len());
        let (_shared, _channels, mut ticket) = loop {
            self.ensure_open()?;
            self.epoch
                .wait_ready(RSpaceOperationSource::Consume(&source))
                .await?;
            let shared = self.gate.read().await;
            self.ensure_open()?;
            let locked = self.consume_lock(&hashes).await?;
            self.ensure_open()?;
            if let Some(ticket) = self
                .epoch
                .begin_operation(RSpaceOperationSource::Consume(&source))?
            {
                break (shared, locked, ticket);
            }
        };
        ticket.authenticate_footprint(&channels, &[])?;
        let outcome = ticket.outcome();
        let decision = ticket.observe_consume(
            &source,
            &channels,
            &patterns,
            &continuation,
            &peeks,
            authority,
        )?;
        // Changed by G3 (DR-135, S6): an owner-refused introduction replays
        // as a skip (R8).
        // if outcome == NativeReplayOutcome::DeniedIntroduction {
        //     require(decision, NativeReplayDecision::Denied)?;
        //     return self.publish_denial(ticket, outcome).map(|()| None);
        // }
        match outcome {
            NativeReplayOutcome::DeniedIntroduction => {
                require(decision, NativeReplayDecision::Denied)?;
                return self.publish_denial(ticket, outcome).map(|()| None);
            }
            NativeReplayOutcome::SkippedIntroduction => {
                require(decision, NativeReplayDecision::OwnerRefused)?;
                return self.publish_denial(ticket, outcome).map(|()| None);
            }
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a,
            // replay step 5a): the recorded limit refused the introduction.
            NativeReplayOutcome::LimitRefused if decision == NativeReplayDecision::LimitRefused => {
                return self.publish_denial(ticket, outcome).map(|()| None);
            }
            NativeReplayOutcome::Stored |
            NativeReplayOutcome::Matched |
            NativeReplayOutcome::DeniedComm => {}
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5;
            // recording format F6): a native-store row is not a produce or a consume.
            NativeReplayOutcome::NativeStored => return Err(mismatch()),
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): a deferral row is
            // replayed only through its deferral.
            NativeReplayOutcome::Deferred => return Err(mismatch()),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a,
            // replay step 5a): a granted introduction of a truncated row reaches its COMM.
            NativeReplayOutcome::LimitRefused => {}
        }
        require(decision, NativeReplayDecision::Granted)?;
        // D-C2c (D-S1, DR-96): the group key of the consume's channels.
        let keys = GroupKeys::from_channel_keys(channel_keys);
        // Changed by C1 (DR-81): the prefetch fills the cache and copies no
        // continuation.
        // self.read_continuations(&channels)?;
        // Changed by D-C2c (D-S1, DR-96): the store reads by the keys.
        // self.prefetch_continuations(&channels)?;
        // for channel in &channels {
        //     self.read_joins(channel)?;
        // }
        self.prefetch_continuations(&channels, &keys)?;
        for (channel, channel_key) in channels.iter().zip(&keys.channels) {
            self.read_joins(channel, *channel_key)?;
        }
        // let reserve =
        //     |operations, scanned, backing| self.history_reserve(operations, scanned, backing);
        // Changed by C2 (DR-82): candidates read copy-free data views.
        // let read_data = |channel: &C| self.read_data_with(channel, &reserve);
        // Changed by D-C2c (D-S1, DR-96): the readers receive the keys.
        // let read_data = |channel: &C| self.read_data_view_with(channel, &reserve);
        let read_data =
            |channel: &C, channel_key: StoreKey| self.read_data_view_with(channel, channel_key);
        // Changed by C1 (DR-81): candidates read shared views.
        // let read_continuations = |channels: &[C]| self.read_continuations(channels);
        // let read_continuations = |channels: &[C]|
        // self.read_continuation_views(channels);
        let read_continuations =
            |channels: &[C], group: &GroupKeys| self.read_continuation_views(channels, group);
        // Changed by the ca-canary merge of 2026-11-28 (CommSource guard ruling,
        // amended 12:12 UTC): the ticket tells the candidate search of a
        // truncated row from the Stored check. It was:
        // let reader = CandidateReader {
        //     data: &read_data,
        //     continuations: &read_continuations,
        // };
        let reader = CandidateReader {
            data: &read_data,
            continuations: &read_continuations,
            counts_guarded: ticket.counts_guarded_candidates(),
        };
        // Added by G3 (DR-135, S6): the refused COMM of the row, which the
        // ticket verifies with its live tuple (R7, SA4). A consume refuses at
        // most one tuple.
        for index in 0..ticket.refusal_count() {
            let refused = {
                let identity = ticket.refusal_identity(index).ok_or_else(mismatch)?;
                self.space.find_refused_consume_tuple(
                    &channels,
                    &keys.channels,
                    &patterns,
                    &continuation,
                    &source,
                    &peeks,
                    identity,
                    &reader,
                )?
            };
            let refused = refused.ok_or_else(mismatch)?;
            ticket.verify_refusal(
                index,
                &refused.comm,
                &continuation,
                persist,
                &refused.data,
                None,
            )?;
        }
        let prepared = self.space.prepare_consume_candidate(
            &channels,
            &keys.channels,
            &patterns,
            &continuation,
            &source,
            &peeks,
            ticket.candidate_identity(),
            // Added by G3 (DR-135, S6): the owner checks of the operation.
            ticket.owner_filter().map(|filter| (filter, persist)),
            &reader,
        )?;
        if outcome == NativeReplayOutcome::Stored {
            if prepared.is_some() {
                return Err(mismatch());
            }
            // Added by DR-134 (DR-70): a reporting session logs the stored
            // consume, as dev's ReplayRSpace does.
            let logged = self
                .logging
                .then(|| (source.clone(), patterns.clone(), continuation.clone(), peeks.clone()));
            let waiting = WaitingContinuation {
                patterns,
                continuation,
                persist,
                peeks,
                source,
            };
            let mut completion = ticket.prepare(outcome)?;
            let publication =
                PublicationGuard::with_invalidation(&self.unavailable, || self.epoch.invalidate());
            // Changed by D-C2c (D-S1, DR-96): the native session uses its
            // digest-keyed store.
            // let store = self.space.get_store();
            // let (inserted, depth) = store.store_consume_metered(&channels, waiting,
            // &reserve)?;
            // Changed by the ca-canary merge of 2026-11-25: dev c9a4c3245
            // counts every stored consume, so the depth is always counted.
            // let (inserted, depth) = self.store.store_consume(&channels, &keys, waiting)?;
            // if inserted {
            //     self.space.inc_replay_waiting_continuations_depth(depth);
            // }
            let depth = self.store.store_consume(&channels, &keys, waiting)?;
            self.space.inc_replay_waiting_continuations_depth(depth);
            completion.publish();
            publication.complete();
            // Added by DR-134 (DR-70).
            if let Some((source, patterns, continuation, peeks)) = logged {
                self.space.log_consume(
                    source,
                    &channels,
                    &patterns,
                    &continuation,
                    persist,
                    &peeks,
                );
            }
            return Ok(None);
        }
        let prepared = prepared.ok_or_else(mismatch)?;
        let decision =
            ticket.observe_comm(&prepared.comm, &continuation, persist, &prepared.data)?;
        if outcome == NativeReplayOutcome::DeniedComm {
            require(decision, NativeReplayDecision::Denied)?;
            return self.publish_denial(ticket, outcome).map(|()| None);
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a,
        // replay step 5a): the recorded limit refused the COMM source or the
        // COMM attempt.
        if outcome == NativeReplayOutcome::LimitRefused {
            require(decision, NativeReplayDecision::LimitRefused)?;
            return self.publish_denial(ticket, outcome).map(|()| None);
        }
        require(decision, NativeReplayDecision::Granted)?;
        // Added by DR-134 (DR-70): a reporting session logs the matched
        // consume and its COMM, as dev's ReplayRSpace does.
        let logged = self.logging.then(|| {
            (prepared.data.clone(), prepared.comm.clone(), channels.clone(), WaitingContinuation {
                patterns: patterns.clone(),
                continuation: continuation.clone(),
                persist,
                peeks: peeks.clone(),
                source: source.clone(),
            })
        });
        let result = result::prepare(prepared.data);
        let continuation = ContResult {
            patterns,
            continuation,
            persistent: persist,
            peek: !peeks.is_empty(),
            channels,
        };
        let mut completion = ticket.prepare(NativeReplayOutcome::Matched)?;
        let publication =
            PublicationGuard::with_invalidation(&self.unavailable, || self.epoch.invalidate());
        // Changed by D-C2c (D-S1, DR-96): the native session uses its
        // digest-keyed store.
        // let store = self.space.get_store();
        // store.retire_data_metered(&result.data, &result.retirement, &reserve)?;
        self.store
            .retire_data(&result.data, &keys.channels, &result.retirement)?;
        completion.publish();
        publication.complete();
        // Added by DR-134 (DR-70).
        if let Some((data_candidates, comm, channels, waiting)) = logged {
            self.space.log_consume(
                waiting.source.clone(),
                &channels,
                &waiting.patterns,
                &waiting.continuation,
                persist,
                &waiting.peeks,
            );
            self.space
                .log_comm(&data_candidates, &channels, &waiting, &comm, "comm.consume");
        }
        Ok(Some((continuation, result.data)))
    }

    pub async fn produce(
        &self,
        channel: C,
        data: A,
        persist: bool,
        authority: &Authority<C, P, A, K, E>,
    ) -> Result<MaybeProduceResult<C, P, A, K>, RSpaceError> {
        self.produce_with_authority(channel, data, persist, |_| Ok(authority))
            .await
    }

    pub async fn produce_with_authority<F, R>(
        &self,
        channel: C,
        data: A,
        persist: bool,
        resolve: F,
    ) -> Result<MaybeProduceResult<C, P, A, K>, RSpaceError>
    where
        F: FnOnce(&Produce) -> Result<R, RSpaceError>,
        R: Borrow<Authority<C, P, A, K, E>>,
    {
        let source = self.produce_source(&channel, &data, persist)?;
        // D-C2c (D-S1, DR-96): the store key of the produced channel is its
        // source digest.
        let key = StoreKey::from_digest(&source.channel_hash)?;
        let authority = resolve(&source)?;
        let authority = authority.borrow();
        let (_shared, _channels, mut ticket) = loop {
            self.ensure_open()?;
            self.epoch
                .wait_ready(RSpaceOperationSource::Produce(&source))
                .await?;
            let shared = self.gate.read().await;
            self.ensure_open()?;
            // Changed by D-C2c (D-S1, DR-96): the lock reads the joins by the
            // channel key.
            // let locked = self.produce_lock(&channel).await?;
            let locked = self.produce_lock(&channel, key).await?;
            self.ensure_open()?;
            if let Some(ticket) = self
                .epoch
                .begin_operation(RSpaceOperationSource::Produce(&source))?
            {
                break (shared, locked, ticket);
            }
        };
        // Changed by D-C2c (D-S1, DR-96): the store reads by the channel key.
        // let joins = self.read_joins(&channel)?;
        let joins = self.read_joins(&channel, key)?;
        ticket.authenticate_footprint(std::slice::from_ref(&channel), &joins)?;
        let outcome = ticket.outcome();
        let decision = ticket.observe_produce(&source, &channel, &data, authority)?;
        // Changed by G3 (DR-135, S6): an owner-refused introduction replays
        // as a skip (R8).
        // if outcome == NativeReplayOutcome::DeniedIntroduction {
        //     require(decision, NativeReplayDecision::Denied)?;
        //     return self.publish_denial(ticket, outcome).map(|()| None);
        // }
        match outcome {
            NativeReplayOutcome::DeniedIntroduction => {
                require(decision, NativeReplayDecision::Denied)?;
                return self.publish_denial(ticket, outcome).map(|()| None);
            }
            NativeReplayOutcome::SkippedIntroduction => {
                require(decision, NativeReplayDecision::OwnerRefused)?;
                return self.publish_denial(ticket, outcome).map(|()| None);
            }
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a,
            // replay step 5a): the recorded limit refused the introduction.
            NativeReplayOutcome::LimitRefused if decision == NativeReplayDecision::LimitRefused => {
                return self.publish_denial(ticket, outcome).map(|()| None);
            }
            NativeReplayOutcome::Stored |
            NativeReplayOutcome::Matched |
            NativeReplayOutcome::DeniedComm => {}
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5;
            // recording format F6): a native-store row is not a produce or a consume.
            NativeReplayOutcome::NativeStored => return Err(mismatch()),
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): a deferral row is
            // replayed only through its deferral.
            NativeReplayOutcome::Deferred => return Err(mismatch()),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a,
            // replay step 5a): a granted introduction of a truncated row reaches its COMM.
            NativeReplayOutcome::LimitRefused => {}
        }
        require(decision, NativeReplayDecision::Granted)?;
        // D-C2c (D-S1, DR-96): the keys of the joins, one digest per channel,
        // computed once for the operation.
        // Changed by D-E3 (DR-110): the keys also reserve the traversals of the
        // join channels that they read.
        // let join_keys = OperationKeys::build(&joins, &reserve)?;
        let join_keys = OperationKeys::build(&joins)?;
        // Changed by C2 (DR-82): the prefetch copies no datum.
        // self.prepare_data(&channel)?;
        // Changed by D-C2c (D-S1, DR-96): the store reads by the keys.
        // self.prefetch_data(&channel)?;
        // for channels in &joins {
        //     for channel in channels {
        //         self.read_joins(channel)?;
        //     }
        // }
        self.prefetch_data(&channel, key)?;
        for (channels, group) in joins.iter().zip(&join_keys.groups) {
            for (joined, joined_key) in channels.iter().zip(&group.channels) {
                self.read_joins(joined, *joined_key)?;
            }
        }
        // let reserve =
        //     |operations, scanned, backing| self.history_reserve(operations, scanned, backing);
        // Changed by C2 (DR-82): candidates read copy-free data views.
        // let read_data = |channel: &C| self.read_data_with(channel, &reserve);
        // Changed by D-C2c (D-S1, DR-96): the readers receive the keys.
        // let read_data = |channel: &C| self.read_data_view_with(channel, &reserve);
        let read_data =
            |channel: &C, channel_key: StoreKey| self.read_data_view_with(channel, channel_key);
        // Changed by C1 (DR-81): candidates read shared views.
        // let read_continuations = |channels: &[C]| self.read_continuations(channels);
        // let read_continuations = |channels: &[C]|
        // self.read_continuation_views(channels);
        let read_continuations =
            |channels: &[C], group: &GroupKeys| self.read_continuation_views(channels, group);
        // Changed by the ca-canary merge of 2026-11-28 (CommSource guard ruling,
        // amended 12:12 UTC): the ticket tells the candidate search of a
        // truncated row from the Stored check. It was:
        // let reader = CandidateReader {
        //     data: &read_data,
        //     continuations: &read_continuations,
        // };
        let reader = CandidateReader {
            data: &read_data,
            continuations: &read_continuations,
            counts_guarded: ticket.counts_guarded_candidates(),
        };
        // Changed by D-D5 (DR-107): the selection owns the incoming datum.
        // It gives the datum back when nothing matches, and the source back
        // when a continuation matches.
        // let prepared = self.space.prepare_metered_produce_candidate(
        //     &channel,
        //     &data,
        //     persist,
        //     &source,
        //     joins,
        //     &join_keys,
        //     ticket.candidate_identity(),
        //     &reader,
        // )?;
        // Added by DR-134 (DR-70): a reporting session logs the produce, so it
        // keeps a copy of the datum that the selection takes.
        let logged_data = self.logging.then(|| data.clone());
        // Changed by G3 (DR-135, S6): the refusals borrow the incoming datum
        // before the selection takes it.
        // let selection = self.space.prepare_produce_candidate(
        //     &channel,
        //     Datum {
        //         a: data,
        //         persist,
        //         source,
        //     },
        //     joins,
        //     &join_keys,
        //     ticket.candidate_identity(),
        //     &reader,
        // )?;
        let incoming = Datum {
            a: data,
            persist,
            source,
        };
        // Added by G3 (DR-135, S6): each refused COMM of the row, which the
        // ticket verifies with its live tuple (R7, SA4). The tuple keeps the
        // produce's own datum, as in play (R6).
        for index in 0..ticket.refusal_count() {
            let refused = {
                let identity = ticket.refusal_identity(index).ok_or_else(mismatch)?;
                let own_datum = ticket
                    .owner_filter()
                    .is_some_and(|filter| filter.requires_own_datum());
                self.space.find_refused_produce_tuple(
                    &channel, &incoming, &joins, &join_keys, identity, own_datum, &reader,
                )?
            };
            let refused = refused.ok_or_else(mismatch)?;
            ticket.verify_refusal(
                index,
                &refused.comm,
                &refused.continuation.continuation,
                refused.continuation.persist,
                &refused.data,
                Some(&incoming.a),
            )?;
        }
        let selection = self.space.prepare_produce_candidate(
            &channel,
            incoming,
            joins,
            &join_keys,
            ticket.candidate_identity(),
            ticket.owner_filter(),
            &reader,
        )?;
        if outcome == NativeReplayOutcome::Stored {
            // if prepared.is_some() {
            //     return Err(mismatch());
            // }
            let ProduceSelection::Unmatched(incoming) = selection else {
                return Err(mismatch());
            };
            // let counter = self
            //     .space
            //     .prepare_metered_produce_counter(&source, persist, &reserve)?;
            let counter = self
                .space
                .prepare_produce_counter(&incoming.source, incoming.persist)?;
            let mut completion = ticket.prepare(outcome)?;
            let publication =
                PublicationGuard::with_invalidation(&self.unavailable, || self.epoch.invalidate());
            // Changed by D-C2c (D-S1, DR-96): the native session uses its
            // digest-keyed store.
            // self.space.get_store().put_datum_metered(
            //     &channel,
            //     Datum {
            //         a: data,
            //         persist,
            //         source,
            //     },
            //     &reserve,
            // )?;
            // Changed by D-C2e (D-S1, DR-96): the publication passes the
            // channel for the collision check.
            // self.store.put_datum(
            //     key,
            //     Datum {
            //         a: data,
            //         persist,
            //         source,
            //     },
            //     &reserve,
            // )?;
            // Changed by D-D5 (DR-107): the store receives the datum that
            // the selection gave back.
            // self.store.put_datum(
            //     &channel,
            //     key,
            //     Datum {
            //         a: data,
            //         persist,
            //         source,
            //     },
            //     &reserve,
            // )?;
            // Added by DR-134 (DR-70): the source of the stored datum.
            let logged = logged_data.map(|data| (incoming.source.clone(), data));
            self.store.put_datum(&channel, key, incoming)?;
            counter.publish();
            completion.publish();
            publication.complete();
            // Added by DR-134 (DR-70): a reporting session logs the stored
            // produce, as dev's ReplayRSpace does.
            if let Some((source, data)) = logged {
                self.space.log_produce(source, &channel, &data, persist);
            }
            return Ok(None);
        }
        // Changed by D-C2c (D-S1, DR-96): the candidate names its join group.
        // let prepared = prepared.ok_or_else(mismatch)?;
        // Changed by D-D5 (DR-107): the selection also gives the source back.
        // let (prepared, group) = prepared.ok_or_else(mismatch)?;
        let ProduceSelection::Matched {
            prepared,
            group,
            source,
        } = selection
        else {
            return Err(mismatch());
        };
        let group_keys = join_keys.groups.get(group).ok_or_else(mismatch)?;
        let candidate = prepared.candidate;
        let decision = ticket.observe_comm(
            &prepared.comm,
            &candidate.continuation.continuation,
            candidate.continuation.persist,
            &candidate.data_candidates,
        )?;
        if outcome == NativeReplayOutcome::DeniedComm {
            require(decision, NativeReplayDecision::Denied)?;
            return self.publish_denial(ticket, outcome).map(|()| None);
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a,
        // replay step 5a): the recorded limit refused the COMM source or the
        // COMM attempt.
        if outcome == NativeReplayOutcome::LimitRefused {
            require(decision, NativeReplayDecision::LimitRefused)?;
            return self.publish_denial(ticket, outcome).map(|()| None);
        }
        require(decision, NativeReplayDecision::Granted)?;
        // Added by DR-134 (DR-70): a reporting session logs the matched
        // produce and its COMM, as dev's ReplayRSpace does.
        let logged = logged_data.map(|data| {
            (
                data,
                candidate.data_candidates.clone(),
                candidate.channels.clone(),
                candidate.continuation.clone(),
                prepared.comm.clone(),
            )
        });
        let returned = ticket.returned_produce(&source)?;
        let result = result::prepare(candidate.data_candidates);
        let continuation = ContResult {
            continuation: candidate.continuation.continuation,
            persistent: candidate.continuation.persist,
            channels: candidate.channels,
            patterns: candidate.continuation.patterns,
            peek: !candidate.continuation.peeks.is_empty(),
        };
        let counter = self.space.prepare_produce_counter(&source, persist)?;
        let mut completion = ticket.prepare(NativeReplayOutcome::Matched)?;
        let publication =
            PublicationGuard::with_invalidation(&self.unavailable, || self.epoch.invalidate());
        // Changed by D-C2c (D-S1, DR-96): the native session uses its
        // digest-keyed store.
        // let store = self.space.get_store();
        // store.retire_produce_match_metered(
        //     &continuation.channels,
        //     candidate.continuation_index,
        //     continuation.persistent,
        //     &result.data,
        //     &result.retirement,
        //     &reserve,
        // )?;
        self.store.retire_produce_match(
            &continuation.channels,
            group_keys,
            candidate.continuation_index,
            continuation.persistent,
            &result.data,
            &result.retirement,
        )?;
        self.space.mark_replay_waiting_continuation_match();
        counter.publish();
        completion.publish();
        publication.complete();
        // Added by DR-134 (DR-70).
        if let Some((data, data_candidates, channels, waiting, comm)) = logged {
            self.space
                .log_produce(source.clone(), &channel, &data, persist);
            self.space
                .log_comm(&data_candidates, &channels, &waiting, &comm, "comm.produce");
        }
        Ok(Some((continuation, result.data, returned)))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5;
    /// recording format F6): replays a `NativeStored` row, the introduction
    /// of the native cell datum `data` on `channel`, whose identity is the
    /// produce of `source`. It runs the hooks of the Stored branch of
    /// `produce_with_authority` without the selection, the store and the
    /// counter, and it logs nothing: the native writes its cells through
    /// the cell view.
    pub async fn native_store_with_authority<F, R>(
        &self,
        channel: C,
        source: A,
        data: A,
        resolve: F,
    ) -> Result<(), RSpaceError>
    where
        F: FnOnce(&Produce) -> Result<R, RSpaceError>,
        R: Borrow<Authority<C, P, A, K, E>>,
    {
        let source = self.produce_source(&channel, &source, false)?;
        let key = StoreKey::from_digest(&source.channel_hash)?;
        let authority = resolve(&source)?;
        let authority = authority.borrow();
        let (_shared, _channels, mut ticket) = loop {
            self.ensure_open()?;
            self.epoch
                .wait_ready(RSpaceOperationSource::Produce(&source))
                .await?;
            let shared = self.gate.read().await;
            self.ensure_open()?;
            let locked = self.produce_lock(&channel, key).await?;
            self.ensure_open()?;
            if let Some(ticket) = self
                .epoch
                .begin_operation(RSpaceOperationSource::Produce(&source))?
            {
                break (shared, locked, ticket);
            }
        };
        let joins = self.read_joins(&channel, key)?;
        ticket.authenticate_footprint(std::slice::from_ref(&channel), &joins)?;
        let outcome = ticket.outcome();
        let decision = ticket.observe_produce(&source, &channel, &data, authority)?;
        match outcome {
            NativeReplayOutcome::NativeStored => {
                require(decision, NativeReplayDecision::Granted)?;
                let mut completion = ticket.prepare(outcome)?;
                let publication = PublicationGuard::with_invalidation(&self.unavailable, || {
                    self.epoch.invalidate()
                });
                completion.publish();
                publication.complete();
                Ok(())
            }
            NativeReplayOutcome::DeniedIntroduction => {
                require(decision, NativeReplayDecision::Denied)?;
                self.publish_denial(ticket, outcome)
            }
            NativeReplayOutcome::SkippedIntroduction => {
                require(decision, NativeReplayDecision::OwnerRefused)?;
                self.publish_denial(ticket, outcome)
            }
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a,
            // replay step 5a): the recorded limit refused the native store.
            NativeReplayOutcome::LimitRefused => {
                require(decision, NativeReplayDecision::LimitRefused)?;
                self.publish_denial(ticket, outcome)
            }
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): a deferral row is
            // replayed only through its deferral.
            NativeReplayOutcome::Deferred => Err(mismatch()),
            NativeReplayOutcome::Stored |
            NativeReplayOutcome::Matched |
            NativeReplayOutcome::DeniedComm => Err(mismatch()),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part
    /// 2 item 5; S3, S4): replays the deferral row of `operation` in the
    /// firing that the COMM attempt `firing` opened: the first available
    /// row with that source and firing, with no wait, because a
    /// deferral row has no footprint and no predecessors. The introduction is
    /// checked with the authority that `resolve` gives, as for any
    /// introduction. A granted precharge publishes the row and returns its
    /// journal index, which the run of the operation names; a denied, skipped
    /// or limit-refused precharge fails as play did, and the operation is not
    /// deferred.
    pub async fn defer_with_authority<F, R>(
        &self,
        operation: crate::rspace::rspace_interface::DeferredOperation<C, P, A, K>,
        firing: usize,
        resolve: F,
    ) -> Result<usize, RSpaceError>
    where
        F: FnOnce(RSpaceOperationSource<'_>) -> Result<R, RSpaceError>,
        R: Borrow<Authority<C, P, A, K, E>>,
    {
        use crate::rspace::rspace_interface::DeferredOperation;
        match operation {
            DeferredOperation::Produce {
                channel,
                data,
                persistent,
            } => {
                let source = self.produce_source(&channel, &data, persistent)?;
                let authority = resolve(RSpaceOperationSource::Produce(&source))?;
                self.ensure_open()?;
                let _shared = self.gate.read().await;
                self.ensure_open()?;
                let mut ticket = self
                    .epoch
                    .begin_deferred_operation(RSpaceOperationSource::Produce(&source), firing)?
                    .ok_or_else(mismatch)?;
                // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 9;
                // step 6, part 2 item 5; S3): S5-R's `reserve_deferral` now
                // authenticates the empty footprint of the deferral row, so a
                // second check would fail at the introduction stage. It was:
                // ticket.authenticate_footprint(&[], &[])?;
                let outcome = ticket.outcome();
                let decision =
                    ticket.observe_produce(&source, &channel, &data, authority.borrow())?;
                self.finish_deferral(ticket, outcome, decision)
            }
            DeferredOperation::Consume {
                channels,
                patterns,
                continuation,
                persistent,
                peeks,
            } => {
                if channels.is_empty() || channels.len() != patterns.len() {
                    return Err(mismatch());
                }
                let (source, _channel_keys) =
                    self.consume_source(&channels, &patterns, &continuation, persistent)?;
                let authority = resolve(RSpaceOperationSource::Consume(&source))?;
                self.ensure_open()?;
                let _shared = self.gate.read().await;
                self.ensure_open()?;
                let mut ticket = self
                    .epoch
                    .begin_deferred_operation(RSpaceOperationSource::Consume(&source), firing)?
                    .ok_or_else(mismatch)?;
                // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 9;
                // step 6, part 2 item 5; S3): S5-R's `reserve_deferral` now
                // authenticates the empty footprint of the deferral row, so a
                // second check would fail at the introduction stage. It was:
                // ticket.authenticate_footprint(&[], &[])?;
                let outcome = ticket.outcome();
                let decision = ticket.observe_consume(
                    &source,
                    &channels,
                    &patterns,
                    &continuation,
                    &peeks,
                    authority.borrow(),
                )?;
                self.finish_deferral(ticket, outcome, decision)
            }
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part
    /// 2 item 5; S3): the end of a replayed deferral row, by its recorded
    /// outcome and the live decision of its introduction.
    fn finish_deferral(
        &self,
        ticket: E::Ticket,
        outcome: NativeReplayOutcome,
        decision: NativeReplayDecision,
    ) -> Result<usize, RSpaceError> {
        match outcome {
            NativeReplayOutcome::Deferred => {
                require(decision, NativeReplayDecision::Granted)?;
                let row = ticket.journal_row().ok_or_else(mismatch)?;
                let mut completion = ticket.prepare(outcome)?;
                let publication = PublicationGuard::with_invalidation(&self.unavailable, || {
                    self.epoch.invalidate()
                });
                completion.publish();
                publication.complete();
                Ok(row)
            }
            NativeReplayOutcome::DeniedIntroduction => {
                require(decision, NativeReplayDecision::Denied)?;
                self.publish_denial(ticket, outcome)
                    .and_then(|()| Err(mismatch()))
            }
            NativeReplayOutcome::SkippedIntroduction => {
                require(decision, NativeReplayDecision::OwnerRefused)?;
                self.publish_denial(ticket, outcome)
                    .and_then(|()| Err(mismatch()))
            }
            NativeReplayOutcome::LimitRefused => {
                require(decision, NativeReplayDecision::LimitRefused)?;
                self.publish_denial(ticket, outcome)
                    .and_then(|()| Err(mismatch()))
            }
            NativeReplayOutcome::Stored |
            NativeReplayOutcome::Matched |
            NativeReplayOutcome::DeniedComm |
            NativeReplayOutcome::NativeStored => Err(mismatch()),
        }
    }
}
