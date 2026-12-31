//! The place on the screens: which screen it is on, the screens drawn as a map, and what a drag or
//! an arrow key makes of it. Pure; the settings map and the watcher both come here.
use domain::ShelfPlace;
use gpui::{Bounds, DisplayId, Pixels, Point, point, px, size};

use super::layout::{LEAST, place_bounds};

/// How close to an edge of the work area a dragged side snaps to it, in map pixels.
const SNAP: f32 = 6.0;
/// How far one arrow key moves or resizes, in screen pixels.
const STEP: f32 = 16.0;

/// A screen as the platform reports it. `bounds` and `work` are its logical coordinates: its own
/// pixels divided by its `scale`.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub id: String,
    pub display: DisplayId,
    pub bounds: Bounds<Pixels>,
    pub work: Bounds<Pixels>,
    pub scale: f32,
    pub main: bool,
}

/// The screen the settings name, else the main one.
pub fn screen_for<'a>(screens: &'a [Screen], wanted: Option<&str>) -> Option<&'a Screen> {
    let named = screens.iter().find(|s| wanted == Some(s.id.as_str()));
    named
        .or_else(|| screens.iter().find(|s| s.main))
        .or_else(|| screens.first())
}

/// `b` of a screen of `scale` in the desk's own pixels, where all screens share one plane.
fn desk(b: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(b.origin.x * scale, b.origin.y * scale),
        size(b.size.width * scale, b.size.height * scale),
    )
}

/// The side of the block that a resize takes: -1 left or top, 1 right or bottom, 0 neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    Move,
    Resize { x: i8, y: i8 },
}

/// The screens drawn into a box, at their true places and sizes.
#[derive(Debug, Clone, Copy)]
pub struct ScreenMap {
    ratio: f32,
    /// Where the desk's zero lands.
    zero: Point<Pixels>,
}

impl ScreenMap {
    /// All of `screens` as large as `room` holds, centred in it.
    pub fn new(screens: &[Screen], room: Bounds<Pixels>) -> Self {
        let all = screens
            .iter()
            .map(|s| desk(s.bounds, s.scale))
            .reduce(|a, b| a.union(&b))
            .unwrap_or(room);
        let ratio = f32::min(
            room.size.width / all.size.width.max(px(1.)),
            room.size.height / all.size.height.max(px(1.)),
        );
        let middle = all.center();
        Self {
            ratio,
            zero: room.center() - point(middle.x * ratio, middle.y * ratio),
        }
    }

    /// Where `b`, of a screen of `scale`, lies on the map.
    pub fn of(&self, b: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
        let b = desk(b, scale);
        Bounds::new(
            self.zero + point(b.origin.x * self.ratio, b.origin.y * self.ratio),
            size(b.size.width * self.ratio, b.size.height * self.ratio),
        )
    }

    /// The desk point under `at`.
    fn desk_at(&self, at: Point<Pixels>) -> Point<Pixels> {
        let ratio = self.ratio.max(f32::EPSILON);
        let from = at - self.zero;
        point(from.x / ratio, from.y / ratio)
    }
}

/// The left, right, top and bottom side of `block`: whether it can be pulled. A side on the work
/// area's edge cannot, unless the one across is on its edge too: the block has to get smaller again.
pub fn free_sides(block: Bounds<Pixels>, work: Bounds<Pixels>) -> [bool; 4] {
    let (left, right) = (block.left() > work.left(), block.right() < work.right());
    let (top, bottom) = (block.top() > work.top(), block.bottom() < work.bottom());
    let (wide, high) = (!left && !right, !top && !bottom);
    [left || wide, right || wide, top || high, bottom || high]
}

/// A block's sides in its work area, in screen pixels from the area's corner.
#[derive(Clone, Copy, PartialEq)]
struct Sides {
    l: f32,
    r: f32,
    t: f32,
    b: f32,
    /// The work area's width and height.
    w: f32,
    h: f32,
}

fn sides(place: &ShelfPlace, work: Bounds<Pixels>) -> Sides {
    let block = place_bounds(place, work);
    Sides {
        l: f32::from(block.left() - work.left()),
        r: f32::from(block.right() - work.left()),
        t: f32::from(block.top() - work.top()),
        b: f32::from(block.bottom() - work.top()),
        w: f32::from(work.size.width),
        h: f32::from(work.size.height),
    }
}

