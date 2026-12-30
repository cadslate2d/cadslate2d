//! What a plot carries (ADR-0027): the page, the scale, every entity kind,
//! the lineweights at their width, the colours, the dashes, the clip; and
//! the property that every primitive lands inside the page.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use cad_commands::{Paper, PlotArea, PlotScale, PlotSettings};
use cad_core::{Aabb, LengthUnit, Point2, Vec2};
use cad_document::{
    ArcEntity, Block, BlockReferenceEntity, CircleEntity, Color, DimensionEntity, Drawing,
    EllipseEntity, Entity, EntityRecord, HatchEntity, HatchStyle, Layer, LayerId, LayoutId,
    LineEntity, Linetype, LinetypeDef, Lineweight, MTextEntity, Measure, Path, PolylineEntity,
    Properties, SplineEntity, TextEntity, ViewportEntity,
};
use proptest::prelude::*;

use super::*;

fn p(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> Entity {
    LineEntity::new(p(x0, y0), p(x1, y1)).into()
}

fn settings() -> PlotSettings {
    PlotSettings::default()
}

/// A layout's plot, pulled apart (#194): what the paper draws, outside
/// any viewport, and what each viewport's block draws — the lines
/// between its `q` and `Q`, its clip first.
struct LayoutPlot {
    paper: String,
    viewports: Vec<String>,
}

fn pull_apart(content: &str) -> LayoutPlot {
    let mut plot = LayoutPlot {
        paper: String::new(),
        viewports: Vec::new(),
    };
    let mut depth = 0;
    for line in content.lines() {
        match line {
            "q" => {
                depth += 1;
                if depth == 2 {
                    plot.viewports.push(String::new());
                }
            }
            "Q" => depth -= 1,
            _ if depth >= 2 => {
                let block = plot.viewports.last_mut().expect("inside a block");
                block.push_str(line);
                block.push('\n');
            }
            _ => {
                plot.paper.push_str(line);
                plot.paper.push('\n');
            }
        }
    }
    plot
}

/// The rectangle a block's first line clips to.
fn clip_of(block: &str) -> Aabb {
    let first = block.lines().next().expect("a clip");
    let values: Vec<f64> = first
        .split_whitespace()
        .take(4)
        .map(|v| v.parse().expect("a clip number"))
        .collect();
    assert!(first.ends_with(" re W n"), "a clip first: {first}");
    Aabb::from_points(
        p(values[0], values[1]),
        p(values[0] + values[2], values[1] + values[3]),
    )
}

fn close(a: Point2, b: Point2) -> bool {
    (a.x - b.x).abs() < 0.002 && (a.y - b.y).abs() < 0.002
}

/// A drawing with a model line from the origin to (100, 0), a layout
/// with the sheet given, and the viewports onto the model.
fn layout_drawing(sheet: Option<Vec2>, viewports: &[ViewportEntity]) -> (Drawing, LayoutId) {
    let mut drawing = Drawing::from_entities([line(0.0, 0.0, 100.0, 0.0)]);
    let mut tx = drawing.transaction();
    let mut layout = cad_document::Layout::named("Sheet");
    if let Some(size) = sheet {
        layout = layout.with_sheet(size);
    }
    let sheet = tx.add_layout(layout).unwrap();
    for viewport in viewports {
        tx.insert_in(sheet, *viewport).unwrap();
    }
    tx.commit();
    (drawing, sheet)
}

/// The content stream of a plot: between `stream` and `endstream`.
fn content_of(pdf: &str) -> &str {
    let start = pdf.find("stream\n").expect("a stream") + "stream\n".len();
    let end = pdf.find("endstream").expect("an end");
    &pdf[start..end]
}

/// What a content stream draws: the points of its path operators, the
/// widths set, the dash arrays, and the stroke colours.
#[derive(Debug, Default)]
struct Ops {
    /// Every point a `m`, `l`, or `c` lands on or passes through — for a
    /// curve, samples along it.
    points: Vec<Point2>,
    widths: Vec<f64>,
    dashes: Vec<Vec<f64>>,
    strokes: Vec<[f64; 3]>,
    operators: Vec<String>,
    /// Each picture drawn (`Do`): the corners of the unit square the
    /// matrix set before it (`cm`) maps it to — lower-left, lower-right,
    /// upper-right, upper-left.
    pictures: Vec<[Point2; 4]>,
}

fn parse(content: &str) -> Ops {
    let mut ops = Ops::default();
    let mut stack: Vec<f64> = Vec::new();
    let mut array: Option<Vec<f64>> = None;
    let mut current = Point2::ORIGIN;
    let mut matrix: Option<[f64; 6]> = None;
    for token in content.split_whitespace() {
        if let Some(rest) = token.strip_prefix('[') {
            let (rest, closed) = match rest.strip_suffix(']') {
                Some(inner) => (inner, true),
                None => (rest, false),
            };
            let mut values = Vec::new();
            if !rest.is_empty() {
                values.push(rest.parse().expect("a number in a dash array"));
            }
            if closed {
                ops.dashes.push(values);
            } else {
                array = Some(values);
            }
            continue;
        }
        if let Some(rest) = token.strip_suffix(']') {
            let mut values = array.take().unwrap_or_default();
            if !rest.is_empty() {
                values.push(rest.parse().expect("a number in a dash array"));
            }
            ops.dashes.push(values);
            continue;
        }
        if let Some(values) = array.as_mut() {
            values.push(token.parse().expect("a number in a dash array"));
            continue;
        }
        if let Ok(value) = token.parse::<f64>() {
            stack.push(value);
            continue;
        }
        match token {
            "m" | "l" => {
                let point = p(stack[0], stack[1]);
                ops.points.push(point);
                current = point;
            }
            "c" => {
                let c1 = p(stack[0], stack[1]);
                let c2 = p(stack[2], stack[3]);
                let end = p(stack[4], stack[5]);
                for sample in 0..=8 {
                    let t = f64::from(sample) / 8.0;
                    let u = 1.0 - t;
                    let point = Point2::ORIGIN
                        + (current - Point2::ORIGIN) * (u * u * u)
                        + (c1 - Point2::ORIGIN) * (3.0 * u * u * t)
                        + (c2 - Point2::ORIGIN) * (3.0 * u * t * t)
                        + (end - Point2::ORIGIN) * (t * t * t);
                    ops.points.push(point);
                }
                current = end;
            }
            "cm" => matrix = Some([stack[0], stack[1], stack[2], stack[3], stack[4], stack[5]]),
            "Do" => {
                let [a, b, c, d, e, f] = matrix.expect("a picture placed by its matrix");
                let at = |x: f64, y: f64| p(a * x + c * y + e, b * x + d * y + f);
                let corners = [at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)];
                ops.points.extend(corners);
                ops.pictures.push(corners);
            }
            "Q" => matrix = None,
            "w" => ops.widths.push(stack[0]),
            "RG" => ops.strokes.push([stack[0], stack[1], stack[2]]),
            _ => {}
        }
        ops.operators.push(token.to_owned());
        stack.clear();
    }
    ops
}

fn media_box(pdf: &str) -> Aabb {
    let start = pdf.find("/MediaBox [").expect("a media box") + "/MediaBox [".len();
    let end = start + pdf[start..].find(']').expect("a closed box");
    let values: Vec<f64> = pdf[start..end]
        .split_whitespace()
        .map(|value| value.parse().unwrap())
        .collect();
    Aabb::from_points(p(values[0], values[1]), p(values[2], values[3]))
}

#[test]
fn the_page_is_landscape_for_a_wide_area_and_fits_it_within_the_margins() {
    let drawing = Drawing::from_entities([line(0.0, 0.0, 400.0, 100.0)]);
    let page = Page::new(&drawing, &settings());
    assert!(page.landscape);
    assert!((page.width - 297.0 * POINTS_PER_MM).abs() < 1e-9);
    assert!((page.height - 210.0 * POINTS_PER_MM).abs() < 1e-9);
    // 400 units across 277 printable millimetres: the width decides.
    assert!((page.scale - 277.0 * POINTS_PER_MM / 400.0).abs() < 1e-9);
    let on_page = page.area_on_page();
    assert!((on_page.min().x - MARGIN_MM * POINTS_PER_MM).abs() < 1e-6);
    assert!((on_page.max().x - (297.0 - MARGIN_MM) * POINTS_PER_MM).abs() < 1e-6);
    assert!((on_page.center().y - page.height / 2.0).abs() < 1e-6);

    let tall = Drawing::from_entities([line(0.0, 0.0, 10.0, 50.0)]);
    let page = Page::new(&tall, &settings());
    assert!(!page.landscape);
    assert!((page.width - 210.0 * POINTS_PER_MM).abs() < 1e-9);
}

