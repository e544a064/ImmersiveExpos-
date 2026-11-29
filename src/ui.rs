//! The full-screen overlay: state machine, animation, painting and input.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::desktops::Desktops;
use crate::draw::{Canvas, Fonts, THEME};
use crate::ffi::*;
use crate::layout::{self, Item};
use crate::thumbs::{self, Capture};
use crate::topwin::{self, WinInfo};
use crate::wallpaper::Wallpaper;
use crate::util::{ease_in_out, wide, Rect};

/// Distinct wallpaper images kept in memory at once.
const MAX_WALLPAPERS: usize = 8;

/// How far past the screen edge the strip travels, so its border is fully gone.
const STRIP_SLIDE_EXTRA: f64 = 16.0;

#[derive(Clone)]
pub struct Settings {
	pub duration_ms: f64,
	pub hold_ms: f64,
	pub gap: f64,
	pub strip_w: f64,
	pub start_view: Option<usize>,
}

pub struct Geometry {
	pub strip: Rect,
	pub container: Rect,
}

/// Shared between the overlay and the `--list` diagnostics so both agree.
pub fn geometry(screen: Rect, dpi: f64, strip_w: f64) -> Geometry {
	let s = |v: f64| v * dpi / 96.0;
	let strip_w = s(strip_w).min(screen.w() * 0.35);
	let strip = Rect::new(
		screen.left,
		screen.top,
		screen.left + strip_w,
		screen.bottom,
	);
	let container = Rect::new(
		screen.left + strip_w + s(36.0),
		screen.top + s(58.0),
		screen.right - s(30.0),
		screen.bottom - s(30.0),
	);
	Geometry { strip, container }
}

pub(crate) fn debug_log(msg: &str) {
	if let Ok(path) = std::env::var("TASKVIEW_DEBUG") {
		use std::sync::atomic::{AtomicU64, Ordering};
		use std::sync::OnceLock;
		static START: OnceLock<std::time::Instant> = OnceLock::new();
		static SEQ: AtomicU64 = AtomicU64::new(0);
		let start = START.get_or_init(std::time::Instant::now);
		let seq = SEQ.fetch_add(1, Ordering::Relaxed);
		if let Ok(mut f) = (
			std::fs::OpenOptions::new()
			. create(true)
			. append(true)
			. open(path)
		) {
			use std::io::Write;
			let _ = writeln!(
				f,
				"{:>6.1}ms #{:<6} {msg}",
				start.elapsed().as_secs_f64() * 1000.0,
				seq
			);
		}
	}
}

impl Default for Settings {
	fn default() -> Self {
		Settings {
			duration_ms: 420.0,
			hold_ms: 80.0,
			gap: 24.0,
			strip_w: 300.0,
			start_view: None,
		}
	}
}

struct Thumb {
	win: WinInfo,
	/// Where the real window is: the reverse animation returns here.
	start: Rect,
	/// Where the layout wants the thumbnail.
	target: Rect,
	/// Current animated rectangle.
	cur: Rect,
	dwm: Option<HTHUMBNAIL>,
	capture: Option<Capture>,
}

impl Drop for Thumb {
	fn drop(&mut self) {
		if let Some(h) = self.dwm.take() {
			thumbs::unregister(h);
		}
	}
}

/// Off-screen copy of the whole overlay. Everything is painted here and then
/// blitted to the window in a single operation, so a repaint can never expose a
/// half-drawn frame (which looked like flicker, especially on hover changes).
struct BackBuffer {
	dc: HDC,
	bitmap: HBITMAP,
	width: i32,
	height: i32,
}

impl Drop for BackBuffer {
	fn drop(&mut self) {
		unsafe {
			DeleteDC(self.dc);
			DeleteObject(self.bitmap);
		}
	}
}

/// Everything that only changes when the view, the desktop list or the hover
/// state changes: background, wallpaper, the left strip and the header. Kept in
/// its own memory bitmap so an animation frame is just one blit plus the
/// thumbnail chrome, instead of repainting the whole overlay.
#[derive(Clone, Copy, PartialEq, Eq)]
struct SceneKey {
	width: i32,
	height: i32,
	view: usize,
	current: usize,
	exiting: bool,
	rev: u64,
}

struct Scene {
	dc: HDC,
	bitmap: HBITMAP,
	key: SceneKey,
}

impl Drop for Scene {
	fn drop(&mut self) {
		unsafe {
			DeleteDC(self.dc);
			DeleteObject(self.bitmap);
		}
	}
}

/// The left strip is cached separately from the rest of the background so that
/// it can slide in and out of the screen while the wallpaper stays put.
#[derive(Clone, Copy, PartialEq, Eq)]
struct StripKey {
	width: i32,
	height: i32,
	view: usize,
	current: usize,
	hover_mini: Option<(usize, usize)>,
	hover_card: Option<usize>,
	rev: u64,
}

struct StripLayer {
	dc: HDC,
	bitmap: HBITMAP,
	key: StripKey,
}

impl Drop for StripLayer {
	fn drop(&mut self) {
		unsafe {
			DeleteDC(self.dc);
			DeleteObject(self.bitmap);
		}
	}
}

/// Pixels of the captured taskbar, painted by the helper window below.
struct TaskbarGfx {
	dc: HDC,
	bitmap: HBITMAP,
}

impl Drop for TaskbarGfx {
	fn drop(&mut self) {
		unsafe {
			DeleteDC(self.dc);
			DeleteObject(self.bitmap);
		}
	}
}

/// A helper window that paints a bitmap and can be used as a DWM thumbnail
/// source. The dive card uses one so it can be stacked above the live window
/// thumbnails, which a painted card could never be.
struct StillWindow {
	hwnd: HWND,
	/// Kept alive for its Drop (deletes the bitmap); the window paints from it.
	_gfx: Box<TaskbarGfx>,
}

impl StillWindow {
	fn create(rect: Rect, dc: HDC, bitmap: HBITMAP) -> Option<StillWindow> {
		unsafe {
			let class = wide("TaskView2Still");
			let instance = GetModuleHandleW(core::ptr::null());
			let wc = WNDCLASSEXW {
				lpfnWndProc: Some(taskbar_proc),
				hInstance: instance,
				lpszClassName: class.as_ptr(),
				..Default::default()
			};
			if RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
				DeleteDC(dc);
				DeleteObject(bitmap);
				return None;
			}
			let gfx = Box::new(TaskbarGfx { dc, bitmap });
			let hwnd = CreateWindowExW(
				WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
				class.as_ptr(),
				core::ptr::null(),
				WS_POPUP,
				rect.left.round() as i32,
				rect.top.round() as i32,
				rect.w().round().max(1.0) as i32,
				rect.h().round().max(1.0) as i32,
				0,
				0,
				instance,
				core::ptr::null_mut(),
			);
			if hwnd == 0 {
				return None;
			}
			SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*gfx as *const TaskbarGfx as isize);
			ShowWindow(hwnd, SW_SHOWNOACTIVATE);
			UpdateWindow(hwnd);
			Some(StillWindow { hwnd, _gfx: gfx })
		}
	}

	/// Repaint the still and push it to the window's surface.
	fn update(&self, paint: impl FnOnce(HDC)) {
		paint(self._gfx.dc);
		unsafe {
			InvalidateRect(self.hwnd, core::ptr::null(), 0);
			UpdateWindow(self.hwnd);
			GdiFlush();
		}
	}
}

impl Drop for StillWindow {
	fn drop(&mut self) {
		unsafe {
			SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
			DestroyWindow(self.hwnd);
		}
	}
}

/// The taskbar of the overlaid monitor. A still is painted into a helper window
/// (behind the overlay) and shown as one more DWM thumbnail, so the bar keeps
/// its real stacking order - above normal windows, below a topmost game - while
/// it slides out of the way and back. A live thumbnail of the taskbar itself is
/// not usable: the shell hides the bar while a fullscreen window is up, and the
/// thumbnail then renders nothing.
struct Taskbar {
	/// The real taskbar, only used to find its z-order position.
	source: HWND,
	/// The helper window that paints the still.
	hwnd: HWND,
	rect: Rect,
	thumb: Option<HTHUMBNAIL>,
	/// Kept alive for its Drop; the helper window paints from it.
	_gfx: Box<TaskbarGfx>,
}

impl Drop for Taskbar {
	fn drop(&mut self) {
		unsafe {
			if let Some(h) = self.thumb.take() {
				thumbs::unregister(h);
			}
			SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
			DestroyWindow(self.hwnd);
		}
	}
}

/// A window drawn inside a desktop miniature in the left strip.
struct MiniThumb {
	win: WinInfo,
	/// Scaled-down position inside the miniature card (screen coordinates).
	rect: Rect,
	dwm: Option<HTHUMBNAIL>,
	capture: Option<Capture>,
}

impl Drop for MiniThumb {
	fn drop(&mut self) {
		if let Some(h) = self.dwm.take() {
			thumbs::unregister(h);
		}
	}
}

/// A desktop preview card: a scaled copy of the layout we would see after
/// navigating to that desktop, with live window thumbnails inside it.
struct DesktopMini {
	desktop: usize,
	label: Rect,
	card: Rect,
	thumbs: Vec<MiniThumb>,
}

