//! Layouts (#191; ADR-0029): the spaces of a drawing. Every entity is in
//! one — the model, which is the first row and always there, or a layout,
//! the sheet of paper a file carried or a drafter made. A layout's row is
//! its name and what the file said of it that the drawing does not read:
//! the `LAYOUT` object's groups, the names its paper block had, and the
//! records of its paper the drawing has no entity for, kept as they were
//! and written back (ADR-0025, narrowed).

use cad_core::{Aabb, LengthUnit, Point2, Vec2};

use crate::kept::{RawEntity, RawGroup};
use crate::names::Named;
use crate::table::{Table, TableChange, TableId};

/// A row of the layout table: a space of the drawing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub name: String,
    /// The paper's width and height in millimetres as the plotter holds
    /// it, when set here (PLOT on the layout, #194); otherwise it is what
    /// the kept plot settings say, or A3 landscape. The writer puts it in
    /// the plot settings' paper size (44, 45).
    pub paper_size: Option<Vec2>,
    /// What to plot of it, at what scale, turned how — when set here
    /// (PLOT on the layout, #208); otherwise what the kept plot settings
    /// say, or a whole sheet at one to one. The writer puts it in the
    /// plot settings' groups. Boxed: a layout change holds two rows, and
    /// most rows have none.
    pub plot: Option<Box<LayoutPlot>>,
    /// The `LAYOUT` object as a file held it — plot settings and the
    /// rest, opaque — written back as it was. Empty for a layout made
    /// here, which the writer gives a sheet of its own.
    pub kept: Vec<RawGroup>,
    /// The handle of the paper-space block record and the block's name
    /// in the file, for the writer to tie the kept groups back together.
    /// Empty for a layout made here.
    pub block_record_handle: String,
    pub block_name: String,
    /// Records of the layout's paper that the drawing has no entity for —
    /// a `VIEWPORT` — kept as the file held them and written back.
    pub kept_entities: Vec<RawEntity>,
}

/// What of a layout's paper a plot takes (#208): the plot type its
/// settings name (74).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LayoutArea {
    /// The sheet: the layout as laid out (5), or its limits (2).
    Layout,
    /// What is on the paper (1).
    Extents,
    /// A window of the paper (4), its corners (48, 49 and 140, 141).
    Window(Aabb),
}

/// A layout's plot settings (#208): the area, the scale — paper units per
/// unit of the layout, or a fit — and the quarter turns the drawing is
/// turned counter-clockwise on the paper the plotter holds (73: 0 none, 1
/// a quarter, 2 a half, 3 three quarters). The sheet is as it is seen,
/// already turned, so a quarter holds the paper the other way and turns
/// nothing on it (ADR-0044).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutPlot {
    pub area: LayoutArea,
    /// `None` to fit; otherwise units of the paper — millimetres, or
    /// inches where the file says so — per layout unit.
    pub scale: Option<f64>,
    pub turns: u8,
}

impl Default for LayoutPlot {
    /// A whole sheet at one to one, upright: what a layout made here plots.
    fn default() -> Self {
        Self {
            area: LayoutArea::Layout,
            scale: Some(1.0),
            turns: 0,
        }
    }
}

impl LayoutPlot {
    /// Whether the settings are ones a plot can follow.
    pub fn is_valid(&self) -> bool {
        self.turns < 4
            && self
                .scale
                .is_none_or(|scale| scale.is_finite() && scale > 0.0)
            && match self.area {
                LayoutArea::Window(window) => {
                    let size = window.max() - window.min();
                    size.x > 0.0 && size.y > 0.0
                }
                _ => true,
            }
    }
}

impl Layout {
    /// The name of the model's row, the first of every drawing.
    pub const MODEL: &'static str = "Model";

    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }
}

impl Layout {
    /// A layout with these plot settings.
    #[must_use]
    pub fn with_plot(self, plot: LayoutPlot) -> Self {
        Self {
            plot: Some(Box::new(plot)),
            ..self
        }
    }

