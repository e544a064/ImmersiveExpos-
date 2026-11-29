//! Small value types shared by every module. Deliberately free of Win32 calls so
//! that the layout solver can be unit-tested natively.

use std::fmt;

/// A COM / Windows GUID, laid out exactly the way Windows expects it in memory.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Default)]
#[repr(C)]
#[allow(clippy::upper_case_acronyms)]
pub struct GUID {
	pub d1: u32,
	pub d2: u16,
	pub d3: u16,
	pub d4: [u8; 8],
}

impl GUID {
	pub const ZERO: GUID = GUID {
		d1: 0,
		d2: 0,
		d3: 0,
		d4: [0; 8],
	};

	pub fn from_bytes(b: &[u8]) -> Option<GUID> {
		if b.len() < 16 {
			return None;
		}
		Some(GUID {
			d1: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
			d2: u16::from_le_bytes([b[4], b[5]]),
			d3: u16::from_le_bytes([b[6], b[7]]),
			d4: [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]],
		})
	}

	/// `{BFE971DA-4BAF-4B00-8329-064B1F936D79}` – the spelling used by the
	/// Explorer registry keys.
	pub fn registry_string(&self) -> String {
		format!(
			"{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
			self.d1,
			self.d2,
			self.d3,
			self.d4[0],
			self.d4[1],
			self.d4[2],
			self.d4[3],
			self.d4[4],
			self.d4[5],
			self.d4[6],
			self.d4[7]
		)
	}
}

impl fmt::Debug for GUID {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(&self.registry_string())
	}
}

/// An axis aligned rectangle stored in floating point screen coordinates.
/// `left/top` inclusive, `right/bottom` exclusive in spirit (width = right-left).
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Rect {
	pub left: f64,
	pub top: f64,
	pub right: f64,
	pub bottom: f64,
}

impl Rect {
	pub const fn new(left: f64, top: f64, right: f64, bottom: f64) -> Rect {
		Rect {
			left,
			top,
			right,
			bottom,
		}
	}

	pub fn from_xywh(x: f64, y: f64, w: f64, h: f64) -> Rect {
		Rect::new(x, y, x + w, y + h)
	}

	pub fn from_center(cx: f64, cy: f64, w: f64, h: f64) -> Rect {
		Rect::new(cx - w * 0.5, cy - h * 0.5, cx + w * 0.5, cy + h * 0.5)
	}

	pub fn w(&self) -> f64 {
		self.right - self.left
	}

	pub fn h(&self) -> f64 {
		self.bottom - self.top
	}

	pub fn area(&self) -> f64 {
		(self.w().max(0.0)) * (self.h().max(0.0))
	}

	pub fn center(&self) -> (f64, f64) {
		(
			(self.left + self.right) * 0.5,
			(self.top + self.bottom) * 0.5,
		)
	}

	pub fn inflate(&self, d: f64) -> Rect {
		Rect::new(self.left - d, self.top - d, self.right + d, self.bottom + d)
	}

	pub fn inset(&self, d: f64) -> Rect {
		self.inflate(-d)
	}

	pub fn translate(&self, dx: f64, dy: f64) -> Rect {
		Rect::new(
			self.left + dx,
			self.top + dy,
			self.right + dx,
			self.bottom + dy,
		)
	}

	pub fn contains(&self, x: f64, y: f64) -> bool {
		x >= self.left && x < self.right && y >= self.top && y < self.bottom
	}

	pub fn intersection(&self, o: &Rect) -> Rect {
		Rect::new(
			self.left.max(o.left),
			self.top.max(o.top),
			self.right.min(o.right),
			self.bottom.min(o.bottom),
		)
	}

	pub fn lerp(a: Rect, b: Rect, t: f64) -> Rect {
		Rect::new(
			a.left + (b.left - a.left) * t,
			a.top + (b.top - a.top) * t,
			a.right + (b.right - a.right) * t,
			a.bottom + (b.bottom - a.bottom) * t,
		)
	}

