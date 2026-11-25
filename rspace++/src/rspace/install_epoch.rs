use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub(crate) struct InstallEpoch {
    seq: AtomicU64,
    closed: tokio::sync::Notify,
}

pub(crate) struct InstallWindow<'a>(&'a InstallEpoch);

impl InstallEpoch {
    pub(crate) fn begin(&self) -> InstallWindow<'_> {
        self.seq.fetch_add(1, Ordering::AcqRel);
        InstallWindow(self)
    }

    pub(crate) async fn read<T>(&self, mut observe: impl FnMut() -> T) -> T {
        loop {
            let start = self.seq.load(Ordering::Acquire);
            if start & 1 == 0 {
                let value = observe();
                if self.seq.load(Ordering::Acquire) == start {
                    return value;
                }
                continue;
            }
            let closed = self.closed.notified();
            if self.seq.load(Ordering::Acquire) == start {
                closed.await;
            }
        }
    }
}

impl Drop for InstallWindow<'_> {
    fn drop(&mut self) {
        self.0.seq.fetch_add(1, Ordering::Release);
        self.0.closed.notify_waiters();
    }
}

#[cfg(test)]
#[path = "../../tests/install_epoch/install_epoch_properties.rs"]
mod install_epoch_properties_tests;
