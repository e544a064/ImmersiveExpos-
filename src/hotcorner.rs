//! Top-left hot corner logic.
//!
//! Deliberately free of Win32 calls so the timing rules can be unit-tested: the
//! resident shell feeds it whether the pointer is currently usable and inside
//! the corner, and it decides when that should open the overlay.
//!
//! A short dwell keeps a pointer that merely crosses the corner from opening
//! anything, and the re-arm rule means an activation has to be followed by
//! leaving the corner before it can happen again.

use std::time::{Duration, Instant};

pub struct HotCorner {
	dwell: Duration,
	cooldown: Duration,
	/// When the pointer entered the corner and started the dwell.
	inside_since: Option<Instant>,
	last_fire: Option<Instant>,
	/// Cleared after firing and while paused; only leaving the corner sets it
	/// again.
	armed: bool,
}

impl HotCorner {
	pub fn new(dwell_ms: u32, cooldown_ms: u32) -> HotCorner {
		HotCorner {
			dwell: Duration::from_millis(u64::from(dwell_ms)),
			cooldown: Duration::from_millis(u64::from(cooldown_ms)),
			inside_since: None,
			last_fire: None,
			armed: false,
		}
	}

	/// Wait for the pointer to leave the corner before the next activation.
	/// Used when detection is paused and after the overlay has been opened, so
	/// a pointer that is still in the corner does not open it again.
	pub fn disarm(&mut self) {
		self.inside_since = None;
		self.armed = false;
	}

	/// True when the corner is armed and the cooldown would let an activation
	/// start now. The shell starts loading the overlay as soon as this is true,
	/// so it does not begin during the cooldown or before a re-arm.
	pub fn can_start(&self, now: Instant) -> bool {
		if !self.armed {
			return false;
		}
		match self.last_fire {
			Some(last) => now.saturating_duration_since(last) >= self.cooldown,
			None => true,
		}
	}

	/// When the current visit would fire if the pointer stays. The dwell and
	/// the cooldown both have to pass.
	pub fn planned_fire(&self) -> Option<Instant> {
		let since = self.inside_since?;
		let dwell_at = since + self.dwell;
		Some(match self.last_fire {
			Some(last) => dwell_at.max(last + self.cooldown),
			None => dwell_at,
		})
	}

	/// Record that the corner fired at `at`, so the cooldown starts there.
	pub fn mark_fired(&mut self, at: Instant) {
		self.armed = false;
		self.inside_since = None;
		self.last_fire = Some(at);
	}

