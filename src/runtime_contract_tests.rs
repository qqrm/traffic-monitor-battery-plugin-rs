//! Controlled I/O against the production worker loop, without touching hardware.
use super::*;
use crate::{abi::WbOptions, config::CONFIG_FILE, model::ASSIGNED};
use std::sync::{atomic::AtomicUsize, mpsc::Sender};
use wireless_battery::device::{DeviceKind, DeviceStatus};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const DEADLINE: Duration = Duration::from_secs(5);

struct BlockedPoll {
    release: Option<Sender<()>>,
    stopped: Receiver<()>,
    directory: PathBuf,
    calls: Arc<AtomicUsize>,
}

impl BlockedPoll {
    fn start() -> TestResult<(Arc<Runtime>, Self)> {
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let directory = std::env::temp_dir().join(format!(
            "tm-battery-controlled-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed),
        ));
        std::fs::create_dir_all(&directory)?;
        let runtime = Arc::new(Runtime::default());
        runtime
            .configure(directory.clone())
            .map_err(|error| error.to_string())?;
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (stopped_tx, stopped_rx) = mpsc::channel();
        let calls = Arc::new(AtomicUsize::new(0));
        let poll_calls = Arc::clone(&calls);
        runtime
            .tick_with(false, move |shared, receiver| {
                let result = worker_loop(shared, receiver, |_| {
                    poll_calls.fetch_add(1, Ordering::Relaxed);
                    entered_tx.send(()).map_err(io::Error::other)?;
                    release_rx
                        .recv_timeout(DEADLINE)
                        .map_err(io::Error::other)?;
                    Ok(vec![DeviceStatus {
                        percent: Some(99),
                        ..DeviceStatus::new("blocked-device", "Blocked device", DeviceKind::Mouse)
                    }])
                });
                let _ = stopped_tx.send(());
                result
            })
            .map_err(|error| error.to_string())?;
        let blocked = Self {
            release: Some(release_tx),
            stopped: stopped_rx,
            directory,
            calls,
        };
        // The test proceeds only after the transport is actually inside its wait.
        entered_rx.recv_timeout(DEADLINE)?;
        Ok((runtime, blocked))
    }

    fn release(&mut self) {
        if let Some(release) = self.release.take() {
            let _ = release.send(());
        }
    }

    fn finish(mut self, runtime: Arc<Runtime>) -> TestResult {
        self.release();
        drop(runtime);
        self.stopped.recv_timeout(DEADLINE)?;
        std::fs::remove_dir_all(&self.directory)?;
        Ok(())
    }
}

impl Drop for BlockedPoll {
    fn drop(&mut self) {
        // Release the test transport even when an assertion fails. Never strand
        // the production scheduler in a test-owned blocking receive.
        self.release();
    }
}

fn wait_snapshot(
    runtime: &Runtime,
    accept: impl Fn(&WbSnapshot) -> bool,
) -> TestResult<WbSnapshot> {
    let deadline = Instant::now() + DEADLINE;
    loop {
        let snapshot = runtime.snapshot();
        if accept(&snapshot) {
            return Ok(snapshot);
        }
        if Instant::now() >= deadline {
            return Err("controlled poll did not publish the expected snapshot".into());
        }
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn blocked_discovery_keeps_reads_and_tick_responsive_and_coalesces_requests() -> TestResult {
    let (runtime, mut blocked) = BlockedPoll::start()?;
    let requester_runtime = Arc::clone(&runtime);
    let (done_tx, done_rx) = mpsc::channel();
    let requester = thread::spawn(move || {
        let mut result = Ok(());
        for _ in 0..1000 {
            let snapshot = requester_runtime.snapshot();
            if snapshot.slots[0].percent != -1 {
                result = Err("an in-flight poll fabricated a reading".to_owned());
                break;
            }
            if let Err(error) = requester_runtime.tick(false) {
                result = Err(error.to_string());
                break;
            }
        }
        let _ = done_tx.send(result);
    });
    let response = done_rx.recv_timeout(Duration::from_secs(2));
    // Cleanup precedes assertions, including the timeout branch. If a future
    // change waits on device I/O, this test fails instead of waiting forever.
    blocked.release();
    requester.join().map_err(|_| "callback thread panicked")?;
    let published = wait_snapshot(&runtime, |snapshot| snapshot.slots[0].percent == 99)?;
    let polls = blocked.calls.load(Ordering::Relaxed);
    blocked.finish(runtime)?;

    response.map_err(|_| "snapshot/tick waited for the blocked device poll")??;
    assert_eq!(polls, 1, "ordinary host ticks must not queue extra polls");
    assert_ne!(published.slots[0].flags & ASSIGNED, 0);
    Ok(())
}

#[test]
fn options_change_discards_the_result_of_an_inflight_device_scan() -> TestResult {
    let (runtime, mut blocked) = BlockedPoll::start()?;
    let options_runtime = Arc::clone(&runtime);
    let (done_tx, done_rx) = mpsc::channel();
    let changer = thread::spawn(move || {
        let result = options_runtime
            .set_options(WbOptions {
                preview: 1,
                ..WbOptions::default()
            })
            .map_err(|error| error.to_string());
        let _ = done_tx.send(result);
    });
    let response = done_rx.recv_timeout(Duration::from_secs(2));
    blocked.release();
    changer.join().map_err(|_| "options thread panicked")?;
    // The option change publishes revision 1. Revision 2 proves that the
    // scheduler resumed after the blocked old-generation scan returned.
    let published = wait_snapshot(&runtime, |snapshot| snapshot.revision >= 2)?;
    let saved = Config::load(&blocked.directory)?;
    let bytes = std::fs::read_to_string(blocked.directory.join(CONFIG_FILE))?;
    blocked.finish(runtime)?;

    response.map_err(|_| "changing options waited for the blocked device poll")??;
    assert_eq!(
        published
            .slots
            .iter()
            .filter(|slot| slot.flags & ASSIGNED != 0)
            .count(),
        4,
        "the old physical result must not enter the new preview model",
    );
    assert!(saved.preview);
    assert!(saved.bindings.iter().all(Option::is_none));
    assert!(!bytes.contains("blocked-device"));
    Ok(())
}