/// What a named screen is stored as: the main one by no name, so it follows the system's choice.
fn stored(screen: &Screen) -> Option<String> {
    (!screen.main).then(|| screen.id.clone())
}

/// `old` with its size kept, its corner at `x`, `y` pixels of `to`'s work area, inside it.
fn moved(old: &ShelfPlace, to: &Screen, x: f32, y: f32) -> ShelfPlace {
    let s = sides(old, to.work);
    ShelfPlace {
        screen: stored(to),
        x: x.round().clamp(0., s.w - (s.r - s.l)) / s.w,
        y: y.round().clamp(0., s.h - (s.b - s.t)) / s.h,
        ..old.clone()
    }
}

/// `old` on `shown` with the sides `s`; a resize of one axis leaves the other's fractions.
fn sized(old: &ShelfPlace, shown: &Screen, was: Sides, s: Sides) -> ShelfPlace {
    let mut place = old.clone();
    place.screen = stored(shown);
    if (s.l, s.r) != (was.l, was.r) {
        (place.x, place.w) = (s.l.round() / s.w, (s.r - s.l).round() / s.w);
    }
    if (s.t, s.b) != (was.t, was.b) {
        (place.y, place.h) = (s.t.round() / s.h, (s.b - s.t).round() / s.h);
    }
    place
}

/// `new` if the block then stands elsewhere than before, else `old` as it was: a screen that is
/// not connected stays named until the block really moves.
fn changed(screens: &[Screen], old: &ShelfPlace, new: ShelfPlace) -> ShelfPlace {
    let at = |p: &ShelfPlace| {
        screen_for(screens, p.screen.as_deref()).map(|s| (s.id.clone(), place_bounds(p, s.work)))
    };
    match at(old) == at(&new) {
        true => old.clone(),
        false => new,
    }
}

/// `value`, or `edge` when it is within `by` of it.
fn snap(value: f32, edge: f32, by: f32) -> f32 {
    match (value - edge).abs() <= by {
        true => edge,
        false => value,
    }
}

/// The smallest side a resize allows along an axis of `room` pixels.
fn least(room: f32) -> f32 {
    LEAST.min(room)
}

/// `place` after the pointer went from `from` to `to` on the map, holding `grip`. A moved block
/// goes to the screen under the pointer and keeps its share of that screen's size.
pub fn dragged(
    screens: &[Screen],
    map: &ScreenMap,
    place: &ShelfPlace,
    grip: Grip,
    from: Point<Pixels>,
    to: Point<Pixels>,
) -> ShelfPlace {
    let Some(shown) = screen_for(screens, place.screen.as_deref()) else {
        return place.clone();
    };
    if from == to {
        return place.clone();
    }
    let new = match grip {
        Grip::Move => {
            let pointer = map.desk_at(to);
            // the screen under the pointer, else the nearest
            let away = |s: &&Screen| {
                let b = desk(s.bounds, s.scale);
                let dx = f32::from((b.left() - pointer.x).max(pointer.x - b.right())).max(0.);
                let dy = f32::from((b.top() - pointer.y).max(pointer.y - b.bottom())).max(0.);
                dx * dx + dy * dy
            };
            let target = screens
                .iter()
                .min_by(|a, b| away(a).total_cmp(&away(b)))
                .unwrap_or(shown);
            let block = desk(place_bounds(place, shown.work), shown.scale);
            // the pointer keeps the spot of the block it took, as a share of its size
            let held = map.desk_at(from) - block.origin;
            let new = sides(place, target.work);
            let x = f32::from(pointer.x) / target.scale
                - held.x / block.size.width * (new.r - new.l)
                - f32::from(target.work.left());
            let y = f32::from(pointer.y) / target.scale
                - held.y / block.size.height * (new.b - new.t)
                - f32::from(target.work.top());
            let by = SNAP / map.ratio.max(f32::EPSILON) / target.scale;
            let x = snap(snap(x, 0., by), new.w - (new.r - new.l), by);
            let y = snap(snap(y, 0., by), new.h - (new.b - new.t), by);
            moved(place, target, x, y)
        }
        Grip::Resize { x, y } => {
            let was = sides(place, shown.work);
            let by = SNAP / map.ratio.max(f32::EPSILON) / shown.scale;
            let delta = map.desk_at(to) - map.desk_at(from);
            let (dx, dy) = (
                f32::from(delta.x) / shown.scale,
                f32::from(delta.y) / shown.scale,
            );
            let mut s = was;
            match x {
                -1 => s.l = snap(s.l + dx, 0., by).clamp(0., s.r - least(s.w)),
                1 => s.r = snap(s.r + dx, s.w, by).clamp(s.l + least(s.w), s.w),
                _ => {}
            }
            match y {
                -1 => s.t = snap(s.t + dy, 0., by).clamp(0., s.b - least(s.h)),
                1 => s.b = snap(s.b + dy, s.h, by).clamp(s.t + least(s.h), s.h),
                _ => {}
            }
            sized(place, shown, was, s)
        }
    };
    changed(screens, place, new)
}

