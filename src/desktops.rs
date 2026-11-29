//! Virtual desktop discovery and switching.
//!
//! The documented `IVirtualDesktopManager` COM interface tells us which desktop
//! each window belongs to. The *ordering* and *names* of the desktops are not
//! exposed publicly, but Explorer stores them in per-user registry values that
//! are stable across Windows builds, so those are read directly.
//!
//! Switching desktops has no public API at all. The shell's internal manager
//! exposes `SwitchDesktop`, which switches *without* the slide animation. Its
//! interface id and vtable layout change between Windows builds, so the build
//! number selects a known layout and everything is validated before use. If
//! that path is unavailable the shell's own `Win+Ctrl+Left/Right` shortcut is
//! used instead (which does animate).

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

/// Switches desktops through the shell's internal manager. `SwitchDesktop`
/// there is the non-animated variant (the shell's own hotkey calls
/// `SwitchDesktopWithAnimation`), which is what lets the overlay keep its
/// reverse animation and still hand over to the target desktop instantly.
pub struct InstantSwitcher {
	mgr: *mut c_void,
	desktop_iid: GUID,
	/// `IVirtualDesktop::GetId` is only known to be at this vtable slot on
	/// Windows 11 (22621+); on Windows 10 the object is selected by index only.
	verify_guid: bool,
}

impl InstantSwitcher {
	fn create() -> Option<InstantSwitcher> {
		let build = windows_build();
		let (mgr_iid, desktop_iid) = if build >= 26100 {
			(IID_VDMGR_26100, IID_VDESKTOP_22621)
		} else if build >= 22621 {
			(IID_VDMGR_22621, IID_VDESKTOP_22621)
		} else if build >= 22000 {
			(IID_VDMGR_22000, IID_VDESKTOP_22621)
		} else if build >= 19041 {
			(IID_VDMGR_19041, IID_VDESKTOP_WIN10)
		} else {
			return None;
		};

		unsafe {
			let mut shell_unknown: *mut c_void = core::ptr::null_mut();
			// The ImmersiveShell is an out-of-process server.
			let hr = CoCreateInstance(
				&CLSID_ImmersiveShell,
				core::ptr::null_mut(),
				CLSCTX_LOCAL_SERVER,
				&IID_IUnknown,
				&mut shell_unknown,
			);
			if hr < 0 || shell_unknown.is_null() {
				return None;
			}

			let mut shell: *mut c_void = core::ptr::null_mut();
			let hr = com_query_interface(shell_unknown, &IID_IServiceProvider, &mut shell);
			com_release(shell_unknown);
			if hr < 0 || shell.is_null() {
				return None;
			}

			let mut mgr: *mut c_void = core::ptr::null_mut();
			let query_service: unsafe extern "system" fn(
				*mut c_void,
				*const GUID,
				*const GUID,
				*mut *mut c_void,
			) -> HRESULT = core::mem::transmute(com_slot(shell, 3));
			let hr = query_service(
				shell,
				&CLSID_VirtualDesktopManagerInternal,
				&mgr_iid,
				&mut mgr,
			);
			com_release(shell);
			if hr < 0 || mgr.is_null() {
				return None;
			}

			// Validate the vtable before ever calling a mutating method.
			let count = manager_count(mgr);
			if !(1..=512).contains(&count) {
				com_release(mgr);
				return None;
			}

			crate::ui::debug_log(&format!(
				"instant desktop switch available (build {build}, {count} desktops)"
			));
			Some(InstantSwitcher {
				mgr,
				desktop_iid,
				verify_guid: build >= 22621,
			})
		}
	}

	fn switch_to_index(&self, index: usize, expected: &GUID) -> bool {
		unsafe {
			let mut array: *mut c_void = core::ptr::null_mut();
			let get_desktops: unsafe extern "system" fn(
				*mut c_void,
				*mut *mut c_void,
			) -> HRESULT = core::mem::transmute(com_slot(self.mgr, 7));
			if get_desktops(self.mgr, &mut array) < 0 || array.is_null() {
				return false;
			}

			let get_count: unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT =
				core::mem::transmute(com_slot(array, 3));
			let mut count = 0i32;
			let hr = get_count(array, &mut count);
			if hr < 0 || count <= 0 {
				com_release(array);
				return false;
			}

			let get_at: unsafe extern "system" fn(
				*mut c_void,
				i32,
				*const GUID,
				*mut *mut c_void,
			) -> HRESULT = core::mem::transmute(com_slot(array, 4));

			// Prefer the registry index, but do not trust it blindly: the internal
			// order can differ from the registry snapshot if a desktop was created
			// or removed elsewhere. Verify the object's GUID and, if needed,
			// search the whole array for the right one.
			let mut desktop: *mut c_void = core::ptr::null_mut();
			if (
				(index as i32) < count
				&& get_at(array, index as i32, &self.desktop_iid, &mut desktop) < 0
			) {
				desktop = core::ptr::null_mut();
			}
			if self.verify_guid && !desktop.is_null() {
				if let Some(id) = desktop_guid(desktop) {
					if id != *expected {
						com_release(desktop);
						desktop = core::ptr::null_mut();
					}
				}
			}
			if self.verify_guid && desktop.is_null() {
				for i in 0..count {
					let mut candidate: *mut c_void = core::ptr::null_mut();
					if get_at(array, i, &self.desktop_iid, &mut candidate) < 0
						|| candidate.is_null()
					{
						continue;
					}
					if desktop_guid(candidate) == Some(*expected) {
						desktop = candidate;
						break;
					}
					com_release(candidate);
				}
			}
			com_release(array);
			if desktop.is_null() {
				return false;
			}

			let switch_desktop: unsafe extern "system" fn(
				*mut c_void,
				*mut c_void,
			) -> HRESULT = core::mem::transmute(com_slot(self.mgr, 9));
			let hr = switch_desktop(self.mgr, desktop);
			com_release(desktop);
			hr >= 0
		}
	}

}

