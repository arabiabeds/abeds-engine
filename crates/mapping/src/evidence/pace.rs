//! How fast a job may ask a server that is not ours.

use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::{Interval, MissedTickBehavior, interval};

/// Lets requests go one after the other, so many in a second. After a pause they do not catch up.
pub(super) struct Pace(Mutex<Interval>);

impl Pace {
    pub fn new(per_second: u32) -> Self {
        let mut interval = interval(Duration::from_secs(1) / per_second);
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self(Mutex::new(interval))
    }

    /// Waits until the next request may go.
    pub async fn wait(&self) {
        self.0.lock().await.tick().await;
    }
}
