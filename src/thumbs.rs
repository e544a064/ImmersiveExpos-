//! DWM live thumbnails plus a static GDI capture fallback (used for minimised
//! windows and for sources that refuse a DWM thumbnail).

use crate::ffi::*;
use crate::util::Rect;

pub fn register(dest: HWND, src: HWND) -> Option<HTHUMBNAIL> {
	let mut h: HTHUMBNAIL = 0;
	let hr = unsafe { DwmRegisterThumbnail(dest, src, &mut h) };
	if hr >= 0 && h != 0 {
		Some(h)
	} else {
		None
	}
}

pub fn apply(handle: HTHUMBNAIL, rect: Rect, opacity: u8) {
	let (l, t, r, b) = rect.to_i32();
	let props = DWM_THUMBNAIL_PROPERTIES {
		dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE,
		rcDestination: RECT {
			left: l,
			top: t,
			right: r,
			bottom: b,
		},
		rcSource: RECT::default(),
		opacity,
		fVisible: 1,
		fSourceClientAreaOnly: 0,
	};
	unsafe {
		DwmUpdateThumbnailProperties(handle, &props);
	}
}

pub fn unregister(handle: HTHUMBNAIL) {
	unsafe {
		DwmUnregisterThumbnail(handle);
	}
}

/// A snapshot of a window, drawn into its own memory DC and blitted into the
/// overlay each frame.
pub struct Capture {
	dc: HDC,
	bmp: HBITMAP,
	w: i32,
	h: i32,
}

impl Capture {
	pub fn grab(hwnd: HWND) -> Option<Capture> {
		unsafe {
			let mut r = RECT::default();
			if GetWindowRect(hwnd, &mut r) == 0 {
				return None;
			}
			let w = r.width().clamp(1, 4096);
			let h = r.height().clamp(1, 2304);

			let screen = GetDC(0);
			if screen == 0 {
				return None;
			}
			let dc = CreateCompatibleDC(screen);
			let bmp = CreateCompatibleBitmap(screen, w, h);
			ReleaseDC(0, screen);
			if dc == 0 || bmp == 0 {
				if bmp != 0 {
					DeleteObject(bmp);
				}
				if dc != 0 {
					DeleteDC(dc);
				}
				return None;
			}
			let old = SelectObject(dc, bmp);
			let ok = PrintWindow(hwnd, dc, PW_RENDERFULLCONTENT) != 0;
			SelectObject(dc, old);
			if !ok {
				DeleteObject(bmp);
				DeleteDC(dc);
				return None;
			}

			// PrintWindow happily "succeeds" with an all-black frame for some
			// protected / suspended windows. Treat that as failure.
			let mut all_black = true;
			'outer: for i in 1..=4 {
				for j in 1..=4 {
					let x = w * i / 5;
					let y = h * j / 5;
					let px = GetPixel(dc, x, y);
					if px != 0 && px != 0xFFFF_FFFF {
						all_black = false;
						break 'outer;
					}
				}
			}
			if all_black {
				DeleteObject(bmp);
				DeleteDC(dc);
				return None;
			}

			Some(Capture { dc, bmp, w, h })
		}
	}

	/// An empty snapshot the caller can paint into.
	pub fn blank(w: i32, h: i32) -> Option<Capture> {
		unsafe {
			let screen = GetDC(0);
			if screen == 0 {
				return None;
			}
			let dc = CreateCompatibleDC(screen);
			let bmp = CreateCompatibleBitmap(screen, w.max(1), h.max(1));
			ReleaseDC(0, screen);
			if dc == 0 || bmp == 0 {
				if bmp != 0 {
					DeleteObject(bmp);
				}
				if dc != 0 {
					DeleteDC(dc);
				}
				return None;
			}
			SelectObject(dc, bmp);
			Some(Capture { dc, bmp, w: w.max(1), h: h.max(1) })
		}
	}

	pub fn dc(&self) -> HDC {
		self.dc
	}

	/// Copy what is currently on screen for `rect` into a bitmap. Used as a
	/// frozen backdrop for the "dive" transition, so it starts from exactly the
	/// picture the user is looking at.
	pub fn grab_screen(rect: Rect) -> Option<Capture> {
		unsafe {
			let w = rect.w().round().max(1.0) as i32;
			let h = rect.h().round().max(1.0) as i32;
			let screen = GetDC(0);
			if screen == 0 {
				return None;
			}
			let dc = CreateCompatibleDC(screen);
			let bmp = CreateCompatibleBitmap(screen, w, h);
			if dc == 0 || bmp == 0 {
				if bmp != 0 {
					DeleteObject(bmp);
				}
				if dc != 0 {
					DeleteDC(dc);
				}
				ReleaseDC(0, screen);
				return None;
			}
			let old = SelectObject(dc, bmp);
			// CAPTUREBLT is what makes layered windows (and the compositor's
			// overlays) show up in the copy.
			let ok = BitBlt(
				dc,
				0,
				0,
				w,
				h,
				screen,
				rect.left.round() as i32,
				rect.top.round() as i32,
				SRCCOPY | 0x4000_0000,
			) != 0;
			SelectObject(dc, old);
			ReleaseDC(0, screen);
			if !ok {
				DeleteObject(bmp);
				DeleteDC(dc);
				return None;
			}
			Some(Capture { dc, bmp, w, h })
		}
	}

	/// Draw the snapshot at its native size with a plain copy.
	pub fn draw_at(&self, hdc: HDC, x: i32, y: i32) {
		unsafe {
			BitBlt(hdc, x, y, self.w, self.h, self.dc, 0, 0, SRCCOPY);
		}
	}

	pub fn draw(&self, hdc: HDC, r: Rect) {
		let (l, t, rr, b) = r.to_i32();
		unsafe {
			SetStretchBltMode(hdc, HALFTONE);
			let mut prev = POINT::default();
			SetBrushOrgEx(hdc, 0, 0, &mut prev);
			StretchBlt(
				hdc,
				l,
				t,
				(rr - l).max(1),
				(b - t).max(1),
				self.dc,
				0,
				0,
				self.w,
				self.h,
				SRCCOPY,
			);
		}
	}
}

impl Drop for Capture {
	fn drop(&mut self) {
		unsafe {
			DeleteObject(self.bmp);
			DeleteDC(self.dc);
		}
	}
}
