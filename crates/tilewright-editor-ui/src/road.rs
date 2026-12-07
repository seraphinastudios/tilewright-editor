// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Terrain mode's Road rule: a line of clicked tiles that becomes one
//! ordinary brush stroke. A road is local input only, like a drag stroke:
//! it keeps the clicked points and nothing else, and its corridor is the
//! brush stamped along the straight cell line between consecutive points
//! by [`Stroke::stamp`], the same code that stamps between a drag's pointer
//! samples, clipped to the view and capped the same way. Finishing it
//! yields the [`Action::PaintStroke`](crate::Action::PaintStroke) or
//! [`Action::ScatterTerrain`](crate::Action::ScatterTerrain) a drag
//! through the same tiles in the same order would; no new kind of edit
//! exists for roads, so nothing about a road is recorded but its cells.
//!
//! Grading is a second step ([`BuiltRoad`], [`RoadMemory`]): once a road's
//! change is published the desktop remembers the cells that change
//! recorded, and "Grade road" publishes an ordinary
//! [`Action::FlattenHeights`] or [`Action::SmoothHeights`] over exactly
//! those cells, as a second Undo step. Nothing new is
//! recorded for that either.
//!
//! With a road style chosen (`editing.road_styles`,
//! `decisions/0019-draw-road.md`) the same clicked points become one
//! [`Action::DrawRoad`] instead, which records the points themselves and,
//! for a style with heights, one height per point ([`Road::heights`]):
//! the committed ground at the point, sampled when it was clicked, for a
//! grade; that ground less the style's depth, the riverbed, for a carve,
//! except that a carve begun on the last point of the carve of the same
//! style this desktop just published ([`StyledEnd`]) starts on that
//! road's recorded bed, so a continued river joins without a step.
use tilewright_editor_preview::{
    HeightGrant, PreviewCatalog, RoadBank, RoadHeights, RoadPaint, RoadStyle,
};
use tilewright_source::World;

use crate::Action;
use crate::brush::{Brush, Stroke, StrokeTarget};

/// Most points one road holds. The view holds at most the stroke cap's
/// cells, so this only bounds a person clicking on and on.
pub const MAXIMUM_ROAD_POINTS: usize = 256;

/// Whether road style `style` draws from a palette, in its centre or its
/// bank: a road drawn with it records a seed.
#[must_use]
pub fn draws_palette(style: &RoadStyle) -> bool {
    matches!(style.center, RoadPaint::Palette(_))
        || matches!(
            style.bank,
            Some(RoadBank {
                paint: RoadPaint::Palette(_),
                ..
            })
        )
}

/// A road being drawn: the tiles clicked, in click order, of one grid of
/// one plane layer, the committed height sampled at each when it was
/// clicked, and the scatter seed it keeps once one is drawn.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Road {
    plane: String,
    layer: i32,
    grid: String,
    points: Vec<[i64; 2]>,
    /// The committed height of each point's tile when it was clicked;
    /// `None` where it has no map chunk. Only a road style with heights
    /// reads them.
    samples: Vec<Option<i32>>,
    /// The end of the styled road this desktop last published, when this
    /// road began on its last point: a carve of the same style starts on
    /// its recorded bed.
    continues: Option<StyledEnd>,
    /// The scatter seed drawn for this road: at its first point when a
    /// palette is chosen, else when one is chosen while it is drawn. It is
    /// kept for the rest of the road, so the preview draws the values
    /// finishing records.
    seed: Option<u32>,
}

