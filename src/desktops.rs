//! Virtual desktop discovery and switching.
//!
//! The documented `IVirtualDesktopManager` COM interface tells us which desktop
//! each window belongs to. The *ordering* and *names* of the desktops are not
//! exposed publicly, but Explorer stores them in per-user registry values that
//! are stable across Windows builds, so those are read directly.
//!
//! Switching desktops has no public API at all. Rather than relying on
//! undocumented COM vtables (whose IIDs change with every other Windows build)
//! we drive the shell's own `Win+Ctrl+Left/Right` shortcut, which works on every
//! version of Windows 10 and 11.

use std::ffi::c_void;

use crate::ffi::*;
use crate::util::{from_wide, wide, GUID};

const VD_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VirtualDesktops";
const VD_DESKTOPS_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VirtualDesktops\\Desktops";

#[derive(Clone, Debug)]
pub struct Desktop {
	pub id: GUID,
	pub name: String,
}

pub struct Vdm {
	ptr: *mut IVirtualDesktopManager,
}

impl Vdm {
	pub fn new() -> Option<Vdm> {
		unsafe {
			let mut p: *mut c_void = core::ptr::null_mut();
			let hr = CoCreateInstance(
				&CLSID_VirtualDesktopManager,
				core::ptr::null_mut(),
				CLSCTX_ALL,
				&IID_IVirtualDesktopManager,
				&mut p,
			);
			if hr >= 0 && !p.is_null() {
				Some(Vdm {
					ptr: p as *mut IVirtualDesktopManager,
				})
			} else {
				None
			}
		}
	}

	fn vtbl(&self) -> &IVirtualDesktopManagerVtbl {
		unsafe { &*(*self.ptr).vtbl }
	}

	pub fn window_desktop(&self, hwnd: HWND) -> Option<GUID> {
		let mut g = GUID::ZERO;
		let hr = unsafe { (self.vtbl().GetWindowDesktopId)(self.ptr, hwnd, &mut g) };
		if hr >= 0 {
			Some(g)
		} else {
			None
		}
	}

	/// True also for windows pinned to "show on all desktops".
	pub fn on_current(&self, hwnd: HWND) -> Option<bool> {
		let mut b: BOOL = 0;
		let hr = unsafe { (self.vtbl().IsWindowOnCurrentVirtualDesktop)(self.ptr, hwnd, &mut b) };
		if hr >= 0 {
			Some(b != 0)
		} else {
			None
		}
	}
}

impl Drop for Vdm {
	fn drop(&mut self) {
		unsafe {
			(self.vtbl().Release)(self.ptr);
		}
	}
}

pub struct Desktops {
	pub list: Vec<Desktop>,
	pub current: usize,
	pub vdm: Option<Vdm>,
}

impl Desktops {
	pub fn load() -> Desktops {
		let mut list: Vec<Desktop> = Vec::new();
		if let Some((_, bytes)) = read_value(VD_KEY, "VirtualDesktopIDs") {
			for chunk in bytes.chunks_exact(16) {
				if let Some(id) = GUID::from_bytes(chunk) {
					if list.iter().any(|d| d.id == id) {
						continue;
					}
					let name = (
						read_string(
							&format!("{VD_DESKTOPS_KEY}\\{}", id.registry_string()),
							"Name",
						)
						. filter(|n| !n.trim().is_empty())
						. unwrap_or_else(|| format!("Desktop {}", list.len() + 1))
					);
					list.push(Desktop { id, name });
				}
			}
		}

		let current_id = (
			read_value(VD_KEY, "CurrentVirtualDesktop")
			. and_then(|(_, b)| GUID::from_bytes(&b))
		);

		if list.is_empty() {
			list.push(Desktop {
				id: current_id.unwrap_or(GUID::ZERO),
				name: "Desktop 1".to_string(),
			});
		}

		let current = (
			current_id
			. and_then(|id| list.iter().position(|d| d.id == id))
			. unwrap_or(0)
		);

		Desktops {
			list,
			current,
			vdm: Vdm::new(),
		}
	}

