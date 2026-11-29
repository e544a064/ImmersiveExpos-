//! Desktop wallpaper loading and drawing.
//!
//! GDI+ decodes the image once (JPEG/PNG/...), draws it into a memory bitmap
//! scaled to at most one monitor, and the overlay later blits it with
//! `AlphaBlend`. Blending over the dark overlay background is what dims the
//! wallpaper; the alpha is also used to fade it between desktops and to bring
//! it back to full brightness during the exit animation.

use core::ffi::c_void;

use crate::ffi::*;
use crate::util::{wide, Rect};

#[repr(C)]
struct GdiplusStartupInput {
	gdiplus_version: u32,
	debug_event_callback: usize,
	suppress_background_thread: i32,
	suppress_external_codecs: i32,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct BlendFunction {
	blend_op: u8,
	blend_flags: u8,
	source_constant_alpha: u8,
	alpha_format: u8,
}

#[link(name = "gdiplus")]
extern "system" {
	fn GdiplusStartup(
		token: *mut usize,
		input: *const GdiplusStartupInput,
		output: *mut c_void,
	) -> i32;
	fn GdiplusShutdown(token: usize);
	fn GdipCreateBitmapFromFile(filename: *const u16, bitmap: *mut *mut c_void) -> i32;
	fn GdipDisposeImage(image: *mut c_void) -> i32;
	fn GdipGetImageWidth(image: *mut c_void, width: *mut u32) -> i32;
	fn GdipGetImageHeight(image: *mut c_void, height: *mut u32) -> i32;
	fn GdipCreateFromHDC(hdc: HDC, graphics: *mut *mut c_void) -> i32;
	fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
	fn GdipSetInterpolationMode(graphics: *mut c_void, mode: i32) -> i32;
	fn GdipSetPixelOffsetMode(graphics: *mut c_void, mode: i32) -> i32;
	fn GdipDrawImageRectRectI(
		graphics: *mut c_void,
		image: *mut c_void,
		dx: i32,
		dy: i32,
		dw: i32,
		dh: i32,
		sx: i32,
		sy: i32,
		sw: i32,
		sh: i32,
		unit: i32,
		attrs: *const c_void,
		callback: *const c_void,
		callback_data: *const c_void,
	) -> i32;
}

#[link(name = "msimg32")]
extern "system" {
	fn AlphaBlend(
		dest: HDC,
		dx: i32,
		dy: i32,
		dw: i32,
		dh: i32,
		src: HDC,
		sx: i32,
		sy: i32,
		sw: i32,
		sh: i32,
		blend: BlendFunction,
	) -> BOOL;
}

/// Keeps GDI+ alive for as long as wallpaper images exist.
pub struct Gdiplus {
	token: usize,
}

impl Gdiplus {
	pub fn start() -> Option<Gdiplus> {
		let input = GdiplusStartupInput {
			gdiplus_version: 1,
			debug_event_callback: 0,
			suppress_background_thread: 0,
			suppress_external_codecs: 0,
		};
		let mut token = 0usize;
		let status = unsafe { GdiplusStartup(&mut token, &input, core::ptr::null_mut()) };
		if status == 0 && token != 0 {
			Some(Gdiplus { token })
		} else {
			None
		}
	}
}

impl Drop for Gdiplus {
	fn drop(&mut self) {
		unsafe {
			GdiplusShutdown(self.token);
		}
	}
}

pub struct Wallpaper {
	dc: HDC,
	bitmap: HBITMAP,
	pub path: String,
	width: i32,
	height: i32,
}

impl Wallpaper {
	/// Load and (if needed) downscale an image, keeping its RGB data in a
	/// memory DC ready for `AlphaBlend`.
	pub fn load(path: &str, max_width: i32, max_height: i32) -> Option<Wallpaper> {
		unsafe {
			let file = wide(path);
			let mut image: *mut c_void = core::ptr::null_mut();
			if GdipCreateBitmapFromFile(file.as_ptr(), &mut image) != 0 || image.is_null() {
				return None;
			}

			let mut iw = 0u32;
			let mut ih = 0u32;
			GdipGetImageWidth(image, &mut iw);
			GdipGetImageHeight(image, &mut ih);
			if iw == 0 || ih == 0 {
				GdipDisposeImage(image);
				return None;
			}

			// Crop/scale the source once to exactly cover one monitor: the
			// main view then draws it 1:1, and every smaller preview only ever
			// downscales it.
			let width = max_width.max(1);
			let height = max_height.max(1);
			let src_aspect = iw as f64 / ih as f64;
			let dst_aspect = width as f64 / height as f64;
			let (sx, sy, sw, sh) = if src_aspect > dst_aspect {
				let sw = (ih as f64 * dst_aspect).round().max(1.0) as i32;
				((iw as i32 - sw) / 2, 0, sw.min(iw as i32), ih as i32)
			} else {
				let sh = (iw as f64 / dst_aspect).round().max(1.0) as i32;
				(0, (ih as i32 - sh) / 2, iw as i32, sh.min(ih as i32))
			};

			let screen = GetDC(0);
			if screen == 0 {
				GdipDisposeImage(image);
				return None;
			}
			let dc = CreateCompatibleDC(screen);
			let bitmap = CreateCompatibleBitmap(screen, width, height);
			ReleaseDC(0, screen);
			if dc == 0 || bitmap == 0 {
				if bitmap != 0 {
					DeleteObject(bitmap);
				}
				if dc != 0 {
					DeleteDC(dc);
				}
				GdipDisposeImage(image);
				return None;
			}

			// Keep the bitmap selected in the memory DC for the lifetime of
			// this Wallpaper: AlphaBlend reads from that DC.
			SelectObject(dc, bitmap);
			let mut graphics: *mut c_void = core::ptr::null_mut();
			if GdipCreateFromHDC(dc, &mut graphics) == 0 && !graphics.is_null() {
				GdipSetInterpolationMode(graphics, 7); // HighQualityBicubic
				GdipSetPixelOffsetMode(graphics, 2); // Half
				GdipDrawImageRectRectI(
					graphics,
					image,
					0,
					0,
					width,
					height,
					sx,
					sy,
					sw,
					sh,
					2, // UnitPixel
					core::ptr::null(),
					core::ptr::null(),
					core::ptr::null(),
				);
				GdipDeleteGraphics(graphics);
			}
			GdipDisposeImage(image);

			Some(Wallpaper {
				dc,
				bitmap,
				path: path.to_string(),
				width,
				height,
			})
		}
	}