impl Road {
    /// A road beginning at `at`, whose tile's committed height is
    /// `sample`. It continues `end` when it begins on `end`'s last point,
    /// in its plane and layer.
    pub(crate) fn begin(
        plane: String,
        layer: i32,
        grid: String,
        at: [i64; 2],
        sample: Option<i32>,
        end: Option<&StyledEnd>,
    ) -> Self {
        let continues = end
            .filter(|end| end.plane == plane && end.layer == layer && end.point == at)
            .cloned();
        Self {
            plane,
            layer,
            grid,
            points: vec![at],
            samples: vec![sample],
            continues,
            seed: None,
        }
    }
    pub fn plane(&self) -> &str {
        &self.plane
    }
    pub fn layer(&self) -> i32 {
        self.layer
    }
    pub fn grid(&self) -> &str {
        &self.grid
    }
    /// The clicked tiles, in click order.
    pub fn points(&self) -> &[[i64; 2]] {
        &self.points
    }
    pub fn seed(&self) -> Option<u32> {
        self.seed
    }
    /// The styled road this one continues, when it began on that road's
    /// last point.
    pub fn continues(&self) -> Option<&StyledEnd> {
        self.continues.as_ref()
    }
    pub(crate) fn set_seed(&mut self, seed: u32) {
        self.seed.get_or_insert(seed);
    }
    /// Add `at` after the last point, with its tile's committed height as
    /// sampled now. A click on the last point adds nothing, so Backspace
    /// always takes away something visible.
    pub(crate) fn push(&mut self, at: [i64; 2], sample: Option<i32>) -> bool {
        if self.points.last() == Some(&at) {
            return false;
        }
        self.points.push(at);
        self.samples.push(sample);
        true
    }
    /// Take away the last point; `false` when it was the only one.
    pub(crate) fn pop(&mut self) -> bool {
        self.points.pop();
        self.samples.pop();
        !self.points.is_empty()
    }
    /// The height a road drawn with style `name` records at point
    /// `index`: for a grade, the ground sampled when the point was
    /// clicked; for a carve, the bed, that ground less the style's depth,
    /// or, on the first point of a road that continues a carve of the same
    /// style ([`Self::continues`]), that road's recorded bed. `None` for a
    /// style without heights. Refused in the Ramp tool's words for a point
    /// with no map chunk; for a grade, when the ground is outside `grant`;
    /// for a carve, only when the bed is, as the engine checks only the
    /// recorded heights.
    ///
    /// # Errors
    /// The refusal's words.
    pub fn height(
        &self,
        index: usize,
        name: &str,
        style: &RoadStyle,
        grant: Option<HeightGrant>,
    ) -> Result<Option<i32>, String> {
        let depth = match style.heights {
            RoadHeights::None => return Ok(None),
            RoadHeights::Grade => None,
            RoadHeights::Carve(depth) => Some(depth),
        };
        let grant = grant.ok_or_else(|| {
            format!(
                "Road style {name} changes heights, and the catalog grants none (editing.heights)."
            )
        })?;
        let [x, y] = self.points[index];
        if let (Some(_), 0, Some(end)) = (depth, index, &self.continues)
            && end.style == name
        {
            if !grant.contains(end.bed) {
                return Err(format!(
                    "Road refused: the riverbed this road continues at ({x}, {y}) is at height {}, outside the granted range {} to {}; start somewhere else.",
                    end.bed, grant.min, grant.max
                ));
            }
            return Ok(Some(end.bed));
        }
        let ground = self.samples[index].ok_or_else(|| {
            format!("Road needs a point with ground: tile ({x}, {y}) has no map chunk.")
        })?;
        let Some(depth) = depth else {
            if !grant.contains(ground) {
                return Err(format!(
                    "Road refused: tile ({x}, {y}) has height {ground}, outside the granted range {} to {}; click on a tile inside it.",
                    grant.min, grant.max
                ));
            }
            return Ok(Some(ground));
        };
        let bed = i64::from(ground) - i64::from(depth);
        match i32::try_from(bed) {
            Ok(bed) if grant.contains(bed) => Ok(Some(bed)),
            _ => Err(format!(
                "Road refused: the bed under tile ({x}, {y}) would be at height {bed}, its ground {ground} less style {name}'s depth {depth}, outside the granted range {} to {}; click a tile whose ground is from {} to {}.",
                grant.min,
                grant.max,
                i64::from(grant.min) + i64::from(depth),
                i64::from(grant.max) + i64::from(depth)
            )),
        }
    }
    /// The heights a road drawn with style `name` records, one per point
    /// ([`Self::height`]); `None` for a style without heights.
    ///
    /// # Errors
    /// The first refused point's words, in click order.
    pub fn heights(
        &self,
        name: &str,
        style: &RoadStyle,
        grant: Option<HeightGrant>,
    ) -> Result<Option<Vec<i32>>, String> {
        (0..self.points.len())
            .map(|index| self.height(index, name, style, grant))
            .collect()
    }
    /// The corridor as a stroke: `brush` stamped at every point in click
    /// order by [`Stroke::stamp`], which also stamps along the line from the
    /// previous point, clips to `bounds` and caps. A drag pressed at the
    /// first point and moved through the others covers the same cells.
    #[must_use]
    pub fn stroke(
        &self,
        target: StrokeTarget,
        brush: Brush,
        expected: [u8; 32],
        generation: u64,
        bounds: [i64; 4],
    ) -> Stroke {
        let mut stroke = Stroke::begin(
            self.plane.clone(),
            self.layer,
            self.grid.clone(),
            target,
            brush,
            expected,
            generation,
            bounds,
        );
        for &point in &self.points {
            stroke.stamp(point);
        }
        stroke
    }
}