/// What the exit animation should focus when it finishes.
#[derive(Copy, Clone)]
struct Activate {
	hwnd: HWND,
	desktop: Option<usize>,
	iconic: bool,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Kind {
	Intro,
	Exit,
}

struct Anim {
	start_at: Instant,
	dur: f64,
	from: Vec<Rect>,
	to: Vec<Rect>,
	kind: Kind,
	/// Index of the raised thumbnail, when one of the main thumbnails was hit.
	chosen: Option<usize>,
	/// Window to activate when the exit animation finishes.
	target: Option<Activate>,
	fade_in: bool,
	/// Slide the strip and the taskbar snapshot with this animation (only for
	/// opening the overlay and closing it, not for view switches).
	slide: bool,
}

/// The "dive into a desktop" transition used when a window is clicked inside a
/// miniature of a non-current desktop: the card grows to fill the screen while
/// its window thumbnails fly to their real on-screen rectangles. The instant
/// desktop switch at the end then reveals the real windows exactly there.
struct Dive {
	start_at: Instant,
	dur: f64,
	/// Index into `minis` of the desktop being zoomed into.
	desktop: usize,
	card_from: Rect,
	card_to: Rect,
	card: Rect,
	from: Vec<Rect>,
	to: Vec<Rect>,
	cur: Vec<Rect>,
	/// DWM thumbnails for the dive's own copy of each miniature window; `None`
	/// for snapshotted (minimised) ones, which are drawn from the miniature.
	flight: Vec<Option<HTHUMBNAIL>>,
	/// The card itself, as a thumbnail of its wallpaper still, so it is stacked
	/// above the overlay's live window thumbnails.
	card_thumb: Option<HTHUMBNAIL>,
	target: Activate,
}

impl Drop for Dive {
	fn drop(&mut self) {
		for handle in self.flight.iter_mut().flatten() {
			thumbs::unregister(*handle);
		}
		if let Some(h) = self.card_thumb.take() {
			thumbs::unregister(h);
		}
	}
}

/// Guards against re-entering the window procedure while application state is
/// already borrowed. Windows sends several messages synchronously from inside
/// calls like `ShowWindow` and `SetCursor`; handling those re-entrantly would
/// alias the `&mut App`.
static IN_WNDPROC: AtomicBool = AtomicBool::new(false);

pub struct App {
	hwnd: HWND,
	screen: Rect,
	dpi: f64,
	strip: Rect,
	container: Rect,
	fonts: Fonts,
	desktops: Desktops,
	all: Vec<WinInfo>,
	view: usize,
	thumbs: Vec<Thumb>,
	minis: Vec<DesktopMini>,
	anim: Option<Anim>,
	dive: Option<Dive>,
	hover_thumb: Option<usize>,
	hover_mini: Option<(usize, usize)>,
	hover_card: Option<usize>,
	quit: bool,
	duration_ms: f64,
	gap: f64,
	wallpapers: Vec<Rc<Wallpaper>>,
	wallpaper_for: Vec<Option<usize>>,
	backbuffer: Option<BackBuffer>,
	logged_first_paint: bool,
	scene: Option<Scene>,
	/// Bumped whenever the static layer's content changes (layout rebuilds,
	/// miniatures added or removed).
	scene_rev: u64,
	strip_layer: Option<StripLayer>,
	taskbar: Option<Taskbar>,
	/// Helper window painting a desktop's wallpaper, used as the dive card.
	dive_card: Option<StillWindow>,
	dive_card_thumb: Option<HTHUMBNAIL>,
	/// Windows that were above the taskbar when the overlay opened (usually
	/// just topmost ones); the taskbar thumbnail is inserted below them.
	taskbar_above: Vec<HWND>,
	/// Horizontal offset of the strip and vertical offset of the taskbar
	/// snapshot, both driven by the intro/exit animation.
	strip_dx: f64,
	taskbar_dy: f64,
	/// Rounded strip offset currently applied to the miniature thumbnails.
	mini_dx: f64,
}

pub fn run(settings: Settings) -> Result<(), String> {
	unsafe {
		SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
	}

	let mut pt = POINT::default();
	unsafe {
		GetCursorPos(&mut pt);
	}
	let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
	let mut mi = MONITORINFO {
		cbSize: core::mem::size_of::<MONITORINFO>() as u32,
		..Default::default()
	};
	if mon == 0 || unsafe { GetMonitorInfoW(mon, &mut mi) } == 0 {
		return Err("could not query the monitor under the cursor".into());
	}
	let screen = Rect::new(
		mi.rcMonitor.left as f64,
		mi.rcMonitor.top as f64,
		mi.rcMonitor.right as f64,
		mi.rcMonitor.bottom as f64,
	);

	let instance = unsafe { GetModuleHandleW(core::ptr::null()) };
	let class_name = wide("TaskView2Overlay");
	let window_name = wide("taskview2");
	let wc = WNDCLASSEXW {
		style: 0x0002 | 0x0001, // CS_HREDRAW | CS_VREDRAW
		lpfnWndProc: Some(wndproc),
		hInstance: instance,
		hCursor: unsafe { LoadCursorW(0, make_int_resource(IDC_ARROW)) },
		hbrBackground: unsafe { GetStockObject(BLACK_BRUSH) } as HBRUSH,
		lpszClassName: class_name.as_ptr(),
		..Default::default()
	};
	if (
		unsafe { RegisterClassExW(&wc) } == 0
		&& unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS
	) {
		return Err("RegisterClassExW failed".into());
	}

	let hwnd = unsafe {
		CreateWindowExW(
			WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
			class_name.as_ptr(),
			window_name.as_ptr(),
			WS_POPUP,
			screen.left as i32,
			screen.top as i32,
			screen.w() as i32,
			screen.h() as i32,
			0,
			0,
			instance,
			core::ptr::null_mut(),
		)
	};
	if hwnd == 0 {
		return Err("CreateWindowExW failed".into());
	}

	let mut dpi = unsafe { GetDpiForWindow(hwnd) } as f64;
	if dpi < 48.0 {
		dpi = 96.0;
	}

	let gdiplus = crate::wallpaper::Gdiplus::start();
	let mut app = Box::new(App::new(
		hwnd,
		screen,
		dpi,
		&settings,
		gdiplus.is_some(),
	));
	unsafe {
		SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *app as *mut App as isize);
		// Put the first frame on the window's surface before it is visible, and
		// paint again once it is, so the very first composited frame already has
		// the artwork (wallpaper included).
		InvalidateRect(hwnd, core::ptr::null(), 0);
		UpdateWindow(hwnd);
		ShowWindow(hwnd, SW_SHOW);
		SetWindowPos(
			hwnd,
			HWND_TOPMOST,
			0,
			0,
			0,
			0,
			SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOACTIVATE,
		);
		force_foreground(hwnd);
		// Paint the first frame now that the window is visible.
		InvalidateRect(hwnd, core::ptr::null(), 0);
		UpdateWindow(hwnd);
		GdiFlush();
		DwmFlush();
	}

	let code = App::message_loop(&mut *app as *mut App);

	unsafe {
		SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
	}
	drop(app);
	unsafe {
		if IsWindow(hwnd) != 0 {
			DestroyWindow(hwnd);
		}
	}
	if code == 0 {
		Ok(())
	} else {
		Err(format!("window loop exited with {code}"))
	}
}

impl App {
	fn new(
		hwnd: HWND,
		screen: Rect,
		dpi: f64,
		settings: &Settings,
		can_load_wallpaper: bool,
	) -> App {
		let geo = geometry(screen, dpi, settings.strip_w);
		let (strip, container) = (geo.strip, geo.container);

		let desktops = Desktops::load();
		let pid = unsafe { GetCurrentProcessId() };
		let scan = topwin::scan(&desktops, pid, unsafe { GetConsoleWindow() });
		let view = (
			settings
			. start_view
			. unwrap_or(desktops.current)
			. min(desktops.list.len().saturating_sub(1))
		);

		let desktop_count = desktops.list.len();
		let mut app = App {
			hwnd,
			screen,
			dpi,
			strip,
			container,
			fonts: Fonts::create(dpi),
			desktops,
			all: scan.windows,
			view,
			thumbs: Vec::new(),
			minis: Vec::new(),
			anim: None,
			dive: None,
			hover_thumb: None,
			hover_mini: None,
			hover_card: None,
			quit: false,
			duration_ms: settings.duration_ms.max(60.0),
			gap: settings.gap * dpi / 96.0,
			wallpapers: Vec::new(),
			wallpaper_for: vec![None; desktop_count],
			backbuffer: None,
			logged_first_paint: false,
			scene: None,
			scene_rev: 0,
			strip_layer: None,
			taskbar: None,
			taskbar_above: Vec::new(),
			dive_card: None,
			dive_card_thumb: None,
			strip_dx: 0.0,
			taskbar_dy: 0.0,
			mini_dx: 0.0,
		};
		app.load_wallpapers(can_load_wallpaper);
		if let Some(taskbar) = capture_taskbar(screen) {
			app.taskbar_above = (
				z_order()
				. iter()
				. take_while(|hwnd| **hwnd != taskbar.source)
				. copied()
				. collect()
			);
			app.taskbar = Some(taskbar);
		}
		app.strip_dx = -(app.strip.w() + STRIP_SLIDE_EXTRA);
		app.mini_dx = app.strip_dx.round();
		app.rebuild_minis();
		app.rebuild_view(false, settings.hold_ms);
		// The dive card is a still of a desktop's wallpaper. Its helper window
		// has to exist before the overlay covers the screen: DWM never composes
		// a window that is only ever created while fully occluded, and a
		// thumbnail of it would stay empty.
		app.dive_card = app.make_still();
		if let Some(still) = &app.dive_card {
			let h = thumbs::register(app.hwnd, still.hwnd);
			if let Some(h) = h {
				thumbs::hide(h);
			}
			debug_log(&format!(
				"dive card helper={:#X} thumbnail={:?}",
				still.hwnd, h
			));
			app.dive_card_thumb = h;
		} else {
			debug_log("dive card helper could not be created");
		}
		app
	}

	/* -------------------------------------------------------------- */
	/* State														   */
	/* -------------------------------------------------------------- */

	fn win_count(&self, desktop: usize) -> usize {
		self.all
		. iter()
		. filter(|w| w.desktop.is_none_or(|d| d == desktop))
		. count()
	}

	/// Screen space -> overlay client space (DWM thumbnails and captures draw
	/// in client coordinates).
	fn to_client(&self, r: Rect) -> Rect {
		r.translate(-self.screen.left, -self.screen.top)
	}

	fn start_rect_for(&self, window_rect: Rect) -> Rect {
		if window_rect.intersection(&self.screen).area() > 1.0 {
			window_rect
		} else {
			window_rect.clamped_inside(self.screen)
		}
	}

	/* -------------------------------------------------------------- */
	/* Desktop preview cards										   */
	/* -------------------------------------------------------------- */

	fn mini_aspect(&self) -> f64 {
		(self.container.w() / self.container.h().max(1.0)).max(0.2)
	}