	/// Re-read the active desktop id from the registry. Cheap and callable right
	/// before switching, so the hotkey count is correct even if the user moved
	/// between desktops while the overlay was up.
	pub fn refresh_current(&mut self) {
		if let Some((_, b)) = read_value(VD_KEY, "CurrentVirtualDesktop") {
			if let Some(id) = GUID::from_bytes(&b) {
				if let Some(i) = self.list.iter().position(|d| d.id == id) {
					self.current = i;
				}
			}
		}
	}

	/// Returns (desktop index if it is one we know about, is on current desktop).
	/// Unknown desktop ids are treated as pinned windows and shown everywhere.
	pub fn classify(&self, hwnd: HWND) -> (Option<usize>, bool) {
		match &self.vdm {
			Some(vdm) => {
				let id = vdm.window_desktop(hwnd);
				let idx = id.and_then(|g| self.list.iter().position(|d| d.id == g));
				let on_current = vdm.on_current(hwnd).unwrap_or(idx == Some(self.current));
				(idx, on_current)
			}
			None => (Some(self.current), true),
		}
	}

	/// Switch the *actual* desktop to `target`, blocking until the shell has
	/// finished its transition. Returns false if no switch was necessary/possible.
	pub fn switch_to(&mut self, target: usize) -> bool {
		if target >= self.list.len() {
			return false;
		}
		self.refresh_current();
		let cur = self.current;
		if cur == target {
			return false;
		}
		let (vk, steps) = if target > cur {
			(VK_RIGHT as u8, target - cur)
		} else {
			(VK_LEFT as u8, cur - target)
		};
		for _ in 0..steps {
			send_win_ctrl(vk);
			std::thread::sleep(std::time::Duration::from_millis(320));
		}
		self.current = target;
		// Let the shell finish animating / uncloaking windows.
		std::thread::sleep(std::time::Duration::from_millis(220));
		true
	}
}

fn send_win_ctrl(vk: u8) {
	unsafe {
		keybd_event(VK_LWIN, 0, 0, 0);
		keybd_event(VK_CONTROL, 0, 0, 0);
		keybd_event(vk, 0, KEYEVENTF_EXTENDEDKEY, 0);
		keybd_event(vk, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
		keybd_event(VK_CONTROL, 0, KEYEVENTF_KEYUP, 0);
		keybd_event(VK_LWIN, 0, KEYEVENTF_KEYUP, 0);
	}
}

/* ------------------------------------------------------------------ */
/* Registry helpers													*/
/* ------------------------------------------------------------------ */

fn read_value(subkey: &str, name: &str) -> Option<(u32, Vec<u8>)> {
	unsafe {
		let sub = wide(subkey);
		let mut key: HKEY = 0;
		if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_READ, &mut key) != ERROR_SUCCESS {
			return None;
		}
		let nm = wide(name);
		let mut ty: u32 = 0;
		let mut size: u32 = 0;
		let mut rc = RegQueryValueExW(
			key,
			nm.as_ptr(),
			core::ptr::null_mut(),
			&mut ty,
			core::ptr::null_mut(),
			&mut size,
		);
		if rc != ERROR_SUCCESS || size == 0 {
			RegCloseKey(key);
			return None;
		}
		let mut buf = vec![0u8; size as usize + 2];
		let mut got = buf.len() as u32;
		rc = RegQueryValueExW(
			key,
			nm.as_ptr(),
			core::ptr::null_mut(),
			&mut ty,
			buf.as_mut_ptr(),
			&mut got,
		);
		RegCloseKey(key);
		if rc != ERROR_SUCCESS {
			return None;
		}
		buf.truncate(got as usize);
		Some((ty, buf))
	}
}

fn read_string(subkey: &str, name: &str) -> Option<String> {
	let (ty, bytes) = read_value(subkey, name)?;
	if ty != REG_SZ && ty != 2 {
		return None;
	}
	let units: Vec<u16> = (
		bytes
		. chunks_exact(2)
		. map(|c| u16::from_le_bytes([c[0], c[1]]))
		. collect()
	);
	Some(from_wide(&units))
}
