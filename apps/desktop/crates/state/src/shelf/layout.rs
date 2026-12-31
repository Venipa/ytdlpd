//! Where the shelf stands and what each point of its window means. Pure: highlight and drop both
//! go through [`target_at`].
use domain::{Preset, ShelfChoices, ShelfPlace};
use gpui::{Bounds, Pixels, Point, point, px, size};

/// Width of the shelf, its 1 px border included.
pub const WIDTH: f32 = 360.0;
/// Height of the header (title, thumbnail, two lines).
pub const HEADER: f32 = 78.0;
/// The shelf's border.
pub const BORDER: f32 = 1.0;
/// A full-width choice row, and a row of the list that stays.
pub const ROW: f32 = 32.0;
/// A choice button.
pub const BUTTON: f32 = 44.0;
/// A section's label line.
pub const LABEL: f32 = 20.0;
/// Space above and below the choices of a section, and the line above it.
pub const PAD: f32 = 6.0;
pub const LINE: f32 = 1.0;
/// Space left and right of the buttons, and between them.
pub const SIDE: f32 = 12.0;
pub const GAP: f32 = 4.0;
/// Space under a section's buttons.
pub const UNDER_BUTTONS: f32 = 4.0;
/// The line under an ending's header with Undo or Close.
pub const FOOTER: f32 = 41.0;
/// The most rows the list that stays shows; the rest scroll.
pub const LIST_ROWS: usize = 6;
/// The tab a copied link shows first.
pub const TAB: (f32, f32) = (208.0, 46.0);
/// A row of the tab's menu, and the space above and below them.
pub const MENU_ROW: f32 = 28.0;
pub const MENU_PAD: f32 = 4.0;
/// The close button of a shelf that came for a copied link, and how far it stands in from the header.
pub const CLOSE: f32 = 20.0;
const CLOSE_IN: f32 = 8.0;

/// Something a link can be dropped on besides the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Choice {
    Preset(Preset),
    WholeList,
    ShowInFolder,
    Later,
    /// The tab's menu: not for an hour, never for this site, the settings.
    Hour,
    Never,
    Settings,
}

/// What a point means: a choice, or else the default download.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Default,
    Choice(Choice),
    /// The close button; only a shelf for a copied link has one.
    Close,
}

/// A block of choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKind {
    Video,
    Audio,
    /// Whole list, show in folder, decide later: rows without a label.
    Other,
}

/// A block of choices with the line above it and its label.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub kind: SectionKind,
    pub bounds: Bounds<Pixels>,
    pub label: Option<Bounds<Pixels>>,
}

/// The side of the work area the shelf slides out of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

/// The window and what stands in it. `window` is in screen coordinates, all else in the window's.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub window: Bounds<Pixels>,
    pub shelf: Bounds<Pixels>,
    pub header: Bounds<Pixels>,
    /// The header stands below the choices.
    pub header_at_bottom: bool,
    pub sections: Vec<Section>,
    /// Each choice as drawn.
    pub cells: Vec<(Choice, Bounds<Pixels>)>,
    /// The footer or list of an ending.
    pub body: Option<Bounds<Pixels>>,
    /// The close button, inside the header.
    pub close: Option<Bounds<Pixels>>,
    pub slide_from: Edge,
}

/// What a layout is made from.
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    /// The screen's work area.
    pub work: Bounds<Pixels>,
    pub place: &'a ShelfPlace,
    pub choices: ShelfChoices,
    /// The choices shown; empty while only the header is.
    pub rows: &'a [Choice],
    /// `Some` for an ending, with the height under the header: the window is the shelf alone then.
    pub ending: Option<f32>,
}

/// The smallest side of a place, in pixels: less is too small to hit with a drag.
pub const LEAST: f32 = 80.0;