	/// Label + card rectangles for every virtual desktop, stacked top to bottom
	/// in the left strip.
	fn mini_entries(&self) -> Vec<(usize, Rect, Rect)> {
		let s = self.dpi / 96.0;
		let n = self.desktops.list.len();
		if n == 0 {
			return Vec::new();
		}
		let left = self.strip.left + 18.0 * s;
		let width = (self.strip.w() - 36.0 * s).max(40.0);
		let top = self.screen.top + 54.0 * s;
		let bottom = self.screen.bottom - 132.0 * s;
		let gap = 14.0 * s;
		let label_h = 21.0 * s;
		let label_gap = 5.0 * s;
		let card_pad = 8.0 * s;

		let avail = (bottom - top - gap * n.saturating_sub(1) as f64).max(40.0);
		let aspect = self.mini_aspect();
		let natural_card_h = width / aspect;
		let natural_entry = label_h + label_gap + natural_card_h + card_pad;
		let per_entry = avail / n as f64;
		let entry_h = per_entry.min(natural_entry);
		let card_h = (entry_h - label_h - label_gap - card_pad).max(12.0 * s);
		let card_w = (card_h * aspect).min(width);
		let card_h = card_w / aspect;

		let mut out = Vec::with_capacity(n);
		let mut y = top;
		for i in 0..n {
			let label = Rect::new(left, y, left + width, y + label_h);
			let card = Rect::from_xywh(
				left + (width - card_w) * 0.5,
				y + label_h + label_gap,
				card_w,
				card_h,
			);
			out.push((i, label, card));
			y += entry_h + gap;
		}
		out
	}

	/// Build one live miniature per desktop: the exact same layout we would use
	/// after navigating there, scaled into the card.
	fn rebuild_minis(&mut self) {
		self.minis.clear();
		self.hover_mini = None;
		self.hover_card = None;

		let aspect_scale = 1.0;
		let mut budget = 240usize;

		for (desktop, label, card) in self.mini_entries() {
			let mut wins: Vec<&WinInfo> = (
				self
				. all
				. iter()
				. filter(|w| w.desktop.is_none_or(|d| d == desktop))
				. collect()
			);
			wins.reverse();

			let items: Vec<Item> = (
				wins
				. iter()
				. map(|w| Item {
					size: (w.rect.w(), w.rect.h()),
					anchor: w.rect.center(),
				})
				. collect()
			);
			let solution = layout::solve(&items, self.container, self.gap);
			let scale = (card.w() / self.container.w().max(1.0)) * aspect_scale;
			debug_log(&format!(
				"mini desktop={} card=({:.0},{:.0},{:.0},{:.0}) scale={:.4} windows={}",
				desktop,
				card.left,
				card.top,
				card.right,
				card.bottom,
				scale,
				wins.len()
			));

			let mut thumbs = Vec::with_capacity(wins.len());
			for (w, packed) in wins.into_iter().zip(solution.rects) {
				let rect = Rect::from_xywh(
					card.left + (packed.left - self.container.left) * scale,
					card.top + (packed.top - self.container.top) * scale,
					packed.w() * scale,
					packed.h() * scale,
				);
				debug_log(&format!(
					"   mini {} {:.0}x{:.0} at {:.0},{:.0}",
					w.title.chars().take(36).collect::<String>(),
					rect.w(),
					rect.h(),
					rect.left,
					rect.top
				));
				let mut t = MiniThumb {
					win: w.clone(),
					rect,
					dwm: None,
					capture: None,
				};
				if budget > 0 {
					if w.iconic {
						t.capture = Capture::grab(w.hwnd);
					} else {
						t.dwm = thumbs::register(self.hwnd, w.hwnd);
						if t.dwm.is_none() {
							t.capture = Capture::grab(w.hwnd);
						}
					}
					if t.dwm.is_some() || t.capture.is_some() {
						budget -= 1;
					}
				}
				thumbs.push(t);
			}
			self.minis.push(DesktopMini {
				desktop,
				label,
				card,
				thumbs,
			});
		}

		self.apply_mini_thumbs();
	}

	/// Apply destination rects and opacity to every live miniature. The hovered
	/// window is inset slightly so its accent outline is not covered by the DWM
	/// thumbnail, and its siblings are dimmed a little.
	fn apply_mini_thumbs(&self) {
		let s = self.dpi / 96.0;
		for (di, m) in self.minis.iter().enumerate() {
			for (ti, t) in m.thumbs.iter().enumerate() {
				if let Some(h) = t.dwm {
					let hovered = self.hover_mini == Some((di, ti));
					let dimmed = self.hover_mini.is_some_and(|(hd, _)| hd == di && !hovered);
					let inset = if hovered { 1.5 * s } else { 0.0 };
					let rect = if inset > 0.0 {
						t.rect.inset(inset)
					} else {
						t.rect
					};
					let rect = rect.translate(self.strip_dx, 0.0);
					thumbs::apply(h, self.to_client(rect), if dimmed { 170 } else { 255 });
				}
			}
		}
	}

	fn hide_minis(&mut self) {
		for m in &mut self.minis {
			m.thumbs.clear();
		}
		self.scene_rev = self.scene_rev.wrapping_add(1);
		self.hover_mini = None;
		self.hover_card = None;
	}

	/// (desktop index, window index inside that desktop) when the point is over
	/// a window inside a preview card; `None` for the window when only the card
	/// or its label was hit.
	fn hit_mini(&self, x: f64, y: f64) -> Option<(usize, Option<usize>)> {
		// While the strip slides in or out, the cards are drawn at an offset.
		let x = x - self.strip_dx;
		let s = self.dpi / 96.0;
		for (di, m) in self.minis.iter().enumerate() {
			if m.label.contains(x, y) {
				return Some((di, None));
			}
			if !m.card.inflate(2.0).contains(x, y) {
				continue;
			}
			for (ti, t) in m.thumbs.iter().enumerate().rev() {
				if t.rect.inflate(1.0 * s).contains(x, y) {
					return Some((di, Some(ti)));
				}
			}
			return Some((di, None));
		}
		None
	}

	/// Clicking a window in a miniature jumps straight to that window, even if
	/// it lives on another virtual desktop.
	fn activate_window(&mut self, win: &WinInfo) {
		if self.exit_started() {
			return;
		}
		let target = Activate {
			hwnd: win.hwnd,
			desktop: win.desktop,
			iconic: win.iconic,
		};

		let chosen = self.thumbs.iter().position(|t| t.win.hwnd == win.hwnd);
		if !self.can_animate_exit(Some(target)) {
			self.finish_now(Some(target));
			return;
		}
		self.start_exit(chosen, Some(target), 0.6);
	}

	/// Start the zoom-into-the-desktop transition for a window clicked inside a
	/// miniature of a non-current desktop. Returns false when that transition
	/// does not apply (no switch needed, or no instant switch available), in
	/// which case the caller falls back to the ordinary activation path.
	fn begin_dive(&mut self, mini_index: usize, win: &WinInfo) -> bool {
		if self.dive.is_some() || self.exit_started() {
			return false;
		}
		self.desktops.refresh_current();
		let needs_switch = win.desktop.is_some_and(|d| d != self.desktops.current);
		if !needs_switch || !self.desktops.has_instant_switch() {
			return false;
		}

		let (desktop, card_from, from, to) = {
			let Some(mini) = self.minis.get(mini_index) else {
				return false;
			};
			if mini.thumbs.is_empty() {
				return false;
			}
			let from: Vec<Rect> = mini.thumbs.iter().map(|t| t.rect).collect();
			let to: Vec<Rect> = (
				mini
				. thumbs
				. iter()
				. map(|t| self.start_rect_for(t.win.rect))
				. collect()
			);
			(mini.desktop, mini.card, from, to)
		};

		// The overlay stays exactly as it is (wallpaper, strip and every live
		// thumbnail); only an intro animation is stopped.
		self.anim = None;
		self.hover_thumb = None;
		self.hover_mini = None;
		self.hover_card = None;

		// The card: the target desktop's wallpaper in a helper window, shown as
		// a thumbnail above the live thumbnails. It would be impossible to paint
		// it there directly, because DWM composites the thumbnails over our
		// surface.
		if let (Some(still), Some(wallpaper)) = (
			&self.dive_card,
			self.wallpaper_for
			. get(desktop)
			. copied()
			. flatten()
			. and_then(|i| self.wallpapers.get(i)),
		) {
			let screen = self.screen;
			still.update(|dc| unsafe {
				let brush = CreateSolidBrush(THEME.bg);
				let full = RECT {
					left: 0,
					top: 0,
					right: screen.w().round() as i32,
					bottom: screen.h().round() as i32,
				};
				FillRect(dc, &full, brush);
				DeleteObject(brush);
				wallpaper.draw_fast(dc, Rect::new(0.0, 0.0, screen.w(), screen.h()));
			});
		}
		// Re-register the card now: a view switch re-registers every live
		// thumbnail, and the latest registration is the one that stacks on top.
		let card_thumb = match &self.dive_card {
			Some(still) => {
				if let Some(old) = self.dive_card_thumb.take() {
					thumbs::unregister(old);
				}
				let h = thumbs::register(self.hwnd, still.hwnd);
				self.dive_card_thumb = h;
				h
			}
			None => None,
		};
		// Keep the taskbar above the card, as it is on the real desktop.
		self.register_taskbar_thumb();

		// The dive's own copy of the miniature's windows, so the miniature keeps
		// its previews while these fly to the real rectangles.
		let mut flight = Vec::with_capacity(from.len());
		if let Some(mini) = self.minis.get(mini_index) {
			for thumb in &mini.thumbs {
				flight.push(if thumb.capture.is_none() {
					thumbs::register(self.hwnd, thumb.win.hwnd)
				} else {
					None
				});
			}
		}

		let target = Activate {
			hwnd: win.hwnd,
			desktop: win.desktop,
			iconic: win.iconic,
		};
		self.dive = Some(Dive {
			start_at: Instant::now(),
			dur: (self.duration_ms * 1.05 / 1000.0).max(0.16),
			desktop,
			card_from,
			card_to: self.screen,
			card: card_from,
			cur: from.clone(),
			from,
			to,
			flight,
			card_thumb,
			target,
		});
		if let Some(dive) = &self.dive {
			if let Some(h) = dive.card_thumb {
				thumbs::apply(h, self.to_client(card_from), 255);
			}
			for (i, handle) in dive.flight.iter().enumerate() {
				if let (Some(h), Some(rect)) = (handle, dive.cur.get(i)) {
					thumbs::apply(*h, self.to_client(*rect), 255);
				}
			}
		}
		debug_log(&format!(
			"dive into desktop {desktop} for hwnd {:#X}",
			target.hwnd
		));
		self.update_cursor();
		self.invalidate();
		true
	}

