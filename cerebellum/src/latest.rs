//! The latest-value seam: one side publishes, the other waits for the next value published and
//! reads whatever was published last. The publisher never waits on the reader for longer than
//! a copy.

use std::sync::{Arc, Condvar, Mutex};

/// The value, and how many have been published.
pub struct Latest<T: Copy>(Arc<(Mutex<(T, u64)>, Condvar)>);

impl<T: Copy> Clone for Latest<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: Copy> Latest<T> {
    pub fn new(value: T) -> Self {
        Self(Arc::new((Mutex::new((value, 0)), Condvar::new())))
    }

    // A poisoned lock means a thread panicked holding it, which under `panic = "abort"` cannot
    // happen; if it ever does, that is a bug to see, not a value to carry on with.
    pub fn publish(&self, value: T) {
        let (lock, published) = &*self.0;
        let mut latest = lock.lock().expect("latest: poisoned");
        *latest = (value, latest.1 + 1);
        published.notify_all();
    }

    /// Waits until a value newer than the one numbered `seen` is published, and returns the
    /// latest; `seen` becomes its number. From 0, it returns at once once any was published.
    pub fn next(&self, seen: &mut u64) -> T {
        let (lock, published) = &*self.0;
        let latest = published
            .wait_while(lock.lock().expect("latest: poisoned"), |latest| latest.1 == *seen)
            .expect("latest: poisoned");
        *seen = latest.1;
        latest.0
    }
}
