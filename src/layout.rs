//! The thumbnail layout solver.
//!
//! Input: the real on-screen rectangles of a set of windows plus the region they
//! have to end up in. Output: a set of non-overlapping rectangles, all scaled by
//! one common factor, that are as large as possible while staying as close as
//! possible to the original window positions.
//!
//! The maximum scale is found by binary search. For a candidate scale several
//! packers are tried and the valid one that moved the windows least wins:
//!
//! 1. *Greedy nearest-home*: sort by area (largest first) and place every
//!    rectangle at the free candidate position closest to its original window
//!    centre. Candidate positions are generated from the edges of already
//!    placed rectangles plus the workspace corners, which naturally produces
//!    flush, grid-like packings.
//! 2. *Size-aware line packing*: group windows into rows (tallest first) or
//!    columns (widest first), keep the order inside each line spatial, and
//!    centre each line near its members' original positions. This is what makes
//!    several maximised windows turn into a tidy grid.
//! 3. *Spatial shelf packing*: rows/columns ordered purely by original
//!    position, used when sizes are so mixed that the size-aware grouping is
//!    wasteful.
//!
//! At the winning scale the layout is "polished": a force-directed relaxation
//! pulls each rectangle towards its original centre, resolving overlaps by
//! pushing neighbours apart. That reduces movement (and removes holes) while
//! keeping the layout valid.

use crate::util::Rect;

#[derive(Copy, Clone, Debug)]
pub struct Item {
	/// Real size of the window the thumbnail represents (unscaled).
	pub size: (f64, f64),
	/// Centre of the real window in screen space. The thumbnail wants to stay
	/// as close to this point as possible.
	pub anchor: (f64, f64),
}

#[derive(Clone, Debug)]
pub struct Solution {
	/// The common scale applied to every window (0 < scale <= 1).
	pub scale: f64,
	/// Final thumbnail rectangles, same order as the input items.
	pub rects: Vec<Rect>,
}

type Candidate = (f64, Vec<Rect>);

pub fn solve(items: &[Item], container: Rect, gap: f64) -> Solution {
	let n = items.len();
	if n == 0 {
		return Solution {
			scale: 1.0,
			rects: Vec::new(),
		};
	}

	let gap = gap.max(0.0);
	// Half the gap on every side keeps thumbnails `gap` apart from each other
	// and `gap / 2` away from the container border.
	let mut ws = container.inset(gap * 0.5);
	if ws.w() < 1.0 || ws.h() < 1.0 {
		ws = Rect::from_center(container.center().0, container.center().1, 1.0, 1.0);
	}

	let total_area: f64 = (
		items
		. iter()
		. map(|it| (it.size.0.max(1.0)) * (it.size.1.max(1.0)))
		. sum()
	);
	let area_scale = (ws.area() / total_area.max(1.0)).sqrt().clamp(0.0001, 1.0);

	// Fast path: the area bound is a hard upper bound for any packing, so if it
	// is feasible it is the answer.
	if let Some((_, rects)) = attempt(items, ws, gap, area_scale) {
		let rects = polish(items, ws, gap, area_scale, rects);
		return Solution {
			scale: area_scale,
			rects,
		};
	}

	let mut lo = 0.0001f64;
	let mut hi = area_scale;
	let mut best: Option<Candidate> = None;

	for _ in 0..20 {
		let mid = (lo + hi) * 0.5;
		if let Some((_, rects)) = attempt(items, ws, gap, mid) {
			lo = mid;
			best = Some((mid, rects));
		} else {
			hi = mid;
		}
		if hi - lo < 1e-4 {
			break;
		}
	}

	if best.is_none() {
		// Degenerate cases (absurdly many windows, tiny container): shrink
		// until something fits rather than giving up.
		let mut s = area_scale;
		for _ in 0..48 {
			s *= 0.8;
			if let Some((_, rects)) = attempt(items, ws, gap, s) {
				best = Some((s, rects));
				break;
			}
			if s < 1e-5 {
				break;
			}
		}
	}

	match best {
		Some((scale, rects)) => Solution {
			scale,
			rects: polish(items, ws, gap, scale, rects),
		},
		None => Solution {
			scale: 0.0,
			rects: vec![Rect::from_center(ws.center().0, ws.center().1, 0.0, 0.0); n],
		},
	}
}

/// Try one scale with every packer, keeping the layout with the least movement.
fn attempt(items: &[Item], ws: Rect, gap: f64, scale: f64) -> Option<Candidate> {
	candidates(items, ws, gap, scale)
		.into_iter()
		.min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
}

fn candidates(items: &[Item], ws: Rect, gap: f64, scale: f64) -> Vec<Candidate> {
	let mut out = Vec::new();
	if let Some(c) = greedy(items, ws, gap, scale) {
		out.push(c);
	}
	if let Some(c) = line_pack(items, ws, gap, scale, false) {
		out.push(c);
	}
	if let Some(c) = line_pack(items, ws, gap, scale, true) {
		out.push(c);
	}
	if let Some(c) = shelf(items, ws, gap, scale, false) {
		out.push(c);
	}
	if let Some(c) = shelf(items, ws, gap, scale, true) {
		out.push(c);
	}
	out
}