	/// Draw the wallpaper into `rect` using "fill" semantics (cover, centred)
	/// and the given constant opacity.
	pub fn draw(&self, dest: HDC, rect: Rect, alpha: f64) {
		let (dx, dy, right, bottom) = rect.to_i32();
		let dw = (right - dx).max(1);
		let dh = (bottom - dy).max(1);

		let src_aspect = self.width as f64 / self.height.max(1) as f64;
		let dst_aspect = dw as f64 / dh as f64;
		let (sx, sy, sw, sh) = if src_aspect > dst_aspect {
			let sw = (self.height as f64 * dst_aspect).round().max(1.0) as i32;
			((self.width - sw) / 2, 0, sw.min(self.width), self.height)
		} else {
			let sh = (self.width as f64 / dst_aspect).round().max(1.0) as i32;
			(0, (self.height - sh) / 2, self.width, sh.min(self.height))
		};

		let blend = BlendFunction {
			blend_op: 0,
			blend_flags: 0,
			source_constant_alpha: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
			alpha_format: 0,
		};
		unsafe {
			let ok = AlphaBlend(dest, dx, dy, dw, dh, self.dc, sx, sy, sw, sh, blend);
			if ok == 0 {
				crate::ui::debug_log("wallpaper: AlphaBlend failed");
			}
		}
	}
}

impl Drop for Wallpaper {
	fn drop(&mut self) {
		unsafe {
			// Deleting the DC releases the selected bitmap, then the bitmap
			// object itself can be freed.
			DeleteDC(self.dc);
			DeleteObject(self.bitmap);
		}
	}
}
