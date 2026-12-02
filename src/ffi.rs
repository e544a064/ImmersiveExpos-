//! Minimal hand-written Win32 bindings. Only what this application needs, so
//! the program has no third party dependencies and builds into one portable exe.
#![allow(non_snake_case, non_upper_case_globals, dead_code, clippy::all)]

use crate::util::GUID;
use core::ffi::c_void;

pub type BOOL = i32;
pub type HWND = isize;
pub type HDC = isize;
pub type HBITMAP = isize;
pub type HBRUSH = isize;
pub type HPEN = isize;
pub type HFONT = isize;
pub type HICON = isize;
pub type HMONITOR = isize;
pub type HINSTANCE = isize;
pub type HKEY = isize;
pub type HMENU = isize;
pub type HGDIOBJ = isize;
pub type HRGN = isize;
pub type HTHUMBNAIL = isize;
pub type LRESULT = isize;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type HRESULT = i32;
pub type LPCWSTR = *const u16;
pub type LPWSTR = *mut u16;
pub type LPVOID = *mut c_void;

pub type WNDPROC = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
pub type WNDENUMPROC = unsafe extern "system" fn(HWND, LPARAM) -> BOOL;
pub type MONITORENUMPROC =
	unsafe extern "system" fn(HMONITOR, HDC, *mut RECT, LPARAM) -> BOOL;

#[repr(C)]
#[derive(Copy, Clone, Default, Debug, PartialEq, Eq)]
pub struct RECT {
	pub left: i32,
	pub top: i32,
	pub right: i32,
	pub bottom: i32,
}

#[repr(C)]
#[derive(Copy, Clone, Default, Debug)]
pub struct POINT {
	pub x: i32,
	pub y: i32,
}

#[repr(C)]
#[derive(Copy, Clone, Default, Debug)]
pub struct SIZE {
	pub cx: i32,
	pub cy: i32,
}

#[repr(C)]
#[derive(Copy, Clone, Default, Debug)]
pub struct MONITORINFO {
	pub cbSize: u32,
	pub rcMonitor: RECT,
	pub rcWork: RECT,
	pub dwFlags: u32,
}

/// Classic 44 byte layout. Windows accepts a shorter `length` than its own
/// struct size, which keeps this compatible with the extra field newer builds
/// appended.
#[repr(C)]
#[derive(Copy, Clone, Default, Debug)]
pub struct WINDOWPLACEMENT {
	pub length: u32,
	pub flags: u32,
	pub showCmd: u32,
	pub ptMinPosition: POINT,
	pub ptMaxPosition: POINT,
	pub rcNormalPosition: RECT,
}

