//! Resident shell: notification-area icon, top-left hot corner and the
//! single-instance hand-off to the overlay.
//!
//! The process stays alive in the notification area. A short timer watches the
//! corner while the pointer is visible and no button is held; when the pointer
//! dwells there the overlay is opened on every monitor. The tray
//! menu can open it manually, pause corner detection or exit.

use core::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::ffi::*;
use crate::hotcorner::HotCorner;
use crate::ui::{self, Settings};
use crate::util::wide;

const WM_TRAY: u32 = WM_APP + 1;
const WM_OPEN: u32 = WM_APP + 2;

const TIMER_POLL: usize = 1;
/// 16 ms keeps the dwell accurate; the corner work itself is a handful of
/// cheap queries.
const POLL_MS: u32 = 16;
const ID_OPEN: usize = 1;
const ID_PAUSE: usize = 2;
const ID_EXIT: usize = 3;

const ICON_SIZE: usize = 32;

/// Options that only matter to the resident shell.
#[derive(Copy, Clone)]
pub struct CornerOptions {
	pub delay_ms: u32,
	pub cooldown_ms: u32,
	/// Corner size at 96 DPI; scaled by the monitor's effective DPI.
	pub size_px: i32,
}

impl Default for CornerOptions {
	fn default() -> Self {
		CornerOptions {
			delay_ms: 400,
			cooldown_ms: 1200,
			size_px: 4,
		}
	}
}

/// Guards against re-entering the window procedure while the tray state is
/// borrowed (track popup menus and the overlay's own message loop can dispatch
/// messages synchronously).
static IN_WNDPROC: AtomicBool = AtomicBool::new(false);

struct Tray {
	hwnd: HWND,
	settings: Settings,
	corner: HotCorner,
	paused: bool,
	want_open: bool,
	overlay_open: bool,
	quit: bool,
	nid: NOTIFYICONDATAW,
	icon: HICON,
	icon_paused: HICON,
	taskbar_created: u32,
	options: CornerOptions,
	/// When the current hot-corner request is due to appear (None for menu and
	/// hand-off opens, which do not wait).
	fire_at: Option<Instant>,
}

pub fn run(settings: Settings, options: CornerOptions) -> Result<(), String> {
	let class = wide("ImmersiveExposeTray");

	unsafe {
		// A second launch just asks the running instance to open the overlay.
		let existing = FindWindowW(class.as_ptr(), core::ptr::null());
		if existing != 0 {
			PostMessageW(existing, WM_OPEN, 0, 0);
			return Ok(());
		}

		let instance = GetModuleHandleW(core::ptr::null());
		let icon = make_icon(false);
		let icon_paused = make_icon(true);
		let wc = WNDCLASSEXW {
			style: 0,
			lpfnWndProc: Some(wndproc),
			hInstance: instance,
			hIcon: icon,
			hCursor: LoadCursorW(0, make_int_resource(IDC_ARROW)),
			lpszClassName: class.as_ptr(),
			..Default::default()
		};
		if RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
			return Err("could not register the tray window class".into());
		}

		let title = wide("ImmersiveExposé");
		let hwnd = CreateWindowExW(
			WS_EX_TOOLWINDOW,
			class.as_ptr(),
			title.as_ptr(),
			WS_POPUP,
			0,
			0,
			0,
			0,
			0,
			0,
			instance,
			core::ptr::null_mut(),
		);
		if hwnd == 0 {
			return Err("could not create the tray window".into());
		}

		let mut tray = Box::new(Tray {
			hwnd,
			settings,
			corner: HotCorner::new(options.delay_ms, options.cooldown_ms),
			paused: false,
			want_open: false,
			overlay_open: false,
			quit: false,
			nid: NOTIFYICONDATAW::default(),
			icon,
			icon_paused,
			taskbar_created: 0,
			options,
			fire_at: None,
		});
		SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *tray as *mut Tray as isize);
		tray.start();

		let ptr = &mut *tray as *mut Tray;
		loop {
			let mut msg = MSG::default();
			let r = GetMessageW(&mut msg, 0, 0, 0);
			if r == 0 || r == -1 {
				break;
			}
			if msg.message == WM_OPEN {
				(*ptr).want_open = true;
				(*ptr).fire_at = None;
			}
			TranslateMessage(&msg);
			DispatchMessageW(&msg);

			// Opening the overlay runs its own message loop, so it happens here
			// rather than inside the window procedure. A hot-corner request is
			// already loading in `ui::run`, which waits for the dwell before it
			// shows anything.
			let (want, fire_at) = {
				let t = &mut *ptr;
				let want = t.want_open && !t.overlay_open;
				t.want_open = false;
				(want, t.fire_at.take())
			};
			if want {
				let gate = match fire_at {
					Some(at) => {
						let options = (*ptr).options;
						Some(ui::Gate {
							not_before: at,
							still_inside: Box::new(move || still_in_corner(options)),
						})
					}
					None => None,
				};
				let shown = open_overlay(ptr, gate);
				if shown {
					if let Some(at) = fire_at {
						(*ptr).corner.mark_fired(at);
					}
				}
			}
			if (*ptr).quit {
				break;
			}
		}

		(*ptr).shutdown();
		SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
		drop(tray);
		DestroyWindow(hwnd);
	}

	Ok(())
}