/// Relax from the best few conventional layouts (and from the raw homes), then
/// keep whichever result moved the windows least. Seeding from several quite
/// different packings lets the relaxation escape local minima.
fn polish(items: &[Item], ws: Rect, gap: f64, scale: f64, base: Vec<Rect>) -> Vec<Rect> {
	let mut seeds = candidates(items, ws, gap, scale);
	seeds.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

	let mut best_movement = movement(items, &base);
	let mut best = base;

	let seeds = if seeds.is_empty() {
		vec![(best_movement, best.clone())]
	} else {
		seeds
	};
	for (m, rects) in seeds.iter().take(3) {
		if *m < best_movement {
			best_movement = *m;
			best = rects.clone();
		}
		if let Some((rm, rr)) = relaxed(items, ws, gap, scale, Some(rects)) {
			if rm < best_movement {
				best_movement = rm;
				best = rr;
			}
		}
	}
	if let Some((rm, rr)) = relaxed(items, ws, gap, scale, None) {
		if rm < best_movement {
			best = rr;
		}
	}
	best
}

fn movement(items: &[Item], rects: &[Rect]) -> f64 {
	rects
	. iter()
	. zip(items)
	. map(|(r, it)| {
		let (cx, cy) = r.center();
		dist2((cx, cy), it.anchor).sqrt()
	})
	. sum()
}

/* ------------------------------------------------------------------ */
/* Helpers															 */
/* ------------------------------------------------------------------ */

fn home_of(item: &Item, outer: (f64, f64), ws: Rect) -> (f64, f64) {
	clamp_center(item.anchor, outer, ws)
}

fn clamp_center(c: (f64, f64), outer: (f64, f64), ws: Rect) -> (f64, f64) {
	let hw = outer.0 * 0.5;
	let hh = outer.1 * 0.5;
	let min_x = ws.left + hw;
	let max_x = ws.right - hw;
	let min_y = ws.top + hh;
	let max_y = ws.bottom - hh;
	let x = if min_x > max_x {
		(ws.left + ws.right) * 0.5
	} else {
		c.0.clamp(min_x, max_x)
	};
	let y = if min_y > max_y {
		(ws.top + ws.bottom) * 0.5
	} else {
		c.1.clamp(min_y, max_y)
	};
	(x, y)
}

fn fits(c: (f64, f64), outer: (f64, f64), ws: Rect) -> bool {
	let hw = outer.0 * 0.5;
	let hh = outer.1 * 0.5;
	c.0 - hw >= ws.left - 0.01
	&& c.0 + hw <= ws.right + 0.01
	&& c.1 - hh >= ws.top - 0.01
	&& c.1 + hh <= ws.bottom + 0.01
}

fn overlaps_at(c: (f64, f64), outer: (f64, f64), r: &Rect) -> bool {
	let hw = outer.0 * 0.5;
	let hh = outer.1 * 0.5;
	(c.0 - hw) < r.right - 0.01
	&& (r.left) < (c.0 + hw) - 0.01
	&& (c.1 - hh) < r.bottom - 0.01
	&& (r.top) < (c.1 + hh) - 0.01
}

fn collides_any(c: (f64, f64), outer: (f64, f64), placed: &[Rect]) -> bool {
	placed.iter().any(|r| overlaps_at(c, outer, r))
}

fn dist2(a: (f64, f64), b: (f64, f64)) -> f64 {
	(a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1)
}

fn outers(items: &[Item], scale: f64, gap: f64, ws: Rect) -> Option<Vec<(f64, f64)>> {
	let mut out = Vec::with_capacity(items.len());
	for it in items {
		let w = it.size.0 * scale + gap;
		let h = it.size.1 * scale + gap;
		if w > ws.w() + 0.01 || h > ws.h() + 0.01 {
			return None;
		}
		out.push((w, h));
	}
	Some(out)
}

fn homes(items: &[Item], outers: &[(f64, f64)], ws: Rect) -> Vec<(f64, f64)> {
	items
	. iter()
	. zip(outers)
	. map(|(it, o)| home_of(it, *o, ws))
	. collect()
}

fn build(
	centers: &[(f64, f64)],
	outers: &[(f64, f64)],
	homes: &[(f64, f64)],
	items: &[Item],
	scale: f64,
	gap: f64,
) -> Candidate {
	let movement = (
		centers
		. iter()
		. zip(homes)
		. map(|(c, h)| dist2(*c, *h).sqrt())
		. sum()
	);
	let rects = (
		centers
		. iter()
		. zip(items)
		. zip(outers)
		. map(|((c, it), o)| {
			Rect::from_center(
				c.0,
				c.1,
				(o.0 - gap).max(it.size.0 * scale * 0.5),
				(o.1 - gap).max(it.size.1 * scale * 0.5),
			)
		})
		. collect()
	);
	(movement, rects)
}