/// The refusal of a grade without `editing.heights`.
pub const GRADE_UNGRANTED: &str =
    "Grade road is unavailable: the catalog does not grant height editing (editing.heights).";

/// Which existing height edit grades a road.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, PartialOrd, Ord)]
pub enum RoadGrade {
    /// `flatten_heights` to the committed height at the road's first point.
    Flatten,
    /// `smooth_heights` with kernel [`crate::sculpt::SMOOTH_KERNEL`].
    Smooth,
}

impl RoadGrade {
    pub const ALL: [Self; 2] = [Self::Flatten, Self::Smooth];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flatten => "flatten",
            Self::Smooth => "smooth",
        }
    }
}

/// A road whose paint or scatter was prepared: the plane and layer, the
/// cells that change recorded (all the corridor's cells, in the order the
/// action holds them, including those that already held the terrain), and
/// the road's first point, where a flatten reads its target.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BuiltRoad {
    plane: String,
    layer: i32,
    cells: Vec<[i64; 2]>,
    first: [i64; 2],
}

impl BuiltRoad {
    /// The road `road` finished into `action`, the
    /// [`Action::PaintStroke`] or [`Action::ScatterTerrain`]
    /// [`crate::tools::ToolState::road_action`] prepared from it; `None` for
    /// any other action, or one of another plane or layer.
    #[must_use]
    pub fn of(road: &Road, action: &Action) -> Option<Self> {
        let (Action::PaintStroke {
            plane,
            layer,
            cells,
            ..
        }
        | Action::ScatterTerrain {
            plane,
            layer,
            cells,
            ..
        }) = action
        else {
            return None;
        };
        (plane == road.plane() && *layer == road.layer()).then(|| Self {
            plane: plane.clone(),
            layer: *layer,
            cells: cells.clone(),
            first: road.points()[0],
        })
    }
    pub fn plane(&self) -> &str {
        &self.plane
    }
    pub fn layer(&self) -> i32 {
        self.layer
    }
    /// The cells the road's change recorded, which a grade covers.
    pub fn cells(&self) -> &[[i64; 2]] {
        &self.cells
    }
    /// The road's first clicked point.
    pub fn first(&self) -> [i64; 2] {
        self.first
    }
    /// The flatten target: the height of the road's first point in
    /// `committed` (the committed World), read once, now, as a Flatten
    /// stroke reads its start tile at the press
    /// ([`crate::sculpt::flatten_target`], the same rule and refusals, in
    /// words about the road).
    ///
    /// # Errors
    /// The refusal's words: no height grant, no chunk at the first point,
    /// or a height outside the granted range there.
    pub fn flatten_target(
        &self,
        committed: &World,
        catalog: &PreviewCatalog,
    ) -> Result<i32, String> {
        let [x, y] = self.first;
        let grant = catalog
            .editing()
            .heights
            .ok_or_else(|| GRADE_UNGRANTED.to_owned())?;
        let height = committed
            .planes()
            .get(&self.plane)
            .and_then(|plane| crate::heights::cell_height(plane, self.layer, x, y))
            .ok_or_else(|| {
                format!("Grade road refused: the road's first point ({x}, {y}) has no map chunk.")
            })?;
        if !grant.contains(height) {
            return Err(format!(
                "Grade road refused: the road's first point ({x}, {y}) has height {height}, outside the granted range {} to {}; a flatten target must lie inside it.",
                grant.min, grant.max
            ));
        }
        Ok(height)
    }
    /// The ordinary height edit `grade` prepares over the road's cells,
    /// against committed revision `expected`: a
    /// [`Action::FlattenHeights`] to [`Self::flatten_target`] or a
    /// [`Action::SmoothHeights`] with kernel
    /// [`crate::sculpt::SMOOTH_KERNEL`]. The engine checks it as it checks
    /// every height edit (the range, the view, the cell cap, nothing to
    /// change). With `walkable` the edit is kept walkable
    /// ([`crate::walkable`]).
    ///
    /// # Errors
    /// [`Self::flatten_target`]'s refusals.
    pub fn grade(
        &self,
        grade: RoadGrade,
        committed: &World,
        catalog: &PreviewCatalog,
        expected: [u8; 32],
        walkable: bool,
    ) -> Result<Action, String> {
        Ok(match grade {
            RoadGrade::Flatten => Action::FlattenHeights {
                plane: self.plane.clone(),
                layer: self.layer,
                cells: self.cells.clone(),
                target: self.flatten_target(committed, catalog)?,
                walkable,
                expected,
            },
            RoadGrade::Smooth => Action::SmoothHeights {
                plane: self.plane.clone(),
                layer: self.layer,
                cells: self.cells.clone(),
                kernel: crate::sculpt::SMOOTH_KERNEL,
                walkable,
                expected,
            },
        })
    }
}