/// Open the overlay and come back to the tray loop when it closes.
fn open_overlay(tray: *mut Tray, gate: Option<ui::Gate>) -> bool {
	unsafe {
		let settings = (*tray).settings.clone();
		(*tray).overlay_open = true;
		(*tray).want_open = false;
		KillTimer((*tray).hwnd, TIMER_POLL);

		let result = ui::run(settings, gate);

		(*tray).overlay_open = false;
		(*tray).corner.disarm();
		SetTimer((*tray).hwnd, TIMER_POLL, POLL_MS, 0);
		match result {
			Ok(ui::Open::Shown) => true,
			Ok(ui::Open::Cancelled) => false,
			Err(err) => {
				ui::debug_log(&format!("overlay failed: {err}"));
				(*tray).balloon("ImmersiveExposé could not open", &err);
				false
			}
		}
	}
}

impl Tray {
	fn start(&mut self) {
		unsafe {
			self.taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
			self.nid.hWnd = self.hwnd;
			self.nid.uID = 1;
			self.nid.uCallbackMessage = WM_TRAY;
			self.add_icon();
			ui::debug_log(&format!(
				"tray started (dwell={}ms, cooldown={}ms, corner={}px)",
				self.options.delay_ms, self.options.cooldown_ms, self.options.size_px
			));
			SetTimer(self.hwnd, TIMER_POLL, POLL_MS, 0);
			self.balloon(
				"ImmersiveExposé is running",
				"Move the pointer to the top-left corner of a screen to open it. \
				 Use this icon to pause the corner or exit.",
			);
		}
	}

	fn add_icon(&mut self) {
		unsafe {
			self.nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
			self.nid.hIcon = if self.paused {
				self.icon_paused
			} else {
				self.icon
			};
			let tip = self.tip();
			set_wide(&mut self.nid.szTip, &tip);
			let added = Shell_NotifyIconW(NIM_ADD, &self.nid);
			ui::debug_log(&format!("tray icon added={added}"));
		}
	}

	fn tip(&self) -> String {
		if self.paused {
			"ImmersiveExposé — hot corner paused".to_string()
		} else {
			"ImmersiveExposé — top-left corner".to_string()
		}
	}

	fn refresh_icon(&mut self) {
		unsafe {
			self.nid.uFlags = NIF_ICON | NIF_TIP;
			self.nid.hIcon = if self.paused {
				self.icon_paused
			} else {
				self.icon
			};
			let tip = self.tip();
			set_wide(&mut self.nid.szTip, &tip);
			Shell_NotifyIconW(NIM_MODIFY, &self.nid);
		}
	}

	fn balloon(&mut self, title: &str, text: &str) {
		unsafe {
			self.nid.uFlags = NIF_INFO;
			self.nid.dwInfoFlags = NIIF_INFO;
			set_wide(&mut self.nid.szInfoTitle, title);
			set_wide(&mut self.nid.szInfo, text);
			Shell_NotifyIconW(NIM_MODIFY, &self.nid);
			self.nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
		}
	}

	/// Remove the icon and release the GDI objects. Safe to call twice.
	fn shutdown(&mut self) {
		unsafe {
			KillTimer(self.hwnd, TIMER_POLL);
			self.nid.uFlags = 0;
			Shell_NotifyIconW(NIM_DELETE, &self.nid);
			if self.icon != 0 {
				DestroyIcon(self.icon);
				self.icon = 0;
			}
			if self.icon_paused != 0 {
				DestroyIcon(self.icon_paused);
				self.icon_paused = 0;
			}
		}
	}