/* ------------------------------------------------------------------ */
/* Greedy nearest-home packing										 */
/* ------------------------------------------------------------------ */

fn greedy(items: &[Item], ws: Rect, gap: f64, scale: f64) -> Option<Candidate> {
	let mut best: Option<Candidate> = None;
	for kind in 0..4 {
		if let Some(candidate) = greedy_order(items, ws, gap, scale, kind) {
			if best.as_ref().is_none_or(|b| candidate.0 < b.0) {
				best = Some(candidate);
			}
		}
	}
	best
}

fn greedy_order(
	items: &[Item],
	ws: Rect,
	gap: f64,
	scale: f64,
	order_kind: usize,
) -> Option<Candidate> {
	let outers = outers(items, scale, gap, ws)?;
	let homes = homes(items, &outers, ws);
	let n = items.len();

	let mut order: Vec<usize> = (0..n).collect();
	order.sort_by(|&a, &b| {
		let cmp = match order_kind {
			0 => {
				let aa = outers[a].0 * outers[a].1;
				let ab = outers[b].0 * outers[b].1;
				ab.partial_cmp(&aa).unwrap_or(std::cmp::Ordering::Equal)
			}
			1 => (
				homes[a]
				. 1
				. partial_cmp(&homes[b].1)
				. unwrap_or(std::cmp::Ordering::Equal)
			),
			2 => (
				homes[a]
				. 0
				. partial_cmp(&homes[b].0)
				. unwrap_or(std::cmp::Ordering::Equal)
			),
			_ => {
				// outermost first, so the inner area can fill up last
				let ca = ws.center();
				let da = dist2(homes[a], ca);
				let db = dist2(homes[b], ca);
				db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
			}
		};
		cmp.then(a.cmp(&b))
	});

	let mut placed: Vec<Rect> = Vec::with_capacity(n);
	let mut centers: Vec<(f64, f64)> = vec![(0.0, 0.0); n];

	for &i in &order {
		let outer = outers[i];
		let home = homes[i];
		let mut best: Option<((f64, f64), f64)> = None;

		let consider = |c: (f64, f64), best: &mut Option<((f64, f64), f64)>| {
			let c = clamp_center(c, outer, ws);
			if !fits(c, outer, ws) || collides_any(c, outer, &placed) {
				return;
			}
			let d = dist2(c, home);
			if best.is_none_or(|(_, bd)| d < bd - 1e-9) {
				*best = Some((c, d));
			}
		};

		consider(home, &mut best);

		for p in &placed {
			let (pcx, pcy) = p.center();
			let xs = [p.left - outer.0 * 0.5, p.right + outer.0 * 0.5];
			let ys = [p.top - outer.1 * 0.5, p.bottom + outer.1 * 0.5];
			for x in xs {
				for y in [pcy, p.top + outer.1 * 0.5, p.bottom - outer.1 * 0.5] {
					consider((x, y), &mut best);
				}
			}
			for y in ys {
				for x in [pcx, p.left + outer.0 * 0.5, p.right - outer.0 * 0.5] {
					consider((x, y), &mut best);
				}
			}
		}
		for x in [ws.left + outer.0 * 0.5, ws.right - outer.0 * 0.5] {
			for y in [ws.top + outer.1 * 0.5, ws.bottom - outer.1 * 0.5] {
				consider((x, y), &mut best);
			}
		}
		if best.is_none() {
			best = scan_grid(outer, &placed, home, ws);
		}

		let (c, _) = best?;
		centers[i] = c;
		placed.push(Rect::from_center(c.0, c.1, outer.0, outer.1));
	}

	slide_toward_homes(&mut centers, &outers, &homes, ws, items.len());
	Some(build(&centers, &outers, &homes, items, scale, gap))
}

/// Dense scan used only when all structured candidates were rejected, keeping
/// the feasibility test generous so the binary search does not under-shoot.
fn scan_grid(
	outer: (f64, f64),
	placed: &[Rect],
	home: (f64, f64),
	ws: Rect,
) -> Option<((f64, f64), f64)> {
	let usable_w = (ws.w() - outer.0).max(0.0);
	let usable_h = (ws.h() - outer.1).max(0.0);
	let mut step = (outer.0.min(outer.1) * 0.3).max(16.0);
	while (usable_w / step + 1.0) * (usable_h / step + 1.0) > 2500.0 {
		step *= 1.5;
		if step > 4096.0 {
			break;
		}
	}
	let min_x = ws.left + outer.0 * 0.5;
	let min_y = ws.top + outer.1 * 0.5;
	let mut best: Option<((f64, f64), f64)> = None;
	let mut y = min_y;
	loop {
		let mut x = min_x;
		loop {
			if !collides_any((x, y), outer, placed) {
				let d = dist2((x, y), home);
				if best.is_none_or(|(_, bd)| d < bd) {
					best = Some(((x, y), d));
				}
			}
			if x + step > min_x + usable_w + 0.01 {
				break;
			}
			x = (x + step).min(min_x + usable_w);
		}
		if y + step > min_y + usable_h + 0.01 {
			break;
		}
		y = (y + step).min(min_y + usable_h);
	}
	best
}