/// The end of a styled road whose [`Action::DrawRoad`] recorded heights:
/// its plane and layer, its style, its last point and the height it
/// recorded there (for a carve, the bed). A road of the same style begun
/// on that point continues it ([`Road::height`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StyledEnd {
    pub plane: String,
    pub layer: i32,
    pub style: String,
    pub point: [i64; 2],
    pub bed: i32,
}

impl StyledEnd {
    /// The end of `action` when it is a [`Action::DrawRoad`] with
    /// recorded heights; `None` for any other action.
    #[must_use]
    pub fn of(action: &Action) -> Option<Self> {
        let Action::DrawRoad {
            plane,
            layer,
            points,
            heights: Some(heights),
            style,
            ..
        } = action
        else {
            return None;
        };
        Some(Self {
            plane: plane.clone(),
            layer: *layer,
            style: style.clone(),
            point: *points.last()?,
            bed: *heights.last()?,
        })
    }
}

/// What [`RoadMemory`] remembers: a plain road's cells, which Grade road
/// covers, or a styled road's end, which a carve continues.
#[derive(Clone, Debug, Eq, PartialEq)]
enum Remembered {
    Built(BuiltRoad),
    Styled(StyledEnd),
}

/// The committed World revision and the active view (plane, layer,
/// bounds) a remembered road's cells belong to.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Anchor {
    revision: [u8; 32],
    view: (String, i32, [i64; 4]),
}

