//! taskview2 – a spatial, pure-Rust take on the Windows Task View.
#![windows_subsystem = "windows"]

mod desktops;
mod draw;
mod ffi;
mod layout;
mod thumbs;
mod topwin;
mod ui;
mod util;
mod wallpaper;

use ffi::*;
use util::wide;

/// Keeps the COM apartment alive for the process lifetime.
struct Com(bool);

impl Com {
	fn init() -> Com {
		let hr = unsafe { CoInitializeEx(core::ptr::null_mut(), COINIT_APARTMENTTHREADED) };
		Com(hr >= 0)
	}
}

impl Drop for Com {
	fn drop(&mut self) {
		if self.0 {
			unsafe { CoUninitialize() };
		}
	}
}

fn main() {
	let args: Vec<String> = std::env::args().skip(1).collect();
	let mut settings = ui::Settings::default();
	let mut list = false;
	let mut i = 0;
	while i < args.len() {
		let arg = args[i].as_str();
		let mut take = |name: &str| -> Option<String> {
			if i + 1 < args.len() {
				i += 1;
				Some(args[i].clone())
			} else {
				eprintln!("{name} needs a value");
				None
			}
		};
		match arg {
			"--list" | "-l" => list = true,
			"--desktop" | "-d" => {
				if let Some(v) = take(arg) {
					if let Ok(n) = v.parse::<usize>() {
						settings.start_view = Some(n.saturating_sub(1));
					}
				}
			}
			"--duration" => {
				if let Some(v) = take(arg) {
					if let Ok(n) = v.parse::<f64>() {
						settings.duration_ms = n.clamp(60.0, 5000.0);
					}
				}
			}
			"--hold" => {
				if let Some(v) = take(arg) {
					if let Ok(n) = v.parse::<f64>() {
						settings.hold_ms = n.clamp(0.0, 5000.0);
					}
				}
			}
			"--gap" => {
				if let Some(v) = take(arg) {
					if let Ok(n) = v.parse::<f64>() {
						settings.gap = n.clamp(0.0, 200.0);
					}
				}
			}
			"--strip" => {
				if let Some(v) = take(arg) {
					if let Ok(n) = v.parse::<f64>() {
						settings.strip_w = n.clamp(140.0, 800.0);
					}
				}
			}
			"--help" | "-h" => {
				print_help();
				return;
			}
			_ => {
				eprintln!("unknown argument: {arg}");
				print_help();
				return;
			}
		}
		i += 1;
	}

	unsafe {
		SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
	}

	let com = Com::init();

	if list {
		print_list();
		drop(com);
		return;
	}

	if let Err(err) = ui::run(settings) {
		show_error(&err);
		std::process::exit(1);
	}
	drop(com);
}

fn print_help() {
	println!(
		"taskview2 {}\n\
		 A spatial task switcher.\n\n\
		 USAGE:\n	taskview2 [OPTIONS]\n\n\
		 OPTIONS:\n\
		 \x20   -l, --list			print desktops and windows, then exit\n\
		 \x20   -d, --desktop <N>	 open showing desktop N (1 based)\n\
		 \x20	   --duration <ms>   animation duration (default 420)\n\
		 \x20	   --hold <ms>	   pause before the intro animation (default 80)\n\
		 \x20	   --gap <px>		space between thumbnails (default 24)\n\
		 \x20	   --strip <px>	  width of the desktop strip (default 300)\n\
		 \x20   -h, --help			show this help\n",
		env!("CARGO_PKG_VERSION")
	);
}

fn print_list() {
	let desktops = desktops::Desktops::load();
	println!(
		"virtual desktop manager: {}",
		if desktops.vdm.is_some() {
			"available"
		} else {
			"unavailable"
		}
	);
	println!("desktops ({}):", desktops.list.len());
	for (i, d) in desktops.list.iter().enumerate() {
		println!(
			"  [{}] {:<24} {}{}",
			i + 1,
			d.name,
			d.id.registry_string(),
			if i == desktops.current {
				"  <- current"
			} else {
				""
			}
		);
	}

	let scan = topwin::scan(&desktops, std::process::id(), unsafe { GetConsoleWindow() });
	println!("\nwindows ({}):", scan.windows.len());
	for (i, w) in scan.windows.iter().enumerate() {
		let desk = match w.desktop {
			Some(d) => format!("{}", d + 1),
			None => "pinned".to_string(),
		};
		println!(
			"  {:2}. hwnd=0x{:08X} desk={:<6} iconic={:<5} cloaked={:<5} current={:<5} {:>5.0}x{:<5.0} at {:>6.0},{:<6.0} class={:<32} title={}",
			i + 1,
			w.hwnd,
			desk,
			w.iconic,
			w.cloaked,
			w.on_current,
			w.rect.w(),
			w.rect.h(),
			w.rect.left,
			w.rect.top,
			w.class,
			w.title
		);
	}

	if !scan.skipped.is_empty() {
		println!("\nignored top level windows ({}):", scan.skipped.len());
		for s in &scan.skipped {
			println!(
				"  - {:<20} pid={:<6} class={:<34} title={}",
				s.reason, s.pid, s.class, s.title
			);
		}
	}
}

fn show_error(message: &str) {
	let text = wide(&format!("taskview2 could not start:\n\n{message}"));
	let caption = wide("taskview2");
	unsafe {
		MessageBoxW(
			0,
			text.as_ptr(),
			caption.as_ptr(),
			0x10, /* MB_ICONERROR */
		);
	}
}
