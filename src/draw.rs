//! GDI drawing helpers and the colour/typography theme.

use crate::ffi::*;
use crate::util::{rgb, wide, Rect};

pub struct Theme {
	pub bg: u32,
	pub strip: u32,
	pub line: u32,
	pub text: u32,
	pub dim: u32,
	pub faint: u32,
	pub accent: u32,
	pub row_hover: u32,
	pub badge: u32,
	pub card: u32,
	pub border: u32,
	pub close_bg: u32,
	pub close_fg: u32,
}

pub const THEME: Theme = Theme {
	bg: rgb(12, 12, 16),
	strip: rgb(19, 19, 25),
	line: rgb(38, 38, 48),
	text: rgb(236, 236, 244),
	dim: rgb(158, 158, 174),
	faint: rgb(108, 108, 124),
	accent: rgb(94, 142, 255),
	row_hover: rgb(28, 28, 36),
	badge: rgb(30, 30, 39),
	card: rgb(26, 26, 34),
	border: rgb(58, 58, 72),
	close_bg: rgb(214, 224, 240),
	close_fg: rgb(34, 50, 78),
};

/// Font handles used across the UI. All sizes are in logical (96 dpi) pixels and
/// are scaled to the monitor DPI when created.
pub struct Fonts {
	pub name: HFONT,
	pub text: HFONT,
	pub small: HFONT,
	pub header: HFONT,
}

impl Fonts {
	pub fn create(dpi: f64) -> Fonts {
		let face = wide("Segoe UI Variable Text");
		let fallback = wide("Segoe UI");
		let font = |size: f64, weight: i32| -> HFONT {
			let height = -((size * dpi / 96.0).round() as i32).max(8);
			let h = unsafe {
				CreateFontW(
					height,
					0, 0, 0,
					weight,
					0, 0, 0,
					DEFAULT_CHARSET,
					0, 0,
					CLEARTYPE_QUALITY,
					DEFAULT_PITCH,
					face.as_ptr(),
				)
			};
			if h != 0 {
				h
			} else {
				unsafe {
					CreateFontW(
						height,
						0, 0, 0,
						weight,
						0, 0, 0,
						DEFAULT_CHARSET,
						0, 0,
						CLEARTYPE_QUALITY,
						DEFAULT_PITCH,
						fallback.as_ptr(),
					)
				}
			}
		};
		Fonts {
			name: font(15.5, FW_SEMIBOLD),
			text: font(13.5, FW_NORMAL),
			small: font(11.5, FW_NORMAL),
			header: font(11.0, FW_SEMIBOLD),
		}
	}
}

impl Drop for Fonts {
	fn drop(&mut self) {
		for f in [self.name, self.text, self.small, self.header] {
			if f != 0 {
				unsafe {
					DeleteObject(f);
				}
			}
		}
	}
}

pub struct Canvas {
	pub hdc: HDC,
	pub dpi: f64,
	/// Screen coordinate of the client area's top-left corner. All drawing
	/// helpers take screen-space rectangles and translate them here.
	pub origin: (f64, f64),
}

impl Canvas {
	pub fn px(&self, v: f64) -> i32 {
		(v * self.dpi / 96.0).round() as i32
	}

	pub fn client(&self, r: Rect) -> Rect {
		r.translate(-self.origin.0, -self.origin.1)
	}

	fn rc(&self, r: Rect) -> RECT {
		let (l, t, rr, b) = self.client(r).to_i32();
		RECT {
			left: l,
			top: t,
			right: rr,
			bottom: b,
		}
	}

	pub fn fill(&self, r: Rect, color: u32) {
		let rc = self.rc(r);
		unsafe {
			let brush = CreateSolidBrush(color);
			FillRect(self.hdc, &rc, brush);
			DeleteObject(brush);
		}
	}

	pub fn fill_round(&self, r: Rect, radius: f64, color: u32) {
		let rc = self.rc(r);
		let d = (radius * 2.0).round() as i32;
		unsafe {
			let brush = CreateSolidBrush(color);
			let null_pen = GetStockObject(NULL_PEN);
			let old_brush = SelectObject(self.hdc, brush);
			let old_pen = SelectObject(self.hdc, null_pen);
			RoundRect(
				self.hdc,
				rc.left,
				rc.top,
				rc.right,
				rc.bottom,
				d.max(1),
				d.max(1),
			);
			SelectObject(self.hdc, old_brush);
			SelectObject(self.hdc, old_pen);
			DeleteObject(brush);
		}
	}

	pub fn stroke_round(&self, r: Rect, radius: f64, width: f64, color: u32) {
		let rc = self.rc(r);
		let d = (radius * 2.0).round() as i32;
		unsafe {
			let pen = CreatePen(0, self.px(width).max(1), color);
			let null_brush = GetStockObject(NULL_BRUSH);
			let old_pen = SelectObject(self.hdc, pen);
			let old_brush = SelectObject(self.hdc, null_brush);
			RoundRect(
				self.hdc,
				rc.left,
				rc.top,
				rc.right,
				rc.bottom,
				d.max(1),
				d.max(1),
			);
			SelectObject(self.hdc, old_pen);
			SelectObject(self.hdc, old_brush);
			DeleteObject(pen);
		}
	}

	pub fn hline(&self, x1: f64, x2: f64, y: f64, color: u32) {
		self.fill(Rect::new(x1, y, x2, y + 1.0), color);
	}

	/// One straight stroke, in screen coordinates. Used for the close cross.
	pub fn line(&self, x1: f64, y1: f64, x2: f64, y2: f64, width: f64, color: u32) {
		let (x1, y1) = (
			self.px(x1 - self.origin.0),
			self.px(y1 - self.origin.1),
		);
		let (x2, y2) = (
			self.px(x2 - self.origin.0),
			self.px(y2 - self.origin.1),
		);
		unsafe {
			let pen = CreatePen(0, self.px(width).max(1), color);
			let old = SelectObject(self.hdc, pen);
			MoveToEx(self.hdc, x1, y1, core::ptr::null_mut());
			LineTo(self.hdc, x2, y2);
			SelectObject(self.hdc, old);
			DeleteObject(pen);
		}
	}

	pub fn text(&self, font: HFONT, r: Rect, text: &str, color: u32, flags: u32) {
		if text.is_empty() {
			return;
		}
		let w = wide(text);
		let mut rc = self.rc(r);
		unsafe {
			let old = SelectObject(self.hdc, font);
			SetTextColor(self.hdc, color);
			SetBkMode(self.hdc, TRANSPARENT);
			DrawTextW(self.hdc, w.as_ptr(), -1, &mut rc, flags);
			SelectObject(self.hdc, old);
		}
	}


	/// Like `text`, with a one pixel dark shadow so labels stay readable over a
	/// bright wallpaper.
	pub fn text_shadow(&self, font: HFONT, r: Rect, text: &str, color: u32, flags: u32) {
		self.text(font, r.translate(1.0, 1.0), text, rgb(4, 4, 6), flags);
		self.text(font, r, text, color, flags);
	}

	pub fn icon(&self, icon: HICON, r: Rect) {
		if icon == 0 {
			return;
		}
		let rc = self.rc(r);
		unsafe {
			DrawIconEx(
				self.hdc,
				rc.left,
				rc.top,
				icon,
				(rc.right - rc.left).max(1),
				(rc.bottom - rc.top).max(1),
				0,
				0,
				DI_NORMAL,
			);
		}
	}
}
