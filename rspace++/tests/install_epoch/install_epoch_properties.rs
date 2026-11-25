use std::cell::{Cell, RefCell};
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Wake, Waker};
use std::thread;
use std::time::Duration;

use super::{InstallEpoch, InstallWindow};

const CLOSED_WINDOWS: u64 = 64;
const PARKED_READERS: usize = 3;
const STRESS_WINDOWS: u64 = 20_000;
const STRESS_READERS: usize = 4;
const STRESS_TIMEOUT: Duration = Duration::from_secs(120);

struct CountingWaker {
    wakes: AtomicUsize,
}

impl Wake for CountingWaker {
    fn wake(self: Arc<Self>) { self.wakes.fetch_add(1, Ordering::SeqCst); }
}

impl CountingWaker {
    fn wakes(&self) -> usize { self.wakes.load(Ordering::SeqCst) }
}

fn counting_waker() -> (Arc<CountingWaker>, Waker) {
    let counter = Arc::new(CountingWaker {
        wakes: AtomicUsize::new(0),
    });
    let waker = Waker::from(Arc::clone(&counter));
    (counter, waker)
}

struct ParkingWaker(thread::Thread);

impl Wake for ParkingWaker {
    fn wake(self: Arc<Self>) { self.0.unpark(); }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ParkingWaker(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}

fn sequence(epoch: &InstallEpoch) -> u64 { epoch.seq.load(Ordering::SeqCst) }

fn open_a_window_then(epoch: &InstallEpoch, outcome: Result<(), String>) -> Result<u64, String> {
    let _window = epoch.begin();
    outcome?;
    Ok(sequence(epoch))
}

#[derive(Clone, Copy, Debug)]
enum Disturbance {
    Nothing,
    WholeWindow,
    OpenedWindow,
}

#[test]
fn seq_is_odd_exactly_while_a_window_is_open() {
    let epoch = InstallEpoch::default();
    assert_eq!(sequence(&epoch), 0, "a new epoch starts with no window open");
    for closed in 0..CLOSED_WINDOWS {
        let window = epoch.begin();
        assert_eq!(sequence(&epoch), 2 * closed + 1, "an open window makes the counter odd");
        drop(window);
        assert_eq!(sequence(&epoch), 2 * closed + 2, "closing the window makes the counter even");
    }

    let before = sequence(&epoch);
    assert_eq!(
        open_a_window_then(&epoch, Ok(())),
        Ok(before + 1),
        "the counter is odd inside the window"
    );
    assert_eq!(sequence(&epoch), before + 2, "a window closes when its scope ends");
    assert_eq!(
        open_a_window_then(&epoch, Err("installation failed".to_string())),
        Err("installation failed".to_string())
    );
    assert_eq!(sequence(&epoch), before + 4, "a window closes on an early error return");
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let _window = epoch.begin();
        panic!("installation panicked inside its window");
    }));
    assert!(unwound.is_err(), "the installation inside the window panicked");
    assert_eq!(sequence(&epoch), before + 6, "a window closes when its installation unwinds");
}

#[test]
fn a_read_returns_only_an_observation_made_while_seq_was_even_and_unchanged() {
    for disturbance in [Disturbance::Nothing, Disturbance::WholeWindow, Disturbance::OpenedWindow] {
        let epoch = InstallEpoch::default();
        let held: RefCell<Option<InstallWindow<'_>>> = RefCell::new(None);
        let observations: RefCell<Vec<(u64, u64)>> = RefCell::new(Vec::with_capacity(2));
        let (counter, waker) = counting_waker();
        let mut context = Context::from_waker(&waker);
        let mut reading = pin!(epoch.read(|| {
            let before = sequence(&epoch);
            if observations.borrow().is_empty() {
                match disturbance {
                    Disturbance::Nothing => {}
                    Disturbance::WholeWindow => drop(epoch.begin()),
                    Disturbance::OpenedWindow => *held.borrow_mut() = Some(epoch.begin()),
                }
            }
            let after = sequence(&epoch);
            observations.borrow_mut().push((before, after));
            (before, after)
        }));

        let first_poll = reading.as_mut().poll(&mut context);
        let returned = match (disturbance, first_poll) {
            (Disturbance::OpenedWindow, Poll::Pending) => {
                assert_eq!(
                    observations.borrow().as_slice(),
                    [(0, 1)],
                    "{disturbance:?}: the reader parks instead of observing inside the window"
                );
                assert_eq!(counter.wakes(), 0, "{disturbance:?}: nothing woke the reader yet");
                drop(held.borrow_mut().take());
                assert_eq!(
                    counter.wakes(),
                    1,
                    "{disturbance:?}: closing the window wakes the reader"
                );
                match reading.as_mut().poll(&mut context) {
                    Poll::Ready(returned) => returned,
                    Poll::Pending => {
                        panic!("{disturbance:?}: the reader stayed parked after the close")
                    }
                }
            }
            (Disturbance::Nothing | Disturbance::WholeWindow, Poll::Ready(returned)) => returned,
            (_, first_poll) => {
                panic!("{disturbance:?}: unexpected first poll (ready: {})", first_poll.is_ready())
            }
        };

        let expected = match disturbance {
            Disturbance::Nothing => ((0, 0), vec![(0, 0)]),
            Disturbance::WholeWindow => ((2, 2), vec![(0, 2), (2, 2)]),
            Disturbance::OpenedWindow => ((2, 2), vec![(0, 1), (2, 2)]),
        };
        assert_eq!(
            (returned, observations.borrow().clone()),
            expected,
            "{disturbance:?}: only an observation with an even, unchanged counter is returned"
        );
        assert!(
            observations
                .borrow()
                .iter()
                .all(|(before, _)| before % 2 == 0),
            "{disturbance:?}: no observation starts while a window is open"
        );
        assert_eq!(
            returned.1,
            sequence(&epoch),
            "{disturbance:?}: the returned observation is current"
        );
    }
}