#[test]
fn a_ratio_scale_lands_lengths_at_their_paper_size() {
    let drawing = Drawing::from_entities([line(0.0, 0.0, 1000.0, 0.0)])
        .with_unit(Some(LengthUnit::Millimetres));
    let page = Page::new(
        &drawing,
        &PlotSettings {
            paper: Paper::A3,
            scale: PlotScale::Ratio(50.0),
            ..settings()
        },
    );
    // A metre at 1:50 is 20 mm on paper.
    assert!((page.length(1000.0) - 20.0 * POINTS_PER_MM).abs() < 1e-9);
    // In metres, the same line of one unit is a metre.
    let metres =
        Drawing::from_entities([line(0.0, 0.0, 1.0, 0.0)]).with_unit(Some(LengthUnit::Metres));
    let page = Page::new(
        &metres,
        &PlotSettings {
            scale: PlotScale::Ratio(50.0),
            ..settings()
        },
    );
    assert!((page.length(1.0) - 20.0 * POINTS_PER_MM).abs() < 1e-9);
    // A unitless drawing is taken in millimetres.
    let unitless = Drawing::from_entities([line(0.0, 0.0, 1000.0, 0.0)]);
    let page = Page::new(
        &unitless,
        &PlotSettings {
            scale: PlotScale::Ratio(50.0),
            ..settings()
        },
    );
    assert!((page.length(1000.0) - 20.0 * POINTS_PER_MM).abs() < 1e-9);
}

#[test]
fn an_empty_drawing_is_still_a_page() {
    let pdf = plot_pdf(&Drawing::new(), &settings());
    assert!(pdf.starts_with("%PDF-1.4\n"));
    assert!(pdf.ends_with("%%EOF\n"));
    assert!(!Page::new(&Drawing::new(), &settings()).landscape);
}

fn weighted(lineweight: Lineweight) -> Drawing {
    Drawing::from_parts(
        [],
        [],
        [(
            line(0.0, 0.0, 100.0, 0.0),
            Properties {
                lineweight,
                ..Properties::default()
            },
        )],
    )
    .unwrap()
}

#[test]
fn lineweights_measure_on_the_page_at_their_width() {
    let half = weighted(Lineweight::Hundredths(50));
    let ops = parse(content_of(&plot_pdf(&half, &settings())));
    assert_eq!(ops.widths, vec![1.417], "0.50 mm in points");
    // Whatever the scale: a lineweight is a width on paper.
    let ops = parse(content_of(&plot_pdf(
        &half,
        &PlotSettings {
            scale: PlotScale::Ratio(1000.0),
            ..settings()
        },
    )));
    assert_eq!(ops.widths, vec![1.417]);
    let default = weighted(Lineweight::Default);
    let ops = parse(content_of(&plot_pdf(&default, &settings())));
    assert_eq!(ops.widths, vec![0.709], "the default is 0.25 mm");
    // Lineweights not plotted: everything at the default.
    let ops = parse(content_of(&plot_pdf(
        &half,
        &PlotSettings {
            lineweights: false,
            ..settings()
        },
    )));
    assert_eq!(ops.widths, vec![0.709]);
}

fn coloured() -> Drawing {
    Drawing::from_parts(
        [Layer {
            color: Color::Index(5),
            ..Layer::named("blue")
        }],
        [],
        [
            (
                line(0.0, 0.0, 100.0, 0.0),
                Properties {
                    color: Color::Index(1),
                    ..Properties::default()
                },
            ),
            (
                line(0.0, 10.0, 100.0, 10.0),
                Properties::on(cad_document::LayerId::from_raw(1)),
            ),
            (line(0.0, 20.0, 100.0, 20.0), Properties::default()),
        ],
    )
    .unwrap()
}

#[test]
fn colours_are_the_palettes_and_the_foreground_is_black_or_everything_is() {
    let ops = parse(content_of(&plot_pdf(&coloured(), &settings())));
    assert_eq!(
        ops.strokes,
        vec![[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, 0.0]],
        "red by the object, blue by the layer, colour 7 black on paper"
    );
    let ops = parse(content_of(&plot_pdf(
        &coloured(),
        &PlotSettings {
            monochrome: true,
            ..settings()
        },
    )));
    assert_eq!(ops.strokes, vec![[0.0, 0.0, 0.0]], "one look for all three");
}

#[test]
fn a_dashed_linetype_becomes_a_dash_array_scaled_to_the_page_and_runs_on_through_a_polyline() {
    let dashed = LinetypeDef::built_in_named("DASHED").unwrap();
    let pattern = dashed.pattern.clone();
    let drawing = Drawing::from_parts(
        [],
        [dashed],
        [(
            Entity::Polyline(PolylineEntity::new(
                vec![p(0.0, 0.0), p(100.0, 0.0), p(100.0, 50.0)],
                false,
            )),
            Properties {
                linetype: Linetype::Named(cad_document::LinetypeId::from_raw(1)),
                ..Properties::default()
            },
        )],
    )
    .unwrap();
    let plot = PlotSettings {
        scale: PlotScale::Ratio(2.0),
        ..settings()
    };
    let page = Page::new(&drawing, &plot);
    let ops = parse(content_of(&plot_pdf(&drawing, &plot)));
    let expected: Vec<f64> = pattern
        .iter()
        .map(|length| num(page.length(*length)).parse().unwrap())
        .collect();
    assert_eq!(ops.dashes, vec![expected]);
    // One `m`, two `l`: the polyline is one subpath, so the dashes run on.
    assert_eq!(
        ops.operators.iter().filter(|op| *op == "m").count(),
        1,
        "{:?}",
        ops.operators
    );
    assert_eq!(ops.operators.iter().filter(|op| *op == "l").count(), 2);
    // A text is plotted continuous whatever its linetype.
    let text = Drawing::from_parts(
        [],
        [LinetypeDef::built_in_named("DASHED").unwrap()],
        [(
            Entity::Text(TextEntity::new(p(0.0, 0.0), 10.0, 0.0, "Dash")),
            Properties {
                linetype: Linetype::Named(cad_document::LinetypeId::from_raw(1)),
                ..Properties::default()
            },
        )],
    )
    .unwrap();
    let ops = parse(content_of(&plot_pdf(&text, &settings())));
    assert_eq!(ops.dashes, vec![Vec::<f64>::new()]);
    // And an attribute definition's tag, which is text too (#405).
    let definition = cad_document::AttributeDefinitionEntity::new(
        "TAG",
        "Tag?",
        TextEntity::new(p(0.0, 0.0), 10.0, 0.0, "Dash"),
    );
    let tagged = Drawing::from_parts(
        [],
        [LinetypeDef::built_in_named("DASHED").unwrap()],
        [(
            Entity::AttributeDefinition(definition),
            Properties {
                linetype: Linetype::Named(cad_document::LinetypeId::from_raw(1)),
                ..Properties::default()
            },
        )],
    )
    .unwrap();
    let ops = parse(content_of(&plot_pdf(&tagged, &settings())));
    assert_eq!(
        ops.dashes,
        vec![Vec::<f64>::new()],
        "the tag is plotted dashed"
    );
}

/// #633: a pattern too fine for the page is drawn solid, as on screen, and
/// never written as zeros alone, which no PDF may have: a viewer stops there
/// and shows a blank page. Every pattern, over a range of scales and
/// widths, on a page that fits the line.
#[test]
fn a_pattern_too_fine_for_the_page_is_drawn_solid() {
    let dashes = |def: &LinetypeDef, lineweight: Lineweight, length: f64| {
        let line = (
            line(0.0, 0.0, length, 0.0),
            Properties {
                linetype: Linetype::Named(cad_document::LinetypeId::from_raw(1)),
                lineweight,
                ..Properties::default()
            },
        );
        let drawing = Drawing::from_parts([], [def.clone()], [line]).unwrap();
        let ops = parse(content_of(&plot_pdf(&drawing, &settings())));
        assert_eq!(ops.widths.len(), 1);
        (ops.dashes.concat(), ops.widths[0])
    };
    for def in LinetypeDef::built_in() {
        for weight in [
            Lineweight::ByLayer,
            Lineweight::Hundredths(0),
            Lineweight::Hundredths(211),
        ] {
            // From a line of a few patterns to one of a million kilometres.
            let mut solid = false;
            for step in 0..48 {
                let length = 10f64.powf(f64::from(step) / 4.0);
                let (written, width) = dashes(&def, weight, length);
                let what = format!("{} {weight:?}, {length}: {written:?}", def.name);
                if written.is_empty() {
                    solid = true;
                } else {
                    assert!(!solid, "{what}: dashed again on a smaller scale");
                    assert_eq!(written.len(), def.pattern.len(), "{what}");
                    let widest = written
                        .iter()
                        .skip(1)
                        .step_by(2)
                        .copied()
                        .fold(0.0, f64::max);
                    assert!(widest > 0.0 && widest >= width / 4.0 - 1e-3, "{what}");
                }
            }
            assert!(solid, "{}: solid in the end", def.name);
        }
        let (written, _) = dashes(&def, Lineweight::ByLayer, 100.0);
        assert!(!written.is_empty(), "{}: dashed where it shows", def.name);
    }
}

#[test]
fn a_window_clips_the_page_to_the_area() {
    let drawing = Drawing::from_entities([line(-1000.0, -1000.0, 1000.0, 1000.0)]);
    let window = Aabb::from_points(p(0.0, 0.0), p(100.0, 50.0));
    let plot = PlotSettings {
        area: PlotArea::Window(window),
        ..settings()
    };
    let pdf = plot_pdf(&drawing, &plot);
    let page = Page::new(&drawing, &plot);
    assert_eq!(page.area, window);
    let clip = page.area_on_page();
    let size = clip.max() - clip.min();
    assert!(pdf.contains(&format!(
        "{} {} {} {} re W n\n",
        num(clip.min().x),
        num(clip.min().y),
        num(size.x),
        num(size.y)
    )));
}