	/// Watch the top-left corner of the monitor under the pointer.
	fn poll(&mut self) {
		if self.paused || self.overlay_open || self.want_open {
			return;
		}
		let inside = still_in_corner(self.options);
		let now = Instant::now();
		let fired = self.corner.tick(now, inside);
		if !inside {
			return;
		}
		if fired {
			// The corner only became eligible while polling (the cooldown was
			// still running when the pointer arrived): build now and show as
			// soon as it is ready.
			ui::debug_log("hot corner: start loading (late)");
			self.want_open = true;
			self.fire_at = Some(now);
			return;
		}
		// Start loading as soon as the pointer settles in the corner, so the
		// dwell and the build overlap instead of adding up.
		if self.corner.can_start(now) {
			if let Some(at) = self.corner.planned_fire() {
				ui::debug_log("hot corner: start loading");
				self.want_open = true;
				self.fire_at = Some(at);
			}
		}
	}

	fn on_tray(&mut self, event: LPARAM) {
		match (event as u32) & 0xFFFF {
			WM_LBUTTONDBLCLK => {
				self.want_open = true;
				self.fire_at = None;
			}
			WM_RBUTTONUP | WM_CONTEXTMENU => self.show_menu(),
			_ => {}
		}
	}

	fn show_menu(&mut self) {
		unsafe {
			let menu = CreatePopupMenu();
			if menu == 0 {
				return;
			}
			let open = wide("Open ImmersiveExposé");
			let pause = wide("Pause hot corner detection");
			let exit = wide("Exit");
			AppendMenuW(menu, MF_STRING, ID_OPEN, open.as_ptr());
			AppendMenuW(
				menu,
				MF_STRING | if self.paused { MF_CHECKED } else { 0 },
				ID_PAUSE,
				pause.as_ptr(),
			);
			AppendMenuW(menu, MF_SEPARATOR, 0, core::ptr::null());
			AppendMenuW(menu, MF_STRING, ID_EXIT, exit.as_ptr());

			let mut pt = POINT::default();
			GetCursorPos(&mut pt);
			SetForegroundWindow(self.hwnd);
			let chosen = TrackPopupMenu(
				menu,
				TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
				pt.x,
				pt.y,
				0,
				self.hwnd,
				core::ptr::null(),
			);
			DestroyMenu(menu);
			// Required so the menu closes when clicking somewhere else.
			PostMessageW(self.hwnd, WM_NULL, 0, 0);
			if chosen > 0 {
				self.command(chosen as usize);
			}
		}
	}

	fn command(&mut self, id: usize) {
		ui::debug_log(&format!("tray command {id}"));
		match id {
			ID_OPEN => {
				self.want_open = true;
				self.fire_at = None;
			}
			ID_PAUSE => {
				self.paused = !self.paused;
				if self.paused {
					self.corner.disarm();
				}
				self.refresh_icon();
			}
			ID_EXIT => self.quit = true,
			_ => {}
		}
	}
}