/// The next screen from `from` towards `dir`.
fn beside<'a>(screens: &'a [Screen], from: &Screen, (dx, dy): (i8, i8)) -> Option<&'a Screen> {
    let here = desk(from.bounds, from.scale);
    let far = |s: &&Screen| {
        let way = desk(s.bounds, s.scale).center() - here.center();
        f32::from(way.x).hypot(f32::from(way.y))
    };
    screens
        .iter()
        .filter(|s| {
            let there = desk(s.bounds, s.scale);
            let one = px(1.);
            (dx > 0 && there.left() >= here.right() - one)
                || (dx < 0 && there.right() <= here.left() + one)
                || (dy > 0 && there.top() >= here.bottom() - one)
                || (dy < 0 && there.bottom() <= here.top() + one)
        })
        .min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// `place` after one arrow key towards `dir`. A move against an edge goes on to the screen beyond
/// it; a resize moves the side that is free, the right or bottom one when both are.
pub fn nudged(screens: &[Screen], place: &ShelfPlace, dir: (i8, i8), resize: bool) -> ShelfPlace {
    let Some(shown) = screen_for(screens, place.screen.as_deref()) else {
        return place.clone();
    };
    let was = sides(place, shown.work);
    let (dx, dy) = (f32::from(dir.0) * STEP, f32::from(dir.1) * STEP);
    let new = if resize {
        let mut s = was;
        match s.r >= s.w && s.l > 0. {
            true => s.l = (s.l + dx).clamp(0., s.r - least(s.w)),
            false => s.r = (s.r + dx).clamp(s.l + least(s.w), s.w),
        }
        match s.b >= s.h && s.t > 0. {
            true => s.t = (s.t + dy).clamp(0., s.b - least(s.h)),
            false => s.b = (s.b + dy).clamp(s.t + least(s.h), s.h),
        }
        sized(place, shown, was, s)
    } else {
        let stuck = match dir {
            (-1, _) => was.l <= 0.,
            (1, _) => was.r >= was.w,
            (_, -1) => was.t <= 0.,
            _ => was.b >= was.h,
        };
        match stuck.then(|| beside(screens, shown, dir)).flatten() {
            // in at the side that faces where it came from, the other axis as it was
            Some(next) => {
                let s = sides(place, next.work);
                let mut new = place.clone();
                new.screen = stored(next);
                match dir {
                    (-1, _) => new.x = (s.w - (s.r - s.l)) / s.w,
                    (1, _) => new.x = 0.,
                    (_, -1) => new.y = (s.h - (s.b - s.t)) / s.h,
                    _ => new.y = 0.,
                }
                new
            }
            None => moved(place, shown, was.l + dx, was.t + dy),
        }
    };
    changed(screens, place, new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(id: &str, x: f32, y: f32, w: f32, h: f32, scale: f32, main: bool) -> Screen {
        let bounds = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        // a task bar of 40 at the foot
        let work = Bounds::new(bounds.origin, size(px(w), px(h - 40.)));
        Screen {
            id: id.into(),
            display: DisplayId::new(1),
            bounds,
            work,
            scale,
            main,
        }
    }

    /// The main screen, and left of and above it a smaller one at 150 %: 1920x1080 of its own
    /// pixels from (-1920, -300).
    fn two() -> [Screen; 2] {
        [
            screen("main", 0., 0., 2560., 1440., 1.0, true),
            screen("left", -1280., -200., 1280., 720., 1.5, false),
        ]
    }

    fn room() -> Bounds<Pixels> {
        Bounds::new(point(px(24.), px(16.)), size(px(448.), px(144.)))
    }

    fn place(screen: Option<&str>, x: f32, y: f32, w: f32, h: f32) -> ShelfPlace {
        ShelfPlace {
            screen: screen.map(Into::into),
            x,
            y,
            w,
            h,
        }
    }

    fn bounds_of(screens: &[Screen], p: &ShelfPlace) -> (String, Bounds<Pixels>) {
        let s = screen_for(screens, p.screen.as_deref()).unwrap();
        (s.id.clone(), place_bounds(p, s.work))
    }

    fn middle(screens: &[Screen], p: &ShelfPlace) -> Point<Pixels> {
        let s = screen_for(screens, p.screen.as_deref()).unwrap();
        ScreenMap::new(screens, room())
            .of(place_bounds(p, s.work), s.scale)
            .center()
    }

    fn drag(screens: &[Screen], p: &ShelfPlace, grip: Grip, dx: f32, dy: f32) -> ShelfPlace {
        let map = ScreenMap::new(screens, room());
        let from = middle(screens, p);
        dragged(screens, &map, p, grip, from, from + point(px(dx), px(dy)))
    }

    fn near(a: Pixels, b: f32) {
        assert!((f32::from(a) - b).abs() < 0.01, "{a:?} is not {b}");
    }

    #[test]
    fn the_screens_stand_on_the_map_as_on_the_desk() {
        let screens = two();
        let map = ScreenMap::new(&screens, room());
        let [main, left] = [&screens[0], &screens[1]].map(|s| map.of(s.bounds, s.scale));
        // 4480 x 1740 desk pixels into 448 x 144: the height holds it
        let ratio = 144. / 1740.;
        near(left.right(), f32::from(main.left()));
        near(main.size.width, 2560. * ratio);
        near(left.size.width, 1920. * ratio);
        near(left.size.height, 1080. * ratio);
        near(main.top() - left.top(), 300. * ratio);
        near(left.top(), 16.);
        near(main.bottom(), 160.);
        // centred in the width it does not use
        near(left.left() - px(24.), f32::from(px(472.) - main.right()));
    }

    #[test]
    fn a_drag_moves_and_snaps_to_corners_and_edges() {
        let screens = two();
        let start = place(None, 0.4, 0.4, 0.1, 0.1);
        let moved = drag(&screens, &start, Grip::Move, 10., 5.);
        let (on, b) = bounds_of(&screens, &moved);
        assert_eq!((on.as_str(), moved.w, moved.h), ("main", 0.1, 0.1));
        // 10 map pixels are 120.8 screen pixels
        assert!((f32::from(b.left() - bounds_of(&screens, &start).1.left()) - 121.).abs() <= 1.);
        // within 6 map pixels of the top right corner
        let start = place(None, 0.87, 0.04, 0.1, 0.1);
        let corner = drag(&screens, &start, Grip::Move, 2., -1.);
        let (_, b) = bounds_of(&screens, &corner);
        assert_eq!((b.right(), b.top()), (px(2560.), px(0.)));
        // and of the bottom edge of the work area only
        let start = place(None, 0.4, 0.85, 0.1, 0.1);
        let edge = drag(&screens, &start, Grip::Move, 0., 2.);
        let (_, b) = bounds_of(&screens, &edge);
        assert_eq!(b.bottom(), px(1400.));
        near(b.left(), 1024.);
    }

    #[test]
    fn a_place_never_leaves_the_work_area() {
        let screens = two();
        for (dx, dy) in [(900., 900.), (-900., -900.), (900., -900.), (-900., 900.)] {
            for grip in [
                Grip::Move,
                Grip::Resize { x: -1, y: -1 },
                Grip::Resize { x: 1, y: 1 },
            ] {
                let p = drag(&screens, &place(None, 0.4, 0.4, 0.1, 0.1), grip, dx, dy);
                let (on, b) = bounds_of(&screens, &p);
                let work = screens.iter().find(|s| s.id == on).unwrap().work;
                assert!(
                    b.left() >= work.left()
                        && b.top() >= work.top()
                        && b.right() <= work.right()
                        && b.bottom() <= work.bottom(),
                    "{grip:?} {dx} {dy}: {b:?} outside {work:?}"
                );
                assert!(
                    p.x >= 0. && p.y >= 0. && p.x + p.w <= 1.001 && p.y + p.h <= 1.001,
                    "{p:?}"
                );
            }
        }
    }

    #[test]
    fn to_another_screen_and_back_keeps_the_fractions() {
        let screens = two();
        let start = place(None, 0.4, 0.4, 0.1, 0.1);
        let map = ScreenMap::new(&screens, room());
        let from = middle(&screens, &start);
        let there = map.of(screens[1].bounds, screens[1].scale).center();
        let away = dragged(&screens, &map, &start, Grip::Move, from, there);
        assert_eq!(away.screen.as_deref(), Some("left"));
        assert_eq!((away.w, away.h), (start.w, start.h));
        let back = dragged(
            &screens,
            &map,
            &away,
            Grip::Move,
            middle(&screens, &away),
            from,
        );
        assert_eq!(back.screen, None, "the main screen is not named");
        assert_eq!((back.w, back.h), (start.w, start.h));
        assert_eq!(bounds_of(&screens, &back), bounds_of(&screens, &start));
    }

    #[test]
    fn arrows_move_and_push_through_to_the_next_screen() {
        let screens = two();
        let start = place(None, 0.4, 0.4, 0.1, 0.1);
        let right = nudged(&screens, &start, (1, 0), false);
        near(bounds_of(&screens, &right).1.left(), 1040.);
        let down = nudged(&screens, &start, (0, 1), false);
        near(bounds_of(&screens, &down).1.top(), 576.);
        // at the left edge, one more goes to the screen there, at its right edge
        let flush = place(None, 0.0, 0.5, 0.1, 0.1);
        let over = nudged(&screens, &flush, (-1, 0), false);
        assert_eq!(over.screen.as_deref(), Some("left"));
        assert_eq!(bounds_of(&screens, &over).1.right(), px(0.));
        assert_eq!((over.y, over.w, over.h), (0.5, 0.1, 0.1));
        let back = nudged(&screens, &over, (1, 0), false);
        assert_eq!(back, flush);
        // nothing that way: nothing changes
        let top = place(None, 0.4, 0.0, 0.1, 0.1);
        assert_eq!(nudged(&screens, &top, (0, -1), false), top);
    }

    #[test]
    fn a_resize_takes_the_free_sides_down_to_the_smallest_size() {
        let screens = two();
        // the default stands top right: its left and bottom sides are free
        let start = ShelfPlace::default();
        let (_, b) = bounds_of(&screens, &start);
        assert_eq!(free_sides(b, screens[0].work), [true, false, false, true]);
        let wider = nudged(&screens, &start, (-1, 0), true);
        let (_, w) = bounds_of(&screens, &wider);
        assert_eq!(
            (w.right(), w.size.width),
            (px(2560.), b.size.width + px(16.))
        );
        let taller = nudged(&screens, &start, (0, 1), true);
        let (_, t) = bounds_of(&screens, &taller);
        assert_eq!((t.top(), t.size.height), (px(0.), b.size.height + px(16.)));
        // dragged by the free corner, past the other sides
        let small = drag(&screens, &start, Grip::Resize { x: -1, y: 1 }, 900., -900.);
        let (_, s) = bounds_of(&screens, &small);
        assert_eq!(s.size, size(px(80.), px(80.)));
        assert_eq!((s.right(), s.top()), (px(2560.), px(0.)));
        // a side in the middle of the screen grows where the arrow points
        let middle = place(None, 0.4, 0.4, 0.1, 0.1);
        let (_, m) = bounds_of(&screens, &middle);
        let (_, g) = bounds_of(&screens, &nudged(&screens, &middle, (1, 0), true));
        assert_eq!((g.left(), g.size.width), (m.left(), m.size.width + px(16.)));
    }

    #[test]
    fn what_changes_nothing_keeps_a_screen_that_is_gone() {
        let screens = two();
        let gone = place(Some("gone"), 0.9, 0.0, 0.1, 0.1);
        assert_eq!(drag(&screens, &gone, Grip::Move, 0., 0.), gone);
        // pushed further into the corner it already stands in
        assert_eq!(drag(&screens, &gone, Grip::Move, 3., -3.), gone);
        let moved = drag(&screens, &gone, Grip::Move, -20., 0.);
        assert_eq!(moved.screen, None);
    }
}