/// Whether `clip` leaves all of the lines through `points`, `width` points
/// wide, to their edges.
fn holds_whole_lines(clip: &Aabb, points: &[Point2], width: f64) -> bool {
    let clip = clip.expanded(0.002);
    let pen = |point: Point2| Aabb::from_points(point, point).expanded(width / 2.0);
    !points.is_empty() && points.iter().all(|point| clip.contains(&pen(*point)))
}

/// #645: a plot of the extents holds the whole width of the lines along
/// their edge: of a horizontal line alone, whose extents have no height,
/// and of an outline 2 mm wide — at a fit, and at a scale. A window is cut
/// at its edge still.
#[test]
fn a_plot_of_the_extents_holds_the_whole_width_of_the_outermost_lines() {
    let plot_of = |drawing: &Drawing, plot: &PlotSettings| {
        let pdf = plot_pdf(drawing, plot);
        let content = content_of(&pdf);
        let paper = pull_apart(content).paper;
        let clip = paper.lines().find(|l| l.ends_with(" re W n")).unwrap();
        (clip_of(clip), parse(content))
    };
    let at_scale = PlotSettings {
        scale: PlotScale::Ratio(1.0),
        ..settings()
    };
    let flat = Drawing::from_entities([line(0.0, 0.0, 100.0, 0.0)]);
    let mut outline = Drawing::from_entities([]);
    let mut tx = outline.transaction();
    let corners = vec![p(0.0, 0.0), p(100.0, 0.0), p(100.0, 60.0), p(0.0, 60.0)];
    let heavy = Properties {
        lineweight: Lineweight::Hundredths(200),
        ..Properties::default()
    };
    tx.insert_with(PolylineEntity::new(corners, true), heavy)
        .unwrap();
    tx.commit();
    for (drawing, width_mm) in [(&flat, DEFAULT_WIDTH_MM), (&outline, 2.0)] {
        let width = width_mm * POINTS_PER_MM;
        for plot in [settings(), at_scale] {
            let (clip, ops) = plot_of(drawing, &plot);
            assert!((ops.widths[0] - width).abs() < 0.001, "{:?}", ops.widths);
            assert!(holds_whole_lines(&clip, &ops.points, width), "{clip:?}");
        }
        let window = PlotSettings {
            area: PlotArea::Window(Aabb::from_points(p(0.0, 0.0), p(100.0, 60.0))),
            ..settings()
        };
        let (clip, ops) = plot_of(drawing, &window);
        assert!(!holds_whole_lines(&clip, &ops.points, width), "{clip:?}");
    }
}

/// #645: on a layout too, whose printable area may be the whole sheet: a
/// fit of what is on it leaves the outermost lines room for their width,
/// the widest of them in a block here. A wider line that is not plotted
/// takes no room.
#[test]
fn a_fit_of_a_layouts_extents_leaves_room_for_the_outermost_lines() {
    use cad_document::{LayoutArea, LayoutPlot};
    let (mut drawing, sheet) = layout_drawing(Some(Vec2::new(297.0, 210.0)), &[]);
    let mut tx = drawing.transaction();
    let heavy = Properties {
        lineweight: Lineweight::Hundredths(200),
        ..Properties::default()
    };
    let sides = [
        line(0.0, 0.0, 29.7, 0.0),
        line(29.7, 0.0, 29.7, 21.0),
        line(29.7, 21.0, 0.0, 21.0),
        line(0.0, 21.0, 0.0, 0.0),
    ];
    let sides = sides.map(|side| EntityRecord::new(side, heavy)).to_vec();
    let frame = tx
        .define_block(Block::new("frame", Point2::ORIGIN, sides))
        .unwrap();
    tx.insert_in(
        sheet,
        BlockReferenceEntity::new(frame, p(50.0, 50.0), 1.0, 0.0),
    )
    .unwrap();
    let guides = Layer {
        plotted: false,
        ..Layer::named("guides")
    };
    let guide = Properties {
        layer: tx.add_layer(guides).unwrap(),
        lineweight: Lineweight::Hundredths(211),
        ..Properties::default()
    };
    tx.insert_with_in(sheet, line(60.0, 60.0, 70.0, 60.0), guide)
        .unwrap();
    tx.set_layout_plot(
        sheet,
        LayoutPlot {
            area: LayoutArea::Extents,
            scale: None,
            turns: 0,
        },
    )
    .unwrap();
    tx.commit();
    let points_of = |lineweights| {
        let plot = PlotSettings {
            lineweights,
            ..settings()
        };
        let page = Page::in_space(&drawing, sheet, &plot);
        assert_eq!(page.clip(), page.printable);
        let pdf = plot_pdf_in(&drawing, sheet, &plot);
        (page, parse(content_of(&pdf)).points)
    };
    for (lineweights, width_mm) in [(true, 2.0), (false, DEFAULT_WIDTH_MM)] {
        let width = width_mm * POINTS_PER_MM;
        let (page, points) = points_of(lineweights);
        assert!(
            holds_whole_lines(&page.clip(), &points, width),
            "{points:?}"
        );
        // And no more room than that: the lines reach the paper's edge.
        let lowest = points.iter().map(|q| q.y).fold(f64::INFINITY, f64::min);
        assert!((lowest - width / 2.0).abs() < 0.002, "{lowest}");
    }
}

/// A layout's whole sheet, plotted smaller than its paper, is cut off at the
/// sheet's edge: what lies beside the sheet is not printed (#645).
#[test]
fn a_sheet_plotted_smaller_than_its_paper_is_cut_off_at_its_edge() {
    use cad_document::LayoutPlot;
    let (mut drawing, sheet) = layout_drawing(Some(Vec2::new(420.0, 297.0)), &[]);
    let mut tx = drawing.transaction();
    tx.insert_in(sheet, line(450.0, 100.0, 480.0, 100.0))
        .unwrap();
    let half = LayoutPlot {
        scale: Some(0.5),
        ..LayoutPlot::default()
    };
    tx.set_layout_plot(sheet, half).unwrap();
    tx.commit();
    let page = Page::in_space(&drawing, sheet, &settings());
    assert_eq!(page.clip(), page.area_on_page());
    let pdf = plot_pdf_in(&drawing, sheet, &settings());
    let paper = pull_apart(content_of(&pdf)).paper;
    let clip = paper.lines().find(|l| l.ends_with(" re W n")).unwrap();
    let points = parse(&paper).points;
    let paper = Aabb::from_points(Point2::ORIGIN, p(page.width, page.height));
    assert_eq!(points.len(), 2);
    for point in points {
        assert!(paper.contains_point(point), "on the paper: {point:?}");
        assert!(!clip_of(clip).contains_point(point), "cut off: {point:?}");
    }
}

/// One of everything the drawing can hold.
fn everything() -> Drawing {
    let mut drawing =
        Drawing::from_parts([], [LinetypeDef::built_in_named("DASHED").unwrap()], []).unwrap();
    let mut tx = drawing.transaction();
    let part = tx
        .define_block(Block::new(
            "Part",
            Point2::ORIGIN,
            vec![EntityRecord::new(
                line(0.0, 0.0, 10.0, 10.0),
                Properties::default(),
            )],
        ))
        .unwrap();
    for entity in [
        line(0.0, 0.0, 100.0, 0.0),
        CircleEntity::new(p(150.0, 50.0), 30.0).into(),
        ArcEntity::new(p(250.0, 50.0), 30.0, 0.0, PI).into(),
        EllipseEntity::new(p(350.0, 50.0), Vec2::new(40.0, 0.0), 0.5).into(),
        SplineEntity::through(&[p(0.0, 100.0), p(50.0, 150.0), p(100.0, 100.0)])
            .unwrap()
            .into(),
        PolylineEntity::with_bulges(
            vec![p(150.0, 100.0), p(250.0, 100.0), p(250.0, 150.0)],
            vec![0.0, 1.0, 0.0],
            true,
        )
        .into(),
        TextEntity::new(p(300.0, 120.0), 10.0, 0.0, "Plot").into(),
        MTextEntity::new(p(300.0, 160.0), 80.0, 8.0, 0.0, "Two\nlines").into(),
        BlockReferenceEntity::new(part, p(0.0, 200.0), 2.0, FRAC_PI_2).into(),
        DimensionEntity::new(
            Measure::Linear {
                a: p(100.0, 200.0),
                b: p(200.0, 200.0),
                rotation: 0.0,
            },
            p(150.0, 230.0),
        )
        .into(),
        HatchEntity::solid(vec![Path {
            vertices: vec![
                p(300.0, 200.0),
                p(360.0, 200.0),
                p(360.0, 260.0),
                p(300.0, 260.0),
            ],
            bulges: vec![0.0, 0.0, 0.0, 0.0],
            closed: true,
        }])
        .into(),
        HatchEntity {
            loops: vec![Path {
                vertices: vec![p(400.0, 200.0), p(460.0, 200.0), p(460.0, 260.0)],
                bulges: vec![0.0, 0.5, 0.0],
                closed: true,
            }],
            style: HatchStyle::Pattern {
                name: "ANSI31".to_owned(),
                angle: 0.0,
                scale: 1.0,
                origin: Point2::ORIGIN,
            },
        }
        .into(),
    ] {
        tx.insert(entity).unwrap();
    }
    tx.commit();
    drawing
}

