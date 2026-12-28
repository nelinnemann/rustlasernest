//! Inspection-page rendering for LaserNest previews.
//!
//! [`render_previews`] turns a finished [`LayoutResult`] into:
//!
//! * `previews/Summary.png` — a summary page (settings, totals, per-group table, nested-island
//!   warning and legend);
//! * one `previews/LaserNest_<group>_Sheet_<nn>_of_<mm>.png` per sheet, named from
//!   [`SheetPlan::filename`] (same stem as the cut DXF);
//! * `previews/index.json` — deterministic page order and metadata for the GUI/tools;
//! * a multipage PDF (summary page first, then one page per sheet) at the given `pdf_path`.
//!
//! Page layout mirrors the Python reference (`lasernest/render.py`, 1500 x 2100 px pages): a dark
//! header band, metric cards/settings/group table on the summary; a stock panel with dashed
//! edge-clearance boundary, exact part polygons, part-number badges, right-hand utilisation panel,
//! parts list and notes on each sheet page. Requirements beyond the reference: the summary also
//! shows the nested-cut-island warning and a legend, and sheet footers state edge clearance + gap.
//!
//! Rendering pipeline: build a 1500 x 2100 SVG document, parse it with `usvg` using only the
//! bundled Fira Sans Regular/Bold faces and rasterise with `resvg` for the PNG previews. The PDF
//! is produced separately from the same SVG pages with `svg2pdf`: paths, shapes and text are
//! real vector PDF content and the bundled fonts are embedded as subsets, so the report text is
//! selectable/searchable and prints sharply at any zoom. PDF pages are 720 x 1008 pt (10 x 14 in).
//!
//! Determinism: no clock, no randomness, no system fonts, no hash-map iteration order. The same
//! `LayoutResult` produces byte-identical PNGs, PDF and `index.json`. The reference footer used a
//! `generated_at` timestamp; it is deliberately omitted here because this API has no timestamp
//! input (the pipeline records run time in `run_info.json` / `summary.txt`).
//!
//! The summary PNG is not returned in the `Vec<PreviewPageInfo>` (which contains only the sheets,
//! in `result.sheets` order); find it at `<previews_dir>/Summary.png` and its metadata in
//! `index.json`.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use geo::{Area, InteriorPoint, LineString};
use image::ImageEncoder as _;
use pdf_writer::{Content, Finish as _, Name, Pdf, Rect, Ref, TextStr};
use serde::Serialize;
use usvg::FontdbResolver;

use crate::model::{LaserNestError, LayoutResult, SheetPlacement, SheetPlan, StockBorderMode};

/// Rendered page width in pixels (10 in at 150 dpi).
pub const PREVIEW_PAGE_WIDTH: u32 = 1500;
/// Rendered page height in pixels (14 in at 150 dpi).
pub const PREVIEW_PAGE_HEIGHT: u32 = 2100;

const PAGE_W: f64 = 1500.0;
const PAGE_H: f64 = 2100.0;
const PDF_WIDTH_PT: f32 = 720.0;
const PDF_HEIGHT_PT: f32 = 1008.0;
const FONT_FAMILY: &str = "Fira Sans";

/// Bundled SIL OFL font faces; the licence text is in `licenses/FiraSans-OFL.txt`.
const FIRA_SANS_REGULAR: &[u8] = include_bytes!("../assets/FiraSans-Regular.ttf");
const FIRA_SANS_BOLD: &[u8] = include_bytes!("../assets/FiraSans-Bold.ttf");

// Palette shared with the Python reference renderer.
const INK: &str = "#182736";
const MUTED: &str = "#5C6C7C";
const BAND: &str = "#14324A";
const BAND_SUBTITLE: &str = "#CBD9E9";
const BRAND: &str = "#9BC5D2";
const ORANGE: &str = "#CD7018";
const BG: &str = "#F5F7FA";
const CARD: &str = "#FFFFFF";
const GRID: &str = "#D3DBE3";
const USABLE: &str = "#FAFBFC";
const DASH: &str = "#A3B0BC";
const STOCK_EDGE_LABEL: &str = "#828F9B";
const CUT_STROKE: &str = "#2D4155";
const HOLE_STROKE: &str = "#465869";
const BADGE_STROKE: &str = "#505F6E";
const TABLE_HEAD: &str = "#E2EAF0";
const TABLE_ALT: &str = "#FAFCFD";
const TABLE_TOTAL: &str = "#EBF2F6";
const ROW_LINE: &str = "#EBEFF3";
const NOTE_CARD: &str = "#FFFBF3";
const WARN_FILL: &str = "#FFF6EA";
const WARN_STROKE: &str = "#E6C08C";
const WARN_TITLE: &str = "#8A4B0B";

/// Fourteen light fill colours, assigned to source specs in ascending spec-index order (same
/// palette as the reference renderer).
const PART_COLORS: [&str; 14] = [
    "#B7D4EE", "#FADBB0", "#C0E1C2", "#F7C6C6", "#DBCCEC", "#F6ECA9", "#BBDBDA", "#F1CCAB",
    "#D3DEF3", "#DBE7CC", "#EECBDE", "#CCDECE", "#F4E2C2", "#CAD6E9",
];

/// Information about one generated sheet preview (PNG).
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewPageInfo {
    pub path: PathBuf,
    pub group_label: String,
    pub sheet_index: usize,
    pub sheet_count: usize,
    pub parts: usize,
    pub utilization: f64,
    pub engine: String,
    pub material: String,
    pub thickness_mm: f64,
    pub width: f64,
    pub height: f64,
    pub edge_clearance: f64,
}

// ---------------------------------------------------------------------------------------------
// index.json (shapes mirror the reference `previews/index.json`; `png`/`dxf` are relative to the
// output folder). `generated_at` is intentionally absent so the output stays deterministic.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct PreviewIndex<'a> {
    pages: &'a [PreviewIndexEntry],
}

#[derive(Debug, Serialize)]
struct PreviewIndexEntry {
    page: usize,
    kind: &'static str,
    label: String,
    png: String,
    sheet: Option<PreviewIndexSheet>,
}

#[derive(Debug, Serialize)]
struct PreviewIndexSheet {
    group: String,
    material: String,
    thickness_mm: f64,
    index: usize,
    count: usize,
    pieces: usize,
    engine: String,
    utilisation_pct: f64,
    dxf: String,
}

/// Render the inspection pages for `result`.
///
/// Writes `Summary.png`, one PNG per sheet, `index.json` into `previews_dir`, and a multipage PDF
/// (summary first, then each sheet) at `pdf_path`. Missing directories are created. Returns one
/// [`PreviewPageInfo`] per entry in `result.sheets`, in that order.
///
/// The PNG names are derived from [`SheetPlan::filename`] (`LaserNest_<group>_Sheet_<nn>_of_<mm>.dxf`
/// -> `.png`).
pub fn render_previews(
    result: &LayoutResult,
    previews_dir: &Path,
    pdf_path: &Path,
    stock_border: StockBorderMode,
) -> Result<Vec<PreviewPageInfo>, LaserNestError> {
    fs::create_dir_all(previews_dir)
        .map_err(|e| output_error("create preview folder", previews_dir, e))?;
    if let Some(parent) = pdf_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| output_error("create PDF folder", parent, e))?;
        }
    }

    let metrics = Metrics::new();
    let resolver = font_resolver();
    let source_name = source_name(result);
    let total_pages = 1 + result.sheets.len();

    // Vector PDF pages: one SVG document per page is converted by svg2pdf and assembled into a
    // single PDF below.  PNG previews are rasterised separately from the same SVG strings.
    let mut pdf_pages: Vec<String> = Vec::with_capacity(total_pages);

    let mut index_entries: Vec<PreviewIndexEntry> = Vec::with_capacity(total_pages);
    let mut pages: Vec<PreviewPageInfo> = Vec::with_capacity(result.sheets.len());

    // ---- page 1: summary -------------------------------------------------------------------
    let summary_svg = build_summary_svg(result, &source_name, total_pages, &metrics, stock_border);
    let summary_rgb = render_svg_to_rgb(&summary_svg, &resolver)?;
    let summary_png = encode_png(&summary_rgb)?;
    let summary_path = previews_dir.join("Summary.png");
    fs::write(&summary_path, &summary_png).map_err(|e| output_error("write", &summary_path, e))?;
    pdf_pages.push(summary_svg);
    index_entries.push(PreviewIndexEntry {
        page: 1,
        kind: "summary",
        label: "Summary".to_owned(),
        png: "previews/Summary.png".to_owned(),
        sheet: None,
    });

    // ---- pages 2..n: one per sheet ---------------------------------------------------------
    for (sheet_pos, sheet) in result.sheets.iter().enumerate() {
        let page_no = sheet_pos + 2;
        let png_name = sheet_png_name(sheet);
        let png_path = previews_dir.join(&png_name);

        let svg = build_sheet_svg(
            result,
            sheet,
            &source_name,
            page_no,
            total_pages,
            &metrics,
            stock_border,
        );
        let rgb = render_svg_to_rgb(&svg, &resolver)?;
        let png = encode_png(&rgb)?;
        fs::write(&png_path, &png).map_err(|e| output_error("write", &png_path, e))?;
        pdf_pages.push(svg);

        let group_label = sheet.group_label();
        let pieces = sheet.placements.len();
        let utilization = sheet.utilization();
        index_entries.push(PreviewIndexEntry {
            page: page_no,
            kind: "sheet",
            label: format!(
                "{} mm {} — Sheet {:02}/{:02}",
                fmt_num(sheet.thickness_mm),
                sheet.material,
                sheet.sheet_index,
                sheet.sheet_count
            ),
            png: format!("previews/{png_name}"),
            sheet: Some(PreviewIndexSheet {
                group: group_label.clone(),
                material: sheet.material.clone(),
                thickness_mm: sheet.thickness_mm,
                index: sheet.sheet_index,
                count: sheet.sheet_count,
                pieces,
                engine: sheet.engine.clone(),
                utilisation_pct: utilization * 100.0,
                dxf: format!("dxf/{}", sheet.filename()),
            }),
        });

        pages.push(PreviewPageInfo {
            path: png_path,
            group_label,
            sheet_index: sheet.sheet_index,
            sheet_count: sheet.sheet_count,
            parts: pieces,
            utilization,
            engine: sheet.engine.clone(),
            material: sheet.material.clone(),
            thickness_mm: sheet.thickness_mm,
            width: sheet.width,
            height: sheet.height,
            edge_clearance: sheet.edge_clearance,
        });
    }

    // ---- vector PDF + index.json -----------------------------------------------------------
    write_vector_pdf(&pdf_pages, pdf_path)?;

    let index = PreviewIndex {
        pages: &index_entries,
    };
    let index_json = serde_json::to_string_pretty(&index)
        .map_err(|e| LaserNestError::output(format!("serialise preview index: {e}")))?;
    let index_path = previews_dir.join("index.json");
    fs::write(&index_path, format!("{index_json}\n"))
        .map_err(|e| output_error("write", &index_path, e))?;

    Ok(pages)
}