#[repr(C)]
#[derive(Copy, Clone, Default, Debug)]
pub struct MSG {
	pub hwnd: HWND,
	pub message: u32,
	pub wParam: WPARAM,
	pub lParam: LPARAM,
	pub time: u32,
	pub pt: POINT,
	pub lPrivate: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
pub struct BLENDFUNCTION {
	pub blend_op: u8,
	pub blend_flags: u8,
	pub source_constant_alpha: u8,
	pub alpha_format: u8,
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
pub struct PAINTSTRUCT {
	pub hdc: HDC,
	pub fErase: BOOL,
	pub rcPaint: RECT,
	pub fRestore: BOOL,
	pub fIncUpdate: BOOL,
	pub rgbReserved: [u8; 32],
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
pub struct CREATESTRUCTW {
	pub lpCreateParams: LPVOID,
	pub hInstance: HINSTANCE,
	pub hMenu: HMENU,
	pub hwndParent: HWND,
	pub cy: i32,
	pub cx: i32,
	pub y: i32,
	pub x: i32,
	pub style: u32,
	pub lpszName: LPCWSTR,
	pub lpszClass: LPCWSTR,
	pub dwExStyle: u32,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct WNDCLASSEXW {
	pub cbSize: u32,
	pub style: u32,
	pub lpfnWndProc: Option<WNDPROC>,
	pub cbClsExtra: i32,
	pub cbWndExtra: i32,
	pub hInstance: HINSTANCE,
	pub hIcon: HICON,
	pub hCursor: HICON,
	pub hbrBackground: HBRUSH,
	pub lpszMenuName: LPCWSTR,
	pub lpszClassName: LPCWSTR,
	pub hIconSm: HICON,
}

impl Default for WNDCLASSEXW {
	fn default() -> Self {
		WNDCLASSEXW {
			cbSize: core::mem::size_of::<WNDCLASSEXW>() as u32,
			style: 0,
			lpfnWndProc: None,
			cbClsExtra: 0,
			cbWndExtra: 0,
			hInstance: 0,
			hIcon: 0,
			hCursor: 0,
			hbrBackground: 0,
			lpszMenuName: core::ptr::null(),
			lpszClassName: core::ptr::null(),
			hIconSm: 0,
		}
	}
}

#[repr(C)]
#[derive(Copy, Clone, Default, Debug)]
pub struct CURSORINFO {
	pub cbSize: u32,
	pub flags: u32,
	pub hCursor: isize,
	pub ptScreenPos: POINT,
}

#[repr(C)]
#[derive(Copy, Clone, Default, Debug)]
pub struct BITMAPINFOHEADER {
	pub biSize: u32,
	pub biWidth: i32,
	pub biHeight: i32,
	pub biPlanes: u16,
	pub biBitCount: u16,
	pub biCompression: u32,
	pub biSizeImage: u32,
	pub biXPelsPerMeter: i32,
	pub biYPelsPerMeter: i32,
	pub biClrUsed: u32,
	pub biClrImportant: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Default, Debug)]
pub struct RGBQUAD {
	pub rgbBlue: u8,
	pub rgbGreen: u8,
	pub rgbRed: u8,
	pub rgbReserved: u8,
}

#[repr(C)]
#[derive(Copy, Clone, Default, Debug)]
pub struct BITMAPINFO {
	pub bmiHeader: BITMAPINFOHEADER,
	pub bmiColors: [RGBQUAD; 1],
}

#[repr(C)]
#[derive(Copy, Clone, Default, Debug)]
pub struct ICONINFO {
	pub fIcon: BOOL,
	pub xHotspot: u32,
	pub yHotspot: u32,
	pub hbmMask: HBITMAP,
	pub hbmColor: HBITMAP,
}

/// Shell notification area icon. `uVersion` shares storage with the legacy
/// timeout field; the GUID tail is present for layout compatibility.
#[repr(C)]
#[derive(Copy, Clone)]
pub struct NOTIFYICONDATAW {
	pub cbSize: u32,
	pub hWnd: HWND,
	pub uID: u32,
	pub uFlags: u32,
	pub uCallbackMessage: u32,
	pub hIcon: HICON,
	pub szTip: [u16; 128],
	pub dwState: u32,
	pub dwStateMask: u32,
	pub szInfo: [u16; 256],
	pub uVersion: u32,
	pub szInfoTitle: [u16; 64],
	pub dwInfoFlags: u32,
	pub guidItem: GUID,
	pub hBalloonIcon: HICON,
}

impl Default for NOTIFYICONDATAW {
	fn default() -> Self {
		NOTIFYICONDATAW {
			cbSize: core::mem::size_of::<NOTIFYICONDATAW>() as u32,
			hWnd: 0,
			uID: 0,
			uFlags: 0,
			uCallbackMessage: 0,
			hIcon: 0,
			szTip: [0; 128],
			dwState: 0,
			dwStateMask: 0,
			szInfo: [0; 256],
			uVersion: 0,
			szInfoTitle: [0; 64],
			dwInfoFlags: 0,
			guidItem: GUID::ZERO,
			hBalloonIcon: 0,
		}
	}
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
pub struct DWM_THUMBNAIL_PROPERTIES {
	pub dwFlags: u32,
	pub rcDestination: RECT,
	pub rcSource: RECT,
	pub opacity: u8,
	pub fVisible: BOOL,
	pub fSourceClientAreaOnly: BOOL,
}

pub const DWM_TNP_RECTDESTINATION: u32 = 0x0000_0001;
pub const DWM_TNP_RECTSOURCE: u32 = 0x0000_0002;
pub const DWM_TNP_OPACITY: u32 = 0x0000_0004;
pub const DWM_TNP_VISIBLE: u32 = 0x0000_0008;
pub const DWM_TNP_SOURCECLIENTAREAONLY: u32 = 0x0000_0010;

pub const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;
pub const DWMWA_CLOAKED: u32 = 14;

pub const S_OK: HRESULT = 0;

/* ------------------------------------------------------------------ */
/* Virtual desktop COM interfaces									  */
/* ------------------------------------------------------------------ */

#[repr(C)]
pub struct IVirtualDesktopManagerVtbl {
	pub QueryInterface: unsafe extern "system" fn(
		*mut IVirtualDesktopManager,
		*const GUID,
		*mut *mut c_void,
	) -> HRESULT,
	pub AddRef: unsafe extern "system" fn(*mut IVirtualDesktopManager) -> u32,
	pub Release: unsafe extern "system" fn(*mut IVirtualDesktopManager) -> u32,
	pub IsWindowOnCurrentVirtualDesktop: unsafe extern "system" fn(*mut IVirtualDesktopManager, HWND, *mut BOOL) -> HRESULT,
	pub GetWindowDesktopId: unsafe extern "system" fn(*mut IVirtualDesktopManager, HWND, *mut GUID) -> HRESULT,
	pub MoveWindowToDesktop: unsafe extern "system" fn(*mut IVirtualDesktopManager, HWND, *const GUID) -> HRESULT,
}

#[repr(C)]
pub struct IVirtualDesktopManager {
	pub vtbl: *const IVirtualDesktopManagerVtbl,
}

pub const CLSID_VirtualDesktopManager: GUID = GUID {
	d1: 0xAA50_9086,
	d2: 0x5CA9,
	d3: 0x4C25,
	d4: [0x8F, 0x95, 0x58, 0x9D, 0x3C, 0x07, 0xB4, 0x8A],
};
pub const IID_IVirtualDesktopManager: GUID = GUID {
	d1: 0xA5CD_92FF,
	d2: 0x29BE,
	d3: 0x454C,
	d4: [0x8D, 0x04, 0xD8, 0x28, 0x79, 0xFB, 0x3F, 0x1B],
};

/* ------------------------------------------------------------------ */
/* Internal virtual desktop switching                                  */
/*                                                                     */
/* The public API cannot switch desktops at all. The shell's internal  */
/* manager can, and unlike `SwitchDesktopWithAnimation` its            */
/* `SwitchDesktop` method switches instantly. The interface id and the */
/* vtable layout differ between Windows builds, so the build number is */
/* used to pick a known layout and every call is validated. If any of  */
/* this fails the caller falls back to the Win+Ctrl+Arrow hotkeys.     */
/* ------------------------------------------------------------------ */

pub const CLSID_ImmersiveShell: GUID = GUID {
	d1: 0xC2F0_3A33,
	d2: 0x21F5,
	d3: 0x47FA,
	d4: [0xB4, 0xBB, 0x15, 0x63, 0x62, 0xA2, 0xF2, 0x39],
};
pub const IID_IServiceProvider: GUID = GUID {
	d1: 0x6D51_40C1,
	d2: 0x7436,
	d3: 0x11CE,
	d4: [0x80, 0x34, 0x00, 0xAA, 0x00, 0x60, 0x09, 0xFA],
};
pub const CLSID_VirtualDesktopManagerInternal: GUID = GUID {
	d1: 0xC5E0_CDCA,
	d2: 0x7B6E,
	d3: 0x41B2,
	d4: [0x9F, 0xC4, 0xD9, 0x39, 0x75, 0xCC, 0x46, 0x7B],
};
pub const IID_IUnknown: GUID = GUID {
	d1: 0x0000_0000,
	d2: 0x0000,
	d3: 0x0000,
	d4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
pub const IID_IObjectArray: GUID = GUID {
	d1: 0x92CA_9DCD,
	d2: 0x5622,
	d3: 0x4BBA,
	d4: [0xA8, 0x05, 0x5E, 0x9F, 0x54, 0x1B, 0xD8, 0xC9],
};

/// Windows 10 2004 (19041) through Windows 11 21H2.
pub const IID_VDMGR_19041: GUID = GUID {
	d1: 0xF315_74D6,
	d2: 0xB682,
	d3: 0x4CDC,
	d4: [0xBD, 0x56, 0x18, 0x27, 0x86, 0x0A, 0xBE, 0xC6],
};
/// Windows 11 21H2 (22000).
pub const IID_VDMGR_22000: GUID = GUID {
	d1: 0xB2F9_25B9,
	d2: 0x5A0F,
	d3: 0x4D2E,
	d4: [0x9F, 0x4D, 0x2B, 0x15, 0x07, 0x59, 0x3C, 0x10],
};
/// Windows 11 22H2/23H2 (22621 .. 26099).
pub const IID_VDMGR_22621: GUID = GUID {
	d1: 0xA317_5F2D,
	d2: 0x239C,
	d3: 0x4BD2,
	d4: [0x8A, 0xA0, 0xEE, 0xBA, 0x8B, 0x0B, 0x13, 0x8E],
};
/// Windows 11 24H2 and later (26100+).
pub const IID_VDMGR_26100: GUID = GUID {
	d1: 0x53F5_CA0B,
	d2: 0x158F,
	d3: 0x4124,
	d4: [0x90, 0x0C, 0x05, 0x71, 0x58, 0x06, 0x0B, 0x27],
};
pub const IID_VDESKTOP_WIN10: GUID = GUID {
	d1: 0xFF72_FFDD,
	d2: 0xBE7E,
	d3: 0x43FC,
	d4: [0x9C, 0x03, 0xAD, 0x81, 0x68, 0x1E, 0x88, 0xE4],
};
pub const IID_VDESKTOP_22621: GUID = GUID {
	d1: 0x3F07_F4BE,
	d2: 0xB107,
	d3: 0x441A,
	d4: [0xAF, 0x0F, 0x39, 0xD8, 0x25, 0x29, 0x07, 0x2C],
};

#[repr(C)]
#[derive(Copy, Clone)]
pub struct OSVERSIONINFOW {
	pub dwOSVersionInfoSize: u32,
	pub dwMajorVersion: u32,
	pub dwMinorVersion: u32,
	pub dwBuildNumber: u32,
	pub dwPlatformId: u32,
	pub szCSDVersion: [u16; 128],
}

impl Default for OSVERSIONINFOW {
	fn default() -> Self {
		OSVERSIONINFOW {
			dwOSVersionInfoSize: core::mem::size_of::<OSVERSIONINFOW>() as u32,
			dwMajorVersion: 0,
			dwMinorVersion: 0,
			dwBuildNumber: 0,
			dwPlatformId: 0,
			szCSDVersion: [0; 128],
		}
	}
}

/// Raw COM vtable access. `index` counts from QueryInterface = 0.
pub unsafe fn com_slot(obj: *mut c_void, index: usize) -> usize {
	let vtbl = *(obj as *mut *const usize);
	*vtbl.add(index)
}

pub unsafe fn com_release(obj: *mut c_void) {
	if obj.is_null() {
		return;
	}
	let f: unsafe extern "system" fn(*mut c_void) -> u32 = core::mem::transmute(com_slot(obj, 2));
	f(obj);
}

pub unsafe fn com_query_interface(
	obj: *mut c_void,
	iid: &GUID,
	out: *mut *mut c_void,
) -> HRESULT {
	let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT =
		core::mem::transmute(com_slot(obj, 0));
	f(obj, iid, out)
}

pub fn windows_build() -> u32 {
	unsafe {
		let mut info = OSVERSIONINFOW::default();
		if RtlGetVersion(&mut info) == 0 {
			info.dwBuildNumber
		} else {
			0
		}
	}
}

#[link(name = "ntdll")]
extern "system" {
	pub fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
}
pub const CLSCTX_ALL: u32 = 0x17;
pub const CLSCTX_LOCAL_SERVER: u32 = 0x4;
pub const COINIT_APARTMENTTHREADED: u32 = 0x2;

/* ------------------------------------------------------------------ */
/* Constants														   */
/* ------------------------------------------------------------------ */

pub const WM_NCCREATE: u32 = 0x0081;
pub const WM_NCDESTROY: u32 = 0x0082;
pub const WM_NULL: u32 = 0x0000;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_QUIT: u32 = 0x0012;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_COMMAND: u32 = 0x0111;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_DISPLAYCHANGE: u32 = 0x007E;
pub const WM_CONTEXTMENU: u32 = 0x007B;
pub const WM_APP: u32 = 0x8000;
pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_SETCURSOR: u32 = 0x0020;
pub const WM_GETICON: u32 = 0x007F;
pub const WM_CAPTURECHANGED: u32 = 0x0215;

pub const BLACK_BRUSH: i32 = 4;

pub const GWLP_USERDATA: i32 = -21;
pub const GWL_EXSTYLE: i32 = -20;
pub const GCLP_HICON: i32 = -14;
pub const GCLP_HICONSM: i32 = -34;

pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_EX_TOPMOST: u32 = 0x0000_0008;
pub const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
pub const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
pub const WS_EX_APPWINDOW: u32 = 0x0004_0000;
pub const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

pub const HWND_TOPMOST: HWND = -1;
pub const SWP_NOMOVE: u32 = 0x0002;
pub const SWP_NOSIZE: u32 = 0x0001;
pub const SWP_SHOWWINDOW: u32 = 0x0040;
pub const SWP_NOACTIVATE: u32 = 0x0010;

pub const SW_HIDE: i32 = 0;
pub const SW_SHOW: i32 = 5;
pub const SW_SHOWNOACTIVATE: i32 = 4;
pub const SW_SHOWNORMAL: i32 = 1;
pub const SW_RESTORE: i32 = 9;

pub const PM_REMOVE: u32 = 0x0001;

pub const SMTO_ABORTIFHUNG: u32 = 0x0002;
pub const ICON_SMALL: i32 = 0;
pub const ICON_SMALL2: i32 = 2;

pub const VK_ESCAPE: usize = 0x1B;
pub const VK_LEFT: usize = 0x25;
pub const VK_RIGHT: usize = 0x27;
pub const VK_TAB: usize = 0x09;
pub const VK_LWIN: u8 = 0x5B;
pub const VK_CONTROL: u8 = 0x11;
pub const KEYEVENTF_EXTENDEDKEY: u32 = 0x0001;
pub const KEYEVENTF_KEYUP: u32 = 0x0002;

pub const IDC_ARROW: usize = 32512;
pub const IDC_HAND: usize = 32649;
pub const IDC_SIZEALL: usize = 32646;

pub const DT_LEFT: u32 = 0x0000;
pub const DT_RIGHT: u32 = 0x0002;
pub const DT_CENTER: u32 = 0x0001;
pub const DT_TOP: u32 = 0x0000;
pub const DT_VCENTER: u32 = 0x0004;
pub const DT_SINGLELINE: u32 = 0x0020;
pub const DT_NOPREFIX: u32 = 0x0800;
pub const DT_END_ELLIPSIS: u32 = 0x8000;
pub const DT_WORDBREAK: u32 = 0x0010;

pub const TRANSPARENT: i32 = 1;
pub const FW_NORMAL: i32 = 400;
pub const FW_SEMIBOLD: i32 = 600;
pub const FW_BOLD: i32 = 700;
pub const CLEARTYPE_QUALITY: u32 = 5;
pub const DEFAULT_CHARSET: u32 = 1;
pub const DEFAULT_PITCH: u32 = 0;

pub const NULL_BRUSH: i32 = 5;
pub const NULL_PEN: i32 = 8;

pub const HALFTONE: i32 = 4;
pub const SRCCOPY: u32 = 0x00CC_0020;
pub const DI_NORMAL: u32 = 0x0003;
pub const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;

pub const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
pub const MONITOR_DEFAULTTONEAREST: u32 = 2;
pub const MDT_EFFECTIVE_DPI: i32 = 0;

pub const CURSOR_SHOWING: u32 = 0x0001;
pub const VK_LBUTTON: i32 = 0x01;
pub const VK_RBUTTON: i32 = 0x02;
pub const VK_MBUTTON: i32 = 0x04;
pub const VK_XBUTTON1: i32 = 0x05;
pub const VK_XBUTTON2: i32 = 0x06;

pub const NIM_ADD: u32 = 0;
pub const NIM_MODIFY: u32 = 1;
pub const NIM_DELETE: u32 = 2;
pub const NIF_MESSAGE: u32 = 0x0000_0001;
pub const NIF_ICON: u32 = 0x0000_0002;
pub const NIF_TIP: u32 = 0x0000_0004;
pub const NIF_INFO: u32 = 0x0000_0010;
pub const NIIF_INFO: u32 = 0x0000_0001;

pub const MF_STRING: u32 = 0x0000_0000;
pub const MF_CHECKED: u32 = 0x0000_0008;
pub const MF_SEPARATOR: u32 = 0x0000_0800;
pub const TPM_RIGHTBUTTON: u32 = 0x0000_0002;
pub const TPM_NONOTIFY: u32 = 0x0000_0080;
pub const TPM_RETURNCMD: u32 = 0x0000_0100;

pub const DIB_RGB_COLORS: u32 = 0;
pub const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;
pub const MONITOR_DEFAULTTOPRIMARY: u32 = 1;

pub const ERROR_SUCCESS: i32 = 0;
pub const HKEY_CURRENT_USER: HKEY = 0x8000_0001u32 as i32 as HKEY;
pub const KEY_READ: u32 = 0x20019;
pub const REG_SZ: u32 = 1;
pub const REG_BINARY: u32 = 3;

pub const MA_ACTIVATE: isize = 1;

/* ------------------------------------------------------------------ */
/* Imports															 */
/* ------------------------------------------------------------------ */

#[link(name = "kernel32")]
extern "system" {
	pub fn GetModuleHandleW(name: LPCWSTR) -> HINSTANCE;
	pub fn GetCurrentProcessId() -> u32;
	pub fn GetCurrentThreadId() -> u32;
	pub fn GetTickCount64() -> u64;
	pub fn GetLastError() -> u32;
}

#[link(name = "user32")]
extern "system" {
	pub fn SetProcessDpiAwarenessContext(ctx: isize) -> BOOL;
	pub fn GetDpiForWindow(hwnd: HWND) -> u32;
	pub fn GetCursorPos(pt: *mut POINT) -> BOOL;
	pub fn GetCursorInfo(info: *mut CURSORINFO) -> BOOL;
	pub fn GetAsyncKeyState(vk: i32) -> i16;
	pub fn SetTimer(hwnd: HWND, id: usize, millis: u32, proc: usize) -> usize;
	pub fn KillTimer(hwnd: HWND, id: usize) -> BOOL;
	pub fn FindWindowW(class: LPCWSTR, window: LPCWSTR) -> HWND;
	pub fn PostMessageW(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> BOOL;
	pub fn RegisterWindowMessageW(name: LPCWSTR) -> u32;
	pub fn CreatePopupMenu() -> HMENU;
	pub fn AppendMenuW(menu: HMENU, flags: u32, id: usize, text: LPCWSTR) -> BOOL;
	pub fn TrackPopupMenu(
		menu: HMENU,
		flags: u32,
		x: i32,
		y: i32,
		reserved: i32,
		hwnd: HWND,
		rect: *const RECT,
	) -> BOOL;
	pub fn DestroyMenu(menu: HMENU) -> BOOL;
	pub fn CreateIconIndirect(info: *const ICONINFO) -> HICON;
	pub fn DestroyIcon(icon: HICON) -> BOOL;
	pub fn CreateBitmap(
		width: i32,
		height: i32,
		planes: u32,
		bits_per_pixel: u32,
		bits: *const c_void,
	) -> HBITMAP;
	pub fn MonitorFromPoint(pt: POINT, flags: u32) -> HMONITOR;
	pub fn GetMonitorInfoW(mon: HMONITOR, mi: *mut MONITORINFO) -> BOOL;
	pub fn EnumDisplayMonitors(
		hdc: HDC,
		clip: *const RECT,
		cb: MONITORENUMPROC,
		data: LPARAM,
	) -> BOOL;
	pub fn EnumWindows(cb: WNDENUMPROC, lparam: LPARAM) -> BOOL;
	pub fn IsWindow(hwnd: HWND) -> BOOL;
	pub fn IsWindowVisible(hwnd: HWND) -> BOOL;
	pub fn IsIconic(hwnd: HWND) -> BOOL;
	pub fn GetWindowRect(hwnd: HWND, r: *mut RECT) -> BOOL;
	pub fn GetWindowPlacement(hwnd: HWND, wp: *mut WINDOWPLACEMENT) -> BOOL;
	pub fn GetWindowTextW(hwnd: HWND, buf: *mut u16, max: i32) -> i32;
	pub fn GetWindowTextLengthW(hwnd: HWND) -> i32;
	pub fn GetClassNameW(hwnd: HWND, buf: *mut u16, max: i32) -> i32;
	pub fn GetWindowLongPtrW(hwnd: HWND, index: i32) -> isize;
	pub fn SetWindowLongPtrW(hwnd: HWND, index: i32, value: isize) -> isize;
	pub fn GetClassLongPtrW(hwnd: HWND, index: i32) -> usize;
	pub fn GetWindowThreadProcessId(hwnd: HWND, pid: *mut u32) -> u32;
	pub fn SendMessageTimeoutW(
		hwnd: HWND,
		msg: u32,
		wparam: WPARAM,
		lparam: LPARAM,
		flags: u32,
		timeout: u32,
		result: *mut usize,
	) -> LRESULT;
	pub fn RegisterClassExW(wc: *const WNDCLASSEXW) -> u16;
	pub fn CreateWindowExW(
		exstyle: u32,
		class: LPCWSTR,
		name: LPCWSTR,
		style: u32,
		x: i32,
		y: i32,
		w: i32,
		h: i32,
		parent: HWND,
		menu: HMENU,
		instance: HINSTANCE,
		param: LPVOID,
	) -> HWND;
	pub fn DestroyWindow(hwnd: HWND) -> BOOL;
	pub fn DefWindowProcW(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT;
	pub fn ShowWindow(hwnd: HWND, cmd: i32) -> BOOL;
	pub fn ShowWindowAsync(hwnd: HWND, cmd: i32) -> BOOL;
	pub fn SetForegroundWindow(hwnd: HWND) -> BOOL;
	pub fn GetForegroundWindow() -> HWND;
	pub fn BringWindowToTop(hwnd: HWND) -> BOOL;
	pub fn AttachThreadInput(id_attach: u32, id_attach_to: u32, attach: BOOL) -> BOOL;
	pub fn SwitchToThisWindow(hwnd: HWND, alt_tab: BOOL);
	pub fn SetWindowPos(
		hwnd: HWND,
		after: HWND,
		x: i32,
		y: i32,
		cx: i32,
		cy: i32,
		flags: u32,
	) -> BOOL;
	pub fn GetMessageW(msg: *mut MSG, hwnd: HWND, min: u32, max: u32) -> i32;
	pub fn PeekMessageW(msg: *mut MSG, hwnd: HWND, min: u32, max: u32, remove: u32) -> BOOL;
	pub fn TranslateMessage(msg: *const MSG) -> BOOL;
	pub fn DispatchMessageW(msg: *const MSG) -> LRESULT;
	pub fn PostQuitMessage(code: i32);
	pub fn InvalidateRect(hwnd: HWND, r: *const RECT, erase: BOOL) -> BOOL;
	pub fn UpdateWindow(hwnd: HWND) -> BOOL;
	pub fn ValidateRect(hwnd: HWND, rect: *const RECT) -> BOOL;
	pub fn BeginPaint(hwnd: HWND, ps: *mut PAINTSTRUCT) -> HDC;
	pub fn EndPaint(hwnd: HWND, ps: *const PAINTSTRUCT) -> BOOL;
	pub fn GetClientRect(hwnd: HWND, r: *mut RECT) -> BOOL;
	pub fn LoadCursorW(instance: HINSTANCE, name: *const u16) -> isize;
	pub fn SetCursor(cursor: isize) -> isize;
	pub fn SetCapture(hwnd: HWND) -> HWND;
	pub fn ReleaseCapture() -> BOOL;
	pub fn GetCapture() -> HWND;
	pub fn SetFocus(hwnd: HWND) -> HWND;
	pub fn GetConsoleWindow() -> HWND;
	pub fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
	pub fn MessageBoxW(hwnd: HWND, text: LPCWSTR, caption: LPCWSTR, flags: u32) -> i32;
	pub fn keybd_event(vk: u8, scan: u8, flags: u32, extra: usize);
	pub fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> BOOL;
	pub fn GetDC(hwnd: HWND) -> HDC;
	pub fn ReleaseDC(hwnd: HWND, hdc: HDC) -> i32;
	pub fn GetSystemMetrics(index: i32) -> i32;
	pub fn ExpandEnvironmentStringsW(src: LPCWSTR, dst: LPWSTR, size: u32) -> u32;
}

#[link(name = "gdi32")]
extern "system" {
	/// Push the pending GDI batch to the window surface. Windows otherwise keeps
	/// blits queued until the thread goes idle, which made animations appear late.
	pub fn GdiFlush() -> BOOL;
	pub fn CreateCompatibleDC(hdc: HDC) -> HDC;
	pub fn CreateCompatibleBitmap(hdc: HDC, w: i32, h: i32) -> HBITMAP;
	pub fn DeleteDC(hdc: HDC) -> BOOL;
	pub fn DeleteObject(obj: HGDIOBJ) -> BOOL;
	pub fn SelectObject(hdc: HDC, obj: HGDIOBJ) -> HGDIOBJ;
	pub fn ExcludeClipRect(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32) -> i32;
	pub fn SelectClipRgn(hdc: HDC, rgn: HRGN) -> i32;
	pub fn GetStockObject(index: i32) -> HGDIOBJ;
	pub fn CreateDIBSection(
		hdc: HDC,
		bmi: *const BITMAPINFO,
		usage: u32,
		bits: *mut *mut c_void,
		section: isize,
		offset: u32,
	) -> HBITMAP;
	pub fn CreateSolidBrush(color: u32) -> HBRUSH;
	pub fn CreatePen(style: i32, width: i32, color: u32) -> HPEN;
	pub fn FillRect(hdc: HDC, r: *const RECT, brush: HBRUSH) -> i32;
	pub fn RoundRect(hdc: HDC, l: i32, t: i32, r: i32, b: i32, ew: i32, eh: i32) -> BOOL;
	pub fn CreateFontW(
		height: i32,
		width: i32,
		escapement: i32,
		orientation: i32,
		weight: i32,
		italic: u32,
		underline: u32,
		strikeout: u32,
		charset: u32,
		out_precision: u32,
		clip_precision: u32,
		quality: u32,
		pitch_and_family: u32,
		face: LPCWSTR,
	) -> HFONT;
	pub fn SetTextColor(hdc: HDC, color: u32) -> u32;
	pub fn SetBkMode(hdc: HDC, mode: i32) -> i32;
	pub fn SetBkColor(hdc: HDC, color: u32) -> u32;
	pub fn DrawTextW(hdc: HDC, text: LPCWSTR, len: i32, r: *mut RECT, flags: u32) -> i32;
	pub fn GetTextExtentPoint32W(hdc: HDC, text: LPCWSTR, len: i32, size: *mut SIZE) -> BOOL;
	pub fn DrawIconEx(
		hdc: HDC,
		x: i32,
		y: i32,
		icon: HICON,
		cx: i32,
		cy: i32,
		step: u32,
		brush: HBRUSH,
		flags: u32,
	) -> BOOL;
	pub fn BitBlt(
		dst: HDC,
		x: i32,
		y: i32,
		w: i32,
		h: i32,
		src: HDC,
		sx: i32,
		sy: i32,
		rop: u32,
	) -> BOOL;
	pub fn StretchBlt(
		dst: HDC,
		x: i32,
		y: i32,
		w: i32,
		h: i32,
		src: HDC,
		sx: i32,
		sy: i32,
		sw: i32,
		sh: i32,
		rop: u32,
	) -> BOOL;
	pub fn SetStretchBltMode(hdc: HDC, mode: i32) -> i32;
	pub fn SetBrushOrgEx(hdc: HDC, x: i32, y: i32, prev: *mut POINT) -> BOOL;
	pub fn MoveToEx(hdc: HDC, x: i32, y: i32, prev: *mut POINT) -> BOOL;
	pub fn LineTo(hdc: HDC, x: i32, y: i32) -> BOOL;
	pub fn GetPixel(hdc: HDC, x: i32, y: i32) -> u32;
}

// Constant-alpha blend (msimg32.dll), used to fade captured (minimised)
// windows in instead of letting them pop into the overlay.
#[link(name = "msimg32")]
extern "system" {
	pub fn AlphaBlend(
		hdc_dst: HDC,
		x_dst: i32,
		y_dst: i32,
		w_dst: i32,
		h_dst: i32,
		hdc_src: HDC,
		x_src: i32,
		y_src: i32,
		w_src: i32,
		h_src: i32,
		blend: BLENDFUNCTION,
	) -> BOOL;
}

// A few GDI+ calls for the antialiased close button. GDI+ is already started
// by the wallpaper loader; these only draw into the existing overlay DC.
#[link(name = "gdiplus")]
extern "system" {
	pub fn GdipCreateFromHDC(hdc: HDC, graphics: *mut *mut c_void) -> i32;
	pub fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
	pub fn GdipSetSmoothingMode(graphics: *mut c_void, mode: i32) -> i32;
	pub fn GdipSetPixelOffsetMode(graphics: *mut c_void, mode: i32) -> i32;
	pub fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> i32;
	pub fn GdipDeleteBrush(brush: *mut c_void) -> i32;
	pub fn GdipFillEllipse(
		graphics: *mut c_void,
		brush: *mut c_void,
		x: f32,
		y: f32,
		width: f32,
		height: f32,
	) -> i32;
	pub fn GdipCreatePen1(
		color: u32,
		width: f32,
		unit: i32,
		pen: *mut *mut c_void,
	) -> i32;
	pub fn GdipDeletePen(pen: *mut c_void) -> i32;
	pub fn GdipSetPenStartCap(pen: *mut c_void, cap: i32) -> i32;
	pub fn GdipSetPenEndCap(pen: *mut c_void, cap: i32) -> i32;
	pub fn GdipDrawLine(
		graphics: *mut c_void,
		pen: *mut c_void,
		x1: f32,
		y1: f32,
		x2: f32,
		y2: f32,
	) -> i32;
}

#[link(name = "dwmapi")]
extern "system" {
	pub fn DwmFlush() -> HRESULT;
	pub fn DwmGetWindowAttribute(hwnd: HWND, attr: u32, value: *mut c_void, size: u32) -> HRESULT;
	pub fn DwmRegisterThumbnail(dest: HWND, src: HWND, out: *mut HTHUMBNAIL) -> HRESULT;
	pub fn DwmUpdateThumbnailProperties(
		thumb: HTHUMBNAIL,
		props: *const DWM_THUMBNAIL_PROPERTIES,
	) -> HRESULT;
	pub fn DwmUnregisterThumbnail(thumb: HTHUMBNAIL) -> HRESULT;
}

#[link(name = "ole32")]
extern "system" {
	pub fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> HRESULT;
	pub fn CoUninitialize();
	pub fn CoCreateInstance(
		clsid: *const GUID,
		outer: *mut c_void,
		clsctx: u32,
		iid: *const GUID,
		out: *mut *mut c_void,
	) -> HRESULT;
}

#[link(name = "shell32")]
extern "system" {
	pub fn Shell_NotifyIconW(message: u32, data: *const NOTIFYICONDATAW) -> BOOL;
}

#[link(name = "shcore")]
extern "system" {
	pub fn GetDpiForMonitor(
		mon: HMONITOR,
		dpi_type: i32,
		dpi_x: *mut u32,
		dpi_y: *mut u32,
	) -> HRESULT;
}

#[link(name = "advapi32")]
extern "system" {
	pub fn RegOpenKeyExW(key: HKEY, sub: LPCWSTR, options: u32, sam: u32, out: *mut HKEY) -> i32;
	pub fn RegQueryValueExW(
		key: HKEY,
		name: LPCWSTR,
		reserved: *mut u32,
		ty: *mut u32,
		data: *mut u8,
		size: *mut u32,
	) -> i32;
	pub fn RegCloseKey(key: HKEY) -> i32;
}

/* ------------------------------------------------------------------ */
/* Helpers															 */
/* ------------------------------------------------------------------ */

impl RECT {
	pub fn from_ltrb(l: f64, t: f64, r: f64, b: f64) -> RECT {
		let (l, t, r, b) = (
			l.round() as i32,
			t.round() as i32,
			r.round() as i32,
			b.round() as i32,
		);
		RECT {
			left: l,
			top: t,
			right: r.max(l),
			bottom: b.max(t),
		}
	}

	pub fn width(&self) -> i32 {
		self.right - self.left
	}

	pub fn height(&self) -> i32 {
		self.bottom - self.top
	}
}

#[inline]
pub fn make_int_resource(id: usize) -> *const u16 {
	id as *const u16
}