	/// The dive card's helper window. It starts as a copy of the desktop (the
	/// overlay may already be up by the time it is shown, and it covers exactly
	/// the same rectangle), and is repainted with the target wallpaper when a
	/// dive starts. Keeping it on screen behind the topmost overlay is what
	/// makes DWM compose it: a window only ever shown while fully covered would
	/// never be drawn, and its thumbnail would stay empty.
	fn make_still(&self) -> Option<StillWindow> {
		let (left, top) = (self.screen.left.round() as i32, self.screen.top.round() as i32);
		let width = self.screen.w().round().max(1.0) as i32;
		let height = self.screen.h().round().max(1.0) as i32;
		let prepared = unsafe {
			let screen = GetDC(0);
			if screen == 0 {
				return None;
			}
			let dc = CreateCompatibleDC(screen);
			let bitmap = CreateCompatibleBitmap(screen, width, height);
			if dc == 0 || bitmap == 0 {
				if dc != 0 {
					DeleteDC(dc);
				}
				if bitmap != 0 {
					DeleteObject(bitmap);
				}
				ReleaseDC(0, screen);
				return None;
			}
			SelectObject(dc, bitmap);
			BitBlt(dc, 0, 0, width, height, screen, left, top, SRCCOPY);
			ReleaseDC(0, screen);
			Some((dc, bitmap))
		};
		let (dc, bitmap) = prepared?;
		StillWindow::create(self.screen, dc, bitmap)
	}

	fn load_wallpapers(&mut self, enabled: bool) {
		if !enabled {
			return;
		}
		let max_w = self.screen.w() as i32;
		let max_h = self.screen.h() as i32;
		for i in 0..self.desktops.list.len() {
			let Some(path) = self.desktops.wallpaper_path(i) else {
				continue;
			};
			if let Some(existing) = self.wallpapers.iter().position(|w| w.path == path) {
				self.wallpaper_for[i] = Some(existing);
				continue;
			}
			if self.wallpapers.len() >= MAX_WALLPAPERS {
				continue;
			}
			if let Some(wallpaper) = crate::wallpaper::cached(&path, max_w, max_h) {
				self.wallpaper_for[i] = Some(self.wallpapers.len());
				self.wallpapers.push(wallpaper);
			} else {
				debug_log(&format!("wallpaper failed to load: {path}"));
			}
		}
		debug_log(&format!(
			"wallpapers: {} image(s) for {} desktop(s)",
			self.wallpapers.len(),
			self.desktops.list.len()
		));
	}

	fn has_wallpaper(&self, desktop: usize) -> bool {
		self.wallpaper_for.get(desktop).copied().flatten().is_some()
	}

	fn draw_wallpaper(&self, c: &Canvas, desktop: usize, rect: Rect) {
		if rect.w() < 2.0 || rect.h() < 2.0 {
			return;
		}
		let Some(index) = self.wallpaper_for.get(desktop).copied().flatten() else {
			return;
		};
		let Some(wallpaper) = self.wallpapers.get(index) else {
			return;
		};
		wallpaper.draw(c.hdc, c.client(rect));
	}

	fn draw_wallpaper_mini(&self, c: &Canvas, desktop: usize, rect: Rect) {
		if rect.w() < 2.0 || rect.h() < 2.0 {
			return;
		}
		let Some(index) = self.wallpaper_for.get(desktop).copied().flatten() else {
			return;
		};
		let Some(wallpaper) = self.wallpapers.get(index) else {
			return;
		};
		wallpaper.draw_mini(c.hdc, c.client(rect));
	}

	fn rebuild_view(&mut self, fade_in: bool, hold_ms: f64) {
		self.thumbs.clear();
		self.hover_thumb = None;

		let view = self.view;
		let mut wins: Vec<&WinInfo> = (
			self
			. all
			. iter()
			. filter(|w| w.desktop.is_none_or(|d| d == view))
			. collect()
		);
		// EnumWindows order is top-most first; thumbnails are registered bottom
		// first so the compositor stacks them the same way the windows are.
		wins.reverse();

		let items: Vec<Item> = (
			wins
			. iter()
			. map(|w| Item {
				size: (w.rect.w(), w.rect.h()),
				anchor: w.rect.center(),
			})
			. collect()
		);
		let solution = layout::solve(&items, self.container, self.gap);
		debug_log(&format!(
			"view={} scale={:.4} container=({:.0},{:.0},{:.0},{:.0}) windows={}",
			view,
			solution.scale,
			self.container.left,
			self.container.top,
			self.container.right,
			self.container.bottom,
			wins.len()
		));
		for (w, r) in wins.iter().zip(solution.rects.iter()) {
			debug_log(&format!(
				"   {} {:.0}x{:.0} at {:.0},{:.0}  (was {:.0},{:.0} {:.0}x{:.0})",
				w.title.chars().take(40).collect::<String>(),
				r.w(),
				r.h(),
				r.left,
				r.top,
				w.rect.left,
				w.rect.top,
				w.rect.w(),
				w.rect.h()
			));
		}

		for (w, packed) in wins.into_iter().zip(solution.rects) {
			let start = self.start_rect_for(w.rect);
			let mut t = Thumb {
				win: w.clone(),
				start,
				target: packed,
				cur: start,
				dwm: None,
				capture: None,
			};
			if w.iconic {
				// DWM does not render a live thumbnail for minimised windows,
				// so use a snapshot instead.
				t.capture = Capture::grab(w.hwnd);
			}
			self.thumbs.push(t);
		}
		self.restack_thumbnails(None, if fade_in { 0 } else { 255 });

		let from: Vec<Rect> = self.thumbs.iter().map(|t| t.start).collect();
		let to: Vec<Rect> = self.thumbs.iter().map(|t| t.target).collect();
		if fade_in {
			// A view switch happens on an overlay that is already open: the
			// strip and taskbar are where they belong, so do not slide them.
			self.strip_dx = 0.0;
			self.taskbar_dy = self.taskbar_height();
			self.sync_mini_offset();
		}
		self.anim = Some(Anim {
			start_at: Instant::now() + Duration::from_millis(hold_ms as u64),
			dur: self.duration_ms / 1000.0,
			from,
			to,
			kind: Kind::Intro,
			chosen: None,
			target: None,
			fade_in,
			slide: !fade_in,
		});
		self.scene_rev = self.scene_rev.wrapping_add(1);
		self.invalidate();
	}

	fn set_view(&mut self, idx: usize) {
		if idx == self.view || idx >= self.desktops.list.len() || self.exit_started() {
			return;
		}
		self.view = idx;
		self.rebuild_view(true, 0.0);
	}

	fn exit_started(&self) -> bool {
		matches!(self.anim.as_ref().map(|a| a.kind), Some(Kind::Exit))
	}

	fn begin_exit(&mut self, chosen: Option<usize>) {
		if self.exit_started() || self.dive.is_some() {
			return;
		}
		let mut chosen = chosen;
		let mut target = None;
		if let Some(i) = chosen {
			if let Some(t) = self.thumbs.get(i) {
				target = Some(Activate {
					hwnd: t.win.hwnd,
					desktop: t.win.desktop,
					iconic: t.win.iconic,
				});
			} else {
				chosen = None;
			}
		}
		if !self.can_animate_exit(target) {
			self.finish_now(target);
			return;
		}
		self.start_exit(chosen, target, 0.85);
	}

	/// The reverse animation only makes sense when the desktop that will be
	/// revealed behind the overlay is the one whose layout is on screen. That is
	/// the case when no desktop switch is needed, or when the switch is instant:
	/// the animation then lands exactly on the real windows and the switch
	/// reveals them without a slide, so the hand-off is seamless. If only the
	/// animated desktop switch is available, dismiss immediately instead - two
	/// transitions in a row would be worse than a single direct one.
	fn can_animate_exit(&mut self, target: Option<Activate>) -> bool {
		let Some(t) = target else {
			return true;
		};
		self.desktops.refresh_current();
		let needs_switch = t.desktop.is_some_and(|d| d != self.desktops.current);
		// Animating thumbnails back to their windows is only honest when those
		// windows really are on the desktop that will be revealed behind the
		// overlay. With an instant switch they are: the animation ends exactly on
		// them and the switch reveals them without any slide. Without the instant
		// switch the shell's animated transition would follow the reversed
		// animation, so dismiss immediately instead of showing two in a row.
		!needs_switch || self.desktops.has_instant_switch()
	}

	/// Dismiss immediately, hide first, then switch/focus. Used when a
	/// different desktop has to be revealed.
	fn finish_now(&mut self, target: Option<Activate>) {
		debug_log("dismiss immediately");
		self.quit = true;
		self.anim = None;
		self.hide_minis();
		self.hover_thumb = None;
		self.hover_mini = None;
		self.hover_card = None;
		self.taskbar = None;
		self.drop_dive_card();
		// Hide before switching so the shell's own desktop transition is the
		// only animation the user sees.
		unsafe {
			ShowWindow(self.hwnd, SW_HIDE);
		}
		self.activate_target(target);
	}