/// Slide every rectangle towards its home as far as possible without creating
/// an overlap. Monotonically reduces movement, never invalidates the layout.
fn slide_toward_homes(
	centers: &mut [(f64, f64)],
	outers: &[(f64, f64)],
	homes: &[(f64, f64)],
	ws: Rect,
	_n: usize,
) {
	let n = centers.len();
	for _pass in 0..4 {
		let mut moved = false;
		for i in 0..n {
			let outer = outers[i];
			let home = homes[i];
			let cur = centers[i];
			let mut best = cur;
			let mut best_d = dist2(cur, home);

			let free = |c: (f64, f64)| -> bool {
				fits(c, outer, ws)
				&& !centers.iter().enumerate().any(|(j, other)| {
					j != i
					&& overlaps_at(
						c,
						outer,
						&Rect::from_center(other.0, other.1, outers[j].0, outers[j].1),
					)
				})
			};

			for k in 1..=12 {
				let t = k as f64 / 12.0;
				let c = clamp_center(
					(cur.0 + (home.0 - cur.0) * t, cur.1 + (home.1 - cur.1) * t),
					outer,
					ws,
				);
				if free(c) {
					let d = dist2(c, home);
					if d < best_d - 1e-9 {
						best = c;
						best_d = d;
					}
				}
			}
			for c in [(home.0, cur.1), (cur.0, home.1)] {
				let c = clamp_center(c, outer, ws);
				if free(c) {
					let d = dist2(c, home);
					if d < best_d - 1e-9 {
						best = c;
						best_d = d;
					}
				}
			}
			if best != cur {
				centers[i] = best;
				moved = true;
			}
		}
		if !moved {
			break;
		}
	}
}

/* ------------------------------------------------------------------ */
/* Size aware line packing											 */
/* ------------------------------------------------------------------ */

/// Group windows into lines by size (rows: tallest first, columns: widest
/// first), order the members of each line by their original position along it,
/// and place each line near its members' original position. This yields tidy
/// grids for equally sized windows while still respecting where things were.
fn line_pack(items: &[Item], ws: Rect, gap: f64, scale: f64, vertical: bool) -> Option<Candidate> {
	let n = items.len();
	let outers = outers(items, scale, gap, ws)?;
	let home = homes(items, &outers, ws);

	let main_size = |i: usize| if vertical { outers[i].1 } else { outers[i].0 };
	let cross_size = |i: usize| if vertical { outers[i].0 } else { outers[i].1 };
	let home_main = |i: usize| if vertical { home[i].1 } else { home[i].0 };
	let home_cross = |i: usize| if vertical { home[i].0 } else { home[i].1 };

	let (main_origin, main_len) = if vertical {
		(ws.top, ws.h())
	} else {
		(ws.left, ws.w())
	};
	let (cross_origin, cross_len) = if vertical {
		(ws.left, ws.w())
	} else {
		(ws.top, ws.h())
	};

	let mut order: Vec<usize> = (0..n).collect();
	order.sort_by(|&a, &b| {
		cross_size(b)
		. partial_cmp(&cross_size(a))
		. unwrap_or(std::cmp::Ordering::Equal)
		. then(a.cmp(&b))
	});

	// First-fit decreasing into lines.
	let mut lines: Vec<(Vec<usize>, f64)> = Vec::new();
	for &i in &order {
		let need = main_size(i);
		let mut fitted = false;
		for line in lines.iter_mut() {
			if line.1 + need <= main_len + 0.01 {
				line.0.push(i);
				line.1 += need;
				fitted = true;
				break;
			}
		}
		if !fitted {
			lines.push((vec![i], need));
		}
	}

	// Line thickness along the stacking axis.
	let mut thickness: Vec<f64> = (
		lines
		. iter()
		. map(|(members, _)| {
			members
			. iter()
			. map(|&i| cross_size(i))
			. fold(0.0f64, f64::max)
		})
		. collect()
	);

	// Order the lines so they follow the original vertical (or horizontal)
	// arrangement of their members.
	let mut line_order: Vec<usize> = (0..lines.len()).collect();
	line_order.sort_by(|&a, &b| {
		let ka = mean_of(&lines[a].0, home_cross);
		let kb = mean_of(&lines[b].0, home_cross);
		ka.partial_cmp(&kb)
		. unwrap_or(std::cmp::Ordering::Equal)
		. then(a.cmp(&b))
	});

	let total: f64 = line_order.iter().map(|&l| thickness[l]).sum();
	if total > cross_len + 0.01 {
		return None;
	}
	let mut cross = cross_origin + (cross_len - total) * 0.5;

	let mut centers = vec![(0.0, 0.0); n];
	for &l in &line_order {
		let mut members = lines[l].0.clone();
		members.sort_by(|&a, &b| {
			home_main(a)
			. partial_cmp(&home_main(b))
			. unwrap_or(std::cmp::Ordering::Equal)
			. then(a.cmp(&b))
		});
		let line_len: f64 = members.iter().map(|&i| main_size(i)).sum();
		let desired = mean_of(&members, home_main);
		let start = (desired - line_len * 0.5).clamp(
			main_origin,
			(main_origin + main_len - line_len).max(main_origin),
		);

		let mut main = start;
		for &i in &members {
			let (w, h) = outers[i];
			let (cw, ch) = if vertical {
				(cross + w * 0.5, main + h * 0.5)
			} else {
				(main + w * 0.5, cross + h * 0.5)
			};
			centers[i] = (cw, ch);
			main += main_size(i);
		}
		cross += thickness[l];
	}
	thickness.clear();

	slide_toward_homes(&mut centers, &outers, &home, ws, n);
	Some(build(&centers, &outers, &home, items, scale, gap))
}

