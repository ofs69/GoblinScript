//! Stopping a draft in flight.
//!
//! The queue and API request a stop directly. CLI drafts handle Ctrl-C
//! without taking over terminal input.
//!
//! Cancelling is always SAFE to do abruptly: nothing downstream of a stage
//! commits until that stage finishes (latents land in a `.part` file, the
//! funscript is written once), and the cache is built to be resumed. So the
//! loops check between chunks and unwind; they never have to unwind cleanly.

use std::sync::atomic::{AtomicUsize, Ordering};

/// How many times the user has asked to stop. Counted, not just flagged: the
/// first ask unwinds the draft, and a second one -- pressed because the first
/// looked ignored, which it will while a 20 s forward finishes -- exits on the
/// spot.
static ASKS: AtomicUsize = AtomicUsize::new(0);

/// Install once for the CLI batch. The first interrupt asks workers to stop
/// at a chunk boundary. A second interrupt exits even during a long forward.
pub fn listen_for_interrupts() -> std::io::Result<()> {
    // SAFETY: the handler only touches an atomic and uses async-signal-safe exit.
    unsafe {
        signal_hook::low_level::register(signal_hook::consts::SIGINT, || {
            if request() > 1 {
                signal_hook::low_level::exit(130);
            }
        })?;
    }
    Ok(())
}

/// Record an ask to stop and return how many there have now been.
pub fn request() -> usize {
    ASKS.fetch_add(1, Ordering::Relaxed) + 1
}

pub fn requested() -> bool {
    ASKS.load(Ordering::Relaxed) > 0
}

/// The error a cancelled stage returns, so `main` can tell "the user stopped
/// this" from "this failed" -- one is a clean exit, the other is a red line and
/// a non-zero code.
#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "stopped")
    }
}

impl std::error::Error for Cancelled {}

/// `?` this anywhere a long loop can afford to stop.
pub fn check() -> anyhow::Result<()> {
    if requested() {
        anyhow::bail!(Cancelled);
    }
    // Whoever borrowed the GPU for something short has it until they are done
    // -- unless that is this very thread, which would wait for itself.
    if !MINE.get() {
        drop(TURN.lock().unwrap_or_else(|e| e.into_inner()));
    }
    Ok(())
}

/// The GPU's turn-taking. A draft holds the card for as long as its encode
/// runs, and the bench may ask for one more model's tracks meanwhile -- a head
/// pass, seconds against the encode's hour. The two never run side by side:
/// the long loop waits at its next chunk boundary, which is the same place it
/// can be stopped at, and goes on when the turn drops.
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

thread_local! {
    static MINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub struct Turn(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

impl Drop for Turn {
    fn drop(&mut self) {
        MINE.set(false);
    }
}

pub fn borrow_gpu() -> Turn {
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    MINE.set(true);
    Turn(turn)
}

/// Test-only: the ask counter is process-global, so a test that SETS it and a
/// test whose loop READS it cannot run at the same time -- the second would
/// see a stop nobody asked of it. Both take this lock, and the setter puts the
/// counter back before it lets go.
#[cfg(test)]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Nobody has asked to stop. The API server calls this between jobs: a
/// client that cancelled one session's draft has not cancelled the next one.
pub fn reset() {
    ASKS.store(0, Ordering::Relaxed);
}

/// Was this error a cancellation rather than a failure?
pub fn is_cancel(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Cancelled>().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    // A cancel has to stay recognizable after a caller adds context to it.
    // Otherwise it reaches `main` as an ordinary failure and the user who
    // pressed Ctrl-C gets a red error line and a dead batch instead of a stop.
    #[test]
    fn a_cancel_survives_being_given_context() {
        let e = anyhow::Error::from(Cancelled).context("while encoding 000123");
        assert!(is_cancel(&e), "{e:#}");
    }

    // ...and nothing else is mistaken for one.
    #[test]
    fn an_ordinary_failure_is_not_a_cancel() {
        let e = anyhow::anyhow!("ffmpeg exited 1").context("while transcoding");
        assert!(!is_cancel(&e), "{e:#}");
    }

    // The long loop's own check runs inside a head pass too, on the thread that
    // borrowed the card: it must not wait for itself, and everybody else must.
    #[test]
    fn a_borrowed_gpu_holds_everyone_but_the_borrower() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        let turn = borrow_gpu();
        assert!(check().is_ok());
        let other = std::thread::spawn(check);
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(!other.is_finished());
        drop(turn);
        assert!(other.join().unwrap().is_ok());
    }

    // The count is what separates "stop at the next chunk" from "stop NOW",
    // and the second press has to be distinguishable even though the first
    // already set the flag.
    #[test]
    fn asks_are_counted_not_just_flagged() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        assert!(!requested());
        assert_eq!(request(), 1);
        assert!(requested());
        assert_eq!(request(), 2);
        assert!(check().is_err());
        reset();
    }
}
