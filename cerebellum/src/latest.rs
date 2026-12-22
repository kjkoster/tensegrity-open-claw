//! The latest-value seam: one side publishes, the other reads whatever was published last.
//! Neither waits on the other for longer than a copy.

use std::sync::{Arc, Mutex};

pub struct Latest<T: Copy>(Arc<Mutex<T>>);

impl<T: Copy> Clone for Latest<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: Copy> Latest<T> {
    pub fn new(value: T) -> Self {
        Self(Arc::new(Mutex::new(value)))
    }

    // A poisoned lock means a thread panicked holding it, which under `panic = "abort"` cannot
    // happen; if it ever does, that is a bug to see, not a value to carry on with.
    pub fn publish(&self, value: T) {
        *self.0.lock().expect("latest: poisoned") = value;
    }

    pub fn get(&self) -> T {
        *self.0.lock().expect("latest: poisoned")
    }
}
