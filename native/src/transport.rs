// SPDX-License-Identifier: GPL-3.0-or-later
//! Integer sample-frame cursor. The device or offline driver requests frames;
//! no wall clock, timers or UI refreshes advance the timeline.

use std::ops::Range;

#[derive(Clone, Debug)]
pub struct Transport {
    start: i64,
    end: i64,
    position: i64,
    cycle: Option<Range<i64>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TransportError {
    InvalidRange,
    InvalidPosition,
}

impl Transport {
    pub fn new(range: Range<i64>) -> Result<Self, TransportError> {
        if range.start < 0 || range.start >= range.end {
            return Err(TransportError::InvalidRange);
        }
        Ok(Self {
            start: range.start,
            end: range.end,
            position: range.start,
            cycle: None,
        })
    }

    pub fn position(&self) -> i64 {
        self.position
    }

    /// Whether it goes back to the start of a loop.
    pub fn cycles(&self) -> bool {
        self.cycle.is_some()
    }

    /// A seek before the loop permits a lead-in. Seeking to or beyond the
    /// exclusive loop end exits cycling instead of silently moving the cursor.
    pub fn seek(&mut self, frame: i64) -> Result<(), TransportError> {
        if !(self.start..=self.end).contains(&frame) {
            return Err(TransportError::InvalidPosition);
        }
        if self.cycle.as_ref().is_some_and(|r| frame >= r.end) {
            self.cycle = None;
        }
        self.position = frame;
        Ok(())
    }

    /// Enable or replace a half-open loop, or pass None to play through.
    /// A newly selected loop behind the cursor starts immediately.
    pub fn set_loop(&mut self, range: Option<Range<i64>>) -> Result<(), TransportError> {
        if let Some(r) = &range {
            if r.start < self.start || r.start >= r.end || r.end > self.end {
                return Err(TransportError::InvalidRange);
            }
            if self.position >= r.end {
                self.position = r.start;
            }
        }
        self.cycle = range;
        Ok(())
    }

    /// Consume at most `frames` contiguous timeline frames. Call again for the
    /// rest of a device block when a loop wraps. None means EOF or no demand.
    /// For speculative reads, advance a copy and commit only after success.
    pub fn next_span(&mut self, frames: usize) -> Option<Range<i64>> {
        let start = self.position;
        let limit = self.cycle.as_ref().map_or(self.end, |r| r.end);
        let count = (limit - start).min(i64::try_from(frames).unwrap_or(i64::MAX));
        if count == 0 {
            return None;
        }
        let end = start + count;
        self.position = match &self.cycle {
            Some(r) if end == r.end => r.start,
            _ => end,
        };
        Some(start..end)
    }
}
