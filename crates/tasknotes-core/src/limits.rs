//! Rate limits (batch 6, ADR 0017: abuse): at most `limit` requests per
//! key in a fixed window that starts with the key's first request. Past it
//! the request is refused with how long to wait, which the Worker answers
//! as 429 with `Retry-After`.
//!
//! The counts live in the memory of the Durable Object that keeps them (the
//! Directory for sign-ins and addresses, each Account for its own writes
//! and AI requests), so they are exact while it runs and start again when
//! Cloudflare moves or restarts it: a guard against abuse, not a bill.

use std::collections::HashMap;

/// Keys kept before windows that are over are swept out.
const SWEEP_AT: usize = 10_000;

#[derive(Debug)]
pub struct RateLimit {
    limit: u32,
    window_ms: i64,
    windows: HashMap<String, (i64, u32)>,
}

impl RateLimit {
    pub fn new(limit: u32, window_ms: i64) -> Self {
        Self {
            limit,
            window_ms: window_ms.max(1),
            windows: HashMap::new(),
        }
    }

    /// Counts one request for `key` at `now` (milliseconds). Past the
    /// limit: `Err` with the whole seconds to wait, at least 1.
    pub fn hit(&mut self, key: &str, now: i64) -> Result<(), u64> {
        if self.windows.len() >= SWEEP_AT {
            let window = self.window_ms;
            self.windows
                .retain(|_, (start, _)| now.saturating_sub(*start) < window);
        }
        let entry = self.windows.entry(key.to_owned()).or_insert((now, 0));
        if now.saturating_sub(entry.0) >= self.window_ms || now < entry.0 {
            *entry = (now, 0);
        }
        if entry.1 >= self.limit {
            let wait_ms = u64::try_from(entry.0 + self.window_ms - now).unwrap_or(1);
            return Err(wait_ms.div_ceil(1000).max(1));
        }
        entry.1 += 1;
        Ok(())
    }
}