fn mean_of(indices: &[usize], f: impl Fn(usize) -> f64) -> f64 {
	if indices.is_empty() {
		return 0.0;
	}
	indices.iter().map(|&i| f(i)).sum::<f64>() / indices.len() as f64
}

/* ------------------------------------------------------------------ */
/* Spatial shelf packing											   */
/* ------------------------------------------------------------------ */

fn shelf(items: &[Item], ws: Rect, gap: f64, scale: f64, vertical: bool) -> Option<Candidate> {
	let n = items.len();
	let outers = outers(items, scale, gap, ws)?;
	let home = homes(items, &outers, ws);

	let q = if vertical {
		ws.w().max(1.0) * 0.25
	} else {
		ws.h().max(1.0) * 0.25
	};
	let mut order: Vec<usize> = (0..n).collect();
	order.sort_by(|&a, &b| {
		let (ka, kb) = if vertical {
			((home[a].0 / q).floor(), (home[b].0 / q).floor())
		} else {
			((home[a].1 / q).floor(), (home[b].1 / q).floor())
		};
		let (sa, sb) = if vertical {
			(home[a].1, home[b].1)
		} else {
			(home[a].0, home[b].0)
		};
		ka.partial_cmp(&kb)
		. unwrap_or(std::cmp::Ordering::Equal)
		. then(sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal))
		. then(a.cmp(&b))
	});

	let mut centers = vec![(0.0, 0.0); n];
	if vertical {
		let mut x = ws.left;
		let mut y = ws.top;
		let mut col_w = 0.0f64;
		for &i in &order {
			let (ow, oh) = outers[i];
			if y + oh > ws.bottom + 0.01 {
				y = ws.top;
				x += col_w;
				col_w = 0.0;
			}
			if x + ow > ws.right + 0.01 {
				return None;
			}
			centers[i] = (x + ow * 0.5, y + oh * 0.5);
			y += oh;
			col_w = col_w.max(ow);
		}
	} else {
		let mut x = ws.left;
		let mut y = ws.top;
		let mut row_h = 0.0f64;
		for &i in &order {
			let (ow, oh) = outers[i];
			if x + ow > ws.right + 0.01 {
				x = ws.left;
				y += row_h;
				row_h = 0.0;
			}
			if y + oh > ws.bottom + 0.01 {
				return None;
			}
			centers[i] = (x + ow * 0.5, y + oh * 0.5);
			x += ow;
			row_h = row_h.max(oh);
		}
	}

	slide_toward_homes(&mut centers, &outers, &home, ws, n);
	Some(build(&centers, &outers, &home, items, scale, gap))
}

/* ------------------------------------------------------------------ */
/* Force directed relaxation										   */
/* ------------------------------------------------------------------ */

fn relaxed(
	items: &[Item],
	ws: Rect,
	gap: f64,
	scale: f64,
	seed: Option<&[Rect]>,
) -> Option<Candidate> {
	let n = items.len();
	if n == 0 {
		return None;
	}
	let outers = outers(items, scale, gap, ws)?;
	let home = homes(items, &outers, ws);

	let mut c = vec![(0.0, 0.0); n];
	let seeded = seed.is_some_and(|s| s.len() == n);
	if let Some(rects) = seed.filter(|s| s.len() == n) {
		for (i, r) in rects.iter().enumerate() {
			c[i] = clamp_center(r.center(), outers[i], ws);
		}
	} else {
		// Deterministic spiral to break the symmetry of identical homes.
		let radius = ws.w().min(ws.h()) * 0.18;
		for i in 0..n {
			let angle = i as f64 * 2.399_963_229_728_653;
			c[i] = clamp_center(
				(
					home[i].0 + radius * angle.cos(),
					home[i].1 + radius * angle.sin(),
				),
				outers[i],
				ws,
			);
		}
	}

	let max_it = if seeded { 1500 } else { 2400 };
	let settle = if seeded { 0.55 } else { 0.6 };
	let k0 = 0.05;
	for it in 1..=max_it {
		let phase = it as f64 / max_it as f64;
		let k = if phase < settle {
			k0
		} else {
			k0 * ((1.0 - phase) / (1.0 - settle)).powi(2)
		};
		for i in 0..n {
			c[i].0 += (home[i].0 - c[i].0) * k;
			c[i].1 += (home[i].1 - c[i].1) * k;
			c[i] = clamp_center(c[i], outers[i], ws);
		}
		separate_once(&mut c, &outers, ws);
		if it % 20 == 0 && phase > settle && max_overlap(&c, &outers) < 0.2 {
			break;
		}
	}

	if max_overlap(&c, &outers) > 0.5 {
		return None;
	}
	Some(build(&c, &outers, &home, items, scale, gap))
}

