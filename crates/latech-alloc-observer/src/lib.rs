//! Audited Rust global-allocator accounting for native CLI jobs.
//!
//! This crate is the only repository location permitted to contain `unsafe`
//! code. Other workspace crates keep the workspace `unsafe_code = "forbid"`
//! lint. The single unsafe module implements `GlobalAlloc` as a thin proxy
//! over `std::alloc::System`; it only records cumulative request totals in
//! lock-free atomics.
//!
//! [`CountingAllocator`] counts every `alloc`, `alloc_zeroed`, and `realloc`
//! request that reaches the global allocator, before delegation. Requested
//! bytes add `Layout::size()` for allocation requests and the full new size
//! for `realloc`; `dealloc` is not charged. Failed attempts still count as
//! requests. The totals exclude allocations outside Rust's global allocator
//! and do not measure live memory, peak memory, or elapsed time.
use std::sync::atomic::{AtomicUsize, Ordering};

/// Cumulative allocator request totals observed by a [`Counter`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub allocation_requests: usize,
    pub requested_bytes: usize,
}

impl Counts {
    /// Return totals accumulated after `baseline`.
    pub fn since(self, baseline: Counts) -> Counts {
        Counts {
            allocation_requests: self
                .allocation_requests
                .saturating_sub(baseline.allocation_requests),
            requested_bytes: self
                .requested_bytes
                .saturating_sub(baseline.requested_bytes),
        }
    }

    /// Format the stable report consumed by `scripts/check-allocations.py`.
    pub fn report(self) -> String {
        format!(
            "allocation_requests={}\nrequested_bytes={}\n",
            self.allocation_requests, self.requested_bytes
        )
    }
}

/// Lock-free counter safe to update from every Rust thread.
pub struct Counter {
    allocation_requests: AtomicUsize,
    requested_bytes: AtomicUsize,
}

impl Counter {
    pub const fn new() -> Self {
        Self {
            allocation_requests: AtomicUsize::new(0),
            requested_bytes: AtomicUsize::new(0),
        }
    }

    pub fn record(&self, bytes: usize) {
        self.allocation_requests.fetch_add(1, Ordering::Relaxed);
        self.requested_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> Counts {
        Counts {
            allocation_requests: self.allocation_requests.load(Ordering::Relaxed),
            requested_bytes: self.requested_bytes.load(Ordering::Relaxed),
        }
    }
}

impl Default for Counter {
    fn default() -> Self {
        Self::new()
    }
}

/// Process-wide counter updated by [`CountingAllocator`].
pub static PROCESS_COUNTER: Counter = Counter::new();

#[allow(unsafe_code)]
mod system_allocator {
    use super::PROCESS_COUNTER;
    use std::alloc::{GlobalAlloc, Layout, System};

    /// Global allocator proxy that counts requests and delegates to `System`.
    pub struct CountingAllocator;

    // SAFETY: Every method forwards the caller's exact pointer, layout, and new
    // size to `std::alloc::System`, retains no pointers, and only updates
    // static atomics that cannot allocate or panic.
    unsafe impl GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            PROCESS_COUNTER.record(layout.size());
            unsafe { System.alloc(layout) }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            PROCESS_COUNTER.record(layout.size());
            unsafe { System.alloc_zeroed(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            PROCESS_COUNTER.record(new_size);
            unsafe { System.realloc(ptr, layout, new_size) }
        }
    }
}

pub use system_allocator::CountingAllocator;

#[cfg(test)]
mod tests {
    use super::{Counter, CountingAllocator, Counts};
    use std::alloc::GlobalAlloc;

    #[test]
    fn counter_accumulates_requests_and_requested_bytes() {
        let counter = Counter::new();
        let start = counter.snapshot();
        counter.record(24);
        counter.record(0);
        counter.record(96);
        assert_eq!(
            counter.snapshot(),
            Counts {
                allocation_requests: 3,
                requested_bytes: 120,
            }
        );
        assert_eq!(
            counter.snapshot().since(start),
            Counts {
                allocation_requests: 3,
                requested_bytes: 120,
            }
        );
        assert_eq!(
            start.since(counter.snapshot()),
            Counts {
                allocation_requests: 0,
                requested_bytes: 0,
            }
        );
    }

    #[test]
    fn report_uses_stable_two_line_key_value_format() {
        let counts = Counts {
            allocation_requests: 1_234,
            requested_bytes: 567_890,
        };
        assert_eq!(
            counts.report(),
            "allocation_requests=1234\nrequested_bytes=567890\n"
        );
    }

    #[test]
    fn allocator_implements_global_alloc() {
        fn check<T: GlobalAlloc>() {}
        check::<CountingAllocator>();
    }
}
