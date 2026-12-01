//! Enumeration of "real" top level windows.

use crate::desktops::Desktops;
use crate::ffi::*;
use crate::util::{from_wide, Rect};
use core::ffi::c_void;

#[derive(Clone)]
pub struct WinInfo {
	pub hwnd: HWND,
	pub rect: Rect,
	pub title: String,
	pub class: String,
	pub iconic: bool,
	pub cloaked: bool,
	/// Index into the desktop list, `None` for windows pinned to every desktop.
	pub desktop: Option<usize>,
	pub on_current: bool,
	pub icon: HICON,
}

pub struct Skipped {
	pub class: String,
	pub title: String,
	pub pid: u32,
	pub reason: &'static str,
}

pub struct Scan {
	pub windows: Vec<WinInfo>,
	pub skipped: Vec<Skipped>,
}

/// Classes that are shell plumbing, not user windows.
const BLACKLIST: &[&str] = &[
	"Progman",
	"WorkerW",
	"Shell_TrayWnd",
	"Shell_SecondaryTrayWnd",
	"Shell_InputSwitchTopLevelWindow",
	"MultitaskingViewFrame",
	"XamlExplorerHostIslandWindow",
	"TaskListThumbnailWnd",
	"TaskListOverlayWnd",
	"ForegroundStaging",
	"Windows.UI.Core.CoreWindow",
	"Windows.Internal.Shell.TabProxyWindow",
	"Windows.Internal.Shell.ShellHostWindow",
	"ApplicationManager_DesktopShellWindow",
	"TopLevelWindowForOverflowXamlIsland",
	"SysShadow",
	"tooltips_class32",
	"IME",
	"MSCTFIME UI",
	"MSCTFInputHost",
	"TextInputHost",
	"EdgeUiInputTopWndClass",
	"NarratorHelperWindow",
	"MediaContextNotificationWindow",
	"DummyDWMListenerWindow",
	"desktopWindowsProxyWindow",
	"Windows.Internal.Shell.DesktopWindowManagerProxy",
	"SearchHost",
	"Windows.UI.Composition.DesktopWindowContentBridge",
];

struct Ctx<'a> {
	me: u32,
	exclude: HWND,
	desktops: &'a Desktops,
	windows: Vec<WinInfo>,
	skipped: Vec<Skipped>,
}

pub fn scan(desktops: &Desktops, exclude_pid: u32, exclude_hwnd: HWND) -> Scan {
	let mut ctx = Ctx {
		me: exclude_pid,
		exclude: exclude_hwnd,
		desktops,
		windows: Vec::new(),
		skipped: Vec::new(),
	};
	unsafe {
		EnumWindows(enum_proc, &mut ctx as *mut Ctx as LPARAM);
	}
	Scan {
		windows: ctx.windows,
		skipped: ctx.skipped,
	}
}

unsafe fn window_title(hwnd: HWND) -> String {
	let mut buf = [0u16; 1024];
	let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
	if n <= 0 {
		String::new()
	} else {
		from_wide(&buf[..n as usize])
	}
}

unsafe fn window_class(hwnd: HWND) -> String {
	let mut buf = [0u16; 256];
	let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
	if n <= 0 {
		String::new()
	} else {
		from_wide(&buf[..n as usize])
	}
}

unsafe fn extended_bounds(hwnd: HWND) -> Option<Rect> {
	let mut r = RECT::default();
	let hr = DwmGetWindowAttribute(
		hwnd,
		DWMWA_EXTENDED_FRAME_BOUNDS,
		&mut r as *mut RECT as *mut c_void,
		core::mem::size_of::<RECT>() as u32,
	);
	if hr == S_OK && r.width() > 0 && r.height() > 0 {
		return Some(Rect::new(
			r.left as f64,
			r.top as f64,
			r.right as f64,
			r.bottom as f64,
		));
	}
	if GetWindowRect(hwnd, &mut r) != 0 && r.width() > 0 && r.height() > 0 {
		return Some(Rect::new(
			r.left as f64,
			r.top as f64,
			r.right as f64,
			r.bottom as f64,
		));
	}
	None
}

/// Origin of the "workspace" coordinate system used by `rcNormalPosition`,
/// which differs from screen coordinates when a taskbar is on the top/left edge
/// of the primary monitor.
unsafe fn workspace_origin() -> (i32, i32) {
	let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
	let mut mi = MONITORINFO {
		cbSize: core::mem::size_of::<MONITORINFO>() as u32,
		..Default::default()
	};
	if mon != 0 && GetMonitorInfoW(mon, &mut mi) != 0 {
		(
			mi.rcWork.left - mi.rcMonitor.left,
			mi.rcWork.top - mi.rcMonitor.top,
		)
	} else {
		(0, 0)
	}
}