fn separate_once(c: &mut [(f64, f64)], cs: &[(f64, f64)], ws: Rect) -> bool {
	let n = c.len();
	let mut any = false;
	for i in 0..n {
		for j in (i + 1)..n {
			let dx = c[j].0 - c[i].0;
			let dy = c[j].1 - c[i].1;
			let ox = (cs[i].0 + cs[j].0) * 0.5 - dx.abs();
			let oy = (cs[i].1 + cs[j].1) * 0.5 - dy.abs();
			if ox <= 0.0 || oy <= 0.0 {
				continue;
			}
			any = true;
			if ox <= oy {
				let dir = if dx > 1e-9 {
					1.0
				} else if dx < -1e-9 {
					-1.0
				} else if (i + j) % 2 == 0 {
					1.0
				} else {
					-1.0
				};
				let cap_i = (c[i].0 - (ws.left + cs[i].0 * 0.5)).max(0.0);
				let cap_j = ((ws.right - cs[j].0 * 0.5) - c[j].0).max(0.0);
				let (mi, mj) = distribute(ox, cap_i, cap_j);
				c[i].0 -= dir * mi;
				c[j].0 += dir * mj;
			} else {
				let dir = if dy > 1e-9 {
					1.0
				} else if dy < -1e-9 {
					-1.0
				} else if (i + j) % 2 == 0 {
					1.0
				} else {
					-1.0
				};
				let cap_i = (c[i].1 - (ws.top + cs[i].1 * 0.5)).max(0.0);
				let cap_j = ((ws.bottom - cs[j].1 * 0.5) - c[j].1).max(0.0);
				let (mi, mj) = distribute(oy, cap_i, cap_j);
				c[i].1 -= dir * mi;
				c[j].1 += dir * mj;
			}
		}
	}
	for i in 0..n {
		c[i] = clamp_center(c[i], cs[i], ws);
	}
	any
}

fn distribute(need: f64, cap_i: f64, cap_j: f64) -> (f64, f64) {
	if cap_i + cap_j < need {
		return (cap_i, cap_j);
	}
	let half = need * 0.5;
	if cap_i >= half && cap_j >= half {
		(half, need - half)
	} else if cap_i < half {
		(cap_i, (need - cap_i).min(cap_j))
	} else {
		((need - cap_j).min(cap_i), cap_j)
	}
}

fn max_overlap(c: &[(f64, f64)], cs: &[(f64, f64)]) -> f64 {
	let n = c.len();
	let mut worst: f64 = 0.0;
	for i in 0..n {
		for j in (i + 1)..n {
			let ox = (cs[i].0 + cs[j].0) * 0.5 - (c[j].0 - c[i].0).abs();
			let oy = (cs[i].1 + cs[j].1) * 0.5 - (c[j].1 - c[i].1).abs();
			if ox > 0.0 && oy > 0.0 {
				worst = worst.max(ox.min(oy));
			}
		}
	}
	worst
}

#[cfg(test)]
mod tests {
	use super::*;

	const GAP: f64 = 24.0;

	fn container() -> Rect {
		Rect::new(300.0, 20.0, 3400.0, 1420.0)
	}

	fn check(items: &[Item], container: Rect, gap: f64, sol: &Solution) {
		assert_eq!(sol.rects.len(), items.len());
		assert!(sol.scale > 0.0, "scale must be positive");
		for (r, it) in sol.rects.iter().zip(items) {
			assert!(
				r.left >= container.left - 0.5
				&& r.top >= container.top - 0.5
				&& r.right <= container.right + 0.5
				&& r.bottom <= container.bottom + 0.5,
				"rect {r:?} outside container {container:?}"
			);
			let sw = r.w() / it.size.0;
			let sh = r.h() / it.size.1;
			assert!((sw - sh).abs() < 0.01, "non-uniform scale {sw} vs {sh}");
			assert!(
				(sw - sol.scale).abs() < 0.01,
				"rect scale {sw} != reported {}",
				sol.scale
			);
			assert!(sw <= 1.0 + 1e-6, "thumbnails never grow beyond the window");
		}
		for i in 0..sol.rects.len() {
			for j in (i + 1)..sol.rects.len() {
				let a = sol.rects[i];
				let b = sol.rects[j];
				let separated = (
					a.right <= b.left + 0.6
					|| b.right <= a.left + 0.6
					|| a.bottom <= b.top + 0.6
					|| b.bottom <= a.top + 0.6
				);
				assert!(separated, "overlap between {a:?} and {b:?}");
				let gx = (b.left - a.right).max(a.left - b.right);
				let gy = (b.top - a.bottom).max(a.top - b.bottom);
				assert!(
					gx.max(gy) >= gap - 1.5,
					"gap violated: {a:?} {b:?} (gx {gx}, gy {gy})"
				);
			}
		}
	}