/// What the desktop remembers of the last road through History: the road
/// the change about to be dispatched comes from (staged), and the road
/// whose change, or a grade of it, was the last one published.
///
/// The remembered road is kept only while nothing could make its cells
/// stale or surprising: it is the road of the last published change (or of
/// a grade of it, which leaves the cells the road's), at the committed
/// revision and active view that publication produced. Any other published
/// change, and any Undo or Redo (of the road, a grade or anything else),
/// drop it, and a committed revision or view that differs from its own
/// hides it on every read and forgets it for good at the next
/// [`Self::settle`]. Nothing else does: a refused dispatch, or a Reopen,
/// which only checks that the files still hold the committed World, keeps
/// it, and a change of the World or catalog on disk pauses or blocks every
/// edit, grades included.
///
/// A styled road ([`Action::DrawRoad`]) is remembered the same way, by
/// its end ([`StyledEnd`]) rather than its cells: it has no Grade road
/// (its style grades or carves it), and only its end is ever read, to
/// continue a carve without a step.
#[derive(Clone, Debug, Default)]
pub struct RoadMemory {
    staged: Option<Remembered>,
    published: Option<(Remembered, Anchor)>,
}

/// What one dispatch did, for [`RoadMemory::settle`].
#[derive(Clone, Copy, Debug)]
pub struct Settled<'a> {
    /// The committed revision before the dispatch.
    pub before: [u8; 32],
    /// The committed revision after it.
    pub after: [u8; 32],
    /// The active view after it.
    pub view: (&'a str, i32, [i64; 4]),
}

impl RoadMemory {
    /// Name `road` as the origin of the change the next dispatch publishes:
    /// the road's own paint or scatter, or a grade of the remembered road.
    /// [`Self::settle`] consumes it whatever the dispatch does, and
    /// [`Self::unstage`] drops it when no dispatch follows.
    pub fn stage(&mut self, road: BuiltRoad) {
        self.staged = Some(Remembered::Built(road));
    }
    /// Name the styled road ending at `end` as the origin of the change the
    /// next dispatch publishes, as [`Self::stage`] does for a plain road.
    pub fn stage_styled(&mut self, end: StyledEnd) {
        self.staged = Some(Remembered::Styled(end));
    }
    /// Drop a staged road that no dispatch consumed.
    pub fn unstage(&mut self) {
        self.staged = None;
    }
    /// Account for one dispatch (every edit and history action goes
    /// through one): a publication (the committed revision moved)
    /// remembers the staged road, if the dispatch had one, and forgets the
    /// remembered road otherwise. Then a remembered road whose revision or
    /// view is not the current one is forgotten.
    pub fn settle(&mut self, settled: Settled<'_>) {
        let staged = self.staged.take();
        if settled.after != settled.before {
            let view = settled.view;
            self.published = staged.map(|road| {
                (
                    road,
                    Anchor {
                        revision: settled.after,
                        view: (view.0.to_owned(), view.1, view.2),
                    },
                )
            });
        }
        if self
            .published
            .as_ref()
            .is_some_and(|(_, anchor)| !anchor.holds(settled.after, settled.view))
        {
            self.published = None;
        }
    }
    /// The remembered road, when its revision and view are `revision` and
    /// `view`: the committed World's and the active view's now.
    #[must_use]
    pub fn road(&self, revision: [u8; 32], view: (&str, i32, [i64; 4])) -> Option<&BuiltRoad> {
        match self.remembered(revision, view)? {
            Remembered::Built(road) => Some(road),
            Remembered::Styled(_) => None,
        }
    }
    /// The end of the remembered styled road, when its revision and view
    /// are `revision` and `view`, as for [`Self::road`].
    #[must_use]
    pub fn styled_end(
        &self,
        revision: [u8; 32],
        view: (&str, i32, [i64; 4]),
    ) -> Option<&StyledEnd> {
        match self.remembered(revision, view)? {
            Remembered::Styled(end) => Some(end),
            Remembered::Built(_) => None,
        }
    }
    fn remembered(&self, revision: [u8; 32], view: (&str, i32, [i64; 4])) -> Option<&Remembered> {
        self.published
            .as_ref()
            .filter(|(_, anchor)| anchor.holds(revision, view))
            .map(|(road, _)| road)
    }
}

