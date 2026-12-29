#[cfg(target_os = "linux")]
use std::sync::OnceLock;
#[cfg(target_os = "linux")]
use std::time::Instant;

#[cfg(target_os = "linux")]
static START: OnceLock<(Instant, f64)> = OnceLock::new();

#[cfg(target_os = "linux")]
fn cpu_seconds() -> f64 {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
    time.tv_sec as f64 + time.tv_nsec as f64 * 1e-9
}

#[cfg(target_os = "linux")]
pub fn enable() {
    START.get_or_init(|| {
        metrics::gauge!("rspace.comm.start.micros")
            .set(chrono::Utc::now().timestamp_micros() as f64);
        (Instant::now(), cpu_seconds())
    });
}

#[cfg(target_os = "linux")]
pub fn sample_clocks() {
    if let Some((wall, cpu)) = START.get() {
        metrics::gauge!("rspace.comm.wall.seconds").set(wall.elapsed().as_secs_f64());
        metrics::gauge!("rspace.comm.cpu.seconds").set(cpu_seconds() - cpu);
    }
}

#[cfg(any(target_os = "linux", test))]
fn counter(phase: &'static str, cpu: usize) -> metrics::Counter {
    metrics::counter!("rspace.comm.events", "phase" => phase, "cpu" => cpu.to_string())
}

#[cfg(target_os = "linux")]
pub(super) fn record(phase: &'static str) {
    if START.get().is_none() {
        return;
    }
    const SIZE: usize = rustix::thread::CpuSet::MAX_CPU;
    static EXECUTION: [OnceLock<metrics::Counter>; SIZE] = [const { OnceLock::new() }; SIZE];
    static REPLAY: [OnceLock<metrics::Counter>; SIZE] = [const { OnceLock::new() }; SIZE];
    let cpu = rustix::thread::sched_getcpu();
    let counters = if phase == "execution" {
        &EXECUTION
    } else {
        &REPLAY
    };
    if let Some(slot) = counters.get(cpu) {
        slot.get_or_init(|| counter(phase, cpu)).increment(1);
    } else {
        counter(phase, cpu).increment(1);
    }
}

#[cfg(not(target_os = "linux"))]
pub(super) fn record(_: &'static str) {}

#[cfg(test)]
mod tests {
    use metrics_util::debugging::{DebugValue, DebuggingRecorder};

    #[test]
    fn separates_processors_and_replay() {
        let recorder = DebuggingRecorder::new();
        metrics::with_local_recorder(&recorder, || {
            super::counter("execution", 2).increment(1);
            super::counter("execution", 2).increment(1);
            super::counter("execution", 5).increment(1);
            super::counter("replay", 2).increment(1);
        });
        let snapshot = recorder.snapshotter().snapshot().into_vec();
        assert_eq!(snapshot.len(), 3);
        assert_eq!(snapshot[0].3, DebugValue::Counter(2));
        assert_eq!(snapshot[1].3, DebugValue::Counter(1));
        assert_eq!(snapshot[2].3, DebugValue::Counter(1));
    }
}