#[test]
fn every_entity_kind_lands_on_the_page() {
    let drawing = everything();
    let pdf = plot_pdf(&drawing, &settings());
    let content = content_of(&pdf);
    let ops = parse(content);
    assert!(content.contains(" c\n"), "arcs as curves");
    assert!(
        content.contains("f*\n"),
        "the solid hatch filled by even-odd"
    );
    assert!(
        content.contains("h f\n") || content.contains(" l\n"),
        "something stroked"
    );
    assert!(
        ops.points.len() > 200,
        "a text's strokes and a pattern's lines"
    );
    let page = media_box(&pdf);
    for point in &ops.points {
        assert!(page.contains_point(*point), "{point:?} is off the page");
    }
    // Twelve entities, some sharing a look: fewer width settings than entities.
    assert!(!ops.widths.is_empty());
}

#[test]
fn the_cross_reference_table_points_at_every_object() {
    let pdf = plot_pdf(&everything(), &settings());
    cross_referenced(&pdf, 5);
}

/// That `pdf`'s cross-reference table points at each of its `objects`,
/// numbered from 1, its content stream's length is what it says, and it
/// is ASCII throughout.
fn cross_referenced(pdf: &str, objects: usize) {
    let head = format!("xref\n0 {}\n", objects + 1);
    let xref_at: usize = pdf
        .rsplit("startxref\n")
        .next()
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(pdf[xref_at..].starts_with(&head));
    let table = &pdf[xref_at + head.len()..];
    for (index, entry) in table.lines().take(objects + 1).enumerate() {
        let offset: usize = entry[..10].parse().unwrap();
        if index == 0 {
            assert_eq!(entry, "0000000000 65535 f ");
        } else {
            assert!(
                pdf[offset..].starts_with(&format!("{index} 0 obj\n")),
                "object {index} at {offset}"
            );
        }
    }
    let length: usize = pdf
        .split("/Length ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(content_of(pdf).len(), length);
    assert!(
        pdf.is_ascii(),
        "ASCII throughout: a text file to any reader"
    );
}

#[test]
fn numbers_are_short_and_plain() {
    assert_eq!(num(0.0), "0");
    assert_eq!(num(-0.0004), "0");
    assert_eq!(num(1.5), "1.5");
    assert_eq!(num(1234.56789), "1234.568");
    assert_eq!(num(1e-7), "0");
    assert_eq!(num(f64::NAN), "0");
}

#[test]
fn the_plot_is_described_for_the_log() {
    assert_eq!(describe(&settings()), "A4 to fit");
    assert_eq!(
        describe(&PlotSettings {
            paper: Paper::Letter,
            scale: PlotScale::Ratio(50.0),
            ..settings()
        }),
        "Letter at 1:50"
    );
}

/// Writes a plot of everything to `target/plot-sample.pdf`, for a reader
/// to open: `cargo test -p cad-plot -- --ignored sample`.
#[test]
#[ignore]
fn the_sample_plot_for_a_reader() {
    let pdf = plot_pdf(&everything(), &settings());
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/plot-sample.pdf");
    std::fs::write(&path, pdf).unwrap();
}

/// #206 (ADR-0031): a construction line plots clipped to the plotted
/// area — every point it draws is on the page within the margins — and
/// leaves the extents, and so the page's fit, to the rest.
#[test]
fn a_construction_line_plots_clipped_to_the_area_and_leaves_the_fit_alone() {
    let mut drawing = Drawing::from_entities([line(0.0, 0.0, 100.0, 50.0)]);
    let plain = Page::new(&drawing, &settings());
    let mut tx = drawing.transaction();
    tx.insert(cad_document::XLineEntity::through(p(0.0, 25.0), p(1.0, 25.0)).unwrap())
        .unwrap();
    tx.commit();
    let page = Page::new(&drawing, &settings());
    assert_eq!(page, plain, "the fit is the line's");
    let pdf = plot_pdf(&drawing, &settings());
    let ops = parse(content_of(&pdf));
    assert_eq!(
        ops.points.len(),
        4,
        "the line and the xline, two points each"
    );
    let margin = MARGIN_MM * POINTS_PER_MM;
    let media = media_box(&pdf);
    let printable = Aabb::from_points(
        media.min() + Vec2::new(margin, margin),
        media.max() - Vec2::new(margin, margin),
    )
    .expanded(0.01);
    for point in &ops.points {
        assert!(printable.contains_point(*point), "{point:?}");
    }
    // The xline spans the plotted area's width at y = 25.
    let mid = page.to_page(p(50.0, 25.0)).y;
    assert!(
        ops.points
            .iter()
            .filter(|point| (point.y - mid).abs() < 0.01)
            .count()
            == 2
    );
}

/// #194: a layout plots on its sheet at one to one — the title line where
/// it is on the paper, the sheet the page — and each viewport that is on
/// draws the model at its own scale, clipped to its frame; the frame
/// itself is not drawn, and a viewport that is off draws nothing.
#[test]
fn a_layout_plots_its_paper_at_one_to_one_and_the_model_through_each_viewport_at_its_scale() {
    let full = ViewportEntity::new(p(100.0, 150.0), 150.0, 100.0, p(50.0, 0.0), 1.0);
    let half = ViewportEntity::new(p(300.0, 150.0), 100.0, 100.0, p(50.0, 0.0), 0.5);
    let mut off = ViewportEntity::new(p(300.0, 40.0), 50.0, 50.0, p(50.0, 0.0), 2.0);
    off.on = false;
    let (mut drawing, sheet) = layout_drawing(None, &[full, half, off]);
    let mut tx = drawing.transaction();
    tx.insert_in(sheet, line(10.0, 10.0, 200.0, 10.0)).unwrap();
    tx.commit();

    let pdf = plot_pdf_in(&drawing, sheet, &settings());
    let mm = POINTS_PER_MM;
    assert!(
        close(media_box(&pdf).max(), p(420.0 * mm, 297.0 * mm)),
        "the sheet is the page"
    );
    let plot = pull_apart(content_of(&pdf));
    let paper = parse(&plot.paper);
    assert_eq!(paper.points.len(), 2, "the title line alone: no frames");
    assert!(close(paper.points[0], p(10.0 * mm, 10.0 * mm)));
    assert!(close(paper.points[1], p(200.0 * mm, 10.0 * mm)));
    assert_eq!(plot.viewports.len(), 2, "the one that is off draws nothing");

    let first = clip_of(&plot.viewports[0]);
    assert!(close(first.min(), p(25.0 * mm, 100.0 * mm)));
    assert!(close(first.max(), p(175.0 * mm, 200.0 * mm)));
    let ops = parse(&plot.viewports[0]);
    assert_eq!(ops.points.len(), 2);
    assert!(
        close(ops.points[0], p(50.0 * mm, 150.0 * mm)),
        "{:?}",
        ops.points
    );
    assert!(close(ops.points[1], p(150.0 * mm, 150.0 * mm)));

    let second = clip_of(&plot.viewports[1]);
    assert!(close(second.min(), p(250.0 * mm, 100.0 * mm)));
    assert!(close(second.max(), p(350.0 * mm, 200.0 * mm)));
    let ops = parse(&plot.viewports[1]);
    assert_eq!(ops.points.len(), 2);
    assert!(
        close(ops.points[0], p(275.0 * mm, 150.0 * mm)),
        "{:?}",
        ops.points
    );
    assert!(close(ops.points[1], p(325.0 * mm, 150.0 * mm)));
    // The look is set afresh inside each block: a stroke colour each.
    assert_eq!(ops.strokes.len(), 1);

    // The model's own plot is as it was: one line, no blocks.
    let model = pull_apart(content_of(&plot_pdf(&drawing, &settings())));
    assert!(model.viewports.is_empty());
    assert_eq!(parse(&model.paper).points.len(), 2);
}

/// #413: on a layout the paper's own objects lie over every viewport, as on
/// screen: a wipeout on the paper masks the model seen through the
/// viewport beneath it, so the viewport is painted first.
#[test]
fn a_layouts_paper_is_painted_over_its_viewports() {
    let full = ViewportEntity::new(p(100.0, 150.0), 150.0, 100.0, p(50.0, 0.0), 1.0);
    let (mut drawing, sheet) = layout_drawing(None, &[full]);
    let mut tx = drawing.transaction();
    tx.insert_in(
        sheet,
        cad_document::WipeoutEntity::new(vec![p(80.0, 120.0), p(140.0, 120.0), p(140.0, 180.0)])
            .unwrap(),
    )
    .unwrap();
    tx.commit();
    let content = content_of(&plot_pdf_in(&drawing, sheet, &settings())).to_owned();
    let mask = content
        .find("q 1 1 1 rg\n")
        .expect("the wipeout's white mask");
    // The page's clip is the first; the viewport's frame the second.
    let viewport = content
        .match_indices(" re W n\n")
        .nth(1)
        .map(|(at, _)| at)
        .expect("the viewport's clip");
    let model_line = content[viewport..].find("S\n").map(|at| viewport + at);
    assert!(
        model_line.is_some_and(|at| at < mask),
        "the model is painted over the mask"
    );
    assert!(viewport < mask);
}

/// #194, #208: the page is the sheet the layout's row says — set here,
/// or A3 landscape for one made here — whatever paper the settings name;
/// a layout made here plots its whole sheet at one to one, to its edges
/// (ADR-0044).
#[test]
fn a_layouts_page_is_its_sheet_at_its_own_scale() {
    let (drawing, sheet) = layout_drawing(Some(Vec2::new(210.0, 297.0)), &[]);
    let plot = PlotSettings {
        paper: Paper::A0,
        ..settings()
    };
    let page = Page::in_space(&drawing, sheet, &plot);
    assert!(!page.landscape);
    assert!((page.width - 210.0 * POINTS_PER_MM).abs() < 1e-9);
    assert!((page.height - 297.0 * POINTS_PER_MM).abs() < 1e-9);
    assert!((page.scale - POINTS_PER_MM).abs() < 1e-9, "one to one");
    assert!(
        close(page.to_page(Point2::ORIGIN), Point2::ORIGIN),
        "where it lies"
    );
    let clip = page.clip();
    assert!(close(clip.min(), Point2::ORIGIN));
    assert!(close(
        clip.max(),
        p(210.0 * POINTS_PER_MM, 297.0 * POINTS_PER_MM)
    ));
    let pdf = plot_pdf_in(&drawing, sheet, &plot);
    assert!(pdf.contains(&format!(
        "{} {} {} {} re W n\n",
        num(clip.min().x),
        num(clip.min().y),
        num(clip.max().x - clip.min().x),
        num(clip.max().y - clip.min().y)
    )));
    assert_eq!(
        Page::in_space(&drawing, LayoutId::MODEL, &plot),
        Page::new(&drawing, &plot)
    );
}

/// #208: a layout set to plot a window, its extents, at a scale, to fit,
/// or turned, plots so; the settings travel on the row.
#[test]
fn a_layouts_plot_settings_shape_the_page() {
    use cad_document::{LayoutArea, LayoutPlot};
    let set = |plot: LayoutPlot| {
        let (mut drawing, sheet) = layout_drawing(Some(Vec2::new(297.0, 210.0)), &[]);
        let mut tx = drawing.transaction();
        tx.insert_in(sheet, line(100.0, 100.0, 140.0, 120.0))
            .unwrap();
        tx.set_layout_plot(sheet, plot).unwrap();
        tx.commit();
        let page = Page::in_space(&drawing, sheet, &settings());
        (drawing, sheet, page)
    };
    // Half scale: a paper millimetre per two units.
    let (_, _, page) = set(LayoutPlot {
        scale: Some(0.5),
        ..LayoutPlot::default()
    });
    assert!((page.scale - POINTS_PER_MM / 2.0).abs() < 1e-9);
    // A window, fitted into the printable area: the whole sheet.
    let window = Aabb::from_points(p(100.0, 100.0), p(140.0, 120.0));
    let (_, _, page) = set(LayoutPlot {
        area: LayoutArea::Window(window),
        scale: None,
        turns: 0,
    });
    assert_eq!(page.area, window);
    let fit = (297.0 / 40.0_f64).min(210.0 / 20.0) * POINTS_PER_MM;
    assert!((page.scale - fit).abs() < 1e-9, "{} {fit}", page.scale);
    let printable = page.printable;
    assert!(
        close(page.to_page(window.center()), printable.center()),
        "centred"
    );
    // The extents: what is on the paper.
    let (_, _, page) = set(LayoutPlot {
        area: LayoutArea::Extents,
        scale: Some(1.0),
        turns: 0,
    });
    assert_eq!(page.area, window, "the line is all there is");
    // A quarter turn holds the paper the other way: the sheet as it is
    // seen is upright, and so is the page. Nothing on it is turned (#628).
    let (drawing, sheet, page) = set(LayoutPlot {
        turns: 1,
        ..LayoutPlot::default()
    });
    assert!((page.width - 210.0 * POINTS_PER_MM).abs() < 1e-9);
    assert!((page.height - 297.0 * POINTS_PER_MM).abs() < 1e-9);
    assert!(close(page.to_page(Point2::ORIGIN), Point2::ORIGIN));
    assert!(close(
        page.to_page(p(210.0, 297.0)),
        p(210.0 * POINTS_PER_MM, 297.0 * POINTS_PER_MM)
    ));
    let pdf = plot_pdf_in(&drawing, sheet, &settings());
    assert!(pdf.contains("/MediaBox [0 0 595.276 841.89]"));
    let ops = parse(&pull_apart(content_of(&pdf)).paper);
    // The line from (100, 100) to (140, 120), where it lies.
    assert!(
        close(
            ops.points[0],
            p(100.0 * POINTS_PER_MM, 100.0 * POINTS_PER_MM)
        ),
        "{:?}",
        ops.points
    );
    assert!(close(
        ops.points[1],
        p(140.0 * POINTS_PER_MM, 120.0 * POINTS_PER_MM)
    ));
}

/// #208: a layout's plot settings as a file gives them — the margins
/// (40–43), the scale (142 over 143, or a fit), the plot type and window
/// (74; 48, 49, 140, 141), the rotation (73) — as the layouts fixture's
/// `Layout1` has them: a whole A3 sheet at one to one within margins of
/// 7.5, 20, 7.5, 20.
#[test]
fn a_layouts_kept_plot_settings_are_read_from_its_groups() {
    use cad_document::{Layout, LayoutArea, LayoutPlot};
    let groups = |pairs: &[(i32, &str)]| -> Vec<(i32, String)> {
        pairs
            .iter()
            .map(|(code, value)| (*code, (*value).to_owned()))
            .collect()
    };
    let fixture = Layout {
        kept: groups(&[
            (40, "7.5"),
            (41, "20.0"),
            (42, "7.5"),
            (43, "20.0"),
            (44, "420.0"),
            (45, "297.0"),
            (48, "0.0"),
            (49, "0.0"),
            (140, "0.0"),
            (141, "0.0"),
            (142, "1.0"),
            (143, "1.0"),
            (70, "0"),
            (73, "0"),
            (74, "5"),
            (75, "16"),
        ]),
        ..Layout::named("Layout1")
    };
    assert_eq!(fixture.plot_settings(), LayoutPlot::default());
    let page = Page::of_layout(&fixture, None, 0.0);
    assert!((page.width - 420.0 * POINTS_PER_MM).abs() < 1e-9);
    assert!((page.scale - POINTS_PER_MM).abs() < 1e-9);
    // The paper's origin is the corner of what is printed (#630).
    assert!(close(
        page.clip().min(),
        p(7.5 * POINTS_PER_MM, 20.0 * POINTS_PER_MM)
    ));
    assert!(close(page.to_page(Point2::ORIGIN), page.clip().min()));
    let turned_window = Layout {
        kept: groups(&[
            (44, "420.0"),
            (45, "297.0"),
            (48, "10.0"),
            (49, "20.0"),
            (140, "110.0"),
            (141, "70.0"),
            (142, "1.0"),
            (143, "4.0"),
            (70, "0"),
            (73, "3"),
            (74, "4"),
            (75, "0"),
        ]),
        ..Layout::named("Detail")
    };
    let plot = turned_window.plot_settings();
    assert_eq!(
        plot.area,
        LayoutArea::Window(Aabb::from_points(p(10.0, 20.0), p(110.0, 70.0)))
    );
    assert_eq!(plot.scale, Some(0.25));
    assert_eq!(plot.turns, 3);
    let fit = Layout {
        kept: groups(&[
            (44, "420.0"),
            (45, "297.0"),
            (70, "16"),
            (74, "1"),
            (75, "0"),
        ]),
        ..Layout::named("Fit")
    };
    assert_eq!(fit.plot_settings().scale, None);
    assert_eq!(fit.plot_settings().area, LayoutArea::Extents);
}

fn any_entity() -> impl Strategy<Value = Entity> {
    let coordinate = -500.0..500.0;
    let radius = 1.0..200.0;
    prop_oneof![
        (
            coordinate.clone(),
            coordinate.clone(),
            coordinate.clone(),
            coordinate.clone()
        )
            .prop_map(|(x0, y0, x1, y1)| line(x0, y0, x1, y1)),
        (coordinate.clone(), coordinate.clone(), radius.clone())
            .prop_map(|(x, y, r)| CircleEntity::new(p(x, y), r).into()),
        (
            coordinate.clone(),
            coordinate.clone(),
            radius.clone(),
            0.0..TAU,
            0.1..TAU
        )
            .prop_map(|(x, y, r, start, sweep)| ArcEntity::new(
                p(x, y),
                r,
                start,
                start + sweep
            )
            .into()),
        (
            prop::collection::vec((coordinate.clone(), coordinate.clone(), -1.0..1.0), 2..6),
            any::<bool>()
        )
            .prop_map(|(vertices, closed)| {
                let bulges = vertices.iter().map(|(_, _, bulge)| *bulge).collect();
                PolylineEntity::with_bulges(
                    vertices.into_iter().map(|(x, y, _)| p(x, y)).collect(),
                    bulges,
                    closed,
                )
                .into()
            }),
        (coordinate.clone(), coordinate, 1.0..50.0, 0.0..TAU)
            .prop_map(|(x, y, height, angle)| TextEntity::new(p(x, y), height, angle, "Ag").into()),
    ]
}

proptest! {
    /// Every point a plot draws is on the page, within its margins, at
    /// any scale that fits — the page is laid out from the extents, and
    /// the extents hold every primitive.
    #[test]
    fn every_primitive_lands_inside_the_page(
        entities in prop::collection::vec(any_entity(), 1..8),
        pictures in prop::collection::vec(
            (-500.0..500.0, -500.0..500.0, 0.5..20.0, 0.0..TAU, any::<bool>(), 0u8..=100),
            0..3,
        ),
        paper in prop::sample::select(Paper::ALL.to_vec()),
    ) {
        // And pictures (#527), placed, turned, mirrored, and faded: every
        // corner of each is on the page.
        let mut drawing = Drawing::from_entities(entities);
        let mut tx = drawing.transaction();
        let def = tx.add_image_def(picture("quarters.png")).unwrap();
        for (x, y, size, angle, mirrored, fade) in pictures {
            let u = Vec2::new(angle.cos(), angle.sin()) * size;
            let v = Vec2::new(-u.y, u.x) * if mirrored { -1.0 } else { 1.0 };
            let mut image =
                cad_document::ImageEntity::new(def, p(x, y), u, v, [16, 12]).unwrap();
            image.fade = fade;
            tx.insert(Entity::Image(image)).unwrap();
        }
        tx.commit();
        let plot = PlotSettings { paper, ..settings() };
        let pdf = plot_pdf(&drawing, &plot);
        let page = media_box(&pdf);
        let margin = MARGIN_MM * POINTS_PER_MM;
        // A quarter-turn Bézier bulges 0.027% of its radius outside the
        // arc, and an arc can be as large as the page: on A0 that is most
        // of a point, so the slack is that share of the page's size.
        let slack = 0.5_f64.max(3.0e-4 * (page.max().x - page.min().x).max(page.max().y - page.min().y));
        let printable = Aabb::from_points(
            page.min() + Vec2::new(margin, margin),
            page.max() - Vec2::new(margin, margin),
        )
        .expanded(slack);
        let ops = parse(content_of(&pdf));
        prop_assert!(!ops.points.is_empty());
        for point in &ops.points {
            prop_assert!(printable.contains_point(*point), "{point:?} outside {printable:?}");
        }
    }

    /// #194: on a layout, every point the paper draws is on the sheet —
    /// the page — and every viewport that is on draws the model inside a
    /// clip to its frame, on the page, with every point it draws a model
    /// point at the viewport's scale: mapped back, it is inside the
    /// model's extents.
    #[test]
    fn every_primitive_of_a_layout_lands_on_the_sheet_and_the_model_through_each_viewport(
        model in prop::collection::vec(any_entity(), 1..6),
        paper in prop::collection::vec((0.0..420.0, 0.0..297.0, 0.0..420.0, 0.0..297.0), 1..4),
        viewports in prop::collection::vec(
            (0.0..320.0, 0.0..197.0, 20.0..100.0, 20.0..100.0, -500.0..500.0, -500.0..500.0, 0.05..5.0, any::<bool>()),
            0..4,
        ),
    ) {
        let windows: Vec<ViewportEntity> = viewports
            .iter()
            .map(|&(x, y, w, h, vx, vy, scale, on)| {
                let mut viewport =
                    ViewportEntity::new(p(x + w / 2.0, y + h / 2.0), w, h, p(vx, vy), scale);
                viewport.on = on;
                viewport
            })
            .collect();
        let mut drawing = Drawing::from_entities(model);
        let extents = drawing.extents().expect("a model with something in it");
        let mut tx = drawing.transaction();
        let sheet = tx.add_layout(cad_document::Layout::named("Sheet")).unwrap();
        for window in &windows {
            tx.insert_in(sheet, *window).unwrap();
        }
        for (x0, y0, x1, y1) in paper {
            tx.insert_in(sheet, line(x0, y0, x1, y1)).unwrap();
        }
        tx.commit();

        let pdf = plot_pdf_in(&drawing, sheet, &settings());
        let media = media_box(&pdf);
        prop_assert!(close(media.max(), p(420.0 * POINTS_PER_MM, 297.0 * POINTS_PER_MM)));
        let page = media.expanded(0.5);
        let plot = pull_apart(content_of(&pdf));
        let paper = parse(&plot.paper);
        prop_assert!(!paper.points.is_empty());
        for point in &paper.points {
            prop_assert!(page.contains_point(*point), "{point:?} off the sheet {page:?}");
        }
        let on: Vec<&ViewportEntity> = windows.iter().filter(|w| w.on).collect();
        prop_assert_eq!(plot.viewports.len(), on.len());
        let laid = Page::in_space(&drawing, sheet, &settings());
        for (block, viewport) in plot.viewports.iter().zip(on) {
            let clip = clip_of(block);
            prop_assert!(page.contains_point(clip.min()) && page.contains_point(clip.max()));
            let frame = viewport.frame();
            prop_assert!(close(clip.min(), laid.to_page(frame.min())));
            prop_assert!(close(clip.max(), laid.to_page(frame.max())));
            let through = laid.through(viewport);
            // Rounding to a thousandth of a point, and a quarter-turn
            // Bézier's bulge, back in model units.
            let within = extents.expanded(1.0 / through.scale + 0.1);
            let ops = parse(block);
            prop_assert!(!ops.points.is_empty());
            for point in &ops.points {
                let model = through.unmap(*point);
                prop_assert!(within.contains_point(model), "{model:?} outside {within:?}");
            }
        }
    }
}

/// #226 (ADR-0032): the page is painted in the drawing order — a line
/// brought to the front is painted last — and a wipeout's mask is the
/// paper's white, painted over what is beneath it and under its frame.
#[test]
fn the_page_is_painted_in_the_drawing_order_and_a_wipeout_masks_in_white() {
    let mut drawing = coloured();
    let red = drawing
        .records()
        .find(|(_, record)| record.properties.color == Color::Index(1))
        .map(|(id, _)| id)
        .unwrap();
    let mut tx = drawing.transaction();
    tx.set_order(red, 1).unwrap();
    tx.commit();
    let ops = parse(content_of(&plot_pdf(&drawing, &settings())));
    assert_eq!(
        ops.strokes,
        vec![[0.0, 0.0, 1.0], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
        "the red line last, over the others"
    );

    let mut tx = drawing.transaction();
    tx.insert_on_top(
        cad_document::WipeoutEntity::new(vec![p(10.0, -5.0), p(60.0, -5.0), p(60.0, 25.0)])
            .unwrap(),
    )
    .unwrap();
    tx.commit();
    let pdf = plot_pdf(&drawing, &settings());
    let content = content_of(&pdf);
    let mask = content.find("q 1 1 1 rg\n").expect("a white mask");
    let red_line = content.find("1 0 0 RG").expect("the red line");
    assert!(red_line < mask, "the mask over what is beneath it");
    let frame = content[mask..].find("S\n").expect("its frame, stroked");
    assert!(
        content[mask..mask + frame].contains("f\nQ\n"),
        "the mask, then the frame"
    );
    let page = media_box(&pdf);
    for point in &parse(content).points {
        assert!(page.contains_point(*point), "{point:?} is off the page");
    }
}

/// #641: what is on a layer that is not plotted is left out of the page: on
/// the model and through a viewport. A block reference on such a layer is
/// left out whole, a nested one too, whatever layers its parts are on; one
/// on another layer loses only the parts that are on it. The page is laid
/// out as if it were all there, as on screen.
#[test]
fn a_layer_that_is_not_plotted_is_left_off_the_page() {
    let sheet = Some(Vec2::new(420.0, 297.0));
    let window = ViewportEntity {
        center: p(210.0, 150.0),
        width: 400.0,
        height: 280.0,
        view_center: p(0.0, 0.0),
        scale: 1.0,
        on: true,
    };
    let (mut drawing, layout) = layout_drawing(sheet, &[window]);
    let mut tx = drawing.transaction();
    let guides = tx.add_layer(Layer::named("guides")).unwrap();
    let walls = tx.add_layer(Layer::named("walls")).unwrap();
    let on = |layer| Properties {
        layer,
        ..Properties::default()
    };
    let part = |y: f64, layer| EntityRecord::new(line(0.0, y, 10.0, y), on(layer));
    let door = tx
        .define_block(Block::new(
            "door",
            Point2::ORIGIN,
            vec![
                part(0.0, LayerId::FIRST),
                part(1.0, guides),
                part(2.0, walls),
            ],
        ))
        .unwrap();
    let at = |x: f64| Entity::from(BlockReferenceEntity::new(door, p(x, 0.0), 1.0, 0.0));
    // A door on the guides' layer, and one on the walls', in another block.
    let pair = tx
        .define_block(Block::new(
            "pair",
            Point2::ORIGIN,
            vec![
                EntityRecord::new(at(0.0), on(guides)),
                EntityRecord::new(at(20.0), on(walls)),
            ],
        ))
        .unwrap();
    let nest = Entity::from(BlockReferenceEntity::new(pair, p(0.0, 20.0), 1.0, 0.0));
    tx.insert_with(line(-50.0, -50.0, 50.0, -50.0), on(guides))
        .unwrap();
    tx.insert_with(line(-50.0, 50.0, 50.0, 50.0), on(walls))
        .unwrap();
    tx.insert_with(at(0.0), on(walls)).unwrap();
    tx.insert_with(at(20.0), on(guides)).unwrap();
    tx.insert_with(nest, on(walls)).unwrap();
    tx.commit();
    let strokes = |drawing: &Drawing, space| {
        let pdf = plot_pdf_in(drawing, space, &settings());
        content_of(&pdf).lines().filter(|l| *l == "S").count()
    };
    let page = Page::new(&drawing, &settings());
    let all = [LayoutId::MODEL, layout].map(|space| strokes(&drawing, space));

    let mut tx = drawing.transaction();
    let row = Layer {
        plotted: false,
        ..Layer::named("guides")
    };
    tx.replace_layer(guides, row).unwrap();
    tx.commit();
    let kept = [LayoutId::MODEL, layout].map(|space| strokes(&drawing, space));
    // Gone are the guide, the three lines of each door on the guides'
    // layer, and the guides' line of each door on the walls'.
    assert_eq!(all.map(|n| n - 9), kept, "{all:?}");
    assert_eq!(Page::new(&drawing, &settings()), page);
}

/// #632 (ADR-0032 §8): a wipeout made into a block with the line beneath it
/// still hides it on paper: the line, then the mask, then its frame.
#[test]
fn a_wipeout_in_a_block_masks_the_line_before_it() {
    let mut h = cad_commands::testing::Harness::new();
    h.enter_all(&["COLOR", "red", "LINE", "0,5", "10,5", ""]);
    h.enter_all(&["COLOR", "blue", "WIPEOUT", "2,0", "8,0", "8,10", "2,10", ""]);
    // The red line, the mask, and the last stroke, the frame's.
    let placed = |h: &cad_commands::testing::Harness| {
        let content = content_of(&plot_pdf(h.session.drawing(), &settings())).to_owned();
        let red = content.rfind("1 0 0 RG").expect("the line's colour");
        let mask = content.find("q 1 1 1 rg").expect("a mask");
        [red, mask, content.rfind("S\n").expect("the frame")]
    };
    assert!(placed(&h).is_sorted(), "as objects");
    h.enter_all(&["BLOCK", "W", "0,0", "ALL", ""]);
    assert_eq!(h.ids().len(), 1, "{:?}", h.log());
    assert!(placed(&h).is_sorted(), "as a block");
    h.enter_all(&["EXPLODE", "ALL", ""]);
    assert_eq!(h.ids().len(), 2, "{:?}", h.log());
    assert!(placed(&h).is_sorted(), "taken apart");
}

/// A solid hatch made after a block with a mask, in its tier, is over the
/// mask on paper as on screen: a tier's areas are painted by ID (#632).
#[test]
fn a_hatch_after_a_block_that_masks_is_painted_over_its_mask() {
    let mut h = cad_commands::testing::Harness::new();
    h.enter_all(&["WIPEOUT", "0,0", "20,0", "20,20", "0,20", ""]);
    h.enter_all(&["BLOCK", "W", "0,0", "ALL", ""]);
    h.enter_all(&["CIRCLE", "10,10", "5", "HATCH", "10,10"]);
    let content = content_of(&plot_pdf(h.session.drawing(), &settings())).to_owned();
    let mask = content.find("q 1 1 1 rg").expect("a mask");
    assert!(mask < content.find("f*\n").expect("the hatch"), "{content}");
}

/// #412 (ADR-0032): within a tier every fill lies beneath every stroke on
/// paper as on screen — the fills inside a block, a nested block, or a
/// multileader's block note too — but that a definition is painted in its
/// own order: its fill after its line is over that line (#632).
#[test]
fn a_tiers_fills_are_painted_beneath_its_strokes_whatever_holds_them() {
    use cad_document::{MLeaderContent, MLeaderEntity};

    let square = |x: f64| {
        HatchEntity::solid(vec![Path {
            vertices: vec![p(x, 0.0), p(x + 10.0, 0.0), p(x + 10.0, 10.0), p(x, 10.0)],
            bulges: vec![0.0; 4],
            closed: true,
        }])
    };
    let in_colour = |index: u8| Properties {
        color: Color::Index(index),
        ..Properties::default()
    };
    let (red, blue) = (in_colour(1), in_colour(5));
    // Where the fill is painted and where the blue line's colour is set.
    // A block note is drawn in the multileader's colour, so the fill is
    // found by what paints it, not by its red.
    let order = |drawing: &Drawing| {
        let content = content_of(&plot_pdf(drawing, &settings())).to_owned();
        let fill = content.find("f*\n").expect("a fill");
        let line = content.find("0 0 1 RG").expect("the blue line");
        (fill, line)
    };

    // A block of a line and a fill: whichever is defined last is over.
    for fill_first in [true, false] {
        let mut parts = vec![
            EntityRecord::new(square(0.0), red),
            EntityRecord::new(line(0.0, 5.0, 10.0, 5.0), blue),
        ];
        if !fill_first {
            parts.reverse();
        }
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        let filled = tx
            .define_block(Block::new("Filled", Point2::ORIGIN, parts))
            .unwrap();
        tx.insert(BlockReferenceEntity::new(filled, Point2::ORIGIN, 1.0, 0.0))
            .unwrap();
        tx.commit();
        let (fill, line_at) = order(&drawing);
        assert_eq!(fill < line_at, fill_first, "in the definition's order");
    }

    // Nested: a filled block inside another, before a line of its own.
    let mut drawing = Drawing::new();
    let mut tx = drawing.transaction();
    let inner = tx
        .define_block(Block::new(
            "Inner",
            Point2::ORIGIN,
            vec![EntityRecord::new(square(0.0), red)],
        ))
        .unwrap();
    let outer = tx
        .define_block(Block::new(
            "Outer",
            Point2::ORIGIN,
            vec![
                EntityRecord::new(
                    BlockReferenceEntity::new(inner, Point2::ORIGIN, 1.0, 0.0),
                    Properties::default(),
                ),
                EntityRecord::new(line(0.0, 5.0, 10.0, 5.0), blue),
            ],
        ))
        .unwrap();
    tx.insert(BlockReferenceEntity::new(outer, Point2::ORIGIN, 1.0, 0.0))
        .unwrap();
    tx.commit();
    let (fill, line_at) = order(&drawing);
    assert!(fill < line_at, "a nested fill is painted over the line");

    // Across entities of one tier: a line, then a reference to a fill.
    let mut drawing = Drawing::new();
    let mut tx = drawing.transaction();
    tx.insert_with(line(0.0, 5.0, 10.0, 5.0), blue).unwrap();
    let block = tx
        .define_block(Block::new(
            "Fill",
            Point2::ORIGIN,
            vec![EntityRecord::new(square(0.0), red)],
        ))
        .unwrap();
    tx.insert(BlockReferenceEntity::new(block, Point2::ORIGIN, 1.0, 0.0))
        .unwrap();
    tx.commit();
    let (fill, line_at) = order(&drawing);
    assert!(
        fill < line_at,
        "a reference's fill is painted over another's line"
    );

    // A multileader's block note, its fill beside a line of the tier.
    let mut drawing = Drawing::new();
    let mut tx = drawing.transaction();
    tx.insert_with(line(20.0, 15.0, 40.0, 15.0), blue).unwrap();
    let tag = tx
        .define_block(Block::new(
            "Tag",
            Point2::ORIGIN,
            vec![EntityRecord::new(square(0.0), red)],
        ))
        .unwrap();
    let note = MLeaderContent::Block {
        block: tag,
        scale: 1.0,
    };
    tx.insert(MLeaderEntity::new(p(0.0, 0.0), p(20.0, 10.0), note))
        .unwrap();
    tx.commit();
    let (fill, line_at) = order(&drawing);
    assert!(fill < line_at, "a note's fill is painted over the line");
}

/// The test pictures (`test-data/images/`): 16 × 12, red above blue on the
/// left, green above yellow on the right.
fn picture(name: &str) -> cad_document::ImageDef {
    let bytes: &[u8] = match name {
        "quarters.png" => include_bytes!("../../../test-data/images/quarters.png"),
        "quarters-grey.png" => include_bytes!("../../../test-data/images/quarters-grey.png"),
        "quarters.jpg" => include_bytes!("../../../test-data/images/quarters.jpg"),
        "quarters-grey.jpg" => include_bytes!("../../../test-data/images/quarters-grey.jpg"),
        _ => unreachable!("no picture {name}"),
    };
    cad_document::ImageDef::new(name, bytes.to_vec()).unwrap()
}

/// A drawing showing each of `defs` at ten units a pixel, side by side
/// from the origin 250 apart, the second turned a quarter and the third
/// mirrored, each kept clear of the others: their IDs and the images, in
/// the order they were placed.
fn pictured(
    defs: Vec<cad_document::ImageDef>,
) -> (
    Drawing,
    Vec<cad_document::ImageDefId>,
    Vec<cad_document::ImageEntity>,
) {
    use cad_document::ImageEntity;
    let mut drawing = Drawing::new();
    let mut tx = drawing.transaction();
    let mut ids = Vec::new();
    let mut images = Vec::new();
    for (i, def) in defs.into_iter().enumerate() {
        let pixels = [def.width, def.height];
        let id = tx.add_image_def(def).unwrap();
        let size = 10.0;
        // Turned, it reaches left as far as it is tall; mirrored, as wide.
        let (u, v, reach) = match i % 3 {
            0 => (Vec2::new(size, 0.0), Vec2::new(0.0, size), 0),
            1 => (Vec2::new(0.0, size), Vec2::new(-size, 0.0), pixels[1]),
            _ => (Vec2::new(-size, 0.0), Vec2::new(0.0, size), pixels[0]),
        };
        let corner = p(250.0 * i as f64 + size * f64::from(reach), 0.0);
        let image = ImageEntity::new(id, corner, u, v, pixels).unwrap();
        tx.insert(Entity::Image(image.clone())).unwrap();
        ids.push(id);
        images.push(image);
    }
    tx.commit();
    (drawing, ids, images)
}

/// `text` in base 85 decoded, as a reader's `ASCII85Decode` does.
fn decode85(text: &str) -> Vec<u8> {
    let text = text.strip_suffix("~>").expect("ended by ~>");
    let mut bytes = Vec::new();
    let mut group = Vec::new();
    let flush = |group: &mut Vec<u8>, bytes: &mut Vec<u8>| {
        let count = group.len();
        if count == 0 {
            return;
        }
        group.resize(5, b'u');
        let value = group
            .iter()
            .fold(0u64, |value, digit| value * 85 + u64::from(digit - b'!'));
        bytes.extend_from_slice(&(value as u32).to_be_bytes()[..count - 1]);
        group.clear();
    };
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()) {
        if c == b'z' {
            assert!(group.is_empty(), "z only between groups");
            bytes.extend_from_slice(&[0; 4]);
            continue;
        }
        assert!((b'!'..=b'u').contains(&c), "{} is not base 85", c as char);
        group.push(c);
        if group.len() == 5 {
            flush(&mut group, &mut bytes);
        }
    }
    flush(&mut group, &mut bytes);
    bytes
}

/// The dictionary and the decoded bytes of the picture `name` names in
/// the page's resources.
fn embedded(pdf: &str, name: &str) -> (String, Vec<u8>) {
    let reference = format!("/{name} ");
    let at = pdf.find(&reference).expect("named in the resources") + reference.len();
    let number: usize = pdf[at..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let object = &pdf[pdf
        .find(&format!("\n{number} 0 obj\n"))
        .expect("its object")..];
    let start = object.find("\nstream\n").unwrap();
    let end = object.find("\nendstream").unwrap();
    let data = &object[start + "\nstream\n".len()..end];
    let dictionary = object[..start].to_owned();
    let length: usize = dictionary
        .split("/Length ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(data.len(), length, "{name}'s length");
    (dictionary, decode85(data))
}

#[test]
fn base_85_is_what_a_reader_decodes() {
    assert_eq!(ascii85(b""), "~>");
    assert_eq!(ascii85(&[0, 0, 0, 0]), "z~>");
    assert_eq!(ascii85(b"Man "), "9jqo^~>");
    assert_eq!(ascii85(b"M"), "9`~>");
    let bytes: Vec<u8> = (0..=255).cycle().take(1001).collect();
    let text = ascii85(&bytes);
    assert!(text.lines().all(|line| line.len() <= 75));
    assert_eq!(decode85(&text), bytes);
}

/// #527 (ADR-0042 §5): each picture is embedded once as it is held — a
/// JPEG's bytes for the reader's `DCTDecode`, a PNG's compressed samples
/// for its `FlateDecode` with the PNG predictor — grey or colour, and
/// drawn in its frame on the page, turned or mirrored as it is.
#[test]
fn a_picture_is_embedded_as_it_is_held_and_drawn_in_its_frame() {
    let (drawing, ids, images) = pictured(vec![
        picture("quarters.jpg"),
        picture("quarters.png"),
        picture("quarters-grey.png"),
        picture("quarters-grey.jpg"),
    ]);
    let pdf = plot_pdf(&drawing, &settings());
    // Four objects of the page, four pictures, and the information.
    cross_referenced(&pdf, 9);
    let ops = parse(content_of(&pdf));
    let placement = Page::new(&drawing, &settings()).placement();
    assert_eq!(ops.pictures.len(), 4);
    for (image, drawn) in images.iter().zip(&ops.pictures) {
        for (corner, on_page) in image.corners().iter().zip(drawn) {
            assert!(
                close(placement.map(*corner), *on_page),
                "{corner:?} at {on_page:?}"
            );
        }
    }
    let defs = drawing.image_defs();
    let held = |i: usize| defs.get(ids[i]).unwrap();
    let (jpeg, bytes) = embedded(&pdf, &format!("Im{}", ids[0].raw()));
    assert!(jpeg.contains(
        "/Subtype /Image /Width 16 /Height 12 /ColorSpace /DeviceRGB /BitsPerComponent 8 \
         /Filter [/ASCII85Decode /DCTDecode] /Length"
    ));
    assert_eq!(bytes, *held(0).bytes, "the JPEG as it is");
    let (png, samples) = embedded(&pdf, &format!("Im{}", ids[1].raw()));
    assert!(png.contains(
        "/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter [/ASCII85Decode /FlateDecode] \
         /DecodeParms [null << /Predictor 15 /Colors 3 /BitsPerComponent 8 /Columns 16 >>]"
    ));
    assert_eq!(samples, held(1).png_samples().unwrap(), "the PNG's samples");
    let (grey, _) = embedded(&pdf, &format!("Im{}", ids[2].raw()));
    assert!(grey.contains("/ColorSpace /DeviceGray"));
    assert!(grey.contains("/Colors 1 "));
    let (grey_photo, bytes) = embedded(&pdf, &format!("Im{}", ids[3].raw()));
    assert!(grey_photo.contains("/ColorSpace /DeviceGray"));
    assert_eq!(bytes, *held(3).bytes);
}

/// A picture shown twice is embedded once; a faded one is painted over in
/// the paper's white at the fade's opacity, inside its frame; a missing
/// one is its frame, stroked, and nothing embedded.
#[test]
fn a_picture_is_embedded_once_faded_as_drawn_and_a_missing_one_is_its_frame() {
    use cad_document::{ImageDef, ImageEntity};
    let (mut drawing, ids, images) = pictured(vec![picture("quarters.png")]);
    let mut tx = drawing.transaction();
    let mut faded =
        images[0].transformed(&cad_geometry::Transform::translation(Vec2::new(0.0, 200.0)));
    faded.fade = 50;
    tx.insert(Entity::Image(faded)).unwrap();
    let missing = tx
        .add_image_def(ImageDef::missing("site.tif", 16, 12).unwrap())
        .unwrap();
    let unseen = ImageEntity::new(
        missing,
        p(400.0, 0.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(0.0, 10.0),
        [16, 12],
    )
    .unwrap();
    tx.insert(Entity::Image(unseen.clone())).unwrap();
    tx.commit();
    let pdf = plot_pdf(&drawing, &settings());
    cross_referenced(&pdf, 6);
    assert_eq!(
        pdf.matches("/Subtype /Image").count(),
        1,
        "one picture, once"
    );
    assert!(pdf.contains(&format!("/XObject << /Im{} 5 0 R >>", ids[0].raw())));
    assert!(pdf.contains("/ExtGState << /Fade50 << /ca 0.5 >> >>"));
    let content = content_of(&pdf);
    let ops = parse(content);
    assert_eq!(ops.pictures.len(), 2);
    assert_eq!(
        content
            .matches("/Fade50 gs 1 1 1 rg 0 0 1 1 re f\nQ\n")
            .count(),
        1
    );
    let placement = Page::new(&drawing, &settings()).placement();
    for corner in unseen.corners() {
        let at = placement.map(corner);
        assert!(
            ops.points.iter().any(|point| close(*point, at)),
            "the frame at {at:?}"
        );
    }
    assert!(content.contains("S\n"), "the frame stroked");
}

/// As on screen (ADR-0042 §2): within a tier a picture lies over the fills
/// and under the strokes, and a higher tier's fill lies over it.
#[test]
fn a_picture_lies_over_its_tiers_fills_and_under_its_strokes() {
    let (mut drawing, _, _) = pictured(vec![picture("quarters.png")]);
    let square = HatchEntity::solid(vec![Path {
        vertices: vec![p(0.0, 0.0), p(50.0, 0.0), p(50.0, 50.0), p(0.0, 50.0)],
        bulges: vec![0.0; 4],
        closed: true,
    }]);
    let mut tx = drawing.transaction();
    tx.insert(line(0.0, 0.0, 160.0, 120.0)).unwrap();
    let hatch = tx.insert(square.clone()).unwrap();
    tx.commit();
    let at = |content: &str, what: &str| content.find(what).unwrap_or_else(|| panic!("{what}"));
    let content = content_of(&plot_pdf(&drawing, &settings())).to_owned();
    let (fill, picture, stroke) = (
        at(&content, "f*\n"),
        at(&content, " Do\n"),
        at(&content, "S\n"),
    );
    assert!(fill < picture && picture < stroke, "fill, picture, stroke");
    let mut tx = drawing.transaction();
    tx.set_order(hatch, 1).unwrap();
    tx.commit();
    let content = content_of(&plot_pdf(&drawing, &settings())).to_owned();
    assert!(
        at(&content, " Do\n") < at(&content, "f*\n"),
        "the higher tier's fill over it"
    );
}

/// Writes a plot of the test pictures to `target/plot-pictures.pdf`, for
/// a reader to open: `cargo test -p cad-plot -- --ignored pictures`.
#[test]
#[ignore]
fn the_sample_pictures_for_a_reader() {
    let (mut drawing, _, images) = pictured(vec![
        picture("quarters.jpg"),
        picture("quarters.png"),
        picture("quarters-grey.png"),
    ]);
    let mut tx = drawing.transaction();
    let mut faded = images[0].transformed(&cad_geometry::Transform::translation(Vec2::new(
        0.0, -200.0,
    )));
    faded.fade = 50;
    tx.insert(Entity::Image(faded)).unwrap();
    tx.commit();
    let pdf = plot_pdf(&drawing, &settings());
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/plot-pictures.pdf");
    std::fs::write(&path, pdf).unwrap();
}