/// True while the pointer is inside the hot corner of its monitor, visible and
/// with no mouse button held.
fn still_in_corner(options: CornerOptions) -> bool {
	unsafe {
		let mut pt = POINT::default();
		if GetCursorPos(&mut pt) == 0 {
			return false;
		}
		let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
		if mon == 0 {
			return false;
		}
		let mut mi = MONITORINFO {
			cbSize: core::mem::size_of::<MONITORINFO>() as u32,
			..Default::default()
		};
		if GetMonitorInfoW(mon, &mut mi) == 0 {
			return false;
		}
		let area = mi.rcMonitor;
		let size = scaled_corner(mon, options.size_px);
		if (
			pt.x < area.left
			|| pt.x >= area.left + size
			|| pt.y < area.top
			|| pt.y >= area.top + size
		) {
			return false;
		}
		let mut ci = CURSORINFO {
			cbSize: core::mem::size_of::<CURSORINFO>() as u32,
			..Default::default()
		};
		if GetCursorInfo(&mut ci) == 0 || ci.flags & CURSOR_SHOWING == 0 {
			return false;
		}
		for vk in [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2] {
			if (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 {
				return false;
			}
		}
		true
	}
}

/// Scale the 96 DPI corner size by the monitor's effective DPI.
fn scaled_corner(mon: HMONITOR, base: i32) -> i32 {
	let mut dpi_x = 96u32;
	let mut dpi_y = 96u32;
	let ok = unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } == 0;
	let dpi = if ok && dpi_x >= 48 { dpi_x } else { 96 };
	((base as f64 * dpi as f64 / 96.0).round() as i32).max(1)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
	if IN_WNDPROC.swap(true, Ordering::Relaxed) {
		return DefWindowProcW(hwnd, msg, wp, lp);
	}
	let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Tray;
	let result = if ptr.is_null() {
		DefWindowProcW(hwnd, msg, wp, lp)
	} else {
		let tray = &mut *ptr;
		match msg {
			WM_TIMER if wp == TIMER_POLL => {
				tray.poll();
				0
			}
			WM_TRAY => {
				tray.on_tray(lp);
				0
			}
			WM_COMMAND => {
				tray.command(wp & 0xFFFF);
				0
			}
			WM_DISPLAYCHANGE => {
				tray.corner.disarm();
				0
			}
			WM_DESTROY => {
				tray.quit = true;
				PostQuitMessage(0);
				0
			}
			_ if msg != 0 && msg == tray.taskbar_created => {
				tray.add_icon();
				0
			}
			_ => DefWindowProcW(hwnd, msg, wp, lp),
		}
	};
	IN_WNDPROC.store(false, Ordering::Relaxed);
	result
}

fn set_wide(dst: &mut [u16], text: &str) {
	let mut i = 0;
	for unit in text.encode_utf16() {
		if i + 1 >= dst.len() {
			break;
		}
		dst[i] = unit;
		i += 1;
	}
	dst[i] = 0;
	for slot in &mut dst[i + 1..] {
		*slot = 0;
	}
}

/* ------------------------------------------------------------------ */
/* Icon																 */
/* ------------------------------------------------------------------ */

/// Tray icon pixels: two overlapping rounded cards, drawn with 4x supersampling.
/// Returned as straight-alpha `0xAARRGGBB` values, transparent where empty.
fn icon_pixels(paused: bool) -> [u32; ICON_SIZE * ICON_SIZE] {
	const SS: usize = 4;
	const W: usize = ICON_SIZE * SS;
	let mut hi = [0u32; W * W];
	let (tile, highlight): (u32, u32) = if paused {
		(0xFF7C818E, 0xFFC3C7D2)
	} else {
		(0xFF5E8EFF, 0xFFA9C2FF)
	};
	fill_round(&mut hi, W, [3.0, 3.0, 13.0, 13.0], 2.5, tile);
	fill_round(&mut hi, W, [19.0, 3.0, 29.0, 13.0], 2.5, tile);
	fill_round(&mut hi, W, [3.0, 19.0, 13.0, 29.0], 2.5, tile);
	fill_round(&mut hi, W, [19.0, 19.0, 29.0, 29.0], 2.5, highlight);

	let mut out = [0u32; ICON_SIZE * ICON_SIZE];
	for y in 0..ICON_SIZE {
		for x in 0..ICON_SIZE {
			let mut sum_a = 0u32;
			let mut sum_r = 0u32;
			let mut sum_g = 0u32;
			let mut sum_b = 0u32;
			for dy in 0..SS {
				for dx in 0..SS {
					let p = hi[(y * SS + dy) * W + x * SS + dx];
					let a = p >> 24;
					sum_a += a;
					sum_r += ((p >> 16) & 0xFF) * a / 255;
					sum_g += ((p >> 8) & 0xFF) * a / 255;
					sum_b += (p & 0xFF) * a / 255;
				}
			}
			let alpha = sum_a / (SS * SS) as u32;
			if alpha == 0 {
				continue;
			}
			let channel = |sum: u32| ((sum * 255 + sum_a / 2) / sum_a).min(255);
			out[y * ICON_SIZE + x] = (alpha.min(255) << 24)
			| (channel(sum_r) << 16)
			| (channel(sum_g) << 8)
			| channel(sum_b);
		}
	}
	out
}