	/// Start the reverse animation. `chosen` is the index of the thumbnail to
	/// keep on top (if any); `target` is the window to focus when it ends.
	fn start_exit(&mut self, chosen: Option<usize>, target: Option<Activate>, factor: f64) {
		self.hover_thumb = None;

		// Put the chosen thumbnail on top for the reverse animation, while the
		// taskbar keeps its real place in the stack.
		self.restack_thumbnails(chosen, 255);

		let from: Vec<Rect> = self.thumbs.iter().map(|t| t.cur).collect();
		let to: Vec<Rect> = self.thumbs.iter().map(|t| t.start).collect();
		self.anim = Some(Anim {
			start_at: Instant::now(),
			dur: (self.duration_ms * factor / 1000.0).max(0.14),
			from,
			to,
			kind: Kind::Exit,
			chosen,
			target,
			fade_in: false,
			slide: true,
		});
		debug_log(&format!(
			"exit towards chosen={chosen:?} target={:?}",
			target.map(|t| t.hwnd)
		));
		self.update_cursor();
		self.invalidate();
	}

	fn complete_exit(&mut self, target: Option<Activate>) {
		debug_log(&format!(
			"complete_exit target={:?}",
			target.map(|t| t.hwnd)
		));
		self.quit = true;

		// Focus before hiding: our process is still the foreground process, so
		// the foreground lock allows the switch.
		self.activate_target(target);
		self.taskbar = None;
		self.drop_dive_card();
		unsafe {
			ShowWindow(self.hwnd, SW_HIDE);
		}
	}

	/// Destroy the dive card's still. It is a full-screen window behind the
	/// overlay, so it has to be gone before the overlay is hidden.
	fn drop_dive_card(&mut self) {
		self.dive_card = None;
		if let Some(h) = self.dive_card_thumb.take() {
			thumbs::unregister(h);
		}
	}

	fn activate_target(&mut self, target: Option<Activate>) {
		let Some(t) = target else {
			return;
		};
		if let Some(d) = t.desktop {
			if d != self.desktops.current {
				self.desktops.switch_to(d);
			}
		}
		unsafe {
			if t.iconic || IsIconic(t.hwnd) != 0 {
				ShowWindowAsync(t.hwnd, SW_RESTORE);
				std::thread::sleep(Duration::from_millis(80));
			}
			if SetForegroundWindow(t.hwnd) == 0 {
				// A synthetic Alt tap clears the foreground lock timeout.
				keybd_event(0x12 /* VK_MENU */, 0, 0, 0);
				keybd_event(0x12, 0, KEYEVENTF_KEYUP, 0);
				if SetForegroundWindow(t.hwnd) == 0 {
					SwitchToThisWindow(t.hwnd, 0);
				}
			}
		}
	}

	/* -------------------------------------------------------------- */
	/* Loop															*/
	/* -------------------------------------------------------------- */

	fn message_loop(ptr: *mut App) -> i32 {
		let mut msg = MSG::default();
		loop {
			if unsafe { (*ptr).quit } {
				return 0;
			}
			let animating = unsafe { (*ptr).anim.is_some() || (*ptr).dive.is_some() };
			if animating {
				loop {
					let more = unsafe { PeekMessageW(&mut msg, 0, 0, 0, PM_REMOVE) };
					if more == 0 {
						break;
					}
					if msg.message == WM_QUIT {
						return msg.wParam as i32;
					}
					if msg.message == WM_PAINT && unsafe { msg.hwnd == (*ptr).hwnd } {
						// The newest frame is painted by UpdateWindow below;
						// painting here too would double the per-frame cost.
						unsafe {
							ValidateRect((*ptr).hwnd, core::ptr::null());
						}
						continue;
					}
					unsafe {
						TranslateMessage(&msg);
						DispatchMessageW(&msg);
					}
				}
				// Messages raised synchronously by the calls inside `tick`
				// (ShowWindow, SetCursor, ...) must not re-enter the app state.
				let quit = {
					let prev = IN_WNDPROC.swap(true, Ordering::Relaxed);
					let q = unsafe {
						(*ptr).tick(Instant::now());
						(*ptr).quit
					};
					IN_WNDPROC.store(prev, Ordering::Relaxed);
					q
				};
				if quit {
					return 0;
				}
				unsafe {
					UpdateWindow((*ptr).hwnd);
					// Push the batched GDI drawing to the window surface before
					// waiting for the next composition.
					GdiFlush();
					DwmFlush();
				}
			} else {
				let r = unsafe { GetMessageW(&mut msg, 0, 0, 0) };
				if r == 0 || r == -1 {
					return 0;
				}
				unsafe {
					TranslateMessage(&msg);
					DispatchMessageW(&msg);
				}
			}
		}
	}

	fn tick(&mut self, now: Instant) {
		if self.dive.is_some() {
			self.tick_dive(now);
			return;
		}
		let anim = match self.anim.take() {
			Some(a) => a,
			None => return,
		};
		let elapsed = now.saturating_duration_since(anim.start_at).as_secs_f64();
		let t = if anim.dur <= 0.0 {
			1.0
		} else {
			(elapsed / anim.dur).clamp(0.0, 1.0)
		};
		let e = ease_in_out(t);
		let fade = if anim.fade_in {
			(t / 0.3).clamp(0.0, 1.0)
		} else {
			1.0
		};

		if anim.slide {
			let travel = self.strip.w() + STRIP_SLIDE_EXTRA;
			match anim.kind {
				Kind::Intro => {
					self.strip_dx = -travel * (1.0 - e);
					self.taskbar_dy = self.taskbar_height() * e;
				}
				Kind::Exit => {
					self.strip_dx = -travel * e;
					self.taskbar_dy = self.taskbar_height() * (1.0 - e);
				}
			}
			self.sync_mini_offset();
			self.apply_taskbar();
		}

		let (ox, oy) = (self.screen.left, self.screen.top);
		for (i, th) in self.thumbs.iter_mut().enumerate() {
			let from = anim.from.get(i).copied().unwrap_or(th.target);
			let to = anim.to.get(i).copied().unwrap_or(th.target);
			th.cur = Rect::lerp(from, to, e);
			// Keep every thumbnail fully opaque while it flies back: a dimmed
			// sibling looks like a rendering glitch next to the real window it
			// is about to land on.
			let opacity = fade;
			if let Some(h) = th.dwm {
				thumbs::apply(
					h,
					th.cur.translate(-ox, -oy),
					(opacity * 255.0).round().clamp(0.0, 255.0) as u8,
				);
			}
		}

		if t >= 1.0 {
			if anim.kind == Kind::Exit {
				self.complete_exit(anim.target);
				return;
			}
			self.strip_dx = 0.0;
			self.taskbar_dy = self.taskbar_height();
			self.sync_mini_offset();
			self.apply_taskbar();
		} else {
			self.anim = Some(anim);
		}
		self.invalidate();
	}

	fn tick_dive(&mut self, now: Instant) {
		let Some(mut dive) = self.dive.take() else {
			return;
		};
		let elapsed = now.saturating_duration_since(dive.start_at).as_secs_f64();
		let t = if dive.dur <= 0.0 {
			1.0
		} else {
			(elapsed / dive.dur).clamp(0.0, 1.0)
		};
		let e = ease_in_out(t);
		dive.card = Rect::lerp(dive.card_from, dive.card_to, e);

		let mut cur = Vec::with_capacity(dive.from.len());
		for i in 0..dive.from.len() {
			cur.push(Rect::lerp(dive.from[i], dive.to[i], e));
		}
		dive.cur = cur;

		if let Some(h) = dive.card_thumb {
			thumbs::apply(h, self.to_client(dive.card), 255);
		}
		for (i, handle) in dive.flight.iter().enumerate() {
			if let (Some(h), Some(rect)) = (handle, dive.cur.get(i)) {
				thumbs::apply(*h, self.to_client(*rect), 255);
			}
		}

		if t >= 1.0 {
			self.finish_dive(dive);
			return;
		}
		self.dive = Some(dive);
		self.invalidate();
	}

	fn finish_dive(&mut self, dive: Dive) {
		debug_log("dive complete");
		self.quit = true;
		// The instant switch cloaks the overlay exactly when the thumbnails sit
		// on their real windows, so the desktop appears already in place.
		self.activate_target(Some(dive.target));
		// Dropping the dive unregisters the flight and card thumbnails.
		self.dive = None;
		self.taskbar = None;
		self.drop_dive_card();
		unsafe {
			ShowWindow(self.hwnd, SW_HIDE);
		}
	}

	fn scene_key(&self, width: i32, height: i32) -> SceneKey {
		SceneKey {
			width,
			height,
			view: self.view,
			current: self.desktops.current,
			exiting: self.exit_started(),
			rev: self.scene_rev,
		}
	}

	/// Return the cached static layer, painting it first if anything it depends
	/// on changed.
	fn ensure_scene(&mut self, width: i32, height: i32) -> HDC {
		let key = self.scene_key(width, height);
		if let Some(scene) = &self.scene {
			if scene.key == key {
				return scene.dc;
			}
		}
		self.scene = None;

		unsafe {
			let screen = GetDC(0);
			if screen == 0 {
				return 0;
			}
			let dc = CreateCompatibleDC(screen);
			let bitmap = CreateCompatibleBitmap(screen, width.max(1), height.max(1));
			ReleaseDC(0, screen);
			if dc == 0 || bitmap == 0 {
				if dc != 0 {
					DeleteDC(dc);
				}
				if bitmap != 0 {
					DeleteObject(bitmap);
				}
				return 0;
			}
			SelectObject(dc, bitmap);
			self.scene = Some(Scene { dc, bitmap, key });
		}

		let scene_dc = self.scene.as_ref().map(|s| s.dc).unwrap_or(0);
		if scene_dc == 0 {
			return 0;
		}
		let c = Canvas {
			hdc: scene_dc,
			dpi: self.dpi,
			origin: (self.screen.left, self.screen.top),
		};
		self.paint_scene_background(&c);
		scene_dc
	}

	/// Background, wallpaper and header - everything that stays still while
	/// thumbnails move. The strip is cached on its own so it can slide.
	fn paint_scene_background(&self, c: &Canvas) {
		if !self.has_wallpaper(self.view) {
			c.fill(self.screen, THEME.bg);
		}
		self.draw_wallpaper(c, self.view, self.screen);
		if !self.exit_started() {
			self.paint_header(c);
			if self.thumbs.is_empty() {
				self.paint_empty(c);
			}
		}
	}

