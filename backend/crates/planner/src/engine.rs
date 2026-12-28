//! Finds arrangements. A floor is a rectangle cut in two again and again
//! until every room has its piece (a slicing tree). Simulated annealing
//! changes the cuts and swaps the rooms; `Floor::judge` says how good a floor
//! is. Upper floors keep every cut around the stairs, so the stairs and the
//! main walls stand on those below.
//!
//! Lengths are whole steps of 5 cm between wall centre lines.

use serde::{Deserialize, Serialize};

use crate::program::{FLIGHT_L, FLIGHT_W, K, LIFT_W, STAIR_L, STAIR_W, Spec};
use crate::vastu::{self, Dir, Thing};

pub const STEP: f64 = 0.05;
const U: f32 = STEP as f32;
/// Half of an outer and of an inner wall.
pub const OUTER: f32 = 0.115;
pub const INNER: f32 = 0.0575;
pub const MAX_ROOMS: usize = 22;
const NODES: usize = MAX_ROOMS * 2 + 2;
const NONE: u8 = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct R {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl R {
    pub fn w(self) -> i32 {
        self.x1 - self.x0
    }
    pub fn h(self) -> i32 {
        self.y1 - self.y0
    }
    fn gap(self, o: R) -> f32 {
        let dx = (self.x0 - o.x1).max(o.x0 - self.x1).max(0);
        let dy = (self.y0 - o.y1).max(o.y0 - self.y1).max(0);
        (dx + dy) as f32 * U
    }
    /// The side of `self` on which `o` lies against it, and the shared
    /// stretch (along x on front and back, along y on the sides).
    pub fn touch(self, o: R) -> Option<(usize, i32, i32)> {
        let (ya, yb) = (self.y0.max(o.y0), self.y1.min(o.y1));
        let (xa, xb) = (self.x0.max(o.x0), self.x1.min(o.x1));
        if ya < yb {
            if self.x1 == o.x0 {
                return Some((1, ya, yb));
            }
            if self.x0 == o.x1 {
                return Some((3, ya, yb));
            }
        }
        if xa < xb {
            if self.y0 == o.y1 {
                return Some((0, xa, xb));
            }
            if self.y1 == o.y0 {
                return Some((2, xa, xb));
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy)]
struct Node {
    /// Room for a leaf, `NONE` for a cut.
    room: u8,
    /// The cut line runs front to back: parts lie side by side.
    upright: bool,
    at: f32,
    a: u8,
    b: u8,
    up: u8,
    /// Around the stairs of the floor below: must stay.
    fixed: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Tree {
    n: [Node; NODES],
    len: usize,
    root: u8,
}

/// A tree as it is given to the user's browser and back, with room names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    Room(String),
    Cut { upright: bool, at: f32, #[serde(default)] fixed: bool, parts: Box<(Form, Form)> },
}

impl Form {
    pub fn names(&self) -> Vec<&str> {
        match self {
            Form::Room(n) => vec![n],
            Form::Cut { parts, .. } => {
                let mut v = parts.0.names();
                v.extend(parts.1.names());
                v
            }
        }
    }
    /// Without the rooms that are gone.
    fn keep(self, ok: &dyn Fn(&str) -> bool) -> Option<Form> {
        match self {
            Form::Room(n) => ok(&n).then_some(Form::Room(n)),
            Form::Cut { upright, at, fixed, parts } => match (parts.0.keep(ok), parts.1.keep(ok)) {
                (Some(a), Some(b)) => Some(Form::Cut { upright, at, fixed, parts: Box::new((a, b)) }),
                (a, b) => a.or(b),
            },
        }
    }
    /// The cuts from the stairs up to the root, each with the part beside it.
    fn chain(self, stairs: &str) -> Option<Vec<(bool, f32, bool, Form)>> {
        match self {
            Form::Room(n) => (n == stairs).then(Vec::new),
            Form::Cut { upright, at, parts, .. } => {
                let (a, b) = *parts;
                let first = a.names().contains(&stairs);
                let (inside, beside) = if first { (a, b) } else { (b, a) };
                let mut v = inside.chain(stairs)?;
                v.push((upright, at, first, beside));
                Some(v)
            }
        }
    }
}

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        ((self.next() >> 33) as usize) % n.max(1)
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

const BLANK: Node = Node { room: NONE, upright: false, at: 0.5, a: NONE, b: NONE, up: NONE, fixed: false };

impl Tree {
    fn empty() -> Self {
        Self { n: [BLANK; NODES], len: 0, root: NONE }
    }
    fn push(&mut self, n: Node) -> u8 {
        self.n[self.len] = n;
        self.len += 1;
        (self.len - 1) as u8
    }
    fn leaf(&mut self, room: usize) -> u8 {
        self.push(Node { room: room as u8, ..BLANK })
    }
    fn cut(&mut self, a: u8, b: u8, upright: bool, at: f32, fixed: bool) -> u8 {
        let i = self.push(Node { a, b, upright, at, fixed, ..BLANK });
        self.n[a as usize].up = i;
        self.n[b as usize].up = i;
        i
    }
    /// A random tree over the given rooms, cut by their wanted sizes.
    fn random(&mut self, rooms: &mut [usize], specs: &[Spec], rng: &mut Rng) -> u8 {
        if rooms.len() == 1 {
            return self.leaf(rooms[0]);
        }
        for i in (1..rooms.len()).rev() {
            rooms.swap(i, rng.below(i + 1));
        }
        let k = 1 + rng.below(rooms.len() - 1);
        let (l, r) = rooms.split_at_mut(k);
        let area = |x: &[usize]| x.iter().map(|i| specs[*i].target).sum::<f32>();
        let at = area(l) / (area(l) + area(r));
        let (a, b) = (self.random(l, specs, rng), self.random(r, specs, rng));
        self.cut(a, b, rng.below(2) == 0, at, false)
    }
    pub fn place(&self, w: i32, h: i32) -> [R; MAX_ROOMS] {
        let mut out = [R::default(); MAX_ROOMS];
        let mut stack = [(0u8, R::default()); NODES];
        stack[0] = (self.root, R { x0: 0, y0: 0, x1: w, y1: h });
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let (i, r) = stack[top];
            let n = &self.n[i as usize];
            if n.room != NONE {
                out[n.room as usize] = r;
                continue;
            }
            let (mut a, mut b) = (r, r);
            if n.upright {
                let c = r.x0 + ((r.w() as f32 * n.at).round() as i32).clamp(1.min(r.w()), (r.w() - 1).max(1));
                (a.x1, b.x0) = (c, c);
            } else {
                let c = r.y0 + ((r.h() as f32 * n.at).round() as i32).clamp(1.min(r.h()), (r.h() - 1).max(1));
                (a.y1, b.y0) = (c, c);
            }
            stack[top] = (n.a, a);
            stack[top + 1] = (n.b, b);
            top += 2;
        }
        out
    }
    pub fn form(&self, specs: &[Spec]) -> Form {
        self.form_of(self.root, specs)
    }
    fn form_of(&self, i: u8, specs: &[Spec]) -> Form {
        let n = &self.n[i as usize];
        if n.room != NONE {
            return Form::Room(specs[n.room as usize].name.clone());
        }
        Form::Cut { upright: n.upright, at: n.at, fixed: n.fixed, parts: Box::new((self.form_of(n.a, specs), self.form_of(n.b, specs))) }
    }
    /// The nearest tree to an earlier one that holds exactly the rooms of `specs`.
    pub fn from_form(form: &Form, specs: &[Spec], rng: &mut Rng) -> Option<Tree> {
        let mut seen: Vec<&str> = form.names();
        seen.sort_unstable();
        seen.dedup();
        if seen.len() != form.names().len() || seen.len() > MAX_ROOMS || specs.len() > MAX_ROOMS {
            return None;
        }
        let kept = form.clone().keep(&|n| specs.iter().any(|s| s.name == n))?;
        let mut t = Tree::empty();
        t.root = t.grow(&kept, specs)?;
        for (i, s) in specs.iter().enumerate() {
            if kept.names().contains(&s.name.as_str()) {
                continue;
            }
            // a new room takes its place beside another one
            let free: Vec<usize> = (0..t.len).filter(|j| t.n[*j].room != NONE && !t.n[*j].fixed).collect();
            let old = *free.get(rng.below(free.len()))? as u8;
            let above = t.n[old as usize].up;
            let new = t.leaf(i);
            let share = s.target / (s.target + specs[t.n[old as usize].room as usize].target);
            let c = t.push(Node { a: new, b: old, upright: rng.below(2) == 0, at: share, up: above, ..BLANK });
            if above == NONE {
                t.root = c;
            } else if t.n[above as usize].a == old {
                t.n[above as usize].a = c;
            } else {
                t.n[above as usize].b = c;
            }
            t.n[old as usize].up = c;
            t.n[new as usize].up = c;
        }
        Some(t)
    }
    fn grow(&mut self, f: &Form, specs: &[Spec]) -> Option<u8> {
        match f {
            Form::Room(n) => {
                let i = specs.iter().position(|s| s.name == *n)?;
                let l = self.leaf(i);
                self.n[l as usize].fixed = false;
                Some(l)
            }
            Form::Cut { upright, at, parts, .. } => {
                let (a, b) = (self.grow(&parts.0, specs)?, self.grow(&parts.1, specs)?);
                let at = if at.is_finite() { at.clamp(0.005, 0.995) } else { 0.5 };
                Some(self.cut(a, b, *upright, at, false))
            }
        }
    }
    /// An earlier upper floor again, around the stairs where they are now.
    pub fn stand_on(form: &Form, stairs: R, w: i32, h: i32, specs: &[Spec], rng: &mut Rng) -> Option<Tree> {
        let core = &specs.iter().find(|s| s.k == K::Core)?.name;
        let old = form.clone().chain(core)?;
        // from the outside in
        let order: Vec<usize> = old.iter().rev().map(|(upright, _, first, _)| side_of(*upright, *first)).collect();
        let cuts = around(stairs, w, h, &order)?;
        let mut f = Form::Room(core.clone());
        for ((.., part), cut) in old.into_iter().zip(cuts.into_iter().rev()) {
            let parts = Box::new(if cut.first { (f, part) } else { (part, f) });
            f = Form::Cut { upright: cut.upright, at: cut.at, fixed: true, parts };
        }
        let mut t = Tree::from_form(&f, specs, rng)?;
        t.hold(specs)?;
        Some(t)
    }
    /// Everything from the stairs to the root stays.
    fn hold(&mut self, specs: &[Spec]) -> Option<()> {
        let mut i = (0..self.len).find(|i| self.n[*i].room != NONE && specs[self.n[*i].room as usize].k == K::Core)? as u8;
        while i != NONE {
            self.n[i as usize].fixed = true;
            i = self.n[i as usize].up;
        }
        Some(())
    }
    fn share(&self, i: u8, specs: &[Spec]) -> f32 {
        let n = &self.n[i as usize];
        if n.room != NONE { specs[n.room as usize].target } else { self.share(n.a, specs) + self.share(n.b, specs) }
    }
    fn under(&self, i: u8, top: u8) -> bool {
        let mut x = i;
        while x != NONE {
            if x == top {
                return true;
            }
            x = self.n[x as usize].up;
        }
        false
    }

    /// One random change. False when nothing could be done.
    fn nudge(&mut self, specs: &[Spec], rng: &mut Rng, heat: f32) -> bool {
        let i = rng.below(self.len);
        match rng.below(100) {
            0..40 => {
                let n = &mut self.n[i];
                if n.room != NONE || n.fixed {
                    return false;
                }
                n.at = (n.at + (rng.unit() - 0.5) * (0.04 + 0.35 * heat)).clamp(0.06, 0.94);
            }
            40..62 => {
                let j = rng.below(self.len);
                let (a, b) = (self.n[i], self.n[j]);
                if i == j || a.room == NONE || b.room == NONE || a.fixed || b.fixed {
                    return false;
                }
                self.n[i].room = b.room;
                self.n[j].room = a.room;
            }
            62..72 => {
                if self.n[i].room != NONE || self.n[i].fixed {
                    return false;
                }
                self.n[i].upright = !self.n[i].upright;
            }
            72..82 => {
                let n = &mut self.n[i];
                if n.room != NONE || n.fixed {
                    return false;
                }
                std::mem::swap(&mut n.a, &mut n.b);
                if rng.below(2) == 0 {
                    n.at = 1.0 - n.at;
                }
            }
            _ => {
                // take a room out and put it back beside another part
                let up = self.n[i].up;
                if self.n[i].room == NONE || self.n[i].fixed || up == NONE || self.n[up as usize].fixed {
                    return false;
                }
                let j = rng.below(self.len) as u8;
                if j as usize == i || j == up || self.n[j as usize].fixed || self.under(j, i as u8) {
                    return false;
                }
                let p = self.n[up as usize];
                let sibling = if p.a as usize == i { p.b } else { p.a };
                self.swap_child(up, sibling);
                let above = self.n[j as usize].up;
                self.swap_child(j, up);
                self.n[up as usize].up = above;
                let first = rng.below(2) == 0;
                (self.n[up as usize].a, self.n[up as usize].b) = if first { (i as u8, j) } else { (j, i as u8) };
                self.n[j as usize].up = up;
                self.n[i].up = up;
                self.n[up as usize].upright = rng.below(2) == 0;
                let (a, b) = (self.share(self.n[up as usize].a, specs), self.share(self.n[up as usize].b, specs));
                self.n[up as usize].at = (a / (a + b)).clamp(0.06, 0.94);
            }
        }
        true
    }
    /// `new` takes the place of `old` under old's parent.
    fn swap_child(&mut self, old: u8, new: u8) {
        let up = self.n[old as usize].up;
        self.n[new as usize].up = up;
        if up == NONE {
            self.root = new;
        } else if self.n[up as usize].a == old {
            self.n[up as usize].a = new;
        } else {
            self.n[up as usize].b = new;
        }
    }
}

/// What a floor stands on and lies in.
pub struct Floor<'a> {
    pub specs: &'a [Spec],
    pub w: i32,
    pub h: i32,
    pub facing: Dir,
    pub vastu: bool,
    /// How much of the vastu weight counts while searching, 0–1. On a very
    /// narrow plot the full weight can hide the few layouts that work at all.
    pub pull: f32,
    pub ground: bool,
    pub home_per_floor: bool,
    /// Windows are possible on this side: enough open space beside it.
    pub light: [bool; 4],
    /// One can walk along this side.
    pub walk: [bool; 4],
    pub lift: bool,
    /// One straight flight: on at one end, off at the other.
    pub straight: bool,
    /// The stairs go on to the next floor or the roof.
    pub up: bool,
    /// Rooms and stair entrance of the floor below.
    pub below: Option<(&'a [Spec], &'a [R], usize)>,
}

#[derive(Debug, Clone, Copy)]
pub struct Verdict {
    pub cost: f32,
    /// Broken musts. Only floors with none are used.
    pub broken: u32,
    /// The side of the stairs where one gets on and off.
    pub entry: usize,
}

struct Tally {
    cost: f32,
    broken: u32,
}

impl Tally {
    fn must(&mut self, short: f32) {
        if short > 0.001 {
            self.broken += 1;
            self.cost += 14.0 + 34.0 * short.min(5.0);
        }
    }
    fn like(&mut self, v: f32) {
        self.cost += v;
    }
}

/// How much vastu counts against room shapes and corridors.
const VASTU: f32 = 1.8;

/// Windows side by side in an outer wall of this length.
pub fn windows_in(l: f64) -> usize {
    ((l / 3.3) as usize).clamp(1, 3)
}

/// Depth of the strip in front of the first step.
pub const LANDING: f32 = 0.9;

/// How much of the stairs' landing lies against `o`, m.
pub fn landing(core: R, entry: usize, o: R) -> f32 {
    let Some((side, a, b)) = core.touch(o) else { return 0.0 };
    if side == entry {
        return (b - a) as f32 * U - 2.0 * INNER;
    }
    if (side + 2) % 4 == entry {
        return 0.0;
    }
    let strip = ((LANDING + 0.2) / U) as i32;
    let (lo, hi) = match entry {
        0 => (core.y0, core.y0 + strip),
        2 => (core.y1 - strip, core.y1),
        1 => (core.x1 - strip, core.x1),
        _ => (core.x0, core.x0 + strip),
    };
    (b.min(hi) - a.max(lo)) as f32 * U - 2.0 * INNER
}

impl Floor<'_> {
    /// The ends of the stairs that must be free, for stairs entered at `e`.
    /// Two flights beside each other end where they began; a straight one
    /// begins again above its own start on every floor.
    pub fn ends(&self, e: usize) -> impl Iterator<Item = usize> {
        let far = (e + 2) % 4;
        let list = if !self.straight { [Some(e), None] } else { [self.up.then_some(e), (!self.ground).then_some(far)] };
        list.into_iter().flatten()
    }
    /// Half the thickness of the wall on each side of a room: outer walls
    /// also stand between a room and a balcony, porch or terrace.
    pub fn halves(&self, r: &[R], i: usize) -> [f32; 4] {
        let q = r[i];
        let mut t = [q.y0 == 0, q.x1 == self.w, q.y1 == self.h, q.x0 == 0].map(|o| if o { OUTER } else { INNER });
        for (j, s) in self.specs.iter().enumerate() {
            if s.k.open() != self.specs[i].k.open()
                && let Some((side, ..)) = q.touch(r[j])
            {
                t[side] = OUTER;
            }
        }
        t
    }
    /// Clear width and depth.
    pub fn clear(&self, r: &[R], i: usize) -> (f32, f32) {
        let t = self.halves(r, i);
        (r[i].w() as f32 * U - t[1] - t[3], r[i].h() as f32 * U - t[0] - t[2])
    }
    /// Length of outside wall on each side.
    fn outside(&self, r: R) -> [f32; 4] {
        [
            if r.y0 == 0 { r.w() as f32 * U } else { 0.0 },
            if r.x1 == self.w { r.h() as f32 * U } else { 0.0 },
            if r.y1 == self.h { r.w() as f32 * U } else { 0.0 },
            if r.x0 == 0 { r.h() as f32 * U } else { 0.0 },
        ]
    }
    /// The room as west, south, east, north fractions of the house.
    pub fn on_compass(&self, r: R) -> [f32; 4] {
        let (w, h) = (self.w as f32, self.h as f32);
        let a = vastu::compass(self.facing, r.x0 as f32 / w, r.y0 as f32 / h);
        let b = vastu::compass(self.facing, r.x1 as f32 / w, r.y1 as f32 / h);
        [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)]
    }

    /// Best main door into a living room: (vastu value, side of the room, from, to).
    pub fn doors(&self, r: &[R]) -> Option<(f32, usize, i32, i32)> {
        let mut best: Option<(f32, usize, i32, i32)> = None;
        let need = (1.25 / U) as i32;
        let edge = (0.15 / U) as i32;
        let mut offer = |room: R, side: usize, a: i32, b: i32, bonus: f32| {
            let (a, b) = (a + edge, b - edge);
            if b - a < need - 2 * edge {
                return;
            }
            let total = if side % 2 == 0 { self.w } else { self.h } as f32;
            let half = (0.525 / U) as i32 + 1;
            // slide along the stretch and keep the best place
            let (lo, hi) = (a + half, (b - half).max(a + half));
            let mut c = lo;
            while c <= hi {
                let v = vastu::door(vastu::dir_of(self.facing, side), vastu::eighth(side, c as f32 / total)) + bonus;
                if best.is_none_or(|x| v > x.0 + 0.001) {
                    best = Some((v, side, c - half, c + half));
                }
                c += 2;
            }
            let _ = room;
        };
        for (i, s) in self.specs.iter().enumerate() {
            if !matches!(s.k, K::Living | K::LivingDining) {
                continue;
            }
            if r[i].y0 == 0 {
                offer(r[i], 0, r[i].x0, r[i].x1, 0.05);
            }
            for (j, o) in self.specs.iter().enumerate() {
                if matches!(o.k, K::Sitout | K::Parking)
                    && let Some((side, a, b)) = r[i].touch(r[j])
                {
                    offer(r[i], side, a, b, if o.k == K::Sitout { 0.08 } else { 0.0 });
                }
            }
        }
        best
    }

    pub fn judge(&self, r: &[R]) -> Verdict {
        let n = self.specs.len();
        let mut t = Tally { cost: 0.0, broken: 0 };
        let s = self.specs;
        let mut entry = 0;

        // who lies against whom, and how long
        let mut meet = [[0.0f32; MAX_ROOMS]; MAX_ROOMS];
        let mut thick = [[INNER; 4]; MAX_ROOMS];
        for i in 0..n {
            let q = r[i];
            for (side, edge) in [q.y0 == 0, q.x1 == self.w, q.y1 == self.h, q.x0 == 0].into_iter().enumerate() {
                if edge {
                    thick[i][side] = OUTER;
                }
            }
            for j in i + 1..n {
                if let Some((side, a, b)) = q.touch(r[j]) {
                    let l = (b - a) as f32 * U - 2.0 * INNER;
                    (meet[i][j], meet[j][i]) = (l, l);
                    if s[i].k.open() != s[j].k.open() {
                        thick[i][side] = OUTER;
                        thick[j][(side + 2) % 4] = OUTER;
                    }
                }
            }
        }
        let clear = |i: usize| (r[i].w() as f32 * U - thick[i][1] - thick[i][3], r[i].h() as f32 * U - thick[i][0] - thick[i][2]);

        let mut core = None;
        for i in 0..n {
            let (cw, ch) = clear(i);
            let (short, long, area) = (cw.min(ch), cw.max(ch), (cw * ch).max(0.0));
            let p = &s[i];
            match p.k {
                K::Core => core = Some(i),
                K::Parking if p.min_a > 20.0 => {
                    // two cars side by side or one behind the other
                    let side = (4.9 - cw).max(0.0) + (4.9 - ch).max(0.0);
                    let row = (2.6 - cw).max(0.0) + (9.4 - ch).max(0.0);
                    t.must(side.min(row) * 1.2);
                }
                K::Parking if p.min_a > 10.0 => t.must(((2.6 - cw).max(0.0) + (4.9 - ch).max(0.0)) * 1.4),
                K::Parking => t.must((1.4 - cw).max(0.0) + (2.1 - ch).max(0.0)),
                _ => {
                    t.must((p.min_w - short) / p.min_w);
                    t.must((p.min_a - area) / p.min_a * 1.5);
                }
            }
            if p.k == K::Core {
                continue;
            }
            let ratio = long / short.max(0.3);
            if ratio > p.aspect {
                t.like(7.0 * (ratio - p.aspect));
                if !p.k.open() && p.k != K::Passage {
                    t.must((ratio - p.aspect * 1.3) / 2.0);
                }
            }
            if area < p.target {
                let short = (p.target - area) / p.target;
                t.like(if p.k == K::Passage { 0.0 } else { 14.0 * short * short });
            } else {
                t.like(1.2 * (area - p.target) / p.target);
                if area > p.max_a {
                    let over = (area - p.max_a) / p.max_a;
                    t.like(10.0 * over + 24.0 * over * over);
                }
            }
            if p.k == K::Passage {
                t.like(0.45 * area + 3.0 * (short - 1.5).max(0.0));
            }
            if let Some(side) = p.side {
                let off = match side {
                    0 => r[i].y0,
                    1 => self.w - r[i].x1,
                    2 => self.h - r[i].y1,
                    _ => r[i].x0,
                } as f32
                    * U;
                t.like(if off > 0.01 { 18.0 + 5.0 * off } else { 0.0 });
            }
        }

        // the rooms one walks through hang together
        let mut group = [0usize; MAX_ROOMS];
        for (i, g) in group.iter_mut().enumerate() {
            *g = i;
        }
        for i in 0..n {
            for j in i + 1..n {
                if s[i].k.hub() && s[j].k.hub() && meet[i][j] >= 1.0 {
                    let (a, b) = (group[i], group[j]);
                    group.iter_mut().filter(|g| **g == b).for_each(|g| *g = a);
                }
            }
        }
        let root = (0..n).find(|i| matches!(s[*i].k, K::Living | K::LivingDining)).or_else(|| (0..n).find(|i| s[*i].k.hub()));
        let Some(root) = root else { return Verdict { cost: 1e6, broken: 99, entry } };
        let reach = |i: usize| s[i].k.hub() && group[i] == group[root];
        for i in 0..n {
            if s[i].k.hub() && !reach(i) {
                let gap = (0..n).filter(|j| reach(*j)).map(|j| r[i].gap(r[j])).fold(f32::MAX, f32::min);
                t.must(1.0 + gap * 0.3);
            }
        }

        // the stairs
        if let Some(c) = core {
            let (cw, ch) = clear(c);
            let judge_entry = |e: usize| {
                let (across, along) = if e % 2 == 0 { (cw, ch) } else { (ch, cw) };
                let need = if self.straight { FLIGHT_W } else if self.lift { STAIR_W + LIFT_W } else { STAIR_W };
                let long = if self.straight { FLIGHT_L } else { STAIR_L };
                let mut m = [0.0f32; 3];
                m[0] = (need - across).max(0.0) / need * 2.0 + (long - along).max(0.0) / long * 2.0;
                // ground beside the stairs is lost. A little is normal on a narrow
                // plot; more than that must not become the hall of a large house
                let lost = |over: f32| 3.0 * over.max(0.0) + 6.0 * (over - 1.0).max(0.0).powi(2);
                m[1] = if m[0] > 0.0 { 0.0 } else { lost(across - need - 0.3) + lost(along - long - 0.5) };
                let inside = (0..n).filter(|j| reach(*j)).map(|j| r[c].gap(r[j])).fold(9.0f32, f32::min);
                let reached = self.ends(e).map(|e| (0..n).filter(|j| reach(*j)).map(|j| landing(r[c], e, r[j])).fold(0.0f32, f32::max)).fold(9.0f32, f32::min);
                let inside = (reached, inside);
                m[2] = if self.ground && self.home_per_floor {
                    // people upstairs must not come through this home
                    let mut best = 0.0f32;
                    for (j, x) in s.iter().enumerate() {
                        if matches!(x.k, K::Parking | K::Sitout) {
                            best = best.max(landing(r[c], e, r[j]));
                        }
                    }
                    let out = self.outside(r[c]);
                    if self.walk[e] {
                        best = best.max(out[e] - 0.35);
                    }
                    if best >= 0.95 { 0.0 } else { 1.0 + (0.95 - best) * 0.3 }
                } else if inside.0 >= 0.95 {
                    0.0
                } else {
                    1.0 + 0.3 * inside.1 + (0.95 - inside.0).min(1.0) * 0.4
                };
                m
            };
            let pick = |e: usize| {
                let m = judge_entry(e);
                m[0] * 40.0 + m[1] + m[2] * 40.0
            };
            entry = match self.below {
                Some((_, _, e)) => e,
                None => (0..4).min_by(|a, b| pick(*a).total_cmp(&pick(*b))).unwrap_or(0),
            };
            let m = judge_entry(entry);
            if self.below.is_none() {
                t.must(m[0]);
                t.like(m[1]);
            }
            t.must(m[2]);
            if s[c].side.is_some_and(|x| self.outside(r[c])[x] == 0.0) {
                t.like(18.0);
            }
            if self.outside(r[c]).iter().zip(self.light).all(|(l, ok)| !ok || *l < 0.6) {
                t.like(2.0);
            }
        }

        for i in 0..n {
            let k = s[i].k;
            // the way in
            let best = |ok: &dyn Fn(usize) -> bool| (0..n).filter(|j| meet[i][*j] > 0.0 && ok(*j)).map(|j| meet[i][j]).fold(0.0f32, f32::max);
            let need = |t: &mut Tally, ok: &dyn Fn(usize) -> bool, min: f32| {
                let len = best(ok);
                if len < min {
                    let gap = (0..n).filter(|j| *j != i && ok(*j)).map(|j| r[i].gap(r[j])).fold(9.0f32, f32::min);
                    t.must(0.6 + 0.35 * gap + (min - len).clamp(0.0, 1.0) * 0.3);
                }
            };
            match k {
                K::Master | K::Bed | K::Study => need(&mut t, &reach, 1.05),
                K::Kitchen => {
                    need(&mut t, &reach, 1.05);
                    if best(&|j| matches!(s[j].k, K::Dining | K::LivingDining)) < 1.05 {
                        t.like(8.0);
                    }
                }
                K::Pooja => need(&mut t, &reach, 0.9),
                K::Common => {
                    need(&mut t, &reach, 0.9);
                    if best(&|j| reach(j) && matches!(s[j].k, K::Passage | K::Family)) < 0.9 {
                        t.like(if best(&|j| s[j].k == K::Living) >= 0.9 { 1.0 } else { 2.0 });
                    }
                }
                K::Bath | K::Dressing => need(&mut t, &|j| s[i].owner == Some(j), 0.95),
                K::Den => need(&mut t, &reach, 1.05),
                K::Utility => need(&mut t, &|j| s[j].k == K::Kitchen, 0.9),
                K::Store => need(&mut t, &|j| s[j].k == K::Kitchen || reach(j), 0.9),
                K::Balcony => need(&mut t, &|j| s[j].k.sleeps() || reach(j), 1.6),
                K::Terrace => need(&mut t, &|j| s[j].k.sleeps() || reach(j), 1.05),
                K::Sitout => need(&mut t, &|j| matches!(s[j].k, K::Living | K::LivingDining), 1.25),
                _ => {}
            }

            // daylight, straight or through a balcony or porch
            let out = self.outside(r[i]);
            let (mut light, mut faces) = (0.0f32, 0);
            // width that windows can take
            let mut glass = 0.0f32;
            for (l, ok) in out.iter().zip(self.light) {
                if ok && *l > 0.9 {
                    light = light.max(*l);
                    // a long wall takes several windows
                    let parts = windows_in(*l as f64) as f32;
                    glass += parts * (l / parts - 0.75).clamp(0.0, 2.4);
                    faces += 1;
                }
            }
            if !k.open() {
                for j in 0..n {
                    if s[j].k.open() && meet[i][j] > 0.8 {
                        light = light.max(meet[i][j] - 0.2);
                        // the main door stands in this wall
                        let door = if matches!(k, K::Living | K::LivingDining) { 1.25 } else { 0.0 };
                        glass += (meet[i][j] - 0.4 - door).clamp(0.0, 2.4);
                    }
                }
            }
            let floor = (r[i].w() * r[i].h()) as f32 * U * U;
            match k {
                K::Living | K::LivingDining | K::Master | K::Bed | K::Study | K::Family => {
                    let want = if matches!(k, K::Living | K::LivingDining) { 1.9 } else { 1.5 };
                    // a tenth of the floor, in windows 1.35 m high
                    if k != K::Family {
                        t.must((floor * 0.1 / 1.35 - glass) * 0.8);
                    }
                    if k == K::Family {
                        t.like(3.0 * (want - light).max(0.0));
                    } else {
                        t.must((want - light) * 0.6);
                    }
                    if faces < 2 {
                        t.like(if k == K::Study { 0.4 } else { 1.0 });
                    }
                }
                K::Kitchen => t.must(((1.2 - light) * 0.6).max((floor * 0.1 / 1.05 - glass) * 0.8)),
                K::Bath | K::Common => t.like(9.0 * (0.9 - light).max(0.0)),
                K::Dining => t.like(2.0 * (1.2 - light).max(0.0)),
                K::Den => t.like(6.0 * (1.5 - light).max(0.0)),
                K::Utility => t.like(4.0 * (0.9 - light).max(0.0)),
                K::Parking => t.must(if r[i].y0 == 0 { 0.0 } else { 1.0 + r[i].y0 as f32 * U * 0.3 }),
                K::Sitout => t.must(if r[i].y0 == 0 { 0.0 } else { 0.6 + r[i].y0 as f32 * U * 0.3 }),
                K::Balcony => t.must((1.4 - light) * 0.8),
                K::Terrace => t.must((1.4 - light) * 0.8),
                _ => {}
            }

            for j in 0..n {
                // a prayer room does not share a wall with a toilet
                if k == K::Pooja && s[j].k.bath() && meet[i][j] > 0.1 {
                    t.like(if self.vastu { 6.0 } else { 2.0 });
                }
            }

            if let Some((bs, br, _)) = self.below
                && k.bath()
            {
                // pipes run straight down, and no toilet above the prayer room
                let mut dry = 1.0f32;
                for (q, o) in bs.iter().zip(br) {
                    let over = ((r[i].x1.min(o.x1) - r[i].x0.max(o.x0)).max(0) * (r[i].y1.min(o.y1) - r[i].y0.max(o.y0)).max(0)) as f32 / (r[i].w() * r[i].h()).max(1) as f32;
                    if q.k.wet() {
                        dry -= over;
                    }
                    if q.k == K::Pooja && over > 0.02 {
                        t.like(if self.vastu { 6.0 } else { 2.0 });
                    }
                }
                t.like(1.6 * dry.max(0.0));
            }

            // the client's own word on a room counts more than vastu
            if self.vastu
                && s[i].side.is_none()
                && let Some(thing) = k.thing()
            {
                let v = vastu::suits(thing, self.on_compass(r[i]));
                let weight = match thing {
                    Thing::Kitchen | Thing::Master | Thing::Pooja => 13.0,
                    Thing::Toilet | Thing::Stairs => 10.0,
                    Thing::Living => 7.0,
                    Thing::Parking | Thing::Store | Thing::Utility | Thing::Open => 2.0,
                    _ => 4.0,
                };
                t.like(VASTU * self.pull * weight * (1.0 - v));
                if v < 0.35 {
                    t.like(VASTU * self.pull * weight * 1.2);
                }
            }
        }

        if self.ground {
            match self.doors(r) {
                None => t.must(1.0),
                Some((v, ..)) => t.like(if self.vastu { 13.0 * self.pull * (1.0 - v).max(0.0) } else { 0.5 * (1.0 - v).max(0.0) }),
            }
        }

        // walls that miss each other by a hand's breadth
        let mut xs = [0i32; MAX_ROOMS];
        let mut ys = [0i32; MAX_ROOMS];
        for i in 0..n {
            (xs[i], ys[i]) = (r[i].x0, r[i].y0);
        }
        for v in [&mut xs[..n], &mut ys[..n]] {
            v.sort_unstable();
            for p in v.windows(2) {
                let d = p[1] - p[0];
                if d > 0 && d < 9 {
                    t.like(1.1);
                }
            }
        }
        Verdict { cost: t.cost, broken: t.broken, entry }
    }

    fn anneal(&self, mut tree: Tree, rng: &mut Rng, turns: u32, hot: f32) -> (Tree, Verdict) {
        let mut now = self.judge(&tree.place(self.w, self.h)[..self.specs.len()]);
        let mut best = (tree, now);
        let cold: f32 = 0.12;
        for i in 0..turns {
            let f = i as f32 / turns as f32;
            let temp = hot * (cold / hot).powf(f);
            let mut next = tree;
            if !next.nudge(self.specs, rng, 1.0 - f) {
                continue;
            }
            let v = self.judge(&next.place(self.w, self.h)[..self.specs.len()]);
            let worse = v.cost - now.cost;
            if worse <= 0.0 || rng.unit() < (-worse / temp).exp() {
                (tree, now) = (next, v);
                if now.cost < best.1.cost {
                    best = (tree, now);
                }
            }
        }
        best
    }

    /// The ground floor, from nothing.
    pub fn solve(&self, rng: &mut Rng, turns: u32) -> (Tree, Verdict) {
        let mut t = Tree::empty();
        let mut rooms: Vec<usize> = (0..self.specs.len()).collect();
        t.root = t.random(&mut rooms, self.specs, rng);
        self.anneal(t, rng, turns, 40.0)
    }

    /// The ground floor of a narrow house: rooms in rows from the street to the
    /// back, the stairs and the way past them in the middle.
    pub fn rows(&self, rng: &mut Rng, turns: u32) -> (Tree, Verdict) {
        let mut rows: [Vec<usize>; 4] = Default::default();
        for (i, s) in self.specs.iter().enumerate() {
            let row = match s.k {
                K::Living | K::LivingDining | K::Parking | K::Sitout => 0,
                K::Core | K::Passage | K::Dining | K::Pooja | K::Family | K::Store => 1,
                K::Common | K::Study | K::Den => 1 + rng.below(2),
                K::Kitchen | K::Utility => 2 + rng.below(2),
                K::Master | K::Bed => 2 + rng.below(2),
                K::Bath | K::Dressing | K::Balcony | K::Terrace => 3,
            };
            rows[row].push(i);
        }
        let mut t = Tree::empty();
        let area = |v: &[usize]| v.iter().map(|i| self.specs[*i].target).sum::<f32>();
        let mut all: Option<(u8, f32)> = None;
        for row in rows.iter_mut().filter(|r| !r.is_empty()) {
            let a = area(row);
            let part = t.random(row, self.specs, rng);
            all = Some(match all {
                Some((node, sum)) => (t.cut(node, part, false, sum / (sum + a), false), sum + a),
                None => (part, a),
            });
        }
        t.root = all.map_or(NONE, |a| a.0);
        self.anneal(t, rng, turns, 25.0)
    }

    /// A finished floor again after small changes to the wishes.
    pub fn improve(&self, tree: Tree, rng: &mut Rng, turns: u32) -> (Tree, Verdict) {
        self.anneal(tree, rng, turns, 5.0)
    }

    /// An upper floor around the stairs of the one below.
    pub fn above(&self, rng: &mut Rng, turns: u32) -> Option<(Tree, Verdict)> {
        let (below, rects, _) = self.below?;
        let stairs = rects[below.iter().position(|x| x.k == K::Core)?];
        let core = self.specs.iter().position(|x| x.k == K::Core)?;
        let gaps = [stairs.y0, self.w - stairs.x1, self.h - stairs.y1, stairs.x0];
        let mut order: Vec<usize> = (0..4).filter(|s| gaps[*s] > 0).collect();
        for i in (1..order.len()).rev() {
            order.swap(i, rng.below(i + 1));
        }
        let cuts = around(stairs, self.w, self.h, &order)?;
        let mut rooms: Vec<usize> = (0..self.specs.len()).filter(|i| *i != core).collect();
        if rooms.len() < cuts.len() {
            return None;
        }
        for i in (1..rooms.len()).rev() {
            rooms.swap(i, rng.below(i + 1));
        }
        let mut share: Vec<Vec<usize>> = cuts.iter().map(|_| Vec::new()).collect();
        let mut left: Vec<f32> = cuts.iter().map(|c| c.area).collect();
        for (k, i) in rooms.iter().enumerate() {
            let empty = share.iter().filter(|s| s.is_empty()).count();
            let must = rooms.len() - k <= empty;
            let p = (0..cuts.len()).filter(|p| !must || share[*p].is_empty()).max_by(|a, b| left[*a].total_cmp(&left[*b]))?;
            left[p] -= self.specs[*i].target;
            share[p].push(*i);
        }
        let mut t = Tree::empty();
        let mut node = t.leaf(core);
        for (cut, mut rooms) in cuts.iter().zip(share).rev() {
            let part = t.random(&mut rooms, self.specs, rng);
            node = if cut.first { t.cut(node, part, cut.upright, cut.at, true) } else { t.cut(part, node, cut.upright, cut.at, true) };
        }
        t.root = node;
        t.hold(self.specs)?;
        Some(self.anneal(t, rng, turns, 40.0))
    }
}