	/// Shift (never resize) the rectangle so it fits inside `outer` if possible.
	/// If it is larger than `outer` on an axis it is centred on that axis instead.
	pub fn clamped_inside(&self, outer: Rect) -> Rect {
		let (mut dx, mut dy) = (0.0, 0.0);
		if self.w() <= outer.w() {
			if self.left < outer.left {
				dx = outer.left - self.left;
			} else if self.right > outer.right {
				dx = outer.right - self.right;
			}
		} else {
			dx = outer.center().0 - self.center().0;
		}
		if self.h() <= outer.h() {
			if self.top < outer.top {
				dy = outer.top - self.top;
			} else if self.bottom > outer.bottom {
				dy = outer.bottom - self.bottom;
			}
		} else {
			dy = outer.center().1 - self.center().1;
		}
		self.translate(dx, dy)
	}

	/// Rounded integer edges for handing to GDI / DWM.
	pub fn to_i32(self) -> (i32, i32, i32, i32) {
		let l = self.left.round() as i32;
		let t = self.top.round() as i32;
		let r = self.right.round() as i32;
		let b = self.bottom.round() as i32;
		(l, t, r.max(l), b.max(t))
	}
}

/// Linear blend of two COLORREFs, `a` = amount of `fg` (0..1).
pub fn blend(fg: u32, bg: u32, a: f64) -> u32 {
	let a = a.clamp(0.0, 1.0);
	let ch = |shift: u32| {
		let f = ((fg >> shift) & 0xff) as f64;
		let b = ((bg >> shift) & 0xff) as f64;
		(f + (b - f) * (1.0 - a)).round().clamp(0.0, 255.0) as u32
	};
	ch(0) | (ch(8) << 8) | (ch(16) << 16)
}

/// Cubic ease-in-out on [0, 1].
pub fn ease_in_out(t: f64) -> f64 {
	let t = t.clamp(0.0, 1.0);
	if t < 0.5 {
		4.0 * t * t * t
	} else {
		let u = -2.0 * t + 2.0;
		1.0 - (u * u * u) * 0.5
	}
}

/// COLORREF helpers. GDI colours are 0x00BBGGRR.
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
	(r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// UTF-16, NUL terminated, for the `...W` APIs.
pub fn wide(s: &str) -> Vec<u16> {
	s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Trim a fixed UTF-16 buffer at the first NUL and convert to a String.
pub fn from_wide(buf: &[u16]) -> String {
	let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
	String::from_utf16_lossy(&buf[..end])
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn guid_roundtrip() {
		let g = GUID {
			d1: 0xBFE971DA,
			d2: 0x4BAF,
			d3: 0x4B00,
			d4: [0x83, 0x29, 0x06, 0x4B, 0x1F, 0x93, 0x6D, 0x79],
		};
		assert_eq!(
			g.registry_string(),
			"{BFE971DA-4BAF-4B00-8329-064B1F936D79}"
		);
		let bytes = [
			0xDA, 0x71, 0xE9, 0xBF, 0xAF, 0x4B, 0x00, 0x4B, 0x83, 0x29, 0x06, 0x4B, 0x1F, 0x93,
			0x6D, 0x79,
		];
		assert_eq!(GUID::from_bytes(&bytes).unwrap(), g);
	}

	#[test]
	fn ease_endpoints() {
		assert!((ease_in_out(0.0) - 0.0).abs() < 1e-9);
		assert!((ease_in_out(0.5) - 0.5).abs() < 1e-9);
		assert!((ease_in_out(1.0) - 1.0).abs() < 1e-9);
		let mut prev = 0.0;
		for i in 0..=100 {
			let v = ease_in_out(i as f64 / 100.0);
			assert!(v >= prev - 1e-12);
			prev = v;
		}
	}

	#[test]
	fn clamp_inside() {
		let outer = Rect::new(0.0, 0.0, 100.0, 100.0);
		let r = Rect::new(-30.0, 20.0, 10.0, 40.0);
		assert_eq!(r.clamped_inside(outer), Rect::new(0.0, 20.0, 40.0, 40.0));
	}
}
