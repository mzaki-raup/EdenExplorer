//! Answers to questions that can take a while to ask, for code that draws
//! every frame.
//!
//! "Is this a folder", "how much space is free", "does this folder have a
//! `desktop.ini`" are each one system call - instant on a local SSD, and
//! seconds on a drive that has spun down, a slow share, or a server that has
//! gone away. Asked from draw code they freeze the window for exactly that
//! long. A [`Lookup`] never waits: it hands back the last answer it has (or
//! `None` the first time), asks again in the background when that answer is
//! missing or old, and repaints once the new one is in.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{Sender, unbounded};

type Job = Box<dyn FnOnce() + Send>;

/// A few shared workers rather than a thread per question: a folder of 500
/// subfolders asks 500 questions at once.
const WORKERS: usize = 4;

static POOL: LazyLock<Sender<Job>> = LazyLock::new(|| {
    let (tx, rx) = unbounded::<Job>();
    for _ in 0..WORKERS {
        let rx = rx.clone();
        std::thread::spawn(move || {
            while let Ok(job) = rx.recv() {
                job();
            }
        });
    }
    tx
});

/// Runs `job` on one of the shared background workers.
pub fn run(job: impl FnOnce() + Send + 'static) {
    let _ = POOL.send(Box::new(job));
}

struct Inner<K, V> {
    known: HashMap<K, (Instant, V)>,
    asking: HashSet<K>,
}

pub struct Lookup<K, V> {
    inner: Arc<Mutex<Inner<K, V>>>,
    /// Answers kept before the oldest are dropped (they are simply asked
    /// again if still needed).
    capacity: usize,
}

impl<K, V> Lookup<K, V>
where
    K: Clone + Eq + Hash + Send + 'static,
    V: Clone + Send + 'static,
{
    pub fn new(capacity: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                known: HashMap::new(),
                asking: HashSet::new(),
            })),
            capacity,
        }
    }

    /// The last known answer for `key` - `None` until the first one is in.
    /// Starts asking in the background when there is none yet, or the one
    /// there is has passed `max_age`; an old answer is still returned in the
    /// meantime, so a value on screen never blinks out while it is refreshed.
    pub fn get(&self, key: &K, max_age: Duration, ask: fn(&K) -> V) -> Option<V> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (fresh, value) = match inner.known.get(key) {
            Some((at, value)) => (at.elapsed() < max_age, Some(value.clone())),
            None => (false, None),
        };
        if !fresh && inner.asking.insert(key.clone()) {
            drop(inner);
            let (shared, key, capacity) = (Arc::clone(&self.inner), key.clone(), self.capacity);
            run(move || {
                let value = ask(&key);
                let mut inner = shared.lock().unwrap_or_else(|e| e.into_inner());
                if inner.known.len() >= capacity && !inner.known.contains_key(&key) {
                    let cutoff = inner.known.len() / 2;
                    let mut ages: Vec<Instant> = inner.known.values().map(|(at, _)| *at).collect();
                    ages.sort_unstable();
                    let oldest_kept = ages[cutoff];
                    inner.known.retain(|_, (at, _)| *at >= oldest_kept);
                }
                inner.asking.remove(&key);
                inner.known.insert(key, (Instant::now(), value));
                drop(inner);
                crate::gui::windows::windowsoverrides::request_repaint();
            });
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn wait_for<V>(mut read: impl FnMut() -> Option<V>) -> V {
        let started = Instant::now();
        loop {
            if let Some(value) = read() {
                return value;
            }
            assert!(started.elapsed() < Duration::from_secs(5), "no answer arrived");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_first_get_does_not_wait_and_the_answer_arrives_later() {
        fn slow(key: &u32) -> u32 {
            std::thread::sleep(Duration::from_millis(150));
            key * 2
        }
        let lookup = Lookup::new(16);
        let started = Instant::now();
        assert_eq!(lookup.get(&21, Duration::from_secs(60), slow), None);
        assert!(started.elapsed() < Duration::from_millis(100), "get waited for the answer");
        assert_eq!(wait_for(|| lookup.get(&21, Duration::from_secs(60), slow)), 42);
    }

    #[test]
    fn a_question_in_flight_is_not_asked_twice() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn counted(_: &u32) -> u32 {
            ASKED.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(100));
            7
        }
        let lookup = Lookup::new(16);
        for _ in 0..50 {
            lookup.get(&1, Duration::from_secs(60), counted);
        }
        assert_eq!(wait_for(|| lookup.get(&1, Duration::from_secs(60), counted)), 7);
        assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn an_old_answer_is_still_returned_while_it_is_asked_again() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn counted(_: &u32) -> usize {
            ASKED.fetch_add(1, Ordering::SeqCst) + 1
        }
        let lookup = Lookup::new(16);
        assert_eq!(wait_for(|| lookup.get(&1, Duration::from_secs(60), counted)), 1);
        // Zero max age: every answer is already old.
        assert_eq!(lookup.get(&1, Duration::ZERO, counted), Some(1));
        assert_eq!(
            wait_for(|| lookup.get(&1, Duration::from_secs(60), counted).filter(|v| *v == 2)),
            2
        );
    }

    #[test]
    fn the_oldest_answers_are_dropped_at_capacity() {
        fn answer(key: &u32) -> u32 {
            *key
        }
        let lookup = Lookup::new(8);
        for key in 0..40u32 {
            wait_for(|| lookup.get(&key, Duration::from_secs(60), answer));
        }
        let kept = lookup.inner.lock().unwrap().known.len();
        assert!(kept <= 8, "kept {kept} answers");
        // The newest is among them.
        assert_eq!(lookup.get(&39, Duration::from_secs(60), answer), Some(39));
    }
}