fn fill_round(
	buf: &mut [u32],
	width: usize,
	rect: [f64; 4],
	radius: f64,
	color: u32,
) {
	let scale = width as f64 / ICON_SIZE as f64;
	let [left, top, right, bottom] = rect;
	let (left, top, right, bottom, radius) = (
		left * scale,
		top * scale,
		right * scale,
		bottom * scale,
		radius * scale,
	);
	let x0 = left.floor().max(0.0) as usize;
	let y0 = top.floor().max(0.0) as usize;
	let x1 = (right.ceil() as usize).min(width);
	let y1 = (bottom.ceil() as usize).min(width);
	for y in y0..y1 {
		for x in x0..x1 {
			if round_contains(
				x as f64 + 0.5,
				y as f64 + 0.5,
				left,
				top,
				right,
				bottom,
				radius,
			) {
				buf[y * width + x] = color;
			}
		}
	}
}

fn round_contains(px: f64, py: f64, l: f64, t: f64, r: f64, b: f64, radius: f64) -> bool {
	if px < l || px > r || py < t || py > b {
		return false;
	}
	let radius = radius.min((r - l) * 0.5).min((b - t) * 0.5);
	let cx = px.clamp(l + radius, r - radius);
	let cy = py.clamp(t + radius, b - radius);
	let dx = px - cx;
	let dy = py - cy;
	dx * dx + dy * dy <= radius * radius
}

fn make_icon(paused: bool) -> HICON {
	unsafe {
		let pixels = icon_pixels(paused);
		let bmi = BITMAPINFO {
			bmiHeader: BITMAPINFOHEADER {
				biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
				biWidth: ICON_SIZE as i32,
				biHeight: -(ICON_SIZE as i32),
				biPlanes: 1,
				biBitCount: 32,
				biCompression: 0, // BI_RGB
				..Default::default()
			},
			..Default::default()
		};
		let screen = GetDC(0);
		if screen == 0 {
			return 0;
		}
		let mut bits: *mut c_void = core::ptr::null_mut();
		let color = CreateDIBSection(screen, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0);
		ReleaseDC(0, screen);
		if color == 0 || bits.is_null() {
			return 0;
		}
		core::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());

		// 32-bit icons take their transparency from the alpha channel; the
		// monochrome mask is therefore all zeros.
		let mask_bits = [0u8; ICON_SIZE * 4];
		let mask = CreateBitmap(
			ICON_SIZE as i32,
			ICON_SIZE as i32,
			1,
			1,
			mask_bits.as_ptr().cast(),
		);
		let info = ICONINFO {
			fIcon: 1,
			xHotspot: 0,
			yHotspot: 0,
			hbmMask: mask,
			hbmColor: color,
		};
		let icon = CreateIconIndirect(&info);
		DeleteObject(color);
		if mask != 0 {
			DeleteObject(mask);
		}
		icon
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn alpha(px: u32) -> u32 {
		px >> 24
	}

	#[test]
	fn icon_has_transparent_corners_and_opaque_tiles() {
		let px = icon_pixels(false);
		assert_eq!(alpha(px[0]), 0, "top-left corner is transparent");
		assert_eq!(
			alpha(px[ICON_SIZE - 1]),
			0,
			"top-right corner is transparent"
		);
		assert_eq!(alpha(px[(ICON_SIZE - 1) * ICON_SIZE]), 0);
		assert_eq!(alpha(px[8 * ICON_SIZE + 8]), 255, "a tile is opaque");
		assert_eq!(alpha(px[16 * ICON_SIZE + 8]), 0, "the gap is transparent");
	}

	#[test]
	fn paused_icon_differs() {
		let normal = icon_pixels(false);
		let paused = icon_pixels(true);
		assert_ne!(normal[8 * ICON_SIZE + 8], paused[8 * ICON_SIZE + 8]);
		assert_ne!(normal[24 * ICON_SIZE + 24], paused[24 * ICON_SIZE + 24]);
	}

	#[test]
	fn strings_fit_the_shell_buffers_and_stay_terminated() {
		let mut buf = [1u16; 8];
		set_wide(&mut buf, "abcdefghijkl");
		assert_eq!(buf[7], 0);
		assert_eq!(
			&buf[..4],
			&[b'a' as u16, b'b' as u16, b'c' as u16, b'd' as u16]
		);

		let mut empty = [9u16; 4];
		set_wide(&mut empty, "");
		assert_eq!(empty, [0; 4]);
	}
}