// ---------------------------------------------------------------------------------------------
// Text metrics (Fira Sans via ttf-parser) and small formatting helpers.
// ---------------------------------------------------------------------------------------------

struct Metrics {
    regular: ttf_parser::Face<'static>,
    bold: ttf_parser::Face<'static>,
}

impl Metrics {
    fn new() -> Self {
        let regular = ttf_parser::Face::parse(FIRA_SANS_REGULAR, 0)
            .expect("bundled FiraSans-Regular.ttf must be a valid TrueType font");
        let bold = ttf_parser::Face::parse(FIRA_SANS_BOLD, 0)
            .expect("bundled FiraSans-Bold.ttf must be a valid TrueType font");
        Self { regular, bold }
    }

    fn face(&self, bold: bool) -> &ttf_parser::Face<'static> {
        if bold {
            &self.bold
        } else {
            &self.regular
        }
    }

    /// Approximate rendered width in page pixels (glyph advances, no kerning).
    fn width(&self, text: &str, size: f64, bold: bool) -> f64 {
        let face = self.face(bold);
        let units = f64::from(face.units_per_em().max(1));
        let mut advance = 0.0f64;
        for character in text.chars() {
            advance += match face
                .glyph_index(character)
                .and_then(|glyph| face.glyph_hor_advance(glyph))
            {
                Some(width) => f64::from(width),
                // The bundled fonts should cover all UI text; approximate any missing glyph.
                None => units * 0.5,
            };
        }
        advance * size / units
    }

    /// Distance from the "top" of a text box (ascender line, PIL's `la` anchor) to the baseline.
    fn baseline(&self, top: f64, size: f64, bold: bool) -> f64 {
        let face = self.face(bold);
        let units = f64::from(face.units_per_em().max(1));
        top + f64::from(face.ascender()) * size / units
    }
}

fn output_error(action: &str, path: &Path, error: impl std::fmt::Display) -> LaserNestError {
    LaserNestError::output(format!("{action} {}: {error}", path.display()))
}

fn font_resolver() -> FontdbResolver {
    let mut db = usvg::fontdb::Database::new();
    db.load_font_data(FIRA_SANS_REGULAR.to_vec());
    db.load_font_data(FIRA_SANS_BOLD.to_vec());
    db.set_sans_serif_family(FONT_FAMILY);
    db.set_serif_family(FONT_FAMILY);
    db.set_monospace_family(FONT_FAMILY);
    db.set_cursive_family(FONT_FAMILY);
    db.set_fantasy_family(FONT_FAMILY);
    // Only Fira Sans is known to the renderer; system fonts are never consulted (determinism).
    FontdbResolver::new(move || Arc::new(db))
}

fn render_svg_to_rgb(svg: &str, resolver: &FontdbResolver) -> Result<Vec<u8>, LaserNestError> {
    let mut options = usvg::Options::default();
    options.font_family = FONT_FAMILY.to_owned();
    options.font_size = 16.0;
    let resolvers = usvg::Resolvers {
        font: resolver,
        ..usvg::Resolvers::default()
    };
    let tree = usvg::Tree::from_str(svg, &options, &resolvers).map_err(|error| {
        LaserNestError::output(format!("could not parse generated preview SVG: {error}"))
    })?;
    let mut pixmap = tiny_skia::Pixmap::new(PREVIEW_PAGE_WIDTH, PREVIEW_PAGE_HEIGHT)
        .ok_or_else(|| LaserNestError::output("could not allocate the preview pixmap"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );

    // tiny-skia stores premultiplied RGBA. The background is opaque, so alpha is 255 everywhere;
    // composite defensively onto white anyway, then keep RGB (the PNG and PDF images are RGB).
    let data = pixmap.data();
    let mut rgb = Vec::with_capacity((PREVIEW_PAGE_WIDTH * PREVIEW_PAGE_HEIGHT * 3) as usize);
    for pixel in data.chunks_exact(4) {
        let alpha = u32::from(pixel[3]);
        for channel in &pixel[..3] {
            let value = if alpha == 255 {
                u32::from(*channel)
            } else {
                // premultiplied channel + white * (1 - alpha)
                (u32::from(*channel) + (255 - alpha)).min(255)
            };
            rgb.push(value as u8);
        }
    }
    Ok(rgb)
}

fn encode_png(rgb: &[u8]) -> Result<Vec<u8>, LaserNestError> {
    let mut bytes = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut bytes);
    encoder
        .write_image(
            rgb,
            PREVIEW_PAGE_WIDTH,
            PREVIEW_PAGE_HEIGHT,
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|error| {
            LaserNestError::output(format!("could not encode preview PNG: {error}"))
        })?;
    Ok(bytes)
}

fn source_name(result: &LayoutResult) -> String {
    result
        .source_folder
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let display = result.source_folder.display().to_string();
            if display.is_empty() {
                "input".to_owned()
            } else {
                display
            }
        })
}

/// `LaserNest_<group>_Sheet_<nn>_of_<mm>.png`: the DXF stem plus `.png`.
fn sheet_png_name(sheet: &SheetPlan) -> String {
    let dxf_name = sheet.filename();
    let stem = dxf_name.strip_suffix(".dxf").unwrap_or(dxf_name.as_str());
    format!("{stem}.png")
}

/// Formats a number like Python's `:g` for ordinary values: no trailing `.0` / zeros.
fn fmt_num(value: f64) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    let mut text = format!("{value}");
    if text == "-0" {
        text = "0".to_owned();
    }
    text
}

fn thousands(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    let len = digits.len();
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (len - index) % 3 == 0 {
            out.push(',');
        }
        out.push(character);
    }
    out
}

fn fmt_m2(mm2: f64) -> String {
    format!("{:.2} m²", mm2 / 1_000_000.0)
}

fn fmt_mm(value: Option<f64>) -> String {
    match value {
        None => "—".to_owned(),
        Some(value) => format!("{value:.2} mm").replace(".00 mm", " mm"),
    }
}

/// `[1, 2, 3, 7]` -> `"1-3, 7"` (same as the reference parts list).
fn format_ranges(numbers: &[usize]) -> String {
    if numbers.is_empty() {
        return String::new();
    }
    let mut sorted = numbers.to_vec();
    sorted.sort_unstable();
    let mut parts: Vec<String> = Vec::new();
    let mut start = sorted[0];
    let mut previous = sorted[0];
    for &number in &sorted[1..] {
        if number == previous + 1 {
            previous = number;
        } else {
            parts.push(if previous != start {
                format!("{start}-{previous}")
            } else {
                start.to_string()
            });
            start = number;
            previous = number;
        }
    }
    parts.push(if previous != start {
        format!("{start}-{previous}")
    } else {
        start.to_string()
    });
    parts.join(", ")
}

