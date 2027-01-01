use std::future::Future;
use std::sync::Arc;

use shared::rust::dag::observation_work::{WorkKind, WorkMeter};
use shared::rust::store::key_value_store::KvStoreError;
use tokio::sync::{oneshot, Semaphore, SemaphorePermit};

#[derive(Debug, thiserror::Error)]
#[error("The observer is busy computing block fault tolerance")]
pub struct BlockReadBusy;

pub struct BlockRead {
    client: oneshot::Sender<()>,
    slots: Arc<Semaphore>,
}

tokio::task_local! {
    static BLOCK_READ: Arc<BlockRead>;
}

impl BlockRead {
    pub async fn scope<T>(
        client: oneshot::Sender<()>,
        slots: Arc<Semaphore>,
        read: impl Future<Output = T>,
    ) -> T {
        BLOCK_READ
            .scope(Arc::new(Self { client, slots }), read)
            .await
    }

    pub(super) fn current() -> Option<Arc<Self>> { BLOCK_READ.try_with(Arc::clone).ok() }

    pub(super) fn enter(&self) -> eyre::Result<SemaphorePermit<'_>> {
        self.check_client()?;
        Ok(self.slots.try_acquire().map_err(|_| BlockReadBusy)?)
    }

    fn check_client(&self) -> Result<(), KvStoreError> {
        if self.client.is_closed() {
            return Err(self.reject("cancelled"));
        }
        Ok(())
    }
}

impl WorkMeter for BlockRead {
    const ENABLED: bool = true;

    fn charge(&self, _: WorkKind, _: u64, _: u64) -> Result<(), KvStoreError> {
        self.check_client()
    }

    fn expand(&self, _: usize) -> Result<(), KvStoreError> { self.check_client() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn block_read_stops_an_active_walk_when_the_client_goes_away() {
        let slots = Arc::new(Semaphore::new(1));
        let (client, connected) = oneshot::channel();
        let (started, ready) = oneshot::channel();
        let (resume, next) = oneshot::channel();
        let worker_slots = slots.clone();
        let worker = tokio::task::spawn_blocking(move || {
            let walk = async {
                let read = BlockRead::current().unwrap();
                let _permit = read.enter().unwrap();
                read.step(WorkKind::Traversal).unwrap();
                started.send(()).unwrap();
                next.await.unwrap();
                assert!(read.step(WorkKind::Traversal).is_err());
                assert!(read.expand(1).is_err());
            };
            tokio::runtime::Handle::current().block_on(BlockRead::scope(client, worker_slots, walk))
        });
        ready.await.unwrap();
        drop(connected);
        assert_eq!(slots.available_permits(), 0);
        resume.send(()).unwrap();
        worker.await.unwrap();
        assert_eq!(slots.available_permits(), 1);
        assert!(BlockRead::current().is_none());
    }

    #[tokio::test]
    async fn block_read_refuses_abandoned_work_before_taking_a_slot() {
        let slots = Arc::new(Semaphore::new(1));
        let (client, connected) = oneshot::channel();
        drop(connected);
        BlockRead::scope(client, slots.clone(), async {
            assert!(BlockRead::current().unwrap().enter().is_err());
            assert_eq!(slots.available_permits(), 1);
        })
        .await;
        assert!(BlockRead::current().is_none());
    }
}
