# ImmersiveExposé

A spatial, Task View–like window switcher for Windows, written in pure Rust with
**no third-party crates** — just a small hand-written Win32 layer.

![ImmersiveExposé](docs/screenshot.png)

## AI use disclosure

This is not a project, this is just a fix to a problem I have with Windows.
So I don't want to spend any time on this, I just want the problem to be fixed.
This program is 100% coded by an agent and I never read the code.
I'm not saying it's a good thing to do with any project, but as I said,
this is not a project.

## What problem does it solve?

Windows's Task View is basically useless, and I'll tell you why.
The main reason is that Alt-Tab exists and Task View is not different enough.

Problems:
1. Task View still needs you to use a two-key shortcut exactly next to Alt-Tab
to open. While every other OS has hotcorners.
2. Task View displays virtual desktops, that's one thing Alt-Tab does not.
But you can't easily switch to another desktop and remain in Task View. Either
you use the key shortcut and you get an animation outside of Task View, or you
click a desktop but then you're not on your target window and need to open it
again.
3. Task View orders by recent, it does not place windows near their real
positions, so you can't use that information to find your windows. That's the
same order as Alt-Tab, if I knew their positions recent-wise, I'd use Alt-Tab.
4. Task View resizes all windows to the same size so you can't use that
information either to find your window. Same, Alt-Tab does the same, I don't
need Alt-Tab 2.