	fn item(x: f64, y: f64, w: f64, h: f64) -> Item {
		Item {
			size: (w, h),
			anchor: (x + w * 0.5, y + h * 0.5),
		}
	}

	#[test]
	fn empty() {
		let s = solve(&[], container(), GAP);
		assert!(s.rects.is_empty());
	}

	#[test]
	fn single_window_stays_put_and_natural_size() {
		let items = [item(1000.0, 500.0, 900.0, 600.0)];
		let sol = solve(&items, container(), GAP);
		check(&items, container(), GAP, &sol);
		assert!((sol.scale - 1.0).abs() < 1e-9);
		assert!((sol.rects[0].left - 1000.0).abs() < 1.0);
		assert!((sol.rects[0].top - 500.0).abs() < 1.0);
	}

	#[test]
	fn disjoint_small_windows_barely_move() {
		let items = [
			item(400.0, 100.0, 420.0, 300.0),
			item(2500.0, 900.0, 500.0, 380.0),
		];
		let sol = solve(&items, container(), GAP);
		check(&items, container(), GAP, &sol);
		assert!((sol.scale - 1.0).abs() < 1e-9);
		for (r, it) in sol.rects.iter().zip(&items) {
			let d = (
				((r.center().0 - it.anchor.0).powi(2) + (r.center().1 - it.anchor.1).powi(2))
				. sqrt()
			);
			assert!(d < 2.0, "moved {d}px");
		}
	}

	#[test]
	fn three_maximised_windows() {
		let items = [
			item(0.0, 0.0, 3440.0, 1440.0),
			item(0.0, 0.0, 3440.0, 1440.0),
			item(0.0, 0.0, 3440.0, 1440.0),
		];
		let sol = solve(&items, container(), GAP);
		check(&items, container(), GAP, &sol);
		let max_w = sol.rects.iter().map(|r| r.w()).fold(0.0, f64::max);
		assert!(max_w > 1000.0, "thumbnails too small: {max_w}");
	}

	#[test]
	fn nine_maximised_windows_use_a_grid() {
		let items = vec![item(0.0, 0.0, 3440.0, 1440.0); 9];
		let sol = solve(&items, container(), GAP);
		check(&items, container(), GAP, &sol);
		let max_w = sol.rects.iter().map(|r| r.w()).fold(0.0, f64::max);
		assert!(max_w > 950.0, "expected roughly a 3x3 grid, got {max_w}");
	}

	#[test]
	fn mixed_sizes_keep_ratio_and_shrink() {
		let items = [
			item(100.0, 80.0, 1600.0, 1000.0),
			item(1800.0, 120.0, 800.0, 600.0),
			item(600.0, 900.0, 1200.0, 700.0),
			item(2200.0, 800.0, 640.0, 480.0),
			item(1400.0, 300.0, 400.0, 300.0),
			item(2600.0, 300.0, 3440.0, 1440.0),
		];
		let sol = solve(&items, container(), GAP);
		check(&items, container(), GAP, &sol);
		assert!(sol.scale < 1.0);
		assert!(sol.scale > 0.15);
	}