/// A cut that takes the strip beside the stairs away.
struct Strip {
    upright: bool,
    at: f32,
    /// The stairs are in the first part.
    first: bool,
    area: f32,
}

fn side_of(upright: bool, first: bool) -> usize {
    match (upright, first) {
        (false, false) => 0,
        (true, true) => 1,
        (false, true) => 2,
        (true, false) => 3,
    }
}

/// The strips around the stairs in the given order, from the outside in.
fn around(c: R, w: i32, h: i32, order: &[usize]) -> Option<Vec<Strip>> {
    let mut r = R { x0: 0, y0: 0, x1: w, y1: h };
    let mut out = Vec::new();
    for side in order {
        let (mut keep, mut part) = (r, r);
        match side {
            0 => (part.y1, keep.y0) = (c.y0, c.y0),
            1 => (keep.x1, part.x0) = (c.x1, c.x1),
            2 => (keep.y1, part.y0) = (c.y1, c.y1),
            _ => (part.x1, keep.x0) = (c.x0, c.x0),
        }
        if part.w() <= 0 || part.h() <= 0 {
            return None;
        }
        let at = match side {
            0 => part.h() as f32 / r.h() as f32,
            1 => keep.w() as f32 / r.w() as f32,
            2 => keep.h() as f32 / r.h() as f32,
            _ => part.w() as f32 / r.w() as f32,
        };
        out.push(Strip { upright: side % 2 == 1, at, first: matches!(side, 1 | 2), area: (part.w() * part.h()) as f32 * U * U });
        r = keep;
    }
    (r == c).then_some(out)
}