	/// Strip content, painted once into a strip sized bitmap.
	fn ensure_strip(&mut self) -> HDC {
		let width = self.strip.w().round().max(1.0) as i32;
		let height = self.screen.h().round().max(1.0) as i32;
		let key = StripKey {
			width,
			height,
			view: self.view,
			current: self.desktops.current,
			hover_mini: self.hover_mini,
			hover_card: self.hover_card,
			rev: self.scene_rev,
		};
		if let Some(layer) = &self.strip_layer {
			if layer.key == key {
				return layer.dc;
			}
		}
		self.strip_layer = None;

		unsafe {
			let screen = GetDC(0);
			if screen == 0 {
				return 0;
			}
			let dc = CreateCompatibleDC(screen);
			let bitmap = CreateCompatibleBitmap(screen, width, height);
			ReleaseDC(0, screen);
			if dc == 0 || bitmap == 0 {
				if dc != 0 {
					DeleteDC(dc);
				}
				if bitmap != 0 {
					DeleteObject(bitmap);
				}
				return 0;
			}
			SelectObject(dc, bitmap);
			self.strip_layer = Some(StripLayer { dc, bitmap, key });
		}

		let dc = self.strip_layer.as_ref().map(|l| l.dc).unwrap_or(0);
		if dc == 0 {
			return 0;
		}
		let c = Canvas {
			hdc: dc,
			dpi: self.dpi,
			// Strip local coordinates: screen x = strip.left + local x.
			origin: (self.strip.left, self.screen.top),
		};
		self.paint_strip(&c);
		dc
	}

	fn taskbar_height(&self) -> f64 {
		self.taskbar.as_ref().map(|t| t.rect.h()).unwrap_or(0.0)
	}

	/// Register the window thumbnails and the taskbar bottom first, in the real
	/// z-order, with the taskbar where the real bar sits. `front` is a thumbnail
	/// raised above the rest (the window picked in the reverse animation);
	/// `opacity` is the initial DWM thumbnail opacity.
	fn restack_thumbnails(&mut self, front: Option<usize>, opacity: u8) {
		for t in self.thumbs.iter_mut() {
			if let Some(h) = t.dwm.take() {
				thumbs::unregister(h);
			}
		}
		if let Some(tb) = &mut self.taskbar {
			if let Some(h) = tb.thumb.take() {
				thumbs::unregister(h);
			}
		}

		let taskbar_at = self.taskbar.as_ref().map(|_| {
			self.thumbs
				. iter()
				.enumerate()
				.filter(|(i, t)| Some(*i) != front && !self.taskbar_above.contains(&t.win.hwnd))
				.count()
		});

		let mut sequence: Vec<Option<usize>> = Vec::with_capacity(self.thumbs.len() + 1);
		for i in 0..self.thumbs.len() {
			if Some(i) == front {
				continue;
			}
			if Some(sequence.len()) == taskbar_at {
				sequence.push(None);
			}
			sequence.push(Some(i));
		}
		if taskbar_at.is_some() && !sequence.iter().any(|item| item.is_none()) {
			sequence.push(None);
		}
		if let Some(i) = front {
			sequence.push(Some(i));
		}

		for item in sequence {
			match item {
				None => self.register_taskbar_thumb(),
				Some(i) => {
					let client = self.to_client(self.thumbs[i].cur);
					let t = &mut self.thumbs[i];
					if t.capture.is_none() {
						t.dwm = thumbs::register(self.hwnd, t.win.hwnd);
						if t.dwm.is_none() {
							t.capture = Capture::grab(t.win.hwnd);
						}
					}
					if let Some(h) = t.dwm {
						thumbs::apply(h, client, opacity);
					}
				}
			}
		}

		if self.taskbar.is_some() {
			debug_log(&format!(
				"thumbnails: {} windows, taskbar inserted at {}/{} ({} windows above it)",
				self.thumbs.len(),
				taskbar_at.unwrap_or(usize::MAX).min(self.thumbs.len()),
				self.thumbs.len(),
				self.taskbar_above.len()
			));
		}
	}

	/// (Re)register the taskbar thumbnail at the current slide offset.
	fn register_taskbar_thumb(&mut self) {
		let Some(tb) = &self.taskbar else {
			return;
		};
		let old = tb.thumb;
		let hwnd = tb.hwnd;
		let rect = self.to_client(tb.rect.translate(0.0, self.taskbar_dy));
		if let Some(h) = old {
			thumbs::unregister(h);
		}
		let thumb = thumbs::register(self.hwnd, hwnd);
		if let Some(h) = thumb {
			thumbs::apply(h, rect, 255);
		} else {
			debug_log("could not register the taskbar thumbnail");
		}
		if let Some(tb) = &mut self.taskbar {
			tb.thumb = thumb;
		}
	}

	/// Move the taskbar thumbnail with the animation.
	fn apply_taskbar(&self) {
		let Some(tb) = &self.taskbar else {
			return;
		};
		let Some(h) = tb.thumb else {
			return;
		};
		thumbs::apply(
			h,
			self.to_client(tb.rect.translate(0.0, self.taskbar_dy)),
			255,
		);
	}

	/// Keep the miniature thumbnails glued to the sliding strip.
	fn sync_mini_offset(&mut self) {
		let dx = self.strip_dx.round();
		if dx != self.mini_dx {
			self.mini_dx = dx;
			self.apply_mini_thumbs();
		}
	}

	fn ensure_backbuffer(&mut self, width: i32, height: i32) -> HDC {
		if let Some(backbuffer) = &self.backbuffer {
			if backbuffer.width == width && backbuffer.height == height {
				return backbuffer.dc;
			}
		}
		self.backbuffer = None;

		unsafe {
			let screen = GetDC(0);
			if screen == 0 {
				return 0;
			}
			let dc = CreateCompatibleDC(screen);
			let bitmap = CreateCompatibleBitmap(screen, width.max(1), height.max(1));
			ReleaseDC(0, screen);
			if dc == 0 || bitmap == 0 {
				if dc != 0 {
					DeleteDC(dc);
				}
				if bitmap != 0 {
					DeleteObject(bitmap);
				}
				return 0;
			}
			SelectObject(dc, bitmap);
			self.backbuffer = Some(BackBuffer {
				dc,
				bitmap,
				width,
				height,
			});
			self.backbuffer.as_ref().map(|b| b.dc).unwrap_or(0)
		}
	}

	fn invalidate(&self) {
		unsafe {
			InvalidateRect(self.hwnd, core::ptr::null(), 0);
		}
	}

	/* -------------------------------------------------------------- */
	/* Input														   */
	/* -------------------------------------------------------------- */

	fn mouse_pos(&self, lparam: LPARAM) -> (f64, f64) {
		let x = (lparam & 0xffff) as u16 as i16 as f64;
		let y = ((lparam >> 16) & 0xffff) as u16 as i16 as f64;
		(x + self.screen.left, y + self.screen.top)
	}

	fn label_rect(&self, t: &Thumb) -> Option<Rect> {
		let s = self.dpi / 96.0;
		if t.cur.w() < 70.0 * s {
			return None;
		}
		let top = t.cur.bottom + 4.0 * s;
		let h = 18.0 * s;
		if top + h > self.screen.bottom {
			return None;
		}
		Some(Rect::new(t.cur.left, top, t.cur.right, top + h))
	}

	fn hit_thumb(&self, x: f64, y: f64) -> Option<usize> {
		for (i, t) in self.thumbs.iter().enumerate().rev() {
			if t.cur.inflate(2.0).contains(x, y) {
				return Some(i);
			}
			if let Some(lr) = self.label_rect(t) {
				if lr.inflate(2.0).contains(x, y) {
					return Some(i);
				}
			}
		}
		None
	}

	fn update_cursor(&self) {
		let hand =
			self.hover_thumb.is_some() || self.hover_mini.is_some() || self.hover_card.is_some();
		let id = if hand { IDC_HAND } else { IDC_ARROW };
		unsafe {
			SetCursor(LoadCursorW(0, make_int_resource(id)));
		}
	}

	fn on_mouse_move(&mut self, lparam: LPARAM) {
		if self.dive.is_some() {
			return;
		}
		let (x, y) = self.mouse_pos(lparam);

		let mini = self.hit_mini(x, y);
		let (hover_mini, hover_card) = match mini {
			Some((d, Some(t))) => (Some((d, t)), None),
			Some((d, None)) => (None, Some(d)),
			None => (None, None),
		};
		let hover_thumb = if mini.is_none() {
			self.hit_thumb(x, y)
		} else {
			None
		};

		if (
			hover_thumb != self.hover_thumb
			|| hover_mini != self.hover_mini
			|| hover_card != self.hover_card
		) {
			self.hover_thumb = hover_thumb;
			self.hover_mini = hover_mini;
			self.hover_card = hover_card;
			self.apply_mini_thumbs();
			self.update_cursor();
			self.invalidate();
		}
	}

	fn on_lbutton_down(&mut self, lparam: LPARAM) {
		if self.exit_started() || self.dive.is_some() {
			return;
		}
		let (x, y) = self.mouse_pos(lparam);
		debug_log(&format!(
			"click at {x:.0},{y:.0} mini={:?} view={}",
			self.hit_mini(x, y),
			self.view
		));

		// A window inside a desktop miniature: zoom into that desktop and then
		// jump straight to the window. Falls back to the ordinary activation when
		// no desktop switch (or no instant switch) is involved.
		if let Some((d, Some(t))) = self.hit_mini(x, y) {
			if let Some(win) = self.minis.get(d).and_then(|m| m.thumbs.get(t)) {
				let win = win.win.clone();
				if self.begin_dive(d, &win) {
					return;
				}
				self.activate_window(&win);
			}
			return;
		}
		// The card or its label: preview that desktop.
		if let Some((d, None)) = self.hit_mini(x, y) {
			self.set_view(d);
			return;
		}
		if let Some(i) = self.hit_thumb(x, y) {
			self.begin_exit(Some(i));
		} else if self.strip.contains(x, y) {
			// Clicks on empty strip space do nothing.
		} else {
			self.begin_exit(None);
		}
	}

