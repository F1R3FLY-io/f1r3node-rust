//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in
//! native replay; step 5): the cell view of the native session. A native call
//! (the REV wallet, bond and genesis natives) reads and writes its token cells
//! through these methods while the session replays the evaluation, as play's
//! natives use the runtime's HotStore.

use super::*;
use crate::rspace::history::native_reader::{NativeLeafKind, decode_datum};
use crate::rspace::hot_store::native_index::NativeEntry;
use crate::rspace::hot_store_action::HotStoreAction;

fn boundary_held() -> RSpaceError {
    RSpaceError::InterpreterError(
        "native replay cell view found a session boundary in progress".to_owned(),
    )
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
    E: NativeReplayEpoch,
{
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives
    /// in native replay; step 5): one cell operation. It takes the shared
    /// side of the gate without waiting, checks that the session is open,
    /// warms the channel's data entry and runs `operation` on the
    /// entry. Every error invalidates the session.
    fn with_cell<T>(
        &self,
        channel: &C,
        operation: impl FnOnce(StoreKey, &NativeEntry<C, Vec<Datum<A>>>) -> Result<T, RSpaceError>,
    ) -> Result<T, RSpaceError> {
        let publication =
            PublicationGuard::with_invalidation(&self.unavailable, || self.epoch.invalidate());
        let _shared = self.gate.try_read().map_err(|_| boundary_held())?;
        self.ensure_open()?;
        let key = channel_key(channel)?;
        let entry = self.store.warm_data(channel, key, &|| {
            self.read_records(NativeLeafKind::Data, &key.0, decode_datum::<A>)
        })?;
        let result = operation(key, entry.as_ref())?;
        publication.complete();
        Ok(result)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives
    /// in native replay; step 5): the data of `channel`, as
    /// `HotStore::get_data` gives it in play.
    pub fn cell_data(&self, channel: &C) -> Result<Vec<Datum<A>>, RSpaceError> {
        self.with_cell(channel, |_, entry| Ok(entry.value.clone()))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23;
    /// step 5; recording format F6): the data of `channel` in the session's
    /// pre-state, read from history at the session's root, as
    /// `HotStore::get_data_at` reads a channel that no write changed. It
    /// warms no entry. Every error invalidates the session.
    pub fn history_data(&self, channel: &C) -> Result<Vec<Datum<A>>, RSpaceError> {
        let publication =
            PublicationGuard::with_invalidation(&self.unavailable, || self.epoch.invalidate());
        let _shared = self.gate.try_read().map_err(|_| boundary_held())?;
        self.ensure_open()?;
        let key = channel_key(channel)?;
        let data = self.read_records(NativeLeafKind::Data, &key.0, decode_datum::<A>)?;
        publication.complete();
        Ok(data)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives
    /// in native replay; step 5): puts `datum` first in the data of
    /// `channel`, as `HotStore::put_datum` does in play.
    pub fn put_cell(&self, channel: &C, datum: Datum<A>) -> Result<(), RSpaceError> {
        self.with_cell(channel, |key, _| self.store.put_datum(channel, key, datum))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives
    /// in native replay; step 5): removes the datum at `index` from the
    /// data of `channel`, as `HotStore::remove_datum` does in play, with
    /// the same bounds error.
    pub fn remove_cell(&self, channel: &C, index: i32) -> Result<(), RSpaceError> {
        self.with_cell(channel, |key, _| self.store.remove_datum(channel, key, index))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives
    /// in native replay; step 5): the session's changes for the merge of a
    /// replayed run: the entries that a write changed since the session
    /// began, as owned actions, continuations, data and joins, each
    /// map in digest order. It takes the exclusive side of the gate.
    pub async fn changes(&self) -> Result<Vec<HotStoreAction<C, P, A, K>>, RSpaceError> {
        let _exclusive = self.gate.write().await;
        self.ensure_open()?;
        Ok(self.store.dirty_entries().owned_actions())
    }
}