impl Drop for InstantSwitcher {
	fn drop(&mut self) {
		unsafe {
			com_release(self.mgr);
		}
	}
}

unsafe fn desktop_guid(desktop: *mut c_void) -> Option<GUID> {
	let get_id: unsafe extern "system" fn(*mut c_void, *mut GUID) -> HRESULT = (
		core::mem::transmute(com_slot(desktop, 4))
	);
	let mut id = GUID::ZERO;
	if get_id(desktop, &mut id) >= 0 {
		Some(id)
	} else {
		None
	}
}

unsafe fn manager_count(mgr: *mut c_void) -> i32 {
	let get_count: unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT =
		core::mem::transmute(com_slot(mgr, 3));
	let mut count = 0i32;
	if get_count(mgr, &mut count) < 0 {
		-1
	} else {
		count
	}
}

pub struct Desktops {
	pub list: Vec<Desktop>,
	pub current: usize,
	pub vdm: Option<Vdm>,
	instant: Option<InstantSwitcher>,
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
			instant: InstantSwitcher::create(),
		}
	}

	/// Re-read the active desktop id from the registry. Cheap and callable right
	/// before switching, so the hotkey count is correct even if the user moved
	/// between desktops while the overlay was up.
	pub fn refresh_current(&mut self) {
		if let Some(id) = current_desktop_id() {
			if let Some(i) = self.list.iter().position(|d| d.id == id) {
				self.current = i;
			}
		}
	}

	/// True when desktops can be switched instantly, without the shell's slide
	/// animation. The overlay only plays its reverse animation when this is the
	/// case; otherwise it dismisses itself immediately and lets the animated
	/// switch be the single transition.
	pub fn has_instant_switch(&self) -> bool {
		self.instant.is_some()
	}

	/// Wallpaper for a desktop. Windows 11 stores per-desktop wallpapers in the
	/// desktop's registry key; when a desktop has none (the common case) the
	/// current user wallpaper is used.
	pub fn wallpaper_path(&self, index: usize) -> Option<String> {
		let desktop = self.list.get(index)?;
		let key = format!("{VD_DESKTOPS_KEY}\\{}", desktop.id.registry_string());
		if let Some(path) = read_string(&key, "Wallpaper") {
			let path = expand_env(path.trim());
			if is_file(&path) {
				return Some(path);
			}
		}
		let path = expand_env(read_string("Control Panel\\Desktop", "Wallpaper")?.trim());
		if is_file(&path) {
			Some(path)
		} else {
			None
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

		if self.try_instant_switch(target) {
			return true;
		}

		crate::ui::debug_log("desktop switch: instant path failed, using hotkeys");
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
		crate::ui::debug_log(&format!("desktop switch: hotkeys ({steps} step(s))"));
		// Let the shell finish animating / uncloaking windows.
		std::thread::sleep(std::time::Duration::from_millis(220));
		true
	}

	/// Try the non-animated switch twice: the cached shell object can be left
	/// disconnected (for example after Explorer restarts), so on failure it is
	/// dropped and rebuilt before falling back to the animated hotkey path.
	fn try_instant_switch(&mut self, target: usize) -> bool {
		let wanted = self.list[target].id;
		for attempt in 0..2 {
			let ok = (
				self
				. instant
				. as_ref()
				. is_some_and(|instant| instant.switch_to_index(target, &wanted))
			);
			if ok {
				// Wait for Explorer to publish the new current desktop, then give
				// DWM a moment to uncloak the target desktop's windows.
				for _ in 0..80 {
					if current_desktop_id() == Some(wanted) {
						break;
					}
					std::thread::sleep(std::time::Duration::from_millis(5));
				}
				self.current = target;
				crate::ui::debug_log("desktop switch: instant");
				std::thread::sleep(std::time::Duration::from_millis(45));
				return true;
			}
			if attempt == 0 {
				self.instant = InstantSwitcher::create();
			}
		}
		false
	}

}

fn current_desktop_id() -> Option<GUID> {
	read_value(VD_KEY, "CurrentVirtualDesktop").and_then(|(_, b)| GUID::from_bytes(&b))
}

fn is_file(path: &str) -> bool {
	!path.is_empty() && std::path::Path::new(path).is_file()
}

fn expand_env(value: &str) -> String {
	if !value.contains('%') {
		return value.to_string();
	}
	unsafe {
		let src = wide(value);
		let mut buf = vec![0u16; 2048];
		let n = ExpandEnvironmentStringsW(src.as_ptr(), buf.as_mut_ptr(), buf.len() as u32);
		if n > 0 && n as usize <= buf.len() {
			from_wide(&buf[..(n as usize).saturating_sub(1)])
		} else {
			value.to_string()
		}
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