/// The place in screen coordinates, kept inside the work area whatever the file says.
pub fn place_bounds(place: &ShelfPlace, work: Bounds<Pixels>) -> Bounds<Pixels> {
    let default = ShelfPlace::default();
    let part = |value: f32, or: f32| match value.is_finite() {
        true => value.clamp(0.0, 1.0),
        false => or,
    };
    let (w, h) = (f32::from(work.size.width), f32::from(work.size.height));
    let pw = (part(place.w, default.w) * w).round().max(LEAST).min(w);
    let ph = (part(place.h, default.h) * h).round().max(LEAST).min(h);
    let x = (part(place.x, default.x) * w).round().min(w - pw);
    let y = (part(place.y, default.y) * h).round().min(h - ph);
    Bounds::new(work.origin + point(px(x), px(y)), size(px(pw), px(ph)))
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

fn kind_of(choice: Choice) -> SectionKind {
    match choice {
        Choice::Preset(Preset::Audio(_)) => SectionKind::Audio,
        Choice::Preset(_) => SectionKind::Video,
        _ => SectionKind::Other,
    }
}

/// Blocks of choices, the choices in them, and where they end.
type Picks = (Vec<Section>, Vec<(Choice, Bounds<Pixels>)>, f32);

/// The sections from `top` on, in the shelf's coordinates.
fn sections(rows: &[Choice], style: ShelfChoices, top: f32) -> Picks {
    let inner = WIDTH - 2.0 * BORDER;
    let (mut sections, mut cells, mut y) = (Vec::new(), Vec::new(), top);
    for group in rows.chunk_by(|a, b| kind_of(*a) == kind_of(*b)) {
        let kind = kind_of(group[0]);
        let start = y;
        y += LINE + PAD;
        let label = (kind != SectionKind::Other).then(|| rect(BORDER, y, inner, LABEL));
        y += if label.is_some() { LABEL } else { 0.0 };
        if style == ShelfChoices::Buttons && label.is_some() {
            let n = group.len() as f32;
            let width = (inner - 2.0 * SIDE - GAP * (n - 1.0)) / n;
            for (i, choice) in group.iter().enumerate() {
                let x = BORDER + SIDE + i as f32 * (width + GAP);
                cells.push((*choice, rect(x, y, width, BUTTON)));
            }
            y += BUTTON + UNDER_BUTTONS;
        } else {
            for choice in group {
                cells.push((*choice, rect(BORDER, y, inner, ROW)));
                y += ROW;
            }
        }
        y += PAD;
        sections.push(Section {
            kind,
            bounds: rect(BORDER, start, inner, y - start),
            label,
        });
    }
    (sections, cells, y)
}

pub fn layout(frame: Frame<'_>) -> Layout {
    let work = frame.work;
    let place = place_bounds(frame.place, work);
    let header_at_bottom = place.center().y > work.center().y;

    let (_, _, picks) = sections(frame.rows, frame.choices, 0.0);
    let under = frame.ending.unwrap_or(picks);
    let height = 2.0 * BORDER + HEADER + under;

    let shelf = standing(work, place, WIDTH, height);
    let window = match frame.ending {
        Some(_) => shelf,
        None => place.union(&shelf),
    };

    let at = shelf.origin - window.origin;
    let moved = |b: Bounds<Pixels>| Bounds::new(b.origin + at, b.size);
    let inner = WIDTH - 2.0 * BORDER;
    let (header_y, under_y) = match header_at_bottom {
        true => (BORDER + under, BORDER),
        false => (BORDER, BORDER + HEADER),
    };
    let (mut sections, mut cells, _) = sections(frame.rows, frame.choices, under_y);
    for section in &mut sections {
        section.bounds = moved(section.bounds);
        section.label = section.label.map(moved);
    }
    for cell in &mut cells {
        cell.1 = moved(cell.1);
    }

    Layout {
        window,
        shelf: moved(rect(0.0, 0.0, WIDTH, height)),
        header: moved(rect(BORDER, header_y, inner, HEADER)),
        header_at_bottom,
        sections,
        cells,
        body: frame.ending.map(|h| moved(rect(BORDER, under_y, inner, h))),
        close: None,
        slide_from: nearest_side(work, place),
    }
}

/// Where a box of this size stands for the place: the same share of the free width, so corners
/// stay corners, and at the place's edge on the header's side.
fn standing(
    work: Bounds<Pixels>,
    place: Bounds<Pixels>,
    width: f32,
    height: f32,
) -> Bounds<Pixels> {
    let free = |all: Pixels, taken: Pixels| f32::from(all - taken);
    let spare = free(work.size.width, place.size.width);
    let share = match spare > 0.0 {
        true => free(place.origin.x, work.origin.x) / spare,
        false => 0.0,
    };
    let x = work.origin.x + px((share * free(work.size.width, px(width)).max(0.0)).round());
    let y = match place.center().y > work.center().y {
        true => place.bottom() - px(height),
        false => place.top(),
    };
    let y = y.min(work.bottom() - px(height)).max(work.top());
    Bounds::new(point(x, y), size(px(width), px(height)))
}

/// The side of the work area the place is closest to.
fn nearest_side(work: Bounds<Pixels>, place: Bounds<Pixels>) -> Edge {
    let middle = place.center();
    [
        (Edge::Right, work.right() - middle.x),
        (Edge::Top, middle.y - work.top()),
        (Edge::Bottom, work.bottom() - middle.y),
        (Edge::Left, middle.x - work.left()),
    ]
    .into_iter()
    .min_by(|a, b| f32::from(a.1).total_cmp(&f32::from(b.1)))
    .map_or(Edge::Right, |e| e.0)
}

impl Layout {
    /// The same shelf for a copied link: its window is the shelf alone, so clicks beside it pass,
    /// and it has a close button.
    pub fn for_click(mut self) -> Self {
        let back = point(px(0.), px(0.)) - self.shelf.origin;
        let moved = |b: Bounds<Pixels>| Bounds::new(b.origin + back, b.size);
        self.window = Bounds::new(self.window.origin + self.shelf.origin, self.shelf.size);
        self.shelf = moved(self.shelf);
        self.header = moved(self.header);
        for section in &mut self.sections {
            section.bounds = moved(section.bounds);
            section.label = section.label.map(moved);
        }
        for cell in &mut self.cells {
            cell.1 = moved(cell.1);
        }
        self.close = Some(rect(
            f32::from(self.header.right()) - CLOSE_IN - CLOSE,
            f32::from(self.header.top()) + CLOSE_IN,
            CLOSE,
            CLOSE,
        ));
        self
    }
}

/// The tab (no `items`) or its menu: a small box at the place, on its own.
pub fn small(work: Bounds<Pixels>, place: &ShelfPlace, items: &[Choice]) -> Layout {
    let place = place_bounds(place, work);
    let (width, height) = match items.len() {
        0 => TAB,
        n => (TAB.0, 2.0 * (BORDER + MENU_PAD) + n as f32 * MENU_ROW),
    };
    let window = standing(work, place, width, height);
    let shelf = rect(0.0, 0.0, width, height);
    let cells = items
        .iter()
        .enumerate()
        .map(|(i, &item)| {
            let y = BORDER + MENU_PAD + i as f32 * MENU_ROW;
            (item, rect(BORDER, y, width - 2.0 * BORDER, MENU_ROW))
        })
        .collect();
    Layout {
        window,
        shelf,
        // a menu has none: every point of it is an item's
        header: match items.is_empty() {
            true => shelf,
            false => rect(0.0, 0.0, width, 0.0),
        },
        header_at_bottom: false,
        sections: Vec::new(),
        cells,
        body: None,
        close: None,
        slide_from: nearest_side(work, place),
    }
}

/// Whether `at` is on `b`'s pixels: its right and bottom edges are the next one's.
fn covers(b: &Bounds<Pixels>, at: Point<Pixels>) -> bool {
    at.x >= b.left() && at.x < b.right() && at.y >= b.top() && at.y < b.bottom()
}

/// What a point of the window means. A point of the shelf outside its header is the nearest
/// choice (labels, lines, paddings and gaps have no dead spots); all else is the default.
pub fn target_at(layout: &Layout, at: Point<Pixels>) -> Target {
    if layout.close.is_some_and(|close| covers(&close, at)) {
        return Target::Close;
    }
    // the choices reach from the header to the shelf's far edge, borders included
    let beyond = match layout.header_at_bottom {
        true => at.y < layout.header.top(),
        false => at.y >= layout.header.bottom(),
    };
    if !beyond || !layout.shelf.contains(&at) {
        return Target::Default;
    }
    let distance = |b: &Bounds<Pixels>| {
        let axis = |v: Pixels, from: Pixels, to: Pixels| f32::from((from - v).max(v - to)).max(0.0);
        let dx = axis(at.x, b.left(), b.right());
        let dy = axis(at.y, b.top(), b.bottom());
        dx * dx + dy * dy
    };
    layout
        .cells
        .iter()
        // where two cells touch, the line belongs to the one it starts
        .min_by(|a, b| {
            distance(&a.1)
                .total_cmp(&distance(&b.1))
                .then_with(|| (!covers(&a.1, at)).cmp(&!covers(&b.1, at)))
        })
        .map_or(Target::Default, |cell| Target::Choice(cell.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::{AudioFormat as A, VideoQuality as V};
    use std::collections::{HashSet, VecDeque};

    fn work() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1040.)))
    }

    fn rows(extra: bool) -> Vec<Choice> {
        let video = [V::Best, V::P1080, V::P720, V::P480].map(|q| Choice::Preset(Preset::Video(q)));
        let audio = [A::Best, A::Mp3, A::M4a].map(|a| Choice::Preset(Preset::Audio(a)));
        let mut rows: Vec<Choice> = video.into_iter().chain(audio).collect();
        if extra {
            rows.insert(1, Choice::Preset(Preset::Video(V::P1440)));
            rows.extend([Choice::WholeList, Choice::ShowInFolder]);
        }
        rows.push(Choice::Later);
        rows
    }

    /// Top right, bottom left, and a place wider than the shelf in the middle of the top edge.
    fn places() -> [ShelfPlace; 3] {
        let place = |x, y, w, h| ShelfPlace {
            screen: None,
            x,
            y,
            w,
            h,
        };
        [
            ShelfPlace::default(),
            place(0.0, 0.855, 0.12, 0.145),
            place(0.3, 0.1, 0.4, 0.2),
        ]
    }

    fn every_layout() -> Vec<Layout> {
        let mut all = Vec::new();
        for place in &places() {
            for choices in [ShelfChoices::Rows, ShelfChoices::Buttons] {
                for rows in [rows(false), rows(true)] {
                    all.push(layout(Frame {
                        work: work(),
                        place,
                        choices,
                        rows: &rows,
                        ending: None,
                    }));
                }
            }
        }
        all
    }

    #[test]
    fn the_window_is_the_box_of_the_place_and_the_shelf() {
        for l in every_layout() {
            assert!(l.shelf.size.height > px(HEADER), "{l:?}");
            let place = places().iter().map(|p| place_bounds(p, work())).find(|p| {
                let shelf = Bounds::new(l.window.origin + l.shelf.origin, l.shelf.size);
                p.union(&shelf) == l.window
            });
            assert!(place.is_some(), "{l:?}");
            let shelf = Bounds::new(l.window.origin + l.shelf.origin, l.shelf.size);
            assert_eq!(
                work().intersect(&shelf),
                shelf,
                "the shelf leaves the screen: {l:?}"
            );
            assert_eq!(
                l.header_at_bottom,
                place.unwrap().center().y > work().center().y
            );
        }
    }

    #[test]
    fn the_header_stays_when_the_choices_arrive() {
        for place in &places() {
            let at = |rows: &[Choice]| {
                let l = layout(Frame {
                    work: work(),
                    place,
                    choices: ShelfChoices::Rows,
                    rows,
                    ending: None,
                });
                l.window.origin + l.header.origin
            };
            assert_eq!(at(&[]), at(&rows(true)), "{place:?}");
        }
    }

    #[test]
    fn every_pixel_has_a_target_and_each_choice_is_one_area_at_least_as_drawn() {
        for l in every_layout() {
            for scale in [1.0f32, 1.25, 1.5, 2.0] {
                let w = (f32::from(l.window.size.width) * scale).ceil() as usize;
                let h = (f32::from(l.window.size.height) * scale).ceil() as usize;
                let at = |x: usize, y: usize| {
                    point(px((x as f32 + 0.5) / scale), px((y as f32 + 0.5) / scale))
                };
                let map: Vec<Target> = (0..w * h)
                    .map(|i| target_at(&l, at(i % w, i / w)))
                    .collect();
                for (choice, cell) in &l.cells {
                    let target = Target::Choice(*choice);
                    let mut drawn = 0;
                    for (i, found) in map.iter().enumerate() {
                        if covers(cell, at(i % w, i / w)) {
                            drawn += 1;
                            assert_eq!(*found, target, "drawn pixel means something else {scale}");
                        }
                    }
                    let all: HashSet<usize> =
                        (0..map.len()).filter(|&i| map[i] == target).collect();
                    assert!(drawn > 0 && all.len() >= drawn, "{choice:?} {scale}");
                    // one connected area
                    let start = *all.iter().next().unwrap();
                    let mut seen = HashSet::from([start]);
                    let mut queue = VecDeque::from([start]);
                    while let Some(i) = queue.pop_front() {
                        let (x, y) = (i % w, i / w);
                        let near = [
                            (x > 0).then(|| i - 1),
                            (x + 1 < w).then(|| i + 1),
                            (y > 0).then(|| i - w),
                            (y + 1 < h).then(|| i + w),
                        ];
                        for n in near.into_iter().flatten() {
                            if all.contains(&n) && seen.insert(n) {
                                queue.push_back(n);
                            }
                        }
                    }
                    assert_eq!(seen.len(), all.len(), "{choice:?} is split at {scale}");
                }
                assert_eq!(l.cells.len(), rows_of(&l));
            }
        }
    }

    fn rows_of(l: &Layout) -> usize {
        match l.cells.iter().any(|c| c.0 == Choice::WholeList) {
            true => rows(true).len(),
            false => rows(false).len(),
        }
    }

    #[test]
    fn what_is_not_a_choice_is_the_default_and_the_choices_leave_no_gap() {
        for l in every_layout() {
            let shelf = l.shelf;
            let mid = |b: Bounds<Pixels>| b.center();
            assert_eq!(target_at(&l, mid(l.header)), Target::Default);
            for section in &l.sections {
                // its label, line, padding and both borders belong to a choice
                for y in [
                    section.bounds.top() + px(0.5),
                    section.bounds.bottom() - px(0.5),
                ] {
                    for x in [
                        shelf.left() + px(0.5),
                        shelf.center().x,
                        shelf.right() - px(0.5),
                    ] {
                        assert_ne!(target_at(&l, point(x, y)), Target::Default, "{section:?}");
                    }
                }
            }
            // beside the shelf and outside the window
            for p in [
                point(px(-5.), px(-5.)),
                point(l.window.size.width + px(5.), px(1.)),
            ] {
                assert_eq!(target_at(&l, p), Target::Default);
            }
        }
    }

    #[test]
    fn a_broken_place_from_the_file_still_lands_on_the_screen() {
        for place in [
            ShelfPlace {
                screen: None,
                x: f32::NAN,
                y: 9.0,
                w: -1.0,
                h: f32::INFINITY,
            },
            ShelfPlace {
                screen: None,
                x: -3.0,
                y: -3.0,
                w: 50.0,
                h: 0.0,
            },
        ] {
            let b = place_bounds(&place, work());
            assert_eq!(work().intersect(&b), b);
            assert!(b.size.width >= px(40.) && b.size.height >= px(40.), "{b:?}");
        }
    }
}