fn escape_xml(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn fit_text(metrics: &Metrics, text: &str, size: f64, bold: bool, max_width: f64) -> String {
    let text = text.trim_end();
    if max_width <= 0.0 {
        return String::new();
    }
    if metrics.width(text, size, bold) <= max_width {
        return text.to_owned();
    }
    let mut candidate = text.to_owned();
    while !candidate.is_empty() {
        let mut chars = candidate.chars();
        chars.next_back();
        candidate = chars.as_str().to_owned();
        let trial = format!("{candidate}…");
        if metrics.width(&trial, size, bold) <= max_width {
            return trial;
        }
    }
    "…".to_owned()
}

fn wrap_text(
    metrics: &Metrics,
    text: &str,
    size: f64,
    bold: bool,
    max_width: f64,
    max_lines: usize,
) -> Vec<String> {
    if max_lines == 0 || max_width <= 0.0 {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut overflow: Vec<&str> = Vec::new();

    for word in text.split_whitespace() {
        if lines.len() >= max_lines {
            overflow.push(word);
            continue;
        }
        let trial = if current.is_empty() {
            word.to_owned()
        } else {
            format!("{current} {word}")
        };
        if current.is_empty() || metrics.width(&trial, size, bold) <= max_width {
            current = trial;
        } else {
            lines.push(std::mem::take(&mut current));
            if lines.len() >= max_lines {
                overflow.push(word);
            } else {
                current = word.to_owned();
            }
        }
    }

    if !overflow.is_empty() {
        let tail = overflow.join(" ");
        if lines.len() >= max_lines {
            let last = lines.pop().unwrap_or_default();
            let merged = if last.is_empty() {
                tail
            } else {
                format!("{last} {tail}")
            };
            lines.push(fit_text(metrics, &merged, size, bold, max_width));
        } else {
            current = if current.is_empty() {
                tail
            } else {
                format!("{current} {tail}")
            };
        }
    }
    if !current.is_empty() && lines.len() < max_lines {
        lines.push(current);
    }

    lines
        .into_iter()
        .map(|line| fit_text(metrics, &line, size, bold, max_width))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// SVG builder
// ---------------------------------------------------------------------------------------------

struct Svg {
    out: String,
}

impl Svg {
    fn new() -> Self {
        let mut out = String::with_capacity(128 * 1024);
        let _ = write!(
            out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{PREVIEW_PAGE_WIDTH}\" height=\"{PREVIEW_PAGE_HEIGHT}\" viewBox=\"0 0 {PAGE_W:.0} {PAGE_H:.0}\">"
        );
        let _ = write!(
            out,
            "<rect x=\"0\" y=\"0\" width=\"{PAGE_W:.0}\" height=\"{PAGE_H:.0}\" fill=\"{BG}\"/>"
        );
        Self { out }
    }

    fn finish(mut self) -> String {
        self.out.push_str("</svg>");
        self.out
    }

    #[allow(clippy::too_many_arguments)]
    fn rect(
        &mut self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        radius: f64,
        fill: &str,
        stroke: Option<&str>,
        stroke_width: f64,
    ) {
        let _ = write!(
            self.out,
            "<rect x=\"{x:.2}\" y=\"{y:.2}\" width=\"{width:.2}\" height=\"{height:.2}\" rx=\"{radius:.2}\" fill=\"{fill}\""
        );
        match stroke {
            Some(stroke) => {
                let _ = write!(
                    self.out,
                    " stroke=\"{stroke}\" stroke-width=\"{stroke_width:.2}\"/>"
                );
            }
            None => self.out.push_str(" stroke=\"none\"/>"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        stroke: &str,
        width: f64,
        dash: Option<&str>,
    ) {
        let _ = write!(
            self.out,
            "<line x1=\"{x1:.2}\" y1=\"{y1:.2}\" x2=\"{x2:.2}\" y2=\"{y2:.2}\" stroke=\"{stroke}\" stroke-width=\"{width:.2}\""
        );
        if let Some(dash) = dash {
            let _ = write!(self.out, " stroke-dasharray=\"{dash}\"");
        }
        self.out.push_str("/>");
    }

    /// Stroke-only rounded rectangle with a dash pattern (used for the edge-clearance boundary).
    #[allow(clippy::too_many_arguments)]
    fn dashed_rect(
        &mut self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        radius: f64,
        stroke: &str,
        stroke_width: f64,
        dash: &str,
    ) {
        let _ = write!(
            self.out,
            "<rect x=\"{x:.2}\" y=\"{y:.2}\" width=\"{width:.2}\" height=\"{height:.2}\" rx=\"{radius:.2}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"{stroke_width:.2}\" stroke-dasharray=\"{dash}\"/>"
        );
    }

    fn polygon(
        &mut self,
        points: &[(f64, f64)],
        fill: Option<&str>,
        stroke: Option<&str>,
        stroke_width: f64,
    ) {
        if points.len() < 3 {
            return;
        }
        self.out.push_str("<polygon points=\"");
        for (index, (x, y)) in points.iter().enumerate() {
            if index > 0 {
                self.out.push(' ');
            }
            let _ = write!(self.out, "{x:.2},{y:.2}");
        }
        self.out.push('"');
        match fill {
            Some(fill) => {
                let _ = write!(self.out, " fill=\"{fill}\"");
            }
            None => self.out.push_str(" fill=\"none\""),
        }
        match stroke {
            Some(stroke) => {
                let _ = write!(
                    self.out,
                    " stroke=\"{stroke}\" stroke-width=\"{stroke_width:.2}\" stroke-linejoin=\"round\""
                );
            }
            None => self.out.push_str(" stroke=\"none\""),
        }
        self.out.push_str("/>");
    }

    /// Draws text with `top` as the ascender line (PIL's default `la` anchor); returns its width.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        metrics: &Metrics,
        x: f64,
        top: f64,
        size: f64,
        bold: bool,
        fill: &str,
        value: &str,
    ) -> f64 {
        if value.is_empty() {
            return 0.0;
        }
        let width = metrics.width(value, size, bold);
        let baseline = metrics.baseline(top, size, bold);
        let weight = if bold { 700 } else { 400 };
        let _ = write!(
            self.out,
            "<text x=\"{x:.2}\" y=\"{baseline:.2}\" font-family=\"{FONT_FAMILY}\" font-size=\"{size:.2}\" font-weight=\"{weight}\" fill=\"{fill}\">{}</text>",
            escape_xml(value)
        );
        width
    }

    #[allow(clippy::too_many_arguments)]
    fn text_right(
        &mut self,
        metrics: &Metrics,
        right: f64,
        top: f64,
        size: f64,
        bold: bool,
        fill: &str,
        value: &str,
    ) -> f64 {
        let width = metrics.width(value, size, bold);
        self.text(metrics, right - width, top, size, bold, fill, value);
        width
    }

    #[allow(clippy::too_many_arguments)]
    fn text_fit(
        &mut self,
        metrics: &Metrics,
        x: f64,
        top: f64,
        size: f64,
        bold: bool,
        fill: &str,
        value: &str,
        max_width: f64,
    ) -> f64 {
        let fitted = fit_text(metrics, value, size, bold, max_width);
        self.text(metrics, x, top, size, bold, fill, &fitted)
    }
}

fn draw_header(svg: &mut Svg, metrics: &Metrics, title: &str, subtitle: &str) {
    svg.rect(0.0, 0.0, PAGE_W, 152.0, 0.0, BAND, None, 0.0);
    svg.text_fit(metrics, 48.0, 30.0, 48.0, true, "#FFFFFF", title, 1180.0);
    svg.text_fit(
        metrics,
        50.0,
        96.0,
        23.0,
        false,
        BAND_SUBTITLE,
        subtitle,
        1380.0,
    );
    svg.text_right(metrics, 1452.0, 42.0, 28.0, true, BRAND, "LaserNest");
}

fn draw_footer(svg: &mut Svg, metrics: &Metrics, left: &str, right: &str) {
    svg.line(48.0, 2018.0, 1452.0, 2018.0, GRID, 1.0, None);
    let right_width = svg.text_right(metrics, 1452.0, 2030.0, 18.0, false, MUTED, right);
    let left_max = (1452.0 - right_width - 24.0 - 48.0).max(40.0);
    svg.text_fit(metrics, 48.0, 2030.0, 18.0, false, MUTED, left, left_max);
}

fn draw_card(svg: &mut Svg, x: f64, y: f64, width: f64, height: f64, fill: &str) {
    svg.rect(x, y, width, height, 16.0, fill, Some(GRID), 2.0);
}

fn engine_label(engine: &str) -> String {
    if let Some(base) = engine.strip_suffix(" + manual touch-up") {
        return format!("{} + manual touch-up", engine_label(base));
    }
    match engine {
        "deepnest" => "True-shape (Deepnest)".to_owned(),
        "envelope" => "Envelope".to_owned(),
        "envelope+holes" => "Envelope + hole nesting".to_owned(),
        "true-shape (NFP)" => "True-shape (u-nesting NFP)".to_owned(),
        "true-shape (BLF)" => "True-shape (u-nesting BLF)".to_owned(),
        "true-shape" => "True-shape (u-nesting)".to_owned(),
        "true-shape (NestBolt)" => "True-shape (NestBolt)".to_owned(),
        "true-shape (staircase comb)" => "True-shape (staircase comb)".to_owned(),
        other => other.to_owned(),
    }
}

fn engine_note(engine: &str) -> String {
    if engine.ends_with(" + manual touch-up") {
        return "Manually adjusted in the LaserNest sheet editor and re-validated exactly."
            .to_owned();
    }
    let lower = engine.to_ascii_lowercase();
    if lower.contains("staircase") {
        "Nested by the staircase comb search for L profiles; independently validated.".to_owned()
    } else if lower.contains("nestbolt") {
        "Nested by the general NestBolt fixed-sheet true-shape search; independently validated."
            .to_owned()
    } else if lower.contains("deepnest") || lower.contains("true-shape") {
        "Nested by true-shape no-fit-polygon placement (u-nesting).".to_owned()
    } else if lower == "envelope+holes" {
        "Envelope packing with parts nested inside large cutouts.".to_owned()
    } else if lower == "envelope" {
        "Fast envelope packing. No true-shape pass was used for this group.".to_owned()
    } else {
        format!("Method: {}.", engine_label(engine))
    }
}

// ---------------------------------------------------------------------------------------------
// Summary page
// ---------------------------------------------------------------------------------------------

struct WarningLayout {
    body: Vec<String>,
    files: Vec<String>,
    height: f64,
}

fn summary_warning(result: &LayoutResult, metrics: &Metrics) -> Option<WarningLayout> {
    let names = &result.metrics.nested_island_files;
    if names.is_empty() {
        return None;
    }
    let inner_width = PAGE_W - 96.0 - 48.0;
    let body_texts = [
        "Some DXFs contain contours inside a cutout (for example concentric circles). Those inner contours are cut as loose islands or rings and are treated as scrap; they are not counted as requested parts. Their host cutouts were kept free of other parts.",
        "Check with the designer or supplier that both the outer and inner contours should be cut.",
    ];
    let mut body: Vec<String> = Vec::new();
    for text in body_texts {
        body.extend(wrap_text(metrics, text, 18.0, false, inner_width, 3));
    }
    const MAX_FILES: usize = 6;
    let mut files: Vec<String> = names
        .iter()
        .take(MAX_FILES)
        .map(|name| {
            format!(
                "- {}",
                fit_text(metrics, name, 17.0, false, inner_width - 24.0)
            )
        })
        .collect();
    if names.len() > MAX_FILES {
        files.push(format!(
            "- … and {} more file(s) — see the run report",
            names.len() - MAX_FILES
        ));
    }
    let height =
        16.0 + 28.0 + 6.0 + body.len() as f64 * 21.0 + 8.0 + files.len() as f64 * 21.0 + 14.0;
    Some(WarningLayout {
        body,
        files,
        height,
    })
}

fn draw_metric_row(
    svg: &mut Svg,
    metrics: &Metrics,
    top: f64,
    cards: &[(&str, String, String)],
    value_size: f64,
    value_top: f64,
) {
    const X0: f64 = 48.0;
    const CARD_W: f64 = 339.0;
    const GAP: f64 = 18.0;
    const CARD_H: f64 = 150.0;
    for (index, (label, value, note)) in cards.iter().enumerate() {
        let x = X0 + index as f64 * (CARD_W + GAP);
        draw_card(svg, x, top, CARD_W, CARD_H, CARD);
        svg.text_fit(
            metrics,
            x + 22.0,
            top + 18.0,
            17.0,
            true,
            MUTED,
            label,
            CARD_W - 44.0,
        );
        svg.text_fit(
            metrics,
            x + 22.0,
            top + value_top,
            value_size,
            true,
            INK,
            value,
            CARD_W - 44.0,
        );
        svg.text_fit(
            metrics,
            x + 22.0,
            top + 112.0,
            16.0,
            false,
            MUTED,
            note,
            CARD_W - 44.0,
        );
    }
}

/// One-line description of what the cut DXF contains, matching the chosen stock-outline mode.
fn dxf_outline_caption(mode: StockBorderMode, width: f64, height: f64) -> String {
    match mode {
        StockBorderMode::Cut => {
            format!("Cut DXF: parts + closed {width:.0} × {height:.0} mm stock outline on layer 0.")
        }
        StockBorderMode::Reference => format!(
            "Cut DXF: parts + closed {width:.0} × {height:.0} mm stock outline on layer STOCK."
        ),
        StockBorderMode::None => "Cut DXF: parts on layer 0; no stock outline.".to_owned(),
    }
}

fn build_summary_svg(
    result: &LayoutResult,
    source_name: &str,
    page_count: usize,
    metrics: &Metrics,
    stock_border: StockBorderMode,
) -> String {
    let mut svg = Svg::new();
    let cfg = &result.config;
    let mirrored_count = result
        .sheets
        .iter()
        .flat_map(|sheet| sheet.placements.iter())
        .filter(|placement| placement.mirrored)
        .count();

    let subtitle = format!(
        "Source: {source_name} · {} sheet(s) · {} piece(s) · {} group(s)",
        result.total_sheets(),
        thousands(result.total_pieces()),
        result.groups.len()
    );
    draw_header(&mut svg, metrics, "Nesting summary", &subtitle);

    // ---- primary metric cards --------------------------------------------------------------
    let cards_top = [
        (
            "SHEETS",
            result.total_sheets().to_string(),
            format!(
                "{} × {} mm stock",
                fmt_num(cfg.stock_width),
                fmt_num(cfg.stock_length)
            ),
        ),
        (
            "PIECES",
            thousands(result.total_pieces()),
            "all quantities accounted for".to_owned(),
        ),
        (
            "NET PART AREA",
            fmt_m2(result.net_area()),
            "material area excluding cutouts".to_owned(),
        ),
        (
            "UTILISATION",
            format!("{:.1}%", result.utilization() * 100.0),
            "net part area / full stock area".to_owned(),
        ),
    ];
    draw_metric_row(&mut svg, metrics, 180.0, &cards_top, 46.0, 46.0);

    let cards_second = [
        (
            "STOCK AREA",
            fmt_m2(result.stock_area()),
            format!("{} full sheet(s)", result.total_sheets()),
        ),
        (
            "SCRAP AREA",
            fmt_m2(result.scrap_area()),
            format!("{:.1}% of stock", 100.0 * (1.0 - result.utilization())),
        ),
        (
            "NESTED IN CUTOUTS",
            result.metrics.nested_parts.to_string(),
            "small parts placed inside large holes".to_owned(),
        ),
        (
            "MIN PART CLEARANCE",
            fmt_mm(result.metrics.min_clearance_mm),
            "measured against exact geometry".to_owned(),
        ),
    ];
    draw_metric_row(&mut svg, metrics, 348.0, &cards_second, 40.0, 48.0);

    // ---- settings strip --------------------------------------------------------------------
    let settings_top = 524.0;
    draw_card(&mut svg, 48.0, settings_top, PAGE_W - 96.0, 112.0, CARD);
    let settings = [
        format!(
            "Stock: {} × {} mm",
            fmt_num(cfg.stock_width),
            fmt_num(cfg.stock_length)
        ),
        format!("Edge clearance: {} mm", fmt_num(cfg.edge_clearance)),
        format!(
            "Part spacing: {} × material thickness",
            fmt_num(cfg.gap_multiplier)
        ),
        format!(
            "Rotations: {} angles ({}° steps)",
            cfg.rotations,
            fmt_num(360.0 / f64::from(cfg.rotations.max(1)))
        ),
        format!(
            "Hole nesting: {}  ·  Search effort: {}",
            if cfg.allow_hole_nesting { "on" } else { "off" },
            cfg.effort.label()
        ),
        format!(
            "Mirror flat patterns: {} ({} piece(s))",
            if cfg.allow_mirror { "allowed" } else { "off" },
            mirrored_count
        ),
    ];
    let settings_col_w = (PAGE_W - 96.0) / 2.0;
    for (index, line) in settings.iter().enumerate() {
        let x = 72.0 + (index % 2) as f64 * settings_col_w;
        let y = settings_top + 18.0 + (index / 2) as f64 * 30.0;
        svg.text_fit(metrics, x, y, 19.0, false, INK, line, settings_col_w - 24.0);
    }

    // ---- heights of the lower cards; the table is capped so the whole page fits ------------
    let warning = summary_warning(result, metrics);
    let legend_h = 124.0;

    let dxf_note = format!(
        "{} Use the preview pages (or the per-sheet PNG files) to inspect part numbers and positions.",
        dxf_outline_caption(stock_border, cfg.stock_width, cfg.stock_length)
    );
    let info_notes = [
        "Every material/thickness group is nested separately. Fewest sheets is optimised first; exact counts, edge clearance and part spacing are validated.".to_owned(),
        "General true-shape groups use the in-process NestBolt fixed-sheet engine; repeated L profiles also try the interlocked staircase comb; u-nesting is the fallback. Envelope groups use fast packing and fill large cutouts first with smaller parts (part-in-hole nesting).".to_owned(),
        "Quality flags only mark low-use sheets without a clean end offcut; clean end offcuts are listed in summary.txt and sheet_summary.csv.".to_owned(),
        dxf_note,
    ];
    let info_width = PAGE_W - 144.0;
    let mut info_lines: Vec<String> = Vec::new();
    for note in &info_notes {
        info_lines.extend(wrap_text(metrics, note, 18.0, false, info_width, 2));
    }
    let info_h = (52.0 + info_lines.len() as f64 * 24.0 + 14.0).max(120.0);
    let warn_extra = warning
        .as_ref()
        .map(|layout| layout.height + 14.0)
        .unwrap_or(0.0);
    let sections_after_table = 28.0 + info_h + warn_extra + 14.0 + legend_h;

    // ---- group table -----------------------------------------------------------------------
    const COLUMNS: [(&str, f64); 10] = [
        ("Material", 150.0),
        ("Thk", 62.0),
        ("Sheets", 78.0),
        ("Pieces", 78.0),
        ("Net", 118.0),
        ("Stock", 118.0),
        ("Scrap", 118.0),
        ("Util", 92.0),
        ("Method", 236.0),
        ("Notes", 340.0),
    ];
    const TABLE_LEFT: f64 = 50.0;
    const TABLE_RIGHT: f64 = 1450.0;
    const TABLE_TITLE_TOP: f64 = 664.0;
    const TABLE_HEADER_TOP: f64 = 712.0;
    const ROWS_TOP: f64 = 750.0;
    const ROW_H: f64 = 38.0;
    let table_bottom_limit = 1970.0 - sections_after_table;

    svg.text(
        metrics,
        TABLE_LEFT,
        TABLE_TITLE_TOP,
        30.0,
        true,
        INK,
        "Material / thickness groups",
    );
    svg.rect(
        TABLE_LEFT,
        TABLE_HEADER_TOP,
        TABLE_RIGHT - TABLE_LEFT,
        ROW_H,
        0.0,
        TABLE_HEAD,
        None,
        0.0,
    );
    let mut column_x: Vec<f64> = Vec::with_capacity(COLUMNS.len());
    let mut cursor = TABLE_LEFT;
    for (name, width) in COLUMNS {
        column_x.push(cursor);
        svg.text_fit(
            metrics,
            cursor + 10.0,
            TABLE_HEADER_TOP + 8.0,
            18.0,
            true,
            INK,
            name,
            width - 14.0,
        );
        cursor += width;
    }

    let capacity = (((table_bottom_limit - ROWS_TOP) / ROW_H).floor()).max(0.0) as usize;
    let group_count = result.groups.len();
    let mut table_y = ROWS_TOP;
    let (shown, truncated) = if group_count + 1 <= capacity {
        (group_count, false)
    } else {
        let total_reserved = usize::from(capacity >= 1);
        let trunc_reserved = usize::from(capacity.saturating_sub(total_reserved) >= 1);
        let max_groups = capacity.saturating_sub(total_reserved + trunc_reserved);
        (group_count.min(max_groups), true)
    };

    for (index, group) in result.groups.iter().take(shown).enumerate() {
        let row_y = table_y;
        if index % 2 == 0 {
            svg.rect(
                TABLE_LEFT,
                row_y,
                TABLE_RIGHT - TABLE_LEFT,
                ROW_H,
                0.0,
                TABLE_ALT,
                None,
                0.0,
            );
        }
        let net = group.net_area / 1_000_000.0;
        let stock = group.stock_area / 1_000_000.0;
        let scrap = (group.stock_area - group.net_area).max(0.0) / 1_000_000.0;
        let util = if group.stock_area > 0.0 {
            group.net_area / group.stock_area * 100.0
        } else {
            0.0
        };
        let notes = group.notes.replace('\n', " ").replace('\r', " ");
        let values = [
            group.material.clone(),
            fmt_num(group.thickness_mm),
            group.sheets.to_string(),
            group.pieces.to_string(),
            format!("{net:.2}"),
            format!("{stock:.2}"),
            format!("{scrap:.2}"),
            format!("{util:.1}%"),
            engine_label(&group.engine),
            notes,
        ];
        for (index, (name, width)) in COLUMNS.iter().enumerate() {
            let (size, max_width) = match *name {
                "Notes" => (16.0, width - 12.0),
                "Method" => (17.0, width - 12.0),
                _ => (18.0, width - 10.0),
            };
            svg.text_fit(
                metrics,
                column_x[index] + 10.0,
                row_y + 7.0,
                size,
                false,
                INK,
                &values[index],
                max_width,
            );
        }
        svg.line(
            TABLE_LEFT,
            row_y + ROW_H,
            TABLE_RIGHT,
            row_y + ROW_H,
            GRID,
            1.0,
            None,
        );
        table_y += ROW_H;
    }

    if truncated && table_y + ROW_H <= table_bottom_limit + 0.5 {
        svg.rect(
            TABLE_LEFT,
            table_y,
            TABLE_RIGHT - TABLE_LEFT,
            ROW_H,
            0.0,
            NOTE_CARD,
            None,
            0.0,
        );
        svg.text_fit(
            metrics,
            TABLE_LEFT + 10.0,
            table_y + 9.0,
            16.0,
            false,
            MUTED,
            &format!(
                "… {} more material/thickness group(s) not shown; see the run report for the full list.",
                group_count - shown
            ),
            TABLE_RIGHT - TABLE_LEFT - 20.0,
        );
        table_y += ROW_H;
    }

    if table_y + ROW_H <= table_bottom_limit + 0.5 {
        svg.rect(
            TABLE_LEFT,
            table_y,
            TABLE_RIGHT - TABLE_LEFT,
            ROW_H,
            0.0,
            TABLE_TOTAL,
            None,
            0.0,
        );
        let totals = [
            "Total".to_owned(),
            String::new(),
            result.total_sheets().to_string(),
            thousands(result.total_pieces()),
            format!("{:.2}", result.net_area() / 1_000_000.0),
            format!("{:.2}", result.stock_area() / 1_000_000.0),
            format!("{:.2}", result.scrap_area() / 1_000_000.0),
            format!("{:.1}%", result.utilization() * 100.0),
            String::new(),
            String::new(),
        ];
        for (index, (_, width)) in COLUMNS.iter().enumerate() {
            if totals[index].is_empty() {
                continue;
            }
            svg.text_fit(
                metrics,
                column_x[index] + 10.0,
                table_y + 8.0,
                18.0,
                true,
                INK,
                &totals[index],
                width - 14.0,
            );
        }
        table_y += ROW_H;
    }

    // Everything after the table is placed top-down, immediately below it (reference layout).
    let info_top = table_y + 28.0;
    let warning_top = warning.as_ref().map(|_| info_top + info_h + 14.0);
    let legend_top = match (&warning, warning_top) {
        (Some(layout), Some(top)) => top + layout.height + 14.0,
        _ => info_top + info_h + 14.0,
    };

    // ---- layout-method / inspection card ---------------------------------------------------
    draw_card(&mut svg, 48.0, info_top, PAGE_W - 96.0, info_h, CARD);
    svg.text(
        metrics,
        72.0,
        info_top + 18.0,
        23.0,
        true,
        INK,
        "Layout method & inspection",
    );
    let mut text_y = info_top + 52.0;
    for line in &info_lines {
        svg.text_fit(metrics, 72.0, text_y, 18.0, false, MUTED, line, info_width);
        text_y += 24.0;
    }

    // ---- nested-island warning -------------------------------------------------------------
    if let (Some(layout), Some(top)) = (&warning, warning_top) {
        svg.rect(
            48.0,
            top,
            PAGE_W - 96.0,
            layout.height,
            16.0,
            WARN_FILL,
            Some(WARN_STROKE),
            2.0,
        );
        svg.text_fit(
            metrics,
            72.0,
            top + 16.0,
            23.0,
            true,
            WARN_TITLE,
            "Attention — source files with nested cut islands",
            PAGE_W - 96.0 - 48.0,
        );
        let mut y = top + 48.0;
        for line in &layout.body {
            svg.text_fit(
                metrics,
                72.0,
                y,
                18.0,
                false,
                INK,
                line,
                PAGE_W - 96.0 - 48.0,
            );
            y += 21.0;
        }
        y += 8.0;
        for line in &layout.files {
            svg.text_fit(
                metrics,
                84.0,
                y,
                17.0,
                false,
                INK,
                line,
                PAGE_W - 96.0 - 72.0,
            );
            y += 21.0;
        }
    }

    // ---- legend ----------------------------------------------------------------------------
    draw_card(&mut svg, 48.0, legend_top, PAGE_W - 96.0, legend_h, CARD);
    svg.text(metrics, 72.0, legend_top + 14.0, 20.0, true, INK, "Legend");
    // Row 1: normal part / orange-outlined part nested in a cutout.
    svg.rect(
        72.0,
        legend_top + 46.0,
        28.0,
        20.0,
        4.0,
        PART_COLORS[0],
        Some(CUT_STROKE),
        2.0,
    );
    svg.text_fit(
        metrics,
        112.0,
        legend_top + 47.0,
        16.0,
        false,
        INK,
        "Part — light fill (colour per item), dark outline = exact cut contour",
        600.0,
    );
    svg.rect(
        740.0,
        legend_top + 46.0,
        28.0,
        20.0,
        0.0,
        "#FFFFFF",
        Some(ORANGE),
        4.0,
    );
    svg.text_fit(
        metrics,
        780.0,
        legend_top + 47.0,
        16.0,
        false,
        INK,
        "Part nested in a cutout (inside_hole) — orange outline",
        648.0,
    );
    // Row 2: dashed edge-clearance boundary / stock.
    svg.line(
        72.0,
        legend_top + 86.0,
        100.0,
        legend_top + 86.0,
        DASH,
        2.0,
        Some("5 5"),
    );
    svg.text_fit(
        metrics,
        112.0,
        legend_top + 77.0,
        16.0,
        false,
        INK,
        "Required edge-clearance boundary (dashed)",
        600.0,
    );
    svg.rect(
        740.0,
        legend_top + 76.0,
        28.0,
        20.0,
        0.0,
        "#FFFFFF",
        Some(INK),
        2.0,
    );
    svg.text_fit(
        metrics,
        780.0,
        legend_top + 77.0,
        16.0,
        false,
        INK,
        "Stock sheet and cutout scrap (white)",
        648.0,
    );
    svg.text_fit(
        metrics,
        72.0,
        legend_top + 104.0,
        15.0,
        false,
        MUTED,
        "Numbers on the sheet pages are part numbers from the parts table; preview only, not for measurement.",
        1356.0,
    );

    let footer_left = format!(
        "LaserNest {} · source: {source_name} · preview only, not for measurement",
        env!("CARGO_PKG_VERSION")
    );
    draw_footer(
        &mut svg,
        metrics,
        &footer_left,
        &format!("Page 1 / {page_count}"),
    );
    svg.finish()
}

// ---------------------------------------------------------------------------------------------
// Sheet page
// ---------------------------------------------------------------------------------------------

/// Builds the inspection page for one stock sheet. All geometry is in stock-sheet millimetres
/// (`SheetPlacement::polygon`); SVG y is flipped so the sheet's lower-left is the drawing origin.
fn build_sheet_svg(
    result: &LayoutResult,
    sheet: &SheetPlan,
    source_name: &str,
    page_no: usize,
    page_count: usize,
    metrics: &Metrics,
    stock_border: StockBorderMode,
) -> String {
    let mut svg = Svg::new();
    let cfg = &result.config;

    let group_title = format!("{} mm {}", fmt_num(sheet.thickness_mm), sheet.material);
    let title = format!(
        "{group_title}   ·   Sheet {:02} / {:02}",
        sheet.sheet_index, sheet.sheet_count
    );
    let subtitle = format!(
        "Stock {}×{} mm · edge {} mm · gap {} mm ({}×) · {} pcs · net util {:.1}% · {}",
        fmt_num(sheet.width),
        fmt_num(sheet.height),
        fmt_num(sheet.edge_clearance),
        fmt_num(sheet.gap_mm),
        fmt_num(cfg.gap_multiplier),
        sheet.placements.len(),
        sheet.utilization() * 100.0,
        engine_label(&sheet.engine),
    );
    draw_header(&mut svg, metrics, &title, &subtitle);

    // ---- stock drawing area -----------------------------------------------------------------
    // Fit 1500 x 3000 mm into the reference's 900 x 1800 px panel (scale 0.6); other stock sizes
    // are scaled to fit the same panel so the right-hand column never overlaps.
    const PANEL_X: f64 = 48.0;
    const PANEL_Y: f64 = 178.0;
    const PANEL_W: f64 = 900.0;
    const PANEL_H: f64 = 1800.0;
    let stock_w = sheet.width.max(f64::EPSILON);
    let stock_h = sheet.height.max(f64::EPSILON);
    let scale = (PANEL_W / stock_w).min(PANEL_H / stock_h);
    let draw_w = stock_w * scale;
    let draw_h = stock_h * scale;
    let dx0 = PANEL_X;
    let dy0 = PANEL_Y;

    let to_px = |x_mm: f64, y_mm: f64| -> (f64, f64) {
        (dx0 + x_mm * scale, dy0 + (stock_h - y_mm) * scale)
    };

    // White stock sheet with a dark border.
    svg.rect(dx0, dy0, draw_w, draw_h, 0.0, "#FFFFFF", Some(INK), 3.0);
    // Usable area (inside the edge clearance), then its dashed boundary.
    let inset = (sheet.edge_clearance * scale).max(0.0);
    let usable_w = (draw_w - 2.0 * inset).max(0.0);
    let usable_h = (draw_h - 2.0 * inset).max(0.0);
    if usable_w > 0.0 && usable_h > 0.0 {
        svg.rect(
            dx0 + inset,
            dy0 + inset,
            usable_w,
            usable_h,
            0.0,
            USABLE,
            None,
            0.0,
        );
        // Dashed boundary of the required edge-clearance inset (stroke only).
        svg.dashed_rect(
            dx0 + inset,
            dy0 + inset,
            usable_w,
            usable_h,
            0.0,
            DASH,
            2.0,
            "8 8",
        );
    }
    svg.text_fit(
        metrics,
        dx0 + 6.0,
        dy0 + 8.0,
        16.0,
        false,
        STOCK_EDGE_LABEL,
        &format!(
            "usable area (inside {} mm edge clearance)",
            fmt_num(sheet.edge_clearance)
        ),
        (draw_w - 12.0).max(40.0),
    );

    // Colour per source spec, in ascending spec-index order (same as the reference).
    let mut ordered_specs: Vec<usize> = sheet
        .placements
        .iter()
        .map(|placement| placement.spec_index)
        .collect();
    ordered_specs.sort_unstable();
    ordered_specs.dedup();
    let mut spec_colors: BTreeMap<usize, &'static str> = BTreeMap::new();
    for (index, spec_index) in ordered_specs.iter().enumerate() {
        spec_colors.insert(*spec_index, PART_COLORS[index % PART_COLORS.len()]);
    }
    let color_for = |spec_index: usize| -> &'static str {
        spec_colors
            .get(&spec_index)
            .copied()
            .unwrap_or(PART_COLORS[0])
    };

    // Larger parts first so parts nested inside a host's cutout are drawn on top of the white
    // cutout fill (stable sort keeps the input order for equal areas).
    let mut ordered: Vec<&SheetPlacement> = sheet.placements.iter().collect();
    ordered.sort_by(|a, b| {
        b.polygon
            .unsigned_area()
            .partial_cmp(&a.polygon.unsigned_area())
            .unwrap_or(Ordering::Equal)
    });

    for placement in &ordered {
        let fill = color_for(placement.spec_index);
        draw_placement(&mut svg, placement, &to_px, fill);
        if placement.inside_hole {
            draw_placement_outline(&mut svg, placement, &to_px, ORANGE, 4.0, 2.0);
        }
    }

    // Part-number badges (after all polygons, so badges are never hidden by a neighbour).
    for placement in &sheet.placements {
        draw_badge(
            &mut svg, metrics, placement, &to_px, dx0, dy0, draw_w, draw_h,
        );
    }

    // ---- right-hand information panel ------------------------------------------------------
    const PANEL_LEFT: f64 = 978.0;
    const PANEL_RIGHT: f64 = 1452.0;
    const PANEL_WIDTH: f64 = PANEL_RIGHT - PANEL_LEFT;
    let panel_y = 178.0;
    draw_card(&mut svg, PANEL_LEFT, panel_y, PANEL_WIDTH, 170.0, CARD);
    let nested_on_sheet = sheet
        .placements
        .iter()
        .filter(|placement| placement.inside_hole)
        .count();
    let mirrored_on_sheet = sheet
        .placements
        .iter()
        .filter(|placement| placement.mirrored)
        .count();
    let inner_max = PANEL_WIDTH - 40.0;
    let text_max = (PANEL_RIGHT - 20.0) - 48.0 - 12.0 - (PANEL_LEFT + 118.0);
    svg.text_fit(
        metrics,
        PANEL_LEFT + 20.0,
        panel_y + 14.0,
        26.0,
        true,
        INK,
        &format!("Sheet utilisation {:.1}%", sheet.utilization() * 100.0),
        inner_max,
    );
    let parts_area = sheet.parts_area();
    let scrap_area = (sheet.sheet_area() - parts_area).max(0.0);
    svg.text_fit(
        metrics,
        PANEL_LEFT + 20.0,
        panel_y + 54.0,
        19.0,
        false,
        MUTED,
        &format!(
            "{} net  ·  {} scrap",
            fmt_m2(parts_area),
            fmt_m2(scrap_area)
        ),
        inner_max,
    );
    svg.text_fit(
        metrics,
        PANEL_LEFT + 20.0,
        panel_y + 84.0,
        18.0,
        false,
        INK,
        &format!("Method: {}", engine_label(&sheet.engine)),
        inner_max,
    );
    let pieces_text = if nested_on_sheet > 0 {
        format!(
            "{} pieces on this sheet  ·  {} nested in cutouts",
            sheet.placements.len(),
            nested_on_sheet
        )
    } else {
        format!("{} pieces on this sheet", sheet.placements.len())
    };
    svg.text_fit(
        metrics,
        PANEL_LEFT + 20.0,
        panel_y + 112.0,
        18.0,
        false,
        if nested_on_sheet > 0 { ORANGE } else { MUTED },
        &pieces_text,
        inner_max,
    );
    svg.text_fit(
        metrics,
        PANEL_LEFT + 20.0,
        panel_y + 138.0,
        15.0,
        false,
        MUTED,
        &format!("DXF: {}", sheet.filename()),
        inner_max,
    );

    // ---- parts list ------------------------------------------------------------------------
    let mut list_y = 366.0;
    svg.text(
        metrics,
        PANEL_LEFT,
        list_y,
        25.0,
        true,
        INK,
        "Parts on this sheet",
    );
    list_y += 40.0;
    let header_y = list_y;
    svg.text_fit(
        metrics,
        PANEL_LEFT + 30.0,
        header_y,
        17.0,
        true,
        MUTED,
        "#",
        84.0,
    );
    svg.text_fit(
        metrics,
        PANEL_LEFT + 118.0,
        header_y,
        17.0,
        true,
        MUTED,
        "Item / description",
        text_max,
    );
    svg.text_right(
        metrics,
        PANEL_RIGHT - 20.0,
        header_y,
        17.0,
        true,
        MUTED,
        "Qty",
    );
    list_y += 30.0;
    svg.line(PANEL_LEFT, list_y, PANEL_RIGHT, list_y, GRID, 1.0, None);
    list_y += 10.0;

    const ROW_LIMIT: f64 = 1830.0;
    let mut overflowed = false;
    for &spec_index in &ordered_specs {
        let items: Vec<&SheetPlacement> = sheet
            .placements
            .iter()
            .filter(|placement| placement.spec_index == spec_index)
            .collect();
        if items.is_empty() {
            continue;
        }
        if list_y + 54.0 > ROW_LIMIT {
            overflowed = true;
            break;
        }
        let swatch = color_for(spec_index);
        svg.rect(
            PANEL_LEFT + 2.0,
            list_y + 4.0,
            22.0,
            22.0,
            4.0,
            swatch,
            Some(BADGE_STROKE),
            1.0,
        );
        let part_numbers: Vec<usize> = items.iter().map(|item| item.part_no).collect();
        svg.text_fit(
            metrics,
            PANEL_LEFT + 30.0,
            list_y + 1.0,
            16.0,
            true,
            INK,
            &format_ranges(&part_numbers),
            84.0,
        );
        let (item_text, description) = match result.specs.get(spec_index) {
            Some(spec) => (spec.item.clone(), spec.description.clone()),
            None => ("?".to_owned(), "part metadata unavailable".to_owned()),
        };
        svg.text_fit(
            metrics,
            PANEL_LEFT + 118.0,
            list_y + 1.0,
            17.0,
            true,
            INK,
            &item_text,
            text_max,
        );
        let description_lines = wrap_text(metrics, &description, 16.0, false, text_max, 2);
        let description_lines = if description_lines.is_empty() {
            vec![String::new()]
        } else {
            description_lines
        };
        for (line_index, line) in description_lines.iter().enumerate() {
            svg.text_fit(
                metrics,
                PANEL_LEFT + 118.0,
                list_y + 23.0 + line_index as f64 * 20.0,
                16.0,
                false,
                MUTED,
                line,
                text_max,
            );
        }
        svg.text_right(
            metrics,
            PANEL_RIGHT - 20.0,
            list_y + 1.0,
            17.0,
            false,
            INK,
            &format!("×{}", items.len()),
        );
        let row_h = 28.0 + 20.0 * description_lines.len() as f64;
        svg.line(
            PANEL_LEFT,
            list_y + row_h + 4.0,
            PANEL_RIGHT,
            list_y + row_h + 4.0,
            ROW_LINE,
            1.0,
            None,
        );
        list_y += row_h + 12.0;
    }
    if overflowed {
        svg.text_fit(
            metrics,
            PANEL_LEFT + 4.0,
            list_y,
            16.0,
            false,
            MUTED,
            "… more parts on this sheet than fit in this list.",
            PANEL_WIDTH - 8.0,
        );
    }

    // ---- notes card under the list ---------------------------------------------------------
    let note_y = (list_y + 12.0).max(1845.0);
    if note_y < 1970.0 {
        draw_card(
            &mut svg,
            PANEL_LEFT,
            note_y,
            PANEL_WIDTH,
            1970.0 - note_y,
            NOTE_CARD,
        );
        let mut notes: Vec<(String, &str)> = vec![(engine_note(&sheet.engine), MUTED)];
        if nested_on_sheet > 0 {
            notes.push((
                format!(
                    "Orange outline = {nested_on_sheet} part(s) nested inside cutouts; numbers refer to the table above."
                ),
                INK,
            ));
        }
        if mirrored_on_sheet > 0 {
            notes.push((
                format!("{mirrored_on_sheet} mirrored flat part(s); 'M' badge suffix marks them."),
                INK,
            ));
        }
        notes.push((
            dxf_outline_caption(stock_border, cfg.stock_width, cfg.stock_length),
            MUTED,
        ));
        let mut y = note_y + 12.0;
        let note_width = PANEL_WIDTH - 28.0;
        'notes: for (text, color) in notes {
            for line in wrap_text(metrics, &text, 16.0, false, note_width, 2) {
                if y > 1960.0 {
                    break 'notes;
                }
                svg.text_fit(
                    metrics,
                    PANEL_LEFT + 14.0,
                    y,
                    16.0,
                    false,
                    color,
                    &line,
                    note_width,
                );
                y += 21.0;
            }
        }
    }

    let footer_left = format!(
        "LaserNest {} · source: {source_name} · edge clearance {} mm · gap {} mm ({}× thickness) · preview only, not for measurement",
        env!("CARGO_PKG_VERSION"),
        fmt_num(sheet.edge_clearance),
        fmt_num(sheet.gap_mm),
        fmt_num(cfg.gap_multiplier),
    );
    draw_footer(
        &mut svg,
        metrics,
        &footer_left,
        &format!("Page {page_no} / {page_count}"),
    );
    svg.finish()
}

/// Converts a placement's polygon rings to pixel points.
fn ring_to_px(ring: &LineString<f64>, to_px: &impl Fn(f64, f64) -> (f64, f64)) -> Vec<(f64, f64)> {
    ring.coords().map(|coord| to_px(coord.x, coord.y)).collect()
}

/// Filled polygon with white cutout fills, a dark outline and a lighter outline for holes.
fn draw_placement(
    svg: &mut Svg,
    placement: &SheetPlacement,
    to_px: &impl Fn(f64, f64) -> (f64, f64),
    fill: &str,
) {
    let exterior = ring_to_px(placement.polygon.exterior(), to_px);
    svg.polygon(&exterior, Some(fill), None, 0.0);
    for interior in placement.polygon.interiors() {
        let hole = ring_to_px(interior, to_px);
        // White covers the host fill wherever the cutout is (a nested part drawn later remains
        // visible because it is smaller and therefore appears after the host).
        svg.polygon(&hole, Some("#FFFFFF"), None, 0.0);
    }
    svg.polygon(&exterior, None, Some(CUT_STROKE), 2.0);
    for interior in placement.polygon.interiors() {
        let hole = ring_to_px(interior, to_px);
        svg.polygon(&hole, None, Some(HOLE_STROKE), 1.0);
    }
}

/// Re-strokes a part in orange (outer boundary and cutouts), on top of the dark outline.
fn draw_placement_outline(
    svg: &mut Svg,
    placement: &SheetPlacement,
    to_px: &impl Fn(f64, f64) -> (f64, f64),
    color: &str,
    outer_width: f64,
    hole_width: f64,
) {
    let exterior = ring_to_px(placement.polygon.exterior(), to_px);
    svg.polygon(&exterior, None, Some(color), outer_width);
    for interior in placement.polygon.interiors() {
        let hole = ring_to_px(interior, to_px);
        svg.polygon(&hole, None, Some(color), hole_width);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_badge(
    svg: &mut Svg,
    metrics: &Metrics,
    placement: &SheetPlacement,
    to_px: &impl Fn(f64, f64) -> (f64, f64),
    dx0: f64,
    dy0: f64,
    draw_w: f64,
    draw_h: f64,
) {
    // A point guaranteed (by the interior-point algorithm) to lie inside the material; fall back
    // to the bbox centre if the geometry is degenerate.
    let point = placement
        .polygon
        .interior_point()
        .map(|point| (point.x(), point.y()))
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .unwrap_or_else(|| {
            let [x0, y0, x1, y1] = placement.bbox;
            ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
        });
    let (mut px, mut py) = to_px(point.0, point.1);
    if !px.is_finite() || !py.is_finite() {
        px = dx0 + draw_w / 2.0;
        py = dy0 + draw_h / 2.0;
    }

    let label = if placement.mirrored {
        format!("{}M", placement.part_no)
    } else {
        placement.part_no.to_string()
    };
    let text_width = metrics.width(&label, 14.0, true);
    let badge_w = text_width + 12.0;
    let badge_h = 21.0;
    let min_x = dx0 + 3.0;
    let max_x = (dx0 + draw_w - badge_w - 3.0).max(min_x);
    let min_y = dy0 + 3.0;
    let max_y = (dy0 + draw_h - badge_h - 3.0).max(min_y);
    let bx = (px - badge_w / 2.0).clamp(min_x, max_x);
    let by = (py - badge_h / 2.0).clamp(min_y, max_y);

    svg.rect(
        bx,
        by,
        badge_w,
        badge_h,
        6.0,
        "#FFFFFF",
        Some(BADGE_STROKE),
        1.0,
    );
    svg.text(metrics, bx + 6.0, by + 1.0, 14.0, true, INK, &label);
}

// ---------------------------------------------------------------------------------------------
// Vector PDF (SVG pages converted to PDF vector content and embedded fonts)
// ---------------------------------------------------------------------------------------------

/// Converts each SVG page to vector PDF content and assembles one multi-page PDF.
///
/// `svg2pdf` keeps paths and text as PDF vector operators and embeds subsets of the bundled Fira
/// Sans fonts, so the report text is real text (searchable/selectable) rather than a raster image.
fn write_vector_pdf(pages: &[String], path: &Path) -> Result<(), LaserNestError> {
    let mut options = svg2pdf::usvg::Options::default();
    options
        .fontdb_mut()
        .load_font_data(FIRA_SANS_REGULAR.to_vec());
    options.fontdb_mut().load_font_data(FIRA_SANS_BOLD.to_vec());
    options.font_family = FONT_FAMILY.to_owned();

    let mut alloc = Ref::new(1);
    let catalog_id = alloc.bump();
    let page_tree_id = alloc.bump();
    let info_id = alloc.bump();

    let mut converted = Vec::with_capacity(pages.len());
    for (index, svg) in pages.iter().enumerate() {
        let tree = svg2pdf::usvg::Tree::from_str(svg, &options).map_err(|error| {
            LaserNestError::output(format!(
                "Vector PDF page {}: cannot parse generated SVG: {error}",
                index + 1
            ))
        })?;
        let (chunk, svg_id) = svg2pdf::to_chunk(&tree, svg2pdf::ConversionOptions::default())
            .map_err(|error| {
                LaserNestError::output(format!(
                    "Vector PDF page {}: cannot convert SVG: {error}",
                    index + 1
                ))
            })?;
        let mut map = HashMap::new();
        let chunk = chunk.renumber(|old| *map.entry(old).or_insert_with(|| alloc.bump()));
        let svg_ref = map.get(&svg_id).copied().ok_or_else(|| {
            LaserNestError::output(format!(
                "Vector PDF page {}: converted SVG XObject was not allocated.",
                index + 1
            ))
        })?;
        converted.push((chunk, svg_ref));
    }

    let page_ids: Vec<Ref> = (0..pages.len()).map(|_| alloc.bump()).collect();
    let content_ids: Vec<Ref> = (0..pages.len()).map(|_| alloc.bump()).collect();
    let mut pdf = Pdf::new();
    pdf.catalog(catalog_id).pages(page_tree_id);
    pdf.pages(page_tree_id)
        .kids(page_ids.iter().copied())
        .count(pages.len() as i32);

    for (index, (chunk, svg_ref)) in converted.iter().enumerate() {
        let svg_name = Name(b"S1");
        {
            let mut page = pdf.page(page_ids[index]);
            page.media_box(Rect::new(0.0, 0.0, PDF_WIDTH_PT, PDF_HEIGHT_PT));
            page.parent(page_tree_id);
            page.contents(content_ids[index]);
            let mut resources = page.resources();
            resources.x_objects().pair(svg_name, *svg_ref);
            resources.finish();
            page.finish();
        }
        let mut content = Content::new();
        content.save_state();
        // `svg2pdf::to_chunk` returns a 1 x 1 pt form XObject (its own matrix scales the
        // 1500 x 2100 SVG page onto that unit square).  Scale the unit XObject up to the
        // full 720 x 1008 pt PDF page; scaling by PDF/PNG instead would draw it at 0.48 pt.
        content.transform([PDF_WIDTH_PT, 0.0, 0.0, PDF_HEIGHT_PT, 0.0, 0.0]);
        content.x_object(svg_name);
        content.restore_state();
        pdf.stream(content_ids[index], &content.finish());
        pdf.extend(chunk);
    }

    {
        let mut info = pdf.document_info(info_id);
        info.title(TextStr("LaserNest report"));
        info.creator(TextStr("LaserNest"));
        info.producer(TextStr(concat!("LaserNest ", env!("CARGO_PKG_VERSION"))));
    }
    fs::write(path, pdf.finish()).map_err(|e| output_error("write", path, e))?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Unit tests for pure helpers (file-level integration tests live in `tests/render.rs`).
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_format_like_the_reference() {
        assert_eq!(fmt_num(1.0), "1");
        assert_eq!(fmt_num(2.5), "2.5");
        assert_eq!(fmt_num(0.0), "0");
        assert_eq!(fmt_num(-0.0), "0");
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(1234567), "1,234,567");
        assert_eq!(fmt_m2(2_500_000.0), "2.50 m²");
        assert_eq!(fmt_mm(None), "—");
        assert_eq!(fmt_mm(Some(10.0)), "10 mm");
        assert_eq!(fmt_mm(Some(3.25)), "3.25 mm");
    }

    #[test]
    fn part_number_ranges() {
        assert_eq!(format_ranges(&[]), "");
        assert_eq!(format_ranges(&[3]), "3");
        assert_eq!(format_ranges(&[1, 2, 3, 7]), "1-3, 7");
        assert_eq!(format_ranges(&[9, 4, 5, 6, 7]), "4-7, 9");
        assert_eq!(format_ranges(&[1, 3, 5]), "1, 3, 5");
    }

    #[test]
    fn xml_escaping() {
        assert_eq!(escape_xml("a & b < c > d"), "a &amp; b &lt; c &gt; d");
        assert_eq!(escape_xml("\"x\" 'y'"), "&quot;x&quot; &apos;y&apos;");
    }

    #[test]
    fn engine_labels_cover_python_and_rust_names() {
        assert_eq!(engine_label("envelope"), "Envelope");
        assert_eq!(engine_label("envelope+holes"), "Envelope + hole nesting");
        assert_eq!(
            engine_label("true-shape (NFP)"),
            "True-shape (u-nesting NFP)"
        );
        assert_eq!(engine_label("deepnest"), "True-shape (Deepnest)");
        assert_eq!(
            engine_label("true-shape (NestBolt)"),
            "True-shape (NestBolt)"
        );
        assert_eq!(
            engine_label("true-shape (staircase comb)"),
            "True-shape (staircase comb)"
        );
        assert_eq!(engine_label("custom"), "custom");
        assert!(engine_note("true-shape (NFP)").contains("u-nesting"));
        assert!(engine_note("true-shape (NestBolt)").contains("NestBolt"));
        assert!(engine_note("true-shape (staircase comb)").contains("staircase comb"));
        assert!(engine_note("envelope+holes").contains("cutouts"));
        assert!(engine_note("envelope").contains("Fast envelope"));
    }

    #[test]
    fn sheet_png_name_matches_dxf_stem() {
        let sheet = SheetPlan {
            material: "S235JR".to_owned(),
            thickness_mm: 2.0,
            sheet_index: 1,
            sheet_count: 3,
            width: 1500.0,
            height: 3000.0,
            edge_clearance: 10.0,
            gap_mm: 2.0,
            engine: "envelope".to_owned(),
            placements: Vec::new(),
        };
        assert_eq!(sheet.filename(), "LaserNest_2mm_S235JR_Sheet_01_of_03.dxf");
        assert_eq!(
            sheet_png_name(&sheet),
            "LaserNest_2mm_S235JR_Sheet_01_of_03.png"
        );
    }

    #[test]
    fn text_measurement_and_fitting_use_the_bundled_fonts() {
        let metrics = Metrics::new();
        assert!(metrics.width("Sheet 1", 18.0, false) > 0.0);
        assert!(
            metrics.width("Sheet 1", 18.0, true) >= metrics.width("Sheet 1", 18.0, false) - 1.0
        );
        let fitted = fit_text(
            &metrics,
            "a very long description that cannot possibly fit",
            16.0,
            false,
            60.0,
        );
        assert!(fitted.ends_with('…'), "got {fitted:?}");
        assert!(metrics.width(&fitted, 16.0, false) <= 60.0 + 0.01);
        let lines = wrap_text(
            &metrics,
            "one two three four five six seven eight nine ten",
            16.0,
            false,
            120.0,
            2,
        );
        assert_eq!(lines.len(), 2);
        assert!(lines
            .iter()
            .all(|line| metrics.width(line, 16.0, false) <= 120.0 + 0.01));
    }

    // ---- page-content regression tests (SVG is checked before rasterisation) ----------------

    fn rect_polygon(x0: f64, y0: f64, x1: f64, y1: f64) -> geo::Polygon<f64> {
        geo::Polygon::new(
            LineString::from(vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]),
            Vec::new(),
        )
    }

    fn sample_result() -> LayoutResult {
        use crate::model::{
            Effort, GroupSummary, LayoutConfig, LayoutMetrics, PartGeometry, PartSpec,
            SheetPlacement, SheetPlan,
        };

        let host_geometry = PartGeometry {
            material: geo::Polygon::new(
                LineString::from(vec![(0.0, 0.0), (600.0, 0.0), (600.0, 500.0), (0.0, 500.0)]),
                vec![LineString::from(vec![
                    (190.0, 140.0),
                    (410.0, 140.0),
                    (410.0, 360.0),
                    (190.0, 360.0),
                ])],
            ),
            silhouette: rect_polygon(0.0, 0.0, 600.0, 500.0),
            net_area: 251_600.0,
            width: 600.0,
            height: 500.0,
            primitives: Vec::new(),
            has_nested_islands: false,
        };
        let nested_geometry = PartGeometry {
            material: rect_polygon(0.0, 0.0, 140.0, 140.0),
            silhouette: rect_polygon(0.0, 0.0, 140.0, 140.0),
            net_area: 19_600.0,
            width: 140.0,
            height: 140.0,
            primitives: Vec::new(),
            has_nested_islands: false,
        };
        let specs = vec![
            PartSpec {
                source: PathBuf::from("10019_host.dxf"),
                item: "10019".to_owned(),
                description: "Sideplade".to_owned(),
                material: "S235JR".to_owned(),
                source_material: "S235JR".to_owned(),
                thickness_mm: 2.0,
                quantity: 1,
                geometry: host_geometry,
                source_sha256: "a".repeat(64),
                index: 0,
                orientation_correction_deg: 0.0,
            },
            PartSpec {
                source: PathBuf::from("10088_nested.dxf"),
                item: "10088".to_owned(),
                description: "Nested bracket".to_owned(),
                material: "S235JR".to_owned(),
                source_material: "S235JR".to_owned(),
                thickness_mm: 2.0,
                quantity: 1,
                geometry: nested_geometry,
                source_sha256: "b".repeat(64),
                index: 1,
                orientation_correction_deg: 0.0,
            },
        ];
        let sheet = SheetPlan {
            material: "S235JR".to_owned(),
            thickness_mm: 2.0,
            sheet_index: 1,
            sheet_count: 1,
            width: 1500.0,
            height: 3000.0,
            edge_clearance: 10.0,
            gap_mm: 2.0,
            engine: "true-shape (NFP)".to_owned(),
            placements: vec![
                SheetPlacement {
                    spec_index: 0,
                    copy_index: 1,
                    x: 150.0,
                    y: 150.0,
                    rotation_deg: 0.0,
                    mirrored: false,
                    polygon: geo::Polygon::new(
                        LineString::from(vec![
                            (150.0, 150.0),
                            (750.0, 150.0),
                            (750.0, 650.0),
                            (150.0, 650.0),
                        ]),
                        vec![LineString::from(vec![
                            (340.0, 290.0),
                            (560.0, 290.0),
                            (560.0, 510.0),
                            (340.0, 510.0),
                        ])],
                    ),
                    bbox: [150.0, 150.0, 750.0, 650.0],
                    inside_hole: false,
                    part_no: 1,
                },
                SheetPlacement {
                    spec_index: 1,
                    copy_index: 1,
                    x: 380.0,
                    y: 320.0,
                    rotation_deg: 0.0,
                    mirrored: false,
                    polygon: rect_polygon(380.0, 320.0, 520.0, 460.0),
                    bbox: [380.0, 320.0, 520.0, 460.0],
                    inside_hole: true,
                    part_no: 2,
                },
            ],
        };
        let parts_area = sheet.parts_area();
        let stock_area = sheet.sheet_area();
        let group = GroupSummary {
            material: "S235JR".to_owned(),
            thickness_mm: 2.0,
            pieces: 2,
            sheets: 1,
            net_area: parts_area,
            stock_area,
            engine: "true-shape (NFP)".to_owned(),
            elapsed_s: 0.5,
            nested_parts: 1,
            notes: "note".to_owned(),
        };

        LayoutResult {
            config: LayoutConfig {
                stock_width: 1500.0,
                stock_length: 3000.0,
                edge_clearance: 10.0,
                gap_multiplier: 1.0,
                allow_hole_nesting: true,
                allow_mirror: true,
                rotations: 4,
                effort: Effort::Balanced,
            },
            source_folder: PathBuf::from("input"),
            output_folder: PathBuf::from("out"),
            specs,
            sheets: vec![sheet],
            groups: vec![group],
            metrics: LayoutMetrics {
                min_clearance_mm: Some(4.0),
                min_edge_margin_mm: Some(0.5),
                nested_parts: 1,
                nested_island_files: vec!["20001_island.dxf".to_owned()],
            },
            elapsed_s: 0.5,
        }
    }

    #[test]
    fn sheet_svg_contains_required_layout_elements() {
        let metrics = Metrics::new();
        let result = sample_result();
        let svg = build_sheet_svg(
            &result,
            &result.sheets[0],
            "input",
            2,
            2,
            &metrics,
            StockBorderMode::Cut,
        );
        for needle in [
            "2 mm S235JR",
            "Sheet 01 / 01",
            "True-shape (u-nesting NFP)",
            "net util",
            "usable area (inside 10 mm edge clearance)",
            "stroke-dasharray=\"8 8\"",
            "stroke=\"#CD7018\"",
            "nested in cutouts",
            "edge clearance 10 mm",
            "gap 2 mm (1× thickness)",
            "Parts on this sheet",
            "Page 2 / 2",
            ">1</text>",
            ">2</text>",
        ] {
            assert!(svg.contains(needle), "sheet SVG is missing {needle:?}");
        }
        // The nested part must be drawn after its host (larger polygon first).
        let host_at = svg.find("fill=\"#B7D4EE\"").expect("host fill");
        let nested_at = svg.find("fill=\"#FADBB0\"").expect("nested fill");
        assert!(
            host_at < nested_at,
            "host should be drawn before the nested part"
        );
    }

    #[test]
    fn summary_svg_contains_warning_legend_and_required_sections() {
        let metrics = Metrics::new();
        let result = sample_result();
        let svg = build_summary_svg(&result, "input", 2, &metrics, StockBorderMode::Cut);
        for needle in [
            "Nesting summary",
            "Stock: 1500 × 3000 mm",
            "Edge clearance: 10 mm",
            "Part spacing: 1 × material thickness",
            "Hole nesting: on",
            "Search effort: Balanced",
            "Material / thickness groups",
            "Attention — source files with nested cut islands",
            "20001_island.dxf",
            "Legend",
            "Part nested in a cutout (inside_hole) — orange outline",
            "Required edge-clearance boundary (dashed)",
            "S235JR",
            "True-shape (u-nesting NFP)",
            "Layout method &amp; inspection",
            "Page 1 / 2",
        ] {
            assert!(svg.contains(needle), "summary SVG is missing {needle:?}");
        }
    }
}