    /// The number of a kept group, the first of its code — the plot
    /// settings come before the layout proper.
    fn kept_number(&self, code: i32) -> Option<f64> {
        self.kept
            .iter()
            .find(|(c, _)| *c == code)
            .and_then(|(_, v)| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
    }

    /// The plot settings: as set here, or as the file's kept groups give
    /// them — the plot type (74), the window (48, 49, 140, 141), the scale
    /// (142 over 143, or a fit when the flags (70, bit 16) and the
    /// standard scale (75, 0) say so), the rotation (73) — or a whole
    /// sheet at one to one for a layout made here.
    pub fn plot_settings(&self) -> LayoutPlot {
        if let Some(plot) = self.plot.as_deref().filter(|plot| plot.is_valid()) {
            return *plot;
        }
        let value = |code: i32| self.kept_number(code);
        if self.kept.is_empty() {
            return LayoutPlot::default();
        }
        let window = || {
            let (x0, y0) = (value(48)?, value(49)?);
            let (x1, y1) = (value(140)?, value(141)?);
            let window = Aabb::from_points(Point2::new(x0, y0), Point2::new(x1, y1));
            let size = window.max() - window.min();
            (size.x > 0.0 && size.y > 0.0).then_some(window)
        };
        let area = match value(74).map(|v| v as i64) {
            Some(1) => LayoutArea::Extents,
            Some(4) => window().map_or(LayoutArea::Layout, LayoutArea::Window),
            _ => LayoutArea::Layout,
        };
        let flags = value(70).map_or(0, |v| v as i64);
        let standard = value(75).map(|v| v as i64);
        let scale = if flags & 16 != 0 && standard == Some(0) {
            None
        } else {
            match (value(142), value(143)) {
                (Some(paper), Some(drawing)) if paper > 0.0 && drawing > 0.0 => {
                    Some(paper / drawing)
                }
                _ => Some(1.0),
            }
        };
        let turns = value(73).map_or(0, |v| (v as i64).rem_euclid(4) as u8);
        LayoutPlot { area, scale, turns }
    }

    /// A layout with this sheet, in millimetres, as it is seen.
    #[must_use]
    pub fn with_sheet(self, size: Vec2) -> Self {
        Self {
            paper_size: Some(self.other_way(size)),
            ..self
        }
    }

    /// Whether a sheet can be this size: finite and positive both ways.
    pub fn sheet_size_allowed(size: Vec2) -> bool {
        size.x.is_finite() && size.y.is_finite() && size.x > 0.0 && size.y > 0.0
    }

    /// `size` between the paper as the plotter holds it and the sheet as
    /// it is seen: the other way round when the plot settings turn the
    /// paper a quarter or three (73).
    fn other_way(&self, size: Vec2) -> Vec2 {
        if self.plot_settings().turns % 2 == 1 {
            Vec2::new(size.y, size.x)
        } else {
            size
        }
    }

    /// The paper's width and height in millimetres as the plotter holds
    /// it, before the rotation: as set here, or as the file's plot
    /// settings gave it (44, 45), or A3 landscape for a layout made here.
    pub fn paper(&self) -> Vec2 {
        if let Some(size) = self
            .paper_size
            .filter(|size| Self::sheet_size_allowed(*size))
        {
            return size;
        }
        let value = |code: i32| self.kept_number(code).filter(|v| *v > 0.0);
        match (value(44), value(45)) {
            (Some(w), Some(h)) => Vec2::new(w, h),
            _ => Vec2::new(420.0, 297.0),
        }
    }

    /// The sheet's width and height in millimetres, as it is seen: the
    /// paper, held the way the plot settings turn it (ADR-0044).
    pub fn sheet_size(&self) -> Vec2 {
        self.other_way(self.paper())
    }

    /// The unit of the paper's coordinates: inches when the file's plot
    /// settings are in them (72, 0), and millimetres otherwise. The paper's
    /// size and margins are in millimetres either way.
    pub fn unit(&self) -> LengthUnit {
        const INCHES: i64 = 0;
        match self.kept_number(72) {
            Some(units) if units as i64 == INCHES => LengthUnit::Inches,
            _ => LengthUnit::Millimetres,
        }
    }

    /// The millimetres of a unit of the paper: 25.4 or one.
    pub fn unit_mm(&self) -> f64 {
        self.unit().convert(1.0, LengthUnit::Millimetres)
    }

    /// The sheet's margins as it is seen, in millimetres: left, bottom,
    /// right, top — the file's (40 to 43), which are the paper's as the
    /// plotter holds it, gone round with it. A layout made here has none.
    fn margins(&self) -> [f64; 4] {
        let mut margins = [40, 41, 42, 43]
            .map(|code| self.kept_number(code).filter(|m| *m >= 0.0).unwrap_or(0.0));
        margins.rotate_right(usize::from(self.plot_settings().turns % 4));
        margins
    }

    /// The sheet, in paper units. The paper's origin is the lower left
    /// corner of its printable area, so the sheet begins a margin before
    /// it (ADR-0044). What a layout's view fits to, and the page a plot of
    /// the layout is (#194).
    pub fn sheet(&self) -> Aabb {
        let size = self.sheet_size() * (1.0 / self.unit_mm());
        let [left, bottom, ..] = self.margins().map(|margin| margin / self.unit_mm());
        // A sheet that begins at the origin does so at 0, not at -0.
        let min = Point2::new(0.0 - left, 0.0 - bottom);
        Aabb::from_points(min, min + size)
    }

    /// The sheet's printable area, in paper units: from the paper's origin
    /// to within the margins the file's plot settings give the layout. A
    /// layout made here has none, and prints all of its sheet. What
    /// `MVIEW Fit` fills.
    pub fn printable_area(&self) -> Aabb {
        let size = self.sheet_size();
        let [left, bottom, right, top] = self.margins();
        let room = Vec2::new(
            (size.x - left - right).max(1.0),
            (size.y - bottom - top).max(1.0),
        );
        Aabb::from_points(
            Point2::ORIGIN,
            Point2::ORIGIN + room * (1.0 / self.unit_mm()),
        )
    }
}

impl Named for Layout {
    fn name(&self) -> &str {
        &self.name
    }
}

pub type LayoutId = TableId<Layout>;
pub type LayoutTable = Table<Layout>;
/// A reversible change to one layout: made, removed, or renamed.
pub type LayoutChange = TableChange<Layout>;

impl LayoutId {
    /// The model: the space every drawing has, and the one new entities
    /// go into unless told otherwise.
    pub const MODEL: Self = Self::FIRST;
}

/// A new drawing's layouts: just the model.
pub(crate) fn initial_layouts() -> LayoutTable {
    Table::starting_with(Layout::named(Layout::MODEL))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(pairs: &[(i32, f64)]) -> Layout {
        Layout {
            kept: pairs
                .iter()
                .map(|(code, value)| (*code, value.to_string()))
                .collect(),
            ..Layout::named("Sheet")
        }
    }

    fn area(x0: f64, y0: f64, x1: f64, y1: f64) -> Aabb {
        Aabb::from_points(Point2::new(x0, y0), Point2::new(x1, y1))
    }

    /// Margins of 1 left, 2 bottom, 3 right, 4 top on 210 by 297.
    const MARGINS: [(i32, f64); 6] = [
        (40, 1.0),
        (41, 2.0),
        (42, 3.0),
        (43, 4.0),
        (44, 210.0),
        (45, 297.0),
    ];

    /// #628, #630: the paper's origin is the corner of its printable area,
    /// and the sheet and its margins go round with the rotation.
    #[test]
    fn a_sheet_lies_a_margin_before_the_origin_whichever_way_it_is_held() {
        for (turns, sheet, printable) in [
            (0.0, area(-1.0, -2.0, 209.0, 295.0), (206.0, 291.0)),
            (1.0, area(-4.0, -1.0, 293.0, 209.0), (291.0, 206.0)),
            (2.0, area(-3.0, -4.0, 207.0, 293.0), (206.0, 291.0)),
            (3.0, area(-2.0, -3.0, 295.0, 207.0), (291.0, 206.0)),
        ] {
            let mut pairs = MARGINS.to_vec();
            pairs.push((73, turns));
            let layout = kept(&pairs);
            assert_eq!(layout.sheet(), sheet, "{turns}");
            assert_eq!(
                layout.printable_area(),
                area(0.0, 0.0, printable.0, printable.1),
                "{turns}"
            );
            assert_eq!(layout.paper(), Vec2::new(210.0, 297.0));
            // A sheet set here is the one seen, and stays so.
            let set = layout.with_sheet(Vec2::new(420.0, 594.0));
            assert_eq!(set.sheet_size(), Vec2::new(420.0, 594.0), "{turns}");
        }
    }

    /// #629: a paper in inches has its size and margins in millimetres and
    /// its own coordinates in inches.
    #[test]
    fn a_sheet_in_inches_is_measured_in_inches() {
        let layout = kept(&[
            (40, 25.4),
            (41, 12.7),
            (42, 25.4),
            (43, 12.7),
            (44, 279.4),
            (45, 215.9),
            (72, 0.0),
        ]);
        assert!((layout.unit_mm() - 25.4).abs() < 1e-12);
        let close = |a: Aabb, b: Aabb| {
            a.min().distance_to(b.min()) < 1e-9 && a.max().distance_to(b.max()) < 1e-9
        };
        assert!(close(layout.sheet(), area(-1.0, -0.5, 10.0, 8.0)));
        assert!(close(layout.printable_area(), area(0.0, 0.0, 9.0, 7.5)));
        assert_eq!(layout.sheet_size(), Vec2::new(279.4, 215.9));
    }

    #[test]
    fn a_layout_made_here_is_all_sheet_from_the_origin() {
        let layout = Layout::named("Sheet");
        assert_eq!(layout.sheet(), area(0.0, 0.0, 420.0, 297.0));
        assert_eq!(layout.printable_area(), layout.sheet());
    }
}