#[test]
fn a_reader_parked_on_a_window_is_woken_when_it_closes() {
    let epoch = InstallEpoch::default();
    let observed = Cell::new(0usize);
    let window = epoch.begin();
    let mut readers: Vec<_> = (0..PARKED_READERS)
        .map(|_| {
            let (counter, waker) = counting_waker();
            let reading = Box::pin(epoch.read(|| {
                observed.set(observed.get() + 1);
                sequence(&epoch)
            }));
            (counter, waker, reading)
        })
        .collect();
    for (counter, waker, reading) in readers.iter_mut() {
        assert!(
            reading
                .as_mut()
                .poll(&mut Context::from_waker(waker))
                .is_pending(),
            "a reader parks while a window is open"
        );
        assert_eq!(counter.wakes(), 0, "a parked reader is not woken before the close");
    }
    assert_eq!(observed.get(), 0, "no reader observes while a window is open");
    drop(window);
    for (counter, waker, reading) in readers.iter_mut() {
        assert_eq!(counter.wakes(), 1, "closing the window wakes every parked reader once");
        assert_eq!(
            reading.as_mut().poll(&mut Context::from_waker(waker)),
            Poll::Ready(2),
            "a woken reader observes the installed state"
        );
    }
    assert_eq!(observed.get(), PARKED_READERS, "each reader observed exactly once");

    let (counter, waker) = counting_waker();
    let mut context = Context::from_waker(&waker);
    let first_window = epoch.begin();
    let mut reparked = pin!(epoch.read(|| sequence(&epoch)));
    assert!(
        reparked.as_mut().poll(&mut context).is_pending(),
        "the reader parks on the first window"
    );
    drop(first_window);
    assert_eq!(counter.wakes(), 1, "the first close wakes the reader");
    let second_window = epoch.begin();
    assert!(
        reparked.as_mut().poll(&mut context).is_pending(),
        "a reader woken into a newly opened window parks again"
    );
    drop(second_window);
    assert_eq!(counter.wakes(), 2, "the second close wakes the re-parked reader");
    assert_eq!(reparked.as_mut().poll(&mut context), Poll::Ready(6));
}

#[test]
fn concurrent_readers_never_observe_a_half_installed_pair_and_always_finish() {
    let epoch = Arc::new(InstallEpoch::default());
    let first = Arc::new(AtomicU64::new(0));
    let second = Arc::new(AtomicU64::new(0));
    let installing = Arc::new(AtomicBool::new(true));
    let (finished_sender, finished) = mpsc::channel::<Result<u64, (u64, u64)>>();
    let mut readers = Vec::with_capacity(STRESS_READERS);
    for _ in 0..STRESS_READERS {
        let epoch = Arc::clone(&epoch);
        let first = Arc::clone(&first);
        let second = Arc::clone(&second);
        let installing = Arc::clone(&installing);
        let finished_sender = finished_sender.clone();
        readers.push(thread::spawn(move || {
            let mut reads = 0u64;
            let mut outcome = Ok(0);
            while installing.load(Ordering::Acquire) {
                let pair = block_on(
                    epoch.read(|| (first.load(Ordering::Acquire), second.load(Ordering::Acquire))),
                );
                if pair.0 != pair.1 {
                    outcome = Err(pair);
                    break;
                }
                reads += 1;
                outcome = Ok(reads);
            }
            finished_sender
                .send(outcome)
                .expect("the test thread waits for every reader");
        }));
    }
    drop(finished_sender);
    for generation in 1..=STRESS_WINDOWS {
        let window = epoch.begin();
        first.store(generation, Ordering::Release);
        thread::yield_now();
        second.store(generation, Ordering::Release);
        drop(window);
    }
    installing.store(false, Ordering::Release);
    for _ in 0..STRESS_READERS {
        let outcome = finished
            .recv_timeout(STRESS_TIMEOUT)
            .expect("a reader parked on a closed window was never woken");
        assert!(outcome.is_ok(), "a reader observed a half-installed pair: {outcome:?}");
    }
    for reader in readers {
        reader.join().expect("a reader thread panicked");
    }
}