/// Restored bounds of a minimised window. `GetWindowRect` reports the tiny
/// off-screen icon position for those, so `GetWindowPlacement` is used instead.
unsafe fn restored_bounds(hwnd: HWND) -> Option<Rect> {
	let mut wp = WINDOWPLACEMENT {
		length: core::mem::size_of::<WINDOWPLACEMENT>() as u32,
		..Default::default()
	};
	if GetWindowPlacement(hwnd, &mut wp) == 0 {
		return None;
	}
	let r = wp.rcNormalPosition;
	if r.width() < 24 || r.height() < 24 {
		return None;
	}
	let (ox, oy) = workspace_origin();
	Some(Rect::new(
		(r.left + ox) as f64,
		(r.top + oy) as f64,
		(r.right + ox) as f64,
		(r.bottom + oy) as f64,
	))
}

unsafe fn window_icon(hwnd: HWND) -> HICON {
	let mut result: usize = 0;
	for kind in [ICON_SMALL2, ICON_SMALL] {
		if (
			SendMessageTimeoutW(
				hwnd,
				WM_GETICON,
				kind as usize,
				0,
				SMTO_ABORTIFHUNG,
				120,
				&mut result,
			) != 0
			&& result != 0
		) {
			return result as HICON;
		}
	}
	let mut icon = GetClassLongPtrW(hwnd, GCLP_HICONSM) as HICON;
	if icon == 0 {
		icon = GetClassLongPtrW(hwnd, GCLP_HICON) as HICON;
	}
	icon
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
	let ctx = &mut *(lparam as *mut Ctx);
	let mut skip = |reason: &'static str, class: &str, title: &str, pid: u32| {
		ctx.skipped.push(Skipped {
			class: class.to_string(),
			title: title.to_string(),
			pid,
			reason,
		});
	};

	if IsWindowVisible(hwnd) == 0 {
		return 1;
	}

	let mut pid: u32 = 0;
	GetWindowThreadProcessId(hwnd, &mut pid);
	if pid == ctx.me || pid == 0 {
		return 1;
	}

	let class = window_class(hwnd);
	let title = window_title(hwnd);

	if hwnd == ctx.exclude {
		skip("own console", &class, &title, pid);
		return 1;
	}
	let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
	if ex & WS_EX_TOOLWINDOW != 0 {
		skip("toolwindow", &class, &title, pid);
		return 1;
	}
	if ex & WS_EX_TRANSPARENT != 0 {
		skip("click-through", &class, &title, pid);
		return 1;
	}
	if BLACKLIST.iter().any(|c| c.eq_ignore_ascii_case(&class)) {
		skip("shell class", &class, &title, pid);
		return 1;
	}

	let iconic = IsIconic(hwnd) != 0;
	let bounds = if iconic {
		restored_bounds(hwnd).or_else(|| extended_bounds(hwnd))
	} else {
		extended_bounds(hwnd)
	};
	let rect = match bounds {
		Some(r) if r.w() >= 24.0 && r.h() >= 24.0 => r,
		Some(_) => {
			skip("tiny", &class, &title, pid);
			return 1;
		}
		None => {
			skip("no bounds", &class, &title, pid);
			return 1;
		}
	};
	if title.is_empty() && ex & WS_EX_APPWINDOW == 0 {
		skip("empty title", &class, &title, pid);
		return 1;
	}

	let mut cloaked_flag: u32 = 0;
	let cloaked = (
		DwmGetWindowAttribute(
			hwnd,
			DWMWA_CLOAKED,
			&mut cloaked_flag as *mut u32 as *mut c_void,
			4,
		) == S_OK
		&& cloaked_flag != 0
	);

	let (desktop, on_current) = ctx.desktops.classify(hwnd);

	// A window minimised into the tray loses its taskbar button, and the
	// virtual desktop manager then reports no desktop for it even though it is
	// still iconic and visible. A normal minimise keeps the desktop, which is
	// how a tray window is told apart from a regular minimised window.
	if iconic && desktop.is_none() {
		skip("minimised to tray", &class, &title, pid);
		return 1;
	}

	// Windows cloaked on the desktop we are looking at are ghost windows (UWP
	// suspended hosts and the like). Cloaked windows that belong to *another*
	// desktop are exactly the ones we want to preview.
	if cloaked && on_current {
		skip("cloaked ghost", &class, &title, pid);
		return 1;
	}

	ctx.windows.push(WinInfo {
		hwnd,
		rect,
		title,
		class,
		iconic,
		cloaked,
		desktop,
		on_current,
		icon: window_icon(hwnd),
	});

	1
}
