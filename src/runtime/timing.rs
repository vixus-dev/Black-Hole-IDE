use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InstanceTimingSnapshot {
    pub program_elapsed: Duration,
    pub real_elapsed: Duration,
    pub waiting_for_input: bool,
    pub started: bool,
    pub finished: bool,
}

#[derive(Default)]
pub(super) struct InstanceTiming {
    started_at: Option<Instant>,
    finished_at: Option<Instant>,
    waiting_for_input: bool,
    input_wait_started_at: Option<Instant>,
    accumulated_input_wait: Duration,
}

impl InstanceTiming {
    pub(super) fn mark_started(&mut self) {
        if self.started_at.is_none() {
            self.started_at = Some(Instant::now());
        }
    }

    pub(super) fn is_finished(&self) -> bool {
        self.finished_at.is_some()
    }

    pub(super) fn set_waiting_for_input(&mut self, waiting: bool) -> bool {
        if self.finished_at.is_some() {
            let changed = self.waiting_for_input;
            self.waiting_for_input = false;
            self.input_wait_started_at = None;
            return changed;
        }
        if self.waiting_for_input == waiting {
            return false;
        }
        let now = Instant::now();
        if waiting {
            self.waiting_for_input = true;
            self.input_wait_started_at = Some(now);
        } else {
            if let Some(ws) = self.input_wait_started_at.take() {
                self.accumulated_input_wait += now.saturating_duration_since(ws);
            }
            self.waiting_for_input = false;
        }
        true
    }

    pub(super) fn mark_finished(&mut self) {
        let now = Instant::now();
        if self.waiting_for_input {
            if let Some(ws) = self.input_wait_started_at.take() {
                self.accumulated_input_wait += now.saturating_duration_since(ws);
            }
            self.waiting_for_input = false;
        }
        if self.finished_at.is_none() {
            self.finished_at = Some(now);
        }
    }

    pub(super) fn snapshot(&self) -> InstanceTimingSnapshot {
        let Some(start) = self.started_at else {
            return InstanceTimingSnapshot::default();
        };
        let ref_now = self.finished_at.unwrap_or_else(Instant::now);
        let real_elapsed = ref_now.saturating_duration_since(start);
        let active_wait = if self.waiting_for_input {
            self.input_wait_started_at
                .map(|ws| ref_now.saturating_duration_since(ws))
                .unwrap_or(Duration::ZERO)
        } else {
            Duration::ZERO
        };
        let total_wait = self.accumulated_input_wait + active_wait;
        let program_elapsed = real_elapsed.saturating_sub(total_wait);
        InstanceTimingSnapshot {
            program_elapsed,
            real_elapsed,
            waiting_for_input: self.waiting_for_input && self.finished_at.is_none(),
            started: true,
            finished: self.finished_at.is_some(),
        }
    }
}
