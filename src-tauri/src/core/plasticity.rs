use std::sync::atomic::{AtomicBool, Ordering};

pub struct PlasticityGate {
    manual_lock: AtomicBool,
}

impl PlasticityGate {
    pub fn new() -> Self {
        Self {
            manual_lock: AtomicBool::new(false),
        }
    }

    pub fn is_locked(&self) -> bool {
        self.manual_lock.load(Ordering::Relaxed)
    }

    pub fn toggle(&self) -> bool {
        let prev = self.manual_lock.fetch_xor(true, Ordering::Relaxed);
        !prev
    }

    pub fn lock(&self) -> bool {
        let was_locked = self.manual_lock.swap(true, Ordering::Relaxed);
        !was_locked
    }
}
