//! Real-time data subscription.
//!
//! Publishes live sensor data to platform UI through callback interface.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;

use crate::dejitter::ProcessedSample;
use crate::types::{CompletedSession, LiveSample, RideState};

/// Callback interface for live data
#[uniffi::export(callback_interface)]
pub trait LiveDataCallback: Send + Sync {
    fn on_sample(&self, sample: LiveSample);
    fn on_state_change(&self, old: RideState, new: RideState);
    fn on_ride_complete(&self, session: CompletedSession);
}

/// Subscription handle
type SubscriptionId = u64;

/// Live data publisher
pub struct LivePublisher {
    subscribers: RwLock<Vec<(SubscriptionId, Box<dyn LiveDataCallback>)>>,
    next_id: AtomicU64,
    sample_count: AtomicU64,
    start_ns: AtomicU64,
}

impl LivePublisher {
    pub fn new() -> Self {
        Self {
            subscribers: RwLock::new(Vec::new()),
            next_id: AtomicU64::new(1),
            sample_count: AtomicU64::new(0),
            start_ns: AtomicU64::new(0),
        }
    }

    /// Subscribe to live data
    pub fn subscribe(&self, callback: Box<dyn LiveDataCallback>) -> SubscriptionId {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut subs) = self.subscribers.write() {
            subs.push((id, callback));
        }
        id
    }

    /// Unsubscribe from live data
    pub fn unsubscribe(&self, id: SubscriptionId) {
        if let Ok(mut subs) = self.subscribers.write() {
            subs.retain(|(sub_id, _)| *sub_id != id);
        }
    }

    /// Reset for new capture session
    pub fn reset(&self, start_ns: i64) {
        self.sample_count.store(0, Ordering::Relaxed);
        self.start_ns.store(start_ns as u64, Ordering::Relaxed);
    }

    /// Publish a processed sample
    pub fn publish_sample(&self, sample: &ProcessedSample, state: RideState) {
        let count = self.sample_count.fetch_add(1, Ordering::Relaxed);
        let start = self.start_ns.load(Ordering::Relaxed) as i64;

        let live_sample = self.make_live_sample(sample, state, count, start);

        if let Ok(subs) = self.subscribers.read() {
            for (_, callback) in subs.iter() {
                callback.on_sample(live_sample.clone());
            }
        }
    }

    /// Publish state change
    pub fn publish_state_change(&self, old: RideState, new: RideState) {
        if let Ok(subs) = self.subscribers.read() {
            for (_, callback) in subs.iter() {
                callback.on_state_change(old, new);
            }
        }
    }

    /// Publish ride completion
    pub fn publish_ride_complete(&self, session: CompletedSession) {
        if let Ok(subs) = self.subscribers.read() {
            for (_, callback) in subs.iter() {
                callback.on_ride_complete(session.clone());
            }
        }
    }

    fn make_live_sample(
        &self,
        sample: &ProcessedSample,
        state: RideState,
        count: u64,
        start_ns: i64,
    ) -> LiveSample {
        const G: f32 = 9.80665;

        let raw = &sample.raw;
        let g_total = (raw.ax * raw.ax + raw.ay * raw.ay + raw.az * raw.az).sqrt() / G;

        // Simplified vertical/lateral split (assumes device orientation)
        let g_vertical = raw.az / G;
        let g_lateral = (raw.ax * raw.ax + raw.ay * raw.ay).sqrt() / G;

        let time_s = if start_ns > 0 {
            (sample.corrected_ns - start_ns) as f32 / 1e9
        } else {
            0.0
        };

        LiveSample {
            time_s,
            g_total,
            g_vertical,
            g_lateral,
            state,
            sample_count: count,
        }
    }
}

impl Default for LivePublisher {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct TestCallback {
        sample_count: AtomicUsize,
    }

    impl TestCallback {
        fn new() -> Self {
            Self {
                sample_count: AtomicUsize::new(0),
            }
        }
    }

    impl LiveDataCallback for TestCallback {
        fn on_sample(&self, _sample: LiveSample) {
            self.sample_count.fetch_add(1, Ordering::Relaxed);
        }

        fn on_state_change(&self, _old: RideState, _new: RideState) {}

        fn on_ride_complete(&self, _session: CompletedSession) {}
    }

    #[test]
    fn test_subscribe_unsubscribe() {
        let publisher = LivePublisher::new();

        let callback = Box::new(TestCallback::new());
        let id = publisher.subscribe(callback);

        assert!(id > 0);

        publisher.unsubscribe(id);
    }
}