	struct Lcg(u64);
	impl Lcg {
		fn next(&mut self) -> f64 {
			self.0 = (
				self.0
				. wrapping_mul(6364136223846793005)
				. wrapping_add(1442695040888963407)
			);
			((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
		}
		fn range(&mut self, lo: f64, hi: f64) -> f64 {
			lo + (hi - lo) * self.next()
		}
	}

	#[test]
	fn random_layouts_are_valid() {
		let mut rng = Lcg(0x5eed);
		for case in 0..120 {
			let n = 1 + (rng.next() * 20.0) as usize;
			let mut items = Vec::new();
			for _ in 0..n {
				let w = rng.range(200.0, 2000.0);
				let h = rng.range(150.0, 1200.0);
				let x = rng.range(-500.0, 3300.0);
				let y = rng.range(-300.0, 1300.0);
				items.push(item(x, y, w, h));
			}
			let sol = solve(&items, container(), GAP);
			check(&items, container(), GAP, &sol);
			assert!(sol.scale > 0.01, "case {case} scale {}", sol.scale);
		}
	}

	#[test]
	fn staggered_windows_avoid_overlap() {
		let items: Vec<Item> = (0..12)
			.map(|i| {
				item(
					200.0 + i as f64 * 40.0,
					100.0 + i as f64 * 30.0,
					1200.0,
					800.0,
				)
			})
			.collect();
		let sol = solve(&items, container(), GAP);
		check(&items, container(), GAP, &sol);
		assert!(sol.scale > 0.2);
	}

	#[test]
	#[ignore]
	fn candidate_report() {
		let real = Rect::new(336.0, 58.0, 3410.0, 1410.0);
		let wins = [
			("Terminal", 337.0, 338.0, 1115.0, 628.0),
			("Explorer", 200.0, 165.0, 1376.0, 869.0),
			("Zed", 206.0, 460.0, 1102.0, 792.0),
			("Firefox", 1200.0, 0.0, 2240.0, 1392.0),
			("Chrome", 2240.0, 0.0, 1200.0, 1392.0),
			("Ferdium", 1348.0, 291.0, 1392.0, 877.0),
		];
		let items: Vec<Item> = (
			wins
			. iter()
			. map(|&(_, x, y, w, h)| item(x, y, w, h))
			. collect()
		);
		let ws = real.inset(GAP * 0.5);
		for scale in [0.55, 0.5641, 0.58, 0.60] {
			println!("scale {scale}");
			let mut report = |name: &str, cand: Option<Candidate>| match cand {
				Some((m, r)) => println!("  {name:<12} movement {m:>7.0}"),
				None => println!("  {name:<12} invalid"),
			};
			report("greedy", greedy(&items, ws, GAP, scale));
			report("lines-rows", line_pack(&items, ws, GAP, scale, false));
			report("lines-cols", line_pack(&items, ws, GAP, scale, true));
			report("shelf-rows", shelf(&items, ws, GAP, scale, false));
			report("shelf-cols", shelf(&items, ws, GAP, scale, true));
			report("relax-homes", relaxed(&items, ws, GAP, scale, None));
		}
	}

	#[test]
	#[ignore]
	fn real_desktop_report() {
		let real = Rect::new(336.0, 58.0, 3410.0, 1410.0);
		let wins = [
			("Terminal", 311.0, 312.0, 1115.0, 628.0),
			("Explorer", 200.0, 165.0, 1376.0, 869.0),
			("Zed", 206.0, 460.0, 1102.0, 792.0),
			("Firefox", 1200.0, 0.0, 2240.0, 1392.0),
			("Chrome", 2240.0, 0.0, 1200.0, 1392.0),
			("Ferdium", 1348.0, 291.0, 1392.0, 877.0),
		];
		let items: Vec<Item> = (
			wins
			. iter()
			. map(|&(_, x, y, w, h)| item(x, y, w, h))
			. collect()
		);
		let start = std::time::Instant::now();
		let sol = solve(&items, real, GAP);
		let elapsed = start.elapsed();
		check(&items, real, GAP, &sol);
		let mut moved = 0.0;
		println!("scale {:.4}, solved in {elapsed:?}", sol.scale);
		for (((name, ..), it), r) in wins.iter().zip(&items).zip(&sol.rects) {
			let d = dist2(r.center(), it.anchor).sqrt();
			moved += d;
			println!(
				"  {name:<9} {:>5.0}x{:<5.0} at {:>5.0},{:<5.0}  moved {:>5.0}",
				r.w(),
				r.h(),
				r.left,
				r.top,
				d
			);
		}
		let used: f64 = sol.rects.iter().map(|r| r.area()).sum();
		println!(
			"total movement {moved:.0} px, fill {:.1}%",
			100.0 * used / real.area()
		);
	}

	#[test]
	#[ignore]
	fn quality_report() {
		let mut rng = Lcg(7);
		for n in [1usize, 2, 3, 4, 6, 9, 12, 16, 20] {
			let items = vec![item(0.0, 0.0, 3440.0, 1440.0); n];
			let sol = solve(&items, container(), GAP);
			println!("n={n:2} identical fullscreen -> scale {:.3}", sol.scale);
		}
		for n in [2usize, 4, 6, 8, 12, 16] {
			let items = vec![item(0.0, 0.0, 1200.0, 800.0); n];
			let sol = solve(&items, container(), GAP);
			println!("n={n:2} identical 1200x800 -> scale {:.3}", sol.scale);
		}
		for n in [4usize, 8, 12, 20] {
			let mut items = Vec::new();
			for _ in 0..n {
				let w = rng.range(300.0, 1600.0);
				let h = rng.range(200.0, 1000.0);
				items.push(item(rng.range(0.0, 3000.0), rng.range(0.0, 1200.0), w, h));
			}
			let sol = solve(&items, container(), GAP);
			let used: f64 = sol.rects.iter().map(|r| r.area()).sum();
			println!(
				"n={n:2} random -> scale {:.3}, fill {:.1}%",
				sol.scale,
				100.0 * used / container().area()
			);
		}
	}
}