	/// Advance the state machine. `inside` must already account for the pointer
	/// being visible and for no mouse button being held.
	pub fn tick(&mut self, now: Instant, inside: bool) -> bool {
		if !inside {
			self.inside_since = None;
			self.armed = true;
			return false;
		}
		if !self.armed {
			return false;
		}
		let since = *self.inside_since.get_or_insert(now);
		if now.saturating_duration_since(since) < self.dwell {
			return false;
		}
		if let Some(last) = self.last_fire {
			if now.saturating_duration_since(last) < self.cooldown {
				return false;
			}
		}
		self.armed = false;
		self.inside_since = None;
		self.last_fire = Some(now);
		true
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn at(ms: u64) -> Instant {
		Instant::now() + Duration::from_millis(ms)
	}

	#[test]
	fn a_quick_pass_does_nothing() {
		let mut corner = HotCorner::new(400, 1200);
		let t = at(0);
		assert!(
			!corner.tick(t, false),
			"starts disarmed until the pointer leaves"
		);
		assert!(!corner.tick(t + Duration::from_millis(100), true));
		assert!(!corner.tick(t + Duration::from_millis(499), true));
		assert!(
			corner.tick(t + Duration::from_millis(500), true),
			"fires after the dwell"
		);
	}

	#[test]
	fn leaving_restarts_the_dwell() {
		let mut corner = HotCorner::new(400, 0);
		let t = at(0);
		assert!(!corner.tick(t, false));
		assert!(!corner.tick(t + Duration::from_millis(100), true));
		assert!(!corner.tick(t + Duration::from_millis(200), false));
		assert!(!corner.tick(t + Duration::from_millis(300), true));
		assert!(!corner.tick(t + Duration::from_millis(650), true));
		assert!(corner.tick(t + Duration::from_millis(700), true));
	}

	#[test]
	fn staying_in_the_corner_does_not_repeat() {
		let mut corner = HotCorner::new(50, 0);
		let t = at(0);
		assert!(!corner.tick(t, false));
		assert!(!corner.tick(t + Duration::from_millis(100), true));
		assert!(corner.tick(t + Duration::from_millis(150), true));
		for step in 1..20 {
			let later = 150 + step * 50;
			assert!(!corner.tick(t + Duration::from_millis(later), true));
		}
	}

	#[test]
	fn cooldown_blocks_a_quick_reentry() {
		let mut corner = HotCorner::new(50, 1200);
		let t = at(0);
		assert!(!corner.tick(t, false));
		assert!(!corner.tick(t + Duration::from_millis(100), true));
		assert!(corner.tick(t + Duration::from_millis(150), true));
		assert!(!corner.tick(t + Duration::from_millis(200), false));
		assert!(!corner.tick(t + Duration::from_millis(400), true));
		assert!(
			!corner.tick(t + Duration::from_millis(1300), true),
			"cooldown has not expired"
		);
		assert!(corner.tick(t + Duration::from_millis(1400), true));
	}

	#[test]
	fn starting_in_the_corner_waits_for_an_exit() {
		let mut corner = HotCorner::new(50, 0);
		let t = at(0);
		assert!(!corner.tick(t, true));
		assert!(
			!corner.tick(t + Duration::from_millis(5000), true),
			"never fires without leaving"
		);
		assert!(!corner.tick(t + Duration::from_millis(5100), false));
		assert!(!corner.tick(t + Duration::from_millis(5150), true));
		assert!(corner.tick(t + Duration::from_millis(5200), true));
	}

	#[test]
	fn pause_and_resume_requires_leaving_first() {
		let mut corner = HotCorner::new(50, 0);
		let t = at(0);
		assert!(!corner.tick(t, false));
		corner.disarm(); // paused
		assert!(!corner.tick(t + Duration::from_millis(100), true));
		assert!(
			!corner.tick(t + Duration::from_millis(5000), true),
			"still inside after resuming"
		);
		assert!(!corner.tick(t + Duration::from_millis(5100), false));
		assert!(!corner.tick(t + Duration::from_millis(5150), true));
		assert!(corner.tick(t + Duration::from_millis(5250), true));
	}

	#[test]
	fn planned_fire_covers_the_dwell_and_the_cooldown() {
		let mut corner = HotCorner::new(400, 1200);
		let t = at(0);
		assert!(!corner.tick(t, false));
		assert!(corner.can_start(t));
		assert!(!corner.tick(t + Duration::from_millis(100), true));
		assert_eq!(corner.planned_fire(), Some(t + Duration::from_millis(500)));
		corner.mark_fired(t + Duration::from_millis(500));
		assert!(!corner.can_start(t + Duration::from_millis(600)));
		assert!(!corner.tick(t + Duration::from_millis(600), false));
		assert!(!corner.tick(t + Duration::from_millis(700), true));
		assert!(!corner.can_start(t + Duration::from_millis(800)));
		assert_eq!(
			corner.planned_fire(),
			Some(t + Duration::from_millis(1700)),
			"the cooldown outlasts the dwell"
		);
		assert!(corner.can_start(t + Duration::from_millis(1700)));
	}

	#[test]
	fn hidden_or_dragging_pointer_does_not_count() {
		let mut corner = HotCorner::new(50, 0);
		let t = at(0);
		assert!(!corner.tick(t, false));
		// The shell passes `false` while the cursor is hidden or a button is held.
		assert!(!corner.tick(t + Duration::from_millis(100), false));
		assert!(!corner.tick(t + Duration::from_millis(4000), false));
		assert!(!corner.tick(t + Duration::from_millis(4100), true));
		assert!(corner.tick(t + Duration::from_millis(4200), true));
	}
}