	fn on_wheel(&mut self, wparam: WPARAM) {
		if self.exit_started() || self.dive.is_some() || self.desktops.list.len() < 2 {
			return;
		}
		let delta = ((wparam >> 16) & 0xffff) as u16 as i16 as i32;
		let step: isize = if delta > 0 { -1 } else { 1 };
		let target = self.view as isize + step;
		if target >= 0 && (target as usize) < self.desktops.list.len() {
			self.set_view(target as usize);
		}
	}

	fn on_key(&mut self, vk: WPARAM) {
		if self.exit_started() || self.dive.is_some() {
			return;
		}
		match vk {
			VK_ESCAPE => self.begin_exit(None),
			VK_LEFT => self.set_view(self.view.saturating_sub(1)),
			VK_RIGHT => {
				let next = (self.view + 1).min(self.desktops.list.len().saturating_sub(1));
				self.set_view(next);
			}
			_ => {}
		}
	}

	/* -------------------------------------------------------------- */
	/* Painting														*/
	/* -------------------------------------------------------------- */

	fn on_paint(&mut self) {
		if !self.logged_first_paint {
			self.logged_first_paint = true;
			debug_log(&format!(
				"first paint (wallpaper={})",
				self.wallpaper_for
				. get(self.view)
				. copied()
				. flatten()
				. is_some()
			));
		}
		let mut ps = PAINTSTRUCT::default();
		let hdc = unsafe { BeginPaint(self.hwnd, &mut ps) };
		if hdc == 0 {
			return;
		}

		let mut client = RECT::default();
		unsafe {
			GetClientRect(self.hwnd, &mut client);
		}
		let width = client.width();
		let height = client.height();
		let backbuffer = self.ensure_backbuffer(width, height);
		let target = if backbuffer != 0 { backbuffer } else { hdc };

		let c = Canvas {
			hdc: target,
			dpi: self.dpi,
			origin: (self.screen.left, self.screen.top),
		};
		{
			// The background, wallpaper and strip only change with the view or
			// the hover state; blit the cached copy and paint just the moving
			// thumbnails.
			let scene = self.ensure_scene(width, height);
			if scene != 0 {
				unsafe {
					BitBlt(target, 0, 0, width, height, scene, 0, 0, SRCCOPY);
				}
			} else {
				self.paint_scene_background(&c);
			}

			let (ox, oy) = (self.screen.left, self.screen.top);
			let strip_dc = self.ensure_strip();
			if strip_dc != 0 {
				let dx = self.strip_dx.round() as i32;
				let w = self.strip.w().round() as i32;
				let h = self.strip.h().round() as i32;
				unsafe {
					BitBlt(
						target,
						(self.strip.left - ox).round() as i32 + dx,
						(self.strip.top - oy).round() as i32,
						w,
						h,
						strip_dc,
						0,
						0,
						SRCCOPY,
					);
				}
			}

			let front = self.anim.as_ref().and_then(|a| a.chosen);
			for i in 0..self.thumbs.len() {
				if Some(i) != front {
					self.paint_thumb(&c, i);
				}
			}
			if let Some(i) = front {
				if i < self.thumbs.len() {
					self.paint_thumb(&c, i);
				}
			}
		}

		// Snapshot (minimised) windows have no live thumbnail, so their dive
		// copies are drawn here at the interpolated rectangles.
		if let Some(dive) = &self.dive {
			if let Some(mini) = self.minis.get(dive.desktop) {
				for (i, thumb) in mini.thumbs.iter().enumerate() {
					let Some(rect) = dive.cur.get(i).copied() else {
						continue;
					};
					if let Some(capture) = &thumb.capture {
						capture.draw(c.hdc, c.client(rect));
					}
				}
			}
		}

		if backbuffer != 0 {
			unsafe {
				BitBlt(hdc, 0, 0, width, height, backbuffer, 0, 0, SRCCOPY);
			}
		}

		unsafe {
			EndPaint(self.hwnd, &ps);
		}
	}

	fn paint_strip(&self, c: &Canvas) {
		let s = self.dpi / 96.0;
		c.fill(self.strip, THEME.strip);
		c.fill(
			Rect::new(
				self.strip.right - 1.0,
				self.strip.top,
				self.strip.right,
				self.strip.bottom,
			),
			THEME.line,
		);
		c.text(
			self.fonts.header,
			Rect::new(
				self.strip.left + 20.0 * s,
				self.screen.top + 22.0 * s,
				self.strip.right - 20.0 * s,
				self.screen.top + 42.0 * s,
			),
			"DESKTOPS",
			THEME.faint,
			DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
		);

		for (di, m) in self.minis.iter().enumerate() {
			let selected = m.desktop == self.view;
			let hovered = self.hover_card == Some(di);
			let count = self.win_count(m.desktop);

			// Label: number badge, name, window count / current marker.
			let badge = Rect::from_xywh(
				m.label.left,
				m.label.top + (m.label.h() - 16.0 * s) * 0.5,
				16.0 * s,
				16.0 * s,
			);
			c.fill_round(
				badge,
				4.0 * s,
				if selected {
					THEME.accent
				} else if hovered {
					THEME.badge
				} else {
					THEME.row_hover
				},
			);
			c.text(
				self.fonts.small,
				badge,
				&format!("{}", di + 1),
				if selected { THEME.bg } else { THEME.dim },
				DT_CENTER | DT_VCENTER | DT_SINGLELINE,
			);

			let name_x = badge.right + 7.0 * s;
			let right = m.label.right;
			let tag = if m.desktop == self.desktops.current {
				format!("{} · current", plural(count))
			} else {
				plural(count)
			};
			c.text(
				self.fonts.small,
				Rect::new(name_x, m.label.top, right - 86.0 * s, m.label.bottom),
				&self.desktops.list[m.desktop].name,
				if selected || hovered {
					THEME.text
				} else {
					THEME.dim
				},
				DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
			);
			c.text(
				self.fonts.small,
				Rect::new(right - 100.0 * s, m.label.top, right, m.label.bottom),
				&tag,
				THEME.faint,
				DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
			);

			// The miniature itself: a scaled copy of the desktop's layout.
			c.fill_round(m.card, 5.0 * s, THEME.bg);
			self.draw_wallpaper_mini(c, m.desktop, m.card.inset(1.0 * s));
			for (ti, t) in m.thumbs.iter().enumerate() {
				if let Some(cap) = &t.capture {
					cap.draw(c.hdc, c.client(t.rect));
				} else if t.dwm.is_none() {
					c.fill(t.rect, THEME.card);
					let side = (t.rect.w().min(t.rect.h()) * 0.6).min(18.0 * s);
					if t.win.icon != 0 && side >= 10.0 * s {
						c.icon(
							t.win.icon,
							Rect::from_xywh(
								t.rect.center().0 - side * 0.5,
								t.rect.center().1 - side * 0.5,
								side,
								side,
							),
						);
					}
				}
				if self.hover_mini == Some((di, ti)) {
					c.stroke_round(t.rect.inflate(1.5 * s), 2.0 * s, 1.5, THEME.accent);
				}
			}
			if m.thumbs.is_empty() {
				c.text_shadow(
					self.fonts.small,
					Rect::new(
						m.card.left,
						m.card.center().1 - 8.0 * s,
						m.card.right,
						m.card.center().1 + 10.0 * s,
					),
					"No windows",
					THEME.faint,
					DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
				);
			}
			let border = if selected {
				THEME.accent
			} else if hovered {
				THEME.dim
			} else {
				THEME.border
			};
			c.stroke_round(
				m.card.inflate(1.5 * s),
				5.0 * s,
				if selected { 2.0 } else { 1.0 },
				border,
			);
		}

		let mut y = self.screen.bottom - 98.0 * s;
		c.hline(
			self.strip.left + 20.0 * s,
			self.strip.right - 20.0 * s,
			y - 14.0 * s,
			THEME.line,
		);
		for line in [
			"Scroll or \u{2190} \u{2192}  switch desktop",
			"Click a window to jump to it",
			"Esc  close",
		] {
			c.text(
				self.fonts.small,
				Rect::new(
					self.strip.left + 20.0 * s,
					y,
					self.strip.right - 20.0 * s,
					y + 18.0 * s,
				),
				line,
				THEME.faint,
				DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
			);
			y += 18.0 * s;
		}
	}
	fn paint_header(&self, c: &Canvas) {
		let s = self.dpi / 96.0;
		let top = self.screen.top + 20.0 * s;
		let h = 28.0 * s;
		let left = self.container.left;
		let right = self.container.right;

		c.fill_round(
			Rect::from_xywh(left, top + h * 0.5 - 3.5 * s, 7.0 * s, 7.0 * s),
			4.0 * s,
			THEME.accent,
		);
		c.text_shadow(
			self.fonts.name,
			Rect::new(left + 16.0 * s, top, right, top + h),
			&self.desktops.list[self.view].name,
			THEME.text,
			DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
		);
		let count = self.win_count(self.view);
		c.text_shadow(
			self.fonts.small,
			Rect::new(left, top, right, top + h),
			&plural(count),
			THEME.faint,
			DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
		);
	}

	fn paint_empty(&self, c: &Canvas) {
		let s = self.dpi / 96.0;
		let cy = self.container.center().1;
		c.text_shadow(
			self.fonts.name,
			Rect::new(self.container.left, cy - 30.0 * s, self.container.right, cy),
			"No windows on this desktop",
			THEME.dim,
			DT_CENTER | DT_VCENTER | DT_SINGLELINE,
		);
		c.text_shadow(
			self.fonts.small,
			Rect::new(self.container.left, cy, self.container.right, cy + 24.0 * s),
			"Scroll to another desktop, or press Esc to close",
			THEME.faint,
			DT_CENTER | DT_VCENTER | DT_SINGLELINE,
		);
	}