impl Anchor {
    fn holds(&self, revision: [u8; 32], (plane, layer, bounds): (&str, i32, [i64; 4])) -> bool {
        self.revision == revision
            && self.view.0 == plane
            && self.view.1 == layer
            && self.view.2 == bounds
    }
}

#[cfg(test)]
mod tests {
    use super::{BuiltRoad, Road, RoadMemory, Settled, StyledEnd};
    use crate::Action;
    use crate::brush::{Brush, BrushShape, MAXIMUM_STROKE_CELLS, StrokeTarget};

    fn line(points: &[[i64; 2]]) -> Road {
        let mut road = Road::begin("main".into(), 0, "floor".into(), points[0], Some(0), None);
        for &point in &points[1..] {
            road.push(point, Some(0));
        }
        road
    }

    fn sand() -> StrokeTarget {
        StrokeTarget::Terrain(Some("sand".into()))
    }

    #[test]
    fn an_erasing_road_is_a_paint_stroke_of_no_terrain_over_the_same_cells() {
        let road = line(&[[0, 1], [5, 3]]);
        let bounds = [0, 0, 8, 6];
        let painted = road
            .stroke(sand(), Brush::default(), [0; 32], 1, bounds)
            .into_action()
            .unwrap();
        let erased = road
            .stroke(
                StrokeTarget::Terrain(None),
                Brush::default(),
                [0; 32],
                1,
                bounds,
            )
            .into_action()
            .unwrap();
        let (
            Action::PaintStroke {
                cells: painted,
                proto: Some(_),
                ..
            },
            Action::PaintStroke {
                cells: erased,
                proto: None,
                ..
            },
        ) = (painted, erased)
        else {
            panic!("a road paints, or erases, one stroke");
        };
        assert_eq!(painted, erased);
    }

    #[test]
    fn the_corridor_is_the_cap_of_the_stroke_code_too() {
        let last = i64::try_from(MAXIMUM_STROKE_CELLS).unwrap() - 1;
        let bounds = [0, 0, 10_000, 10];
        let brush = Brush::default();
        let full = line(&[[0, 0], [last, 0]]).stroke(sand(), brush, [0; 32], 1, bounds);
        assert_eq!(full.len(), MAXIMUM_STROKE_CELLS);
        assert!(!full.capped());
        // One more point past the cap adds nothing, and nothing after it.
        let capped =
            line(&[[0, 0], [last, 0], [last, 2], [0, 5]]).stroke(sand(), brush, [0; 32], 1, bounds);
        assert!(capped.capped());
        assert_eq!(capped.len(), MAXIMUM_STROKE_CELLS);
        assert!(capped.cells().all(|[_, y]| y == 0));
    }

    #[test]
    fn the_corridor_is_clipped_to_the_view_and_follows_click_order() {
        let brush = Brush {
            shape: BrushShape::Square,
            radius: 2,
        };
        let bounds = [0, 0, 8, 6];
        let road = line(&[[0, 0], [7, 5]]);
        let stroke = road.stroke(sand(), brush, [0; 32], 1, bounds);
        assert!(
            stroke
                .cells()
                .all(|[x, y]| (0..8).contains(&x) && (0..6).contains(&y))
        );
        assert!(stroke.cells().any(|cell| cell == [0, 0]));
        // The line rule depends on direction: a reversed road may cover
        // other cells, and the clicks' order decides which.
        let one =
            line(&[[0, 0], [6, 5]]).stroke(sand(), Brush::default(), [0; 32], 1, [0, 0, 9, 9]);
        let other =
            line(&[[6, 5], [0, 0]]).stroke(sand(), Brush::default(), [0; 32], 1, [0, 0, 9, 9]);
        let (one, other): (Vec<_>, Vec<_>) = (one.cells().collect(), other.cells().collect());
        assert_ne!(one, other);
    }