Solutions?:
1. ✅ Can be solved with [TaskViewHotCorner](https://github.com/e544a064/TaskViewHotCorner),
yay, 1 problem solved
2. ❌ Can be solved with [TaskViewHotCorner](https://github.com/e544a064/TaskViewHotCorner)'s
scroll wheel feature on Task View. Actually no, because if you have many
windows, you need to scroll on Task View to see more windows...
3. ❌ Can't be fixed
4. ❌ Can't be fixed

So yeah, the real solution is, re-create task view but correctly.

## What it does

The program lives in the notification area and opens a full-screen overlay on
**every monitor** - from the **top-left hot corner** or from its tray menu. Each
monitor gets its own view of only the windows that sit on it, shown as **live
DWM thumbnails**:

* Thumbnails start **exactly where their windows are**, at their real size and
  with the same stacking order.
* Every monitor has its own **view**: its own packed layout, wallpaper crop and
  left-hand strip, showing only the windows that live on that monitor. A window
  that straddles screens belongs to the one it covers most. Monitors keep their
  own DPI scaling, so a 5K portrait screen and a 1440p one both look right.
* Windows **minimised into the notification area** are left out. Closing an app
  to its tray icon drops its taskbar and virtual-desktop association, which is
  how it is told apart from a normally minimised window; those are still shown,
  the way Task View shows them.
* Every preview uses the desktop's **wallpaper** — the main view and each
  left-hand miniature. Per-desktop wallpapers are used where Windows stores
  one, otherwise the current wallpaper. Each one is laid out exactly like the
  real desktop (Windows' own fit setting, including its fill crop), then dimmed
  once at load, so it is present in the very first frame, sits where the real
  wallpaper sits, and is only copied where the frame actually changes.
* They then animate (ease-in/ease-out) into a packed layout that satisfies, in
  priority order:
  1. every thumbnail is fully visible and nothing overlaps;
  2. one single scale factor is used, so relative window sizes are preserved
     (a small Explorer stays small next to a big Firefox);
  3. the thumbnails are as large as possible;
  4. they move as little as possible — the layout tries to keep each thumbnail
     near the window it stands for.
* Virtual desktops are shown **on the left as live miniature previews**: every
  card is a scaled copy of the exact layout you would get after navigating to
  that desktop, with live window thumbnails inside. The card for the desktop
  being viewed is highlighted, and the real current desktop is marked.
* **Mouse wheel** (or ← / →) switches the view to the previous/next virtual
  desktop, without switching the actual desktop. Windows on other desktops are
  shown live too.
* **Click a card** to preview that desktop. **Click a window inside a
  miniature** of another desktop and the miniature **zooms up to fill the
  screen** while its window thumbnails fly to their real positions, then that
  desktop is switched to instantly and the window is focused in one go.
* **Drag a window thumbnail** — from the main view or from inside a desktop
  miniature — onto another desktop card to move the window to that desktop.
  Nothing navigates: the overlay stays on the same view, the main view
  re-packs with an ease-in-out transition when the moved window enters or
  leaves it, and the miniature previews update immediately.
* **Hover a window thumbnail** to reveal a close button in its title row
  (titles now sit above the thumbnails). Clicking it closes that window
  without leaving the overlay. If the app shows a confirmation dialog, the
  overlay gets out of the way after a moment.
* **Clicking a thumbnail** reverses the animation (the clicked thumbnail is
  raised above the other windows, which keep their normal stacking), then the
  app exits and the corresponding window is focused - switching virtual
  desktops first if necessary. Minimised windows are restored. When the chosen window
  lives on another virtual desktop, the desktop switch happens **instantly**
  just as the animation lands, so the thumbnails turn into the real windows
  with no separate desktop-slide transition in between.
* **Esc** or **right-click** plays the reverse animation and closes the overlay
  without changing focus. Clicking the **background** does the same, except
  that it lands on the desktop being viewed: scroll to another desktop and
  click its wallpaper, and the overlay closes onto that desktop (with the same
  instant switch as a window click).

## Hot corner and tray

With no arguments `ImmersiveExposé` starts as a small resident utility: a
notification-area icon plus a hot corner in the top-left of whichever monitor
the pointer is on. (It shows up as **ImmersiveExposé** in the tray.)

* Resting the pointer in the corner opens the overlay on every monitor. The
  overlay **starts loading as soon as the pointer settles there**, so the
  400 ms dwell and the loading overlap: it appears 400 ms after entry, or as
  soon as the build finishes if that takes longer. Moving the pointer away
  before it appears cancels the open (a quick pass through does nothing). The
  corner is 4 px at 96 DPI, scaled by that monitor's DPI, and works on any
  monitor - including ones left of or above the primary display.
* Nothing happens while the pointer is **hidden or suppressed** (fullscreen
  video, games) or while a mouse button is held (dragging a window).
* After an opening the pointer must **leave the corner** before it can open
  again, and there is a 1200 ms cooldown. If the program starts with the pointer
  already in the corner, it waits for it to leave first.
* **Double-click** the tray icon to open the overlay. **Right-click** for
  *Open ImmersiveExposé*, *Pause hot corner detection* (checkable) and *Exit*.
  While paused the icon turns grey and the tooltip says so; the pause is not
  kept across restarts, and resuming while the pointer is in the corner requires
  leaving it first.
* Only one copy runs: starting the executable again asks the running instance to
  open the overlay, then exits, so no second tray icon ever appears.
* The icon is drawn at runtime, and is re-added automatically if Explorer
  restarts.

`--once` skips the tray and the hot corner and opens the overlay immediately,
which is handy if you prefer to bind it to a keyboard shortcut.

## Build

Requires Rust 1.82+ on Windows and either the MSVC toolchain (Visual Studio
Build Tools with the C++ workload) or MinGW-w64 (the `x86_64-pc-windows-gnu`
target).

```powershell
cargo build --release
# or, to pick a working linker automatically:
.\build.ps1
```

The result is one self-contained executable (~510 KB). `.cargo/config.toml`
enables the static CRT, so the exe needs no redistributable and no DLLs of its
own; it only imports DLLs that ship with Windows.

### Releases

Pushing a tag that starts with `v` runs `.github/workflows/release.yml` on a
Windows runner: it tests, lints and builds the static-CRT executable, then
attaches `ImmersiveExpose-<tag>-windows-x64.zip` (the exe, this README, the
license and a SHA-256 checksum) to a new GitHub release.

```powershell
git tag v0.1.0
git push origin v0.1.0
```

The workflow can also be started by hand (Actions → Release → Run
workflow) for an existing tag; running it again replaces the assets of the
release that is already published.

### Diagnostics

```powershell
ImmersiveExposé --list      # desktops, windows and why other windows were ignored
```

```
OPTIONS
  -l, --list                  print desktops and windows, then exit
  -d, --desktop <N>           open showing desktop N (1 based)
      --once                  open the overlay now, then exit (no tray)
      --duration <ms>         animation duration (default 420)
      --hold <ms>             pause before the intro animation (default 80)
      --gap <px>              space between thumbnails (default 24)
      --strip <px>            width of the desktop strip (default 300)
      --hotcorner-delay <ms>     dwell before opening (default 400)
      --hotcorner-cooldown <ms>  minimum time between openings (default 1200)
      --hotcorner-size <px>      corner size at 96 DPI (default 4)
  -h, --help                  show help
```

Set the `IMMERSIVE_DEBUG` environment variable to a file path to log the computed
layout (scale, positions, original positions) for every view.

## How the layout is computed

For every window we know its rectangle. The solver receives, per window, the
scaled size and the original centre ("home"), plus the usable area next to the
desktop strip.

The maximum scale is found by binary search. For a candidate scale several
packers build a non-overlapping arrangement:

1. **Greedy nearest-home** — place rectangles largest first, at the free
   candidate position closest to their home. Candidates come from the edges of
   already placed rectangles and the workspace corners, which produces flush,
   grid-like packings and keeps movement small.
2. **Size-aware line packing** — group windows into rows (tallest first) or
   columns (widest first), order each line by the windows' original positions
   and place each line near its members' homes. This is what turns several
   maximised windows into a tidy grid.
3. **Spatial shelf packing** — rows/columns ordered purely by original position,
   a fallback when sizes are very mixed.

The valid layout with the least total movement wins. At the winning scale a
force-directed **relaxation** then pulls every rectangle towards its home while
pushing overlapping neighbours apart, seeded from the conventional layouts; if
the relaxed result is valid and moved less, it is used. Finally each rectangle
is slid towards its home as far as it can go without overlapping anything.

Thumbnails are never scaled above 1:1 — the overlay never magnifies a window
bigger than it really is.

The same solver builds every desktop preview card in the left strip: the
resulting layout is scaled down as a whole, so a miniature is literally the
view you get after navigating there.

Unit tests cover the invariants (all inside, no overlap, common scale,
order-independent random cases) and the quality of typical arrangements.

## How the animation works

DWM thumbnails are drawn by the compositor; the app updates their destination
rectangles every frame and calls `DwmFlush()` to stay in sync with vsync.
Positions are interpolated with a cubic ease-in-out. The intro starts from the
windows' real rectangles (with an optional short hold so you can see that
starting state); the reverse animation returns every thumbnail to its window's
rectangle, so hiding the overlay at the end is seamless. Cross-desktop view
changes fade the new thumbnails in via the DWM thumbnail opacity. Minimised
windows are handled separately: during the opening slide they start fully
transparent and reach full opacity as the animation lands, instead of popping
into existence at their restored position. A view switch fades them with the
other thumbnails, and the closing animation fades them back out — except the
window being restored, which stays opaque. Where DWM cannot supply a thumbnail,
the `PrintWindow` snapshot is alpha-blended by hand with the same curve.

The background, wallpaper and left strip only change when the view or the hover
state does, so they are painted once into cached bitmaps (the strip on its own,
since it moves). Each frame compares the current state with the last painted one
and invalidates only the rectangles that differ: thumbnail borders and titles,
the sliding strip, snapshot thumbnails. The cached layers are blitted through
that clip, so an animation frame copies a few small bands instead of the whole
screen. Painting goes straight into the window's DWM-managed surface (no extra
full-screen buffer), followed by `GdiFlush()` and `DwmFlush()` to stay in sync
with vsync.

The opening animation also slides the **desktop strip in from the left edge**,
with the live thumbnails inside it, and pushes the **taskbar** down off the
screen. The reverse animation mirrors both: the strip leaves to the left while
the taskbar rises back into its real place, so the hand-off when the overlay
disappears is exact. A view switch (wheel / arrow keys) does not repeat those
slides.

Both animations keep the real stacking order. Window thumbnails are registered
bottom first from the window z-order, and the taskbar is registered at the same
place in that stack as the real bar: above normal windows, below anything that
covers it (a topmost fullscreen game, for instance). The bar itself is a still
captured just before the overlay appears, painted by a helper window that the
overlay thumbnails - a live thumbnail of the taskbar is not usable, because the
shell hides the bar once a fullscreen window is up and the thumbnail then renders
nothing. In the closing animation the clicked window is raised above the other
windows (but the taskbar keeps its place), so the selection stays visible while
everything flies back.

Clicking a window inside a *miniature* of another desktop uses a dedicated
"dive" transition. The current desktop's windows slide off as one sheet through
the top when the target desktop is later in the list (and through the bottom
when it is earlier), the strip slides away with the target miniature's
wallpaper, and the target desktop's windows fly out of the miniature to the
windows' real rectangles, with the clicked one raised on top. Each of those
windows gets its own thumbnail copy for the flight, so the miniature keeps its
previews as they leave. On the other monitors the same two sheets cross: their
current windows leave through the same edge while the target desktop's windows
come in from the opposite one, so nothing pops in at the switch. The wallpaper
of the main view never moves, and the windows and taskbar are stacked and
brought back exactly like the ordinary close animation, so the bar slides into
its real place under the incoming windows. The instant desktop switch at the
end reveals the real windows exactly where they landed.

Wallpapers are decoded once per desktop with GDI+ and laid out the way Windows
lays out the desktop wallpaper (`HKCU\Control Panel\Desktop\WallpaperStyle`:
fill, fit, stretch, centre or tile). The fill crop matters: Windows centres it
horizontally but anchors it one third of the overflow from the top, so a plain
centred crop makes the wallpaper jump when the overlay opens. The result is
pre-dimmed against the overlay background, so drawing one is a plain `BitBlt`
instead of a full-screen `AlphaBlend`. The miniatures use a pre-scaled
quarter-size copy.

## Virtual desktops

* Window membership comes from the documented `IVirtualDesktopManager` COM
  interface.
* The ordered desktop list and desktop names are read from Explorer's
  `HKCU\...\Explorer\VirtualDesktops` registry values, which are stable across
  Windows builds.
* Switching desktops uses the shell's internal
  `IVirtualDesktopManagerInternal::SwitchDesktop`, which switches **without**
  the slide animation (the shell's own hotkey calls a separate
  `SwitchDesktopWithAnimation` method). The interface id and vtable layout
  change between Windows builds, so the build number selects a known layout;
  the object is validated with `GetCount`, the target desktop is matched by its
  GUID, and a failed call retries with a freshly created shell object before
  falling back to `Win+Ctrl+Left/Right`. In that fallback case the overlay
  dismisses itself immediately instead of playing the reverse animation first,
  so you still never get two transitions in a row. (The core approach mirrors
  [Ciantic/VirtualDesktopAccessor](https://github.com/Ciantic/VirtualDesktopAccessor),
  which uses the same non-animated `SwitchDesktop`.)

## Known limits / design notes

* **Windows only.** "Portable" here means a single self-contained `.exe`, not a
  cross-platform program; a Task View clone inherently needs Win32/DWM.
* Only the monitor under the cursor is covered. Windows on other monitors are
  included in the layout; their thumbnails start from the nearest visible
  position.
* The window list is a snapshot taken when the overlay opens; windows opened or
  closed while it is up are not tracked.
* Every miniature uses its own live DWM thumbnail per window. To keep resource
  usage bounded the app registers at most ~240 of them and draws simple
  silhouettes beyond that; the miniature layouts themselves are computed once
  from the same snapshot.
* DWM thumbnails are composited **above** the destination window's own painting,
  so the app draws title labels and borders in the gaps around the thumbnails
  rather than on top of them.
* The stacking order of DWM thumbnails follows the order in which they were
  registered, which is used to reproduce the real z-order and to raise the
  clicked thumbnail.
* Minimised windows use a `PrintWindow` snapshot when one can be captured;
  otherwise a DWM thumbnail is tried, and if that is unavailable too a
  placeholder card with the app icon is shown.
* Windows "pinned to all desktops" appear on every desktop view.
* Windows may refuse foreground activation when the app is started from a
  background process; clicking a thumbnail always selects it, while keyboard
  shortcuts need the overlay to be focused (it is when launched normally).
* Instant desktop switching and moving a window to another desktop rely on
  internal shell COM interfaces. They are version-gated and validated, with a
  keyboard-shortcut fallback for switching, but a future Windows update could
  still break them (the app then uses the fallback).
* The tray icon needs the standard Windows Explorer shell. The hot corner polls
  the pointer every 16 ms: idle CPU is negligible, but it does wake the CPU
  often, which matters on battery.
* Wallpaper layout follows Windows' `WallpaperStyle` (fill, fit, stretch,
  centre, tile); span is treated as fill on a single monitor, and animated
  (slideshow) wallpapers are shown as a still. A desktop without its own
  wallpaper entry falls back to the current user wallpaper.
* There is no desktop-creation or desktop-reordering UI; dragging a window
  only moves it to an existing desktop. ImmersiveExposé remains a switcher,
  not a replacement for the shell's full Task View.

## Source map

| file | purpose |
| --- | --- |
| `src/main.rs` | CLI, COM lifetime, diagnostics |
| `src/ffi.rs` | hand-written Win32/DWM/COM bindings and constants |
| `src/ui.rs` | overlay window, state machine, animation, input, painting |
| `src/layout.rs` | the layout solver (pure, unit-tested) |
| `src/desktops.rs` | virtual desktops: registry list, membership, switching |
| `src/topwin.rs` | top-level window enumeration and filtering |
| `src/tray.rs` | resident shell: tray icon, menu, hot corner polling |
| `src/hotcorner.rs` | the hot corner dwell/cooldown state machine (unit-tested) |
| `src/thumbs.rs` | DWM thumbnails and the capture fallback |
| `src/draw.rs` | GDI canvas, colours, fonts |
| `src/wallpaper.rs` | GDI+ wallpaper loading, pre-cropping and blitting |
| `src/util.rs` | `Rect`, `GUID`, easing and colour helpers |

## Development

```powershell
# If your default host target has no C linker (e.g. MinGW only), add
# --target x86_64-pc-windows-gnu to the cargo commands below.
cargo test                     # layout invariants and random cases
cargo run -- --list
$env:IMMERSIVE_DEBUG="$PWD\layout.log"; cargo run
```

`tools/diff.py` compares a desktop screenshot with the overlay's first frame to
verify that thumbnails start exactly on their windows.