	fn paint_thumb(&self, c: &Canvas, i: usize) {
		let t = &self.thumbs[i];
		if let Some(cap) = &t.capture {
			cap.draw(c.hdc, c.client(t.cur));
		} else if t.dwm.is_none() {
			self.paint_placeholder(c, t);
		}

		let s = self.dpi / 96.0;
		let chosen = self.anim.as_ref().and_then(|a| a.chosen);
		let hot = self.hover_thumb == Some(i) || chosen == Some(i);
		if hot {
			c.stroke_round(t.cur.inflate(2.5 * s), 9.0 * s, 2.0, THEME.accent);
		} else if t.cur.w() > 8.0 * s {
			c.stroke_round(t.cur.inflate(1.5 * s), 9.0 * s, 1.0, THEME.border);
		}

		if !self.exit_started() {
			if let Some(lr) = self.label_rect(t) {
				let mut x = lr.left + 1.0 * s;
				let icon_size = 15.0 * s;
				if t.win.icon != 0 && lr.w() > 90.0 * s {
					c.icon(
						t.win.icon,
						Rect::from_xywh(
							x,
							lr.top + (lr.h() - icon_size) * 0.5,
							icon_size,
							icon_size,
						),
					);
					x += icon_size + 6.0 * s;
				}
				c.text_shadow(
					self.fonts.small,
					Rect::new(x, lr.top, lr.right, lr.bottom),
					&t.win.title,
					if hot { THEME.text } else { THEME.dim },
					DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
				);
			}
		}
	}

	fn paint_placeholder(&self, c: &Canvas, t: &Thumb) {
		let s = self.dpi / 96.0;
		c.fill_round(t.cur, 8.0 * s, THEME.card);
		let size = (t.cur.w().min(t.cur.h()) * 0.35).clamp(16.0, 64.0 * s);
		if t.win.icon != 0 {
			c.icon(
				t.win.icon,
				Rect::from_xywh(
					t.cur.center().0 - size * 0.5,
					t.cur.center().1 - size * 0.5,
					size,
					size,
				),
			);
		}
		if t.cur.w() > 120.0 * s && t.cur.h() > 70.0 * s {
			c.text(
				self.fonts.small,
				Rect::new(
					t.cur.left + 8.0 * s,
					t.cur.center().1 + size * 0.6,
					t.cur.right - 8.0 * s,
					t.cur.center().1 + size * 0.6 + 18.0 * s,
				),
				if t.win.iconic {
					"Minimised window"
				} else {
					"Preview unavailable"
				},
				THEME.faint,
				DT_CENTER | DT_VCENTER | DT_SINGLELINE,
			);
		}
	}
}

/// Capture the taskbar of `screen` into a helper window that the overlay can
/// thumbnail, so the bar keeps its real place in the stacking order.
fn capture_taskbar(screen: Rect) -> Option<Taskbar> {
	struct Search {
		screen: Rect,
		best: Option<(HWND, Rect)>,
		area: f64,
	}

	unsafe extern "system" fn visit(hwnd: HWND, lp: LPARAM) -> BOOL {
		let search = &mut *(lp as *mut Search);
		let mut class = [0u16; 64];
		let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
		if len <= 0 {
			return 1;
		}
		let name = String::from_utf16_lossy(&class[..len as usize]);
		if name != "Shell_TrayWnd" && name != "Shell_SecondaryTrayWnd" {
			return 1;
		}
		if IsWindowVisible(hwnd) == 0 {
			return 1;
		}
		let mut r = RECT::default();
		if GetWindowRect(hwnd, &mut r) == 0 {
			return 1;
		}
		let rect = Rect::new(
			r.left as f64,
			r.top as f64,
			r.right as f64,
			r.bottom as f64,
		);
		let visible = rect.intersection(&search.screen);
		let area = visible.area();
		if area > search.area {
			search.area = area;
			search.best = Some((hwnd, visible));
		}
		1
	}

	let mut search = Search {
		screen,
		best: None,
		area: 0.0,
	};
	unsafe {
		EnumWindows(visit, &mut search as *mut Search as LPARAM);
	}
	let (source, rect) = search.best?;
	// An auto-hidden taskbar is only a sliver on screen; there is nothing to show.
	if rect.w() < 8.0 || rect.h() < 8.0 {
		return None;
	}
	let (width, height) = (rect.w().round() as i32, rect.h().round() as i32);

	unsafe {
		let screen_dc = GetDC(0);
		if screen_dc == 0 {
			return None;
		}
		let dc = CreateCompatibleDC(screen_dc);
		let bitmap = CreateCompatibleBitmap(screen_dc, width, height);
		if dc == 0 || bitmap == 0 {
			if dc != 0 {
				DeleteDC(dc);
			}
			if bitmap != 0 {
				DeleteObject(bitmap);
			}
			ReleaseDC(0, screen_dc);
			return None;
		}
		SelectObject(dc, bitmap);
		BitBlt(
			dc,
			0,
			0,
			width,
			height,
			screen_dc,
			rect.left.round() as i32,
			rect.top.round() as i32,
			SRCCOPY,
		);
		ReleaseDC(0, screen_dc);

		let instance = GetModuleHandleW(core::ptr::null());
		let class = wide("TaskView2Taskbar");
		let wc = WNDCLASSEXW {
			lpfnWndProc: Some(taskbar_proc),
			hInstance: instance,
			lpszClassName: class.as_ptr(),
			..Default::default()
		};
		if RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
			DeleteDC(dc);
			DeleteObject(bitmap);
			return None;
		}
		let mut gfx = Box::new(TaskbarGfx { dc, bitmap });
		let hwnd = CreateWindowExW(
			WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
			class.as_ptr(),
			core::ptr::null(),
			WS_POPUP,
			rect.left.round() as i32,
			rect.top.round() as i32,
			width,
			height,
			0,
			0,
			instance,
			core::ptr::null_mut(),
		);
		if hwnd == 0 {
			return None;
		}
		SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *gfx as *mut TaskbarGfx as isize);
		// Showing it is invisible: it paints exactly the pixels of the bar it
		// covers, and the overlay hides it immediately afterwards.
		ShowWindow(hwnd, SW_SHOWNOACTIVATE);
		UpdateWindow(hwnd);
		Some(Taskbar {
			source,
			hwnd,
			rect,
			thumb: None,
			_gfx: gfx,
		})
	}
}

/// Paints the captured taskbar still; used as a DWM thumbnail source.
unsafe extern "system" fn taskbar_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
	match msg {
		WM_ERASEBKGND => 1,
		WM_PAINT => {
			let mut ps = PAINTSTRUCT::default();
			let hdc = BeginPaint(hwnd, &mut ps);
			let gfx = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const TaskbarGfx;
			if hdc != 0 && !gfx.is_null() {
				let mut client = RECT::default();
				GetClientRect(hwnd, &mut client);
				BitBlt(
					hdc,
					0,
					0,
					client.width(),
					client.height(),
					(*gfx).dc,
					0,
					0,
					SRCCOPY,
				);
			}
			EndPaint(hwnd, &ps);
			0
		}
		_ => DefWindowProcW(hwnd, msg, wp, lp),
	}
}


/// Top-level windows in z-order, top-most first.
fn z_order() -> Vec<HWND> {
	unsafe extern "system" fn collect(hwnd: HWND, lp: LPARAM) -> BOOL {
		let list = &mut *(lp as *mut Vec<HWND>);
		list.push(hwnd);
		1
	}
	let mut list: Vec<HWND> = Vec::new();
	unsafe {
		EnumWindows(collect, &mut list as *mut Vec<HWND> as LPARAM);
	}
	list
}

fn plural(n: usize) -> String {
	if n == 1 {
		"1 window".to_string()
	} else {
		format!("{n} windows")
	}
}

/// Best effort foreground activation. Windows refuses `SetForegroundWindow`
/// from a background process, so attach to the current foreground thread and
/// (if still needed) tap Alt, which is the documented reset for the foreground
/// lock timeout.
unsafe fn force_foreground(hwnd: HWND) {
	if SetForegroundWindow(hwnd) != 0 && GetForegroundWindow() == hwnd {
		SetFocus(hwnd);
		return;
	}
	let fg = GetForegroundWindow();
	let mut fg_pid = 0u32;
	let fg_thread = if fg != 0 {
		GetWindowThreadProcessId(fg, &mut fg_pid)
	} else {
		0
	};
	let me = GetCurrentThreadId();
	let attached = fg_thread != 0 && fg_thread != me && AttachThreadInput(me, fg_thread, 1) != 0;
	BringWindowToTop(hwnd);
	SetForegroundWindow(hwnd);
	SetFocus(hwnd);
	if attached {
		AttachThreadInput(me, fg_thread, 0);
	}
	if GetForegroundWindow() != hwnd {
		keybd_event(0x12 /* VK_MENU */, 0, 0, 0);
		keybd_event(0x12, 0, KEYEVENTF_KEYUP, 0);
		SetForegroundWindow(hwnd);
		SetFocus(hwnd);
	}
	if GetForegroundWindow() != hwnd {
		SwitchToThisWindow(hwnd, 0);
		SetFocus(hwnd);
	}
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
	if IN_WNDPROC.swap(true, Ordering::Relaxed) {
		return DefWindowProcW(hwnd, msg, wp, lp);
	}
	let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
	let result = if ptr.is_null() {
		DefWindowProcW(hwnd, msg, wp, lp)
	} else {
		let app = &mut *ptr;
		match msg {
			WM_PAINT => {
				app.on_paint();
				0
			}
			WM_ERASEBKGND => 1,
			WM_MOUSEMOVE => {
				app.on_mouse_move(lp);
				0
			}
			WM_LBUTTONDOWN => {
				app.on_lbutton_down(lp);
				0
			}
			WM_RBUTTONDOWN => {
				app.begin_exit(None);
				0
			}
			WM_MOUSEWHEEL => {
				app.on_wheel(wp);
				0
			}
			WM_KEYDOWN | WM_SYSKEYDOWN => {
				app.on_key(wp);
				0
			}
			WM_SETCURSOR => {
				app.update_cursor();
				1
			}
			WM_CLOSE => {
				app.begin_exit(None);
				0
			}
			WM_DESTROY => {
				PostQuitMessage(0);
				0
			}
			WM_NCDESTROY => {
				SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
				DefWindowProcW(hwnd, msg, wp, lp)
			}
			_ => DefWindowProcW(hwnd, msg, wp, lp),
		}
	};
	IN_WNDPROC.store(false, Ordering::Relaxed);
	result
}