    #[test]
    fn a_repeated_point_adds_nothing_and_the_last_pop_ends_the_road() {
        let mut road = line(&[[1, 1]]);
        assert!(!road.push([1, 1], Some(0)));
        assert!(road.push([2, 1], Some(0)));
        assert_eq!(road.points(), [[1, 1], [2, 1]]);
        assert!(road.pop());
        assert!(!road.pop());
        // The first seed is kept.
        road.set_seed(3);
        road.set_seed(4);
        assert_eq!(road.seed(), Some(3));
    }

    fn built(points: &[[i64; 2]]) -> BuiltRoad {
        let road = line(points);
        let action = road
            .stroke(sand(), Brush::default(), [0; 32], 1, [0, 0, 8, 6])
            .into_action()
            .unwrap();
        BuiltRoad::of(&road, &action).unwrap()
    }

    #[test]
    fn a_built_road_keeps_the_recorded_cells_and_the_first_point() {
        let road = line(&[[3, 1], [0, 1]]);
        let stroke = road.stroke(sand(), Brush::default(), [0; 32], 1, [0, 0, 8, 6]);
        let action = stroke.clone().into_action().unwrap();
        let built = BuiltRoad::of(&road, &action).unwrap();
        assert_eq!(built.cells(), stroke.cells().collect::<Vec<_>>());
        // The first clicked point, not the first cell in order.
        assert_eq!(built.first(), [3, 1]);
        assert_eq!(built.cells()[0], [0, 1]);
        // Only a paint or scatter of the road's own plane and layer.
        assert!(BuiltRoad::of(&road, &Action::Undo).is_none());
        let Action::PaintStroke {
            plane,
            layer,
            grid,
            cells,
            proto,
            by_terrain,
            expected,
        } = action
        else {
            panic!("a road paints");
        };
        let other = Action::PaintStroke {
            plane,
            layer: layer + 1,
            grid,
            cells,
            proto,
            by_terrain,
            expected,
        };
        assert!(BuiltRoad::of(&road, &other).is_none());
    }

    const VIEW: (&str, i32, [i64; 4]) = ("main", 0, [0, 0, 8, 6]);

    fn settled(before: u8, after: u8) -> Settled<'static> {
        Settled {
            before: [before; 32],
            after: [after; 32],
            view: VIEW,
        }
    }

    /// Publish (staged or not): the memory after it.
    fn publish(memory: &mut RoadMemory, staged: Option<BuiltRoad>, from: u8, to: u8) {
        if let Some(road) = staged {
            memory.stage(road);
        }
        memory.settle(settled(from, to));
    }

    #[test]
    fn the_remembered_road_lives_only_as_long_as_its_cells() {
        let road = built(&[[0, 1], [3, 1]]);
        let mut memory = RoadMemory::default();
        // Refused: nothing remembered.
        memory.stage(road.clone());
        memory.settle(settled(1, 1));
        assert!(memory.road([1; 32], VIEW).is_none());
        // Published: remembered at the new revision and this view only.
        publish(&mut memory, Some(road.clone()), 1, 2);
        assert_eq!(memory.road([2; 32], VIEW), Some(&road));
        assert!(memory.road([1; 32], VIEW).is_none());
        assert!(memory.road([2; 32], ("main", 1, VIEW.2)).is_none());
        assert!(memory.road([2; 32], ("other", 0, VIEW.2)).is_none());
        assert!(memory.road([2; 32], ("main", 0, [0, 0, 8, 7])).is_none());
        // A refused grade keeps it; a published grade keeps it at the
        // grade's revision.
        memory.stage(road.clone());
        memory.settle(settled(2, 2));
        assert_eq!(memory.road([2; 32], VIEW), Some(&road));
        publish(&mut memory, Some(road.clone()), 2, 3);
        assert_eq!(memory.road([3; 32], VIEW), Some(&road));
        // A refused dispatch consumes the staged road: a later change
        // published without one is not the road's.
        memory.stage(built(&[[5, 5], [6, 5]]));
        memory.settle(settled(3, 3));
        assert_eq!(memory.road([3; 32], VIEW), Some(&road));
        // Anything else published (an edit, an Undo, a Redo) drops it, and
        // it does not come back when the revision does.
        publish(&mut memory, None, 3, 2);
        assert!(memory.road([2; 32], VIEW).is_none());
        assert!(memory.road([3; 32], VIEW).is_none());
        publish(&mut memory, None, 2, 3);
        assert!(memory.road([3; 32], VIEW).is_none());
    }

    #[test]
    fn an_unstaged_road_is_gone_and_a_moved_view_forgets_the_road() {
        let road = built(&[[0, 1], [3, 1]]);
        let mut memory = RoadMemory::default();
        memory.stage(road.clone());
        memory.unstage();
        memory.settle(settled(1, 2));
        assert!(memory.road([2; 32], VIEW).is_none());
        // A dispatch seen with a revision or view that does not hold the
        // road forgets it at once.
        publish(&mut memory, Some(road.clone()), 2, 3);
        memory.settle(Settled {
            view: ("main", 0, [0, 0, 9, 9]),
            ..settled(3, 3)
        });
        assert!(memory.road([3; 32], VIEW).is_none());
    }

    #[test]
    fn a_styled_end_is_remembered_like_a_road_and_never_graded() {
        let end = StyledEnd {
            plane: "main".into(),
            layer: 0,
            style: "river".into(),
            point: [3, 1],
            bed: -2,
        };
        let mut memory = RoadMemory::default();
        memory.stage_styled(end.clone());
        memory.settle(settled(1, 2));
        assert_eq!(memory.styled_end([2; 32], VIEW), Some(&end));
        // It is no road to grade, and a plain road replaces it.
        assert!(memory.road([2; 32], VIEW).is_none());
        let road = built(&[[0, 1], [3, 1]]);
        publish(&mut memory, Some(road.clone()), 2, 3);
        assert!(memory.styled_end([3; 32], VIEW).is_none());
        assert_eq!(memory.road([3; 32], VIEW), Some(&road));
        // Anything else published, an Undo among them, forgets it.
        memory.stage_styled(end.clone());
        memory.settle(settled(3, 4));
        publish(&mut memory, None, 4, 3);
        assert!(memory.styled_end([3; 32], VIEW).is_none());
        assert!(memory.styled_end([4; 32], VIEW).is_none());
        // A refused dispatch keeps it; another view hides it.
        memory.stage_styled(end.clone());
        memory.settle(settled(3, 5));
        memory.stage_styled(end.clone());
        memory.settle(settled(5, 5));
        assert_eq!(memory.styled_end([5; 32], VIEW), Some(&end));
        assert!(memory.styled_end([5; 32], ("main", 1, VIEW.2)).is_none());
    }

    #[test]
    fn a_continued_road_reads_the_end_only_on_its_first_point_of_the_same_layer() {
        let end = StyledEnd {
            plane: "main".into(),
            layer: 0,
            style: "river".into(),
            point: [3, 1],
            bed: -2,
        };
        let road = Road::begin(
            "main".into(),
            0,
            "floor".into(),
            [3, 1],
            Some(5),
            Some(&end),
        );
        assert_eq!(road.continues(), Some(&end));
        let elsewhere = Road::begin(
            "main".into(),
            0,
            "floor".into(),
            [3, 2],
            Some(5),
            Some(&end),
        );
        assert!(elsewhere.continues().is_none());
        let other = Road::begin(
            "main".into(),
            1,
            "floor".into(),
            [3, 1],
            Some(5),
            Some(&end),
        );
        assert!(other.continues().is_none());
    }
}
