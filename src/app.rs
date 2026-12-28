//! LaserNest desktop GUI (iced 0.14).
//!
//! [`run`] starts the production desktop application. The GUI is a thin shell over
//! [`crate::pipeline::run_layout`]: the form is validated inline, then the layout run
//! (load → nest → DXF/report export → preview rendering) runs on a dedicated `std::thread`
//! while the UI stays responsive. Progress updates and the final [`RunOutcome`] travel back
//! over an unbounded `futures::channel::mpsc` channel and are turned into iced messages with
//! `Task::stream` (the pattern verified in `research/iced-probe/FINDINGS.md`).
//!
//! Layout:
//! * dark header band with the app name and a Ready / Running / Done status pill;
//! * a prominent amber banner for nested-cut-island warnings (when the run reports them);
//! * a scrollable left sidebar: source folder + Browse, nesting settings, Create layouts,
//!   inline validation errors, result totals and Open folder / Open preview PDF buttons;
//! * a large right-hand `Preview` panel: page image with Prev / Next and a page picker
//!   (Summary page first, then one page per sheet, using [`PreviewPageInfo`] metadata), or a
//!   scrollable `Text report` showing the pipeline's `summary_text`;
//! * a footer with the progress bar, the latest pipeline status message and elapsed time.
//!
//! Behaviour notes:
//! * While a run is in flight the form is disabled; a previous result (if any) stays visible
//!   and browsable until the new run finishes. A failed run keeps the previous result and shows
//!   the error inline.
//! * Editing the source folder clears the stale result (and preview); changing settings keeps it
//!   until the next run.
//! * Cards are flat (no drop shadows) — see the iced 0.14 tiny-skia shadow pitfall in the
//!   research findings.
//! * Fira Sans Regular/Bold are bundled (`assets/FiraSans-*.ttf`, OFL) and loaded at boot.
//!
//! # Automation / smoke hook
//!
//! Enabled **only** when the environment variable `LASERNEST_AUTORUN=1` is set (normal use is
//! completely unaffected):
//!
//! * `LASERNEST_AUTORUN_SOURCE` — source folder to prefill and run immediately;
//! * `LASERNEST_AUTORUN_PAGE` — optional page to show when the run finishes: `summary` (default,
//!   also page `1`), `first`, `last`, or a 1-based page number (`2` = first sheet page).
//! * `LASERNEST_AUTORUN_VIEW` — optional `page` (default) or `report` to show the text report
//!   panel (`summary_text`) instead of the page image.
//!
//! In autorun mode the app prints `[lasernest-autorun] starting/finished/failed ...` lines to
//! stderr so a smoke harness can wait for completion without polling the UI. Autorun never
//! closes the window; the harness (or the user) closes it.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Local;
use geo::LineString;
use iced::advanced::graphics::geometry::path::Builder as CanvasPathBuilder;
use iced::advanced::graphics::geometry::Frame as CanvasFrame;
use iced::advanced::text::{LineHeight, Shaping};
use iced::border::{self, Border};
use iced::futures::channel::mpsc;
use iced::mouse;
use iced::theme::Palette;
use iced::widget::canvas::{self, Event as CanvasEvent, Path as CanvasPath, Text as CanvasText};
use iced::widget::image::Handle as ImageHandle;
use iced::widget::text::Wrapping;
use iced::widget::{
    button, checkbox, column, container, pick_list, progress_bar, row, rule, scrollable, space,
    text, text_input,
};
use iced::window;
use iced::{
    Alignment, Background, Color, ContentFit, Element, Fill, Font, Length, Point, Rectangle,
    Shadow, Size, Subscription, Task, Theme,
};

use crate::editor::{EditorInfo, EditorSession, ReleaseOutcome};
use crate::model::{Effort, LayoutConfig, SheetPlacement, SheetPlan, StockBorderMode};
use crate::pipeline::{apply_manual_touchup, run_layout, ProgressUpdate, RunOptions, RunOutcome};
use crate::render::PreviewPageInfo;
use crate::touchup;

// ---------------------------------------------------------------------------------------------
// Colours (matched to the preview pages / reference renderer)
// ---------------------------------------------------------------------------------------------

const COLOR_INK: Color = Color::from_rgb8(0x1F, 0x29, 0x37);
const COLOR_MUTED: Color = Color::from_rgb8(0x5C, 0x6C, 0x7C);
const COLOR_BAND: Color = Color::from_rgb8(0x14, 0x32, 0x4A);
const COLOR_SUBTITLE: Color = Color::from_rgb8(0xCB, 0xD9, 0xE9);
const COLOR_GRID: Color = Color::from_rgb8(0xD3, 0xDB, 0xE3);
const COLOR_PREVIEW: Color = Color::from_rgb8(0xE9, 0xED, 0xF3);
const COLOR_WARN_BG: Color = Color::from_rgb8(0xFF, 0xF6, 0xEA);
const COLOR_WARN_BORDER: Color = Color::from_rgb8(0xE6, 0xC0, 0x8C);
const COLOR_WARN_TITLE: Color = Color::from_rgb8(0x8A, 0x4B, 0x0B);
const COLOR_STAT_BG: Color = Color::from_rgb8(0xF5, 0xF7, 0xFA);
const COLOR_STAT_BORDER: Color = Color::from_rgb8(0xE5, 0xE9, 0xF0);
const COLOR_SUCCESS: Color = Color::from_rgb8(0x16, 0xA3, 0x4A);
const COLOR_DANGER: Color = Color::from_rgb8(0xDC, 0x26, 0x26);

// Touch-up editor palette
const EDITOR_BG: Color = Color::from_rgb8(0xE4, 0xE9, 0xF0);
const EDITOR_PART_FILL: Color = Color::from_rgb8(0xCF, 0xDD, 0xEE);
const EDITOR_PART_EDGE: Color = Color::from_rgb8(0x4A, 0x6B, 0x91);
const EDITOR_SELECTED_FILL: Color = Color::from_rgb8(0xFF, 0xE7, 0xC2);
const EDITOR_SELECTED_EDGE: Color = Color::from_rgb8(0xC2, 0x6A, 0x08);
const EDITOR_INVALID_FILL: Color = Color::from_rgb8(0xFB, 0xD5, 0xD5);
const EDITOR_INVALID_EDGE: Color = Color::from_rgb8(0xB9, 0x1C, 0x1C);
const EDITOR_GUIDE: Color = Color::from_rgb8(0x1E, 0x66, 0xD6);
const EDITOR_NEAREST: Color = Color::from_rgb8(0x0B, 0x8A, 0x5E);
const EDITOR_OK_BG: Color = Color::from_rgb8(0xEC, 0xF8, 0xF1);
const EDITOR_OK_BORDER: Color = Color::from_rgb8(0xA7, 0xDF, 0xC0);
const EDITOR_OK_TEXT: Color = Color::from_rgb8(0x11, 0x6B, 0x43);

const STOCK_WIDTH_MM: f64 = 1500.0;
const STOCK_LENGTH_MM: f64 = 3000.0;
const DEFAULT_EDGE_CLEARANCE: &str = "10";
const DEFAULT_GAP_MULTIPLIER: &str = "1.0";

type EditorFrame = CanvasFrame<iced::Renderer>;

// ---------------------------------------------------------------------------------------------
// Public choices + validation (also used by `tests/app.rs`)
// ---------------------------------------------------------------------------------------------

/// Rotation choice for the rotations picker: 90° steps (4 angles) or 45° steps (8 angles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RotationChoice {
    /// 0°, 90°, 180°, 270° — 4 rotations (the default).
    #[default]
    Steps90,
    /// Every 45° — 8 rotations.
    Steps45,
}

impl RotationChoice {
    /// Options shown in the picker, in display order.
    pub const ALL: [Self; 2] = [Self::Steps90, Self::Steps45];

    /// Number of allowed rotation angles (`LayoutConfig::rotations`).
    pub fn angles(self) -> u32 {
        match self {
            Self::Steps90 => 4,
            Self::Steps45 => 8,
        }
    }
}

impl std::fmt::Display for RotationChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Steps90 => "90° steps (4 rotations)",
            Self::Steps45 => "45° steps (8 rotations)",
        })
    }
}

/// Search-effort choice for the effort picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EffortChoice {
    Quick,
    #[default]
    Balanced,
    Thorough,
}

impl EffortChoice {
    /// Options shown in the picker, in display order.
    pub const ALL: [Self; 3] = [Self::Quick, Self::Balanced, Self::Thorough];

    fn effort(self) -> Effort {
        match self {
            Self::Quick => Effort::Quick,
            Self::Balanced => Effort::Balanced,
            Self::Thorough => Effort::Thorough,
        }
    }
}

impl std::fmt::Display for EffortChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Quick => "Quick",
            Self::Balanced => "Balanced",
            Self::Thorough => "Thorough",
        })
    }
}

/// Stock-outline choice for exported DXFs (cut layer, reference layer or omitted).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StockBorderChoice {
    #[default]
    Cut,
    Reference,
    None,
}

impl StockBorderChoice {
    pub const ALL: [Self; 3] = [Self::Cut, Self::Reference, Self::None];

    pub fn mode(self) -> StockBorderMode {
        match self {
            Self::Cut => StockBorderMode::Cut,
            Self::Reference => StockBorderMode::Reference,
            Self::None => StockBorderMode::None,
        }
    }
}

impl std::fmt::Display for StockBorderChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.mode().label())
    }
}

/// Validates the GUI form and builds the nesting configuration.
///
/// Stock is fixed at 1500 × 3000 mm here. Returns a user-facing message on the first problem:
/// empty/missing source folder, no top-level `.dxf` files, non-numeric or negative edge
/// clearance (or one that leaves no usable stock), or a part-spacing multiplier outside
/// `0.5..=2.0`. The pipeline repeats these checks, but doing them here gives immediate inline
/// feedback without spawning a worker thread.
pub fn validate_form(
    source: &str,
    edge_clearance: &str,
    gap_multiplier: &str,
    nest_holes: bool,
    rotations: RotationChoice,
    effort: EffortChoice,
) -> Result<LayoutConfig, String> {
    let folder = source.trim();
    if folder.is_empty() {
        return Err("Choose a DXF source folder first.".to_owned());
    }
    let path = Path::new(folder);
    if !path.is_dir() {
        return Err(format!("Source folder not found: {folder}"));
    }
    let has_dxf = std::fs::read_dir(path)
        .map_err(|error| format!("Cannot read source folder: {error}"))?
        .filter_map(|entry| entry.ok())
        .any(|entry| {
            let path = entry.path();
            path.is_file()
                && path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .map(|extension| extension.eq_ignore_ascii_case("dxf"))
                    .unwrap_or(false)
        });
    if !has_dxf {
        return Err(format!(
            "No .dxf files found directly in {folder}. Export the PDMFABEXPORT DXFs into this folder."
        ));
    }

    let edge_clearance_mm: f64 = edge_clearance
        .trim()
        .parse()
        .map_err(|_| "Edge clearance must be a number in mm (for example 10).".to_owned())?;
    if !edge_clearance_mm.is_finite() || edge_clearance_mm < 0.0 {
        return Err("Edge clearance must be a finite, non-negative number in mm.".to_owned());
    }
    let limit = STOCK_WIDTH_MM.min(STOCK_LENGTH_MM) / 2.0;
    if edge_clearance_mm >= limit {
        return Err(format!(
            "Edge clearance must be less than {limit:.0} mm so usable stock remains on a 1500 × 3000 mm sheet."
        ));
    }

    let gap: f64 = gap_multiplier
        .trim()
        .parse()
        .map_err(|_| "Part spacing must be a number between 0.5 and 2.0.".to_owned())?;
    if !gap.is_finite() || !(0.5..=2.0).contains(&gap) {
        return Err(
            "Part spacing multiplier must be between 0.5 and 2.0 × material thickness.".to_owned(),
        );
    }

    Ok(LayoutConfig {
        stock_width: STOCK_WIDTH_MM,
        stock_length: STOCK_LENGTH_MM,
        edge_clearance: edge_clearance_mm,
        gap_multiplier: gap,
        allow_hole_nesting: nest_holes,
        allow_mirror: true,
        rotations: rotations.angles(),
        effort: effort.effort(),
    })
}

// ---------------------------------------------------------------------------------------------
// Messages and worker events
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct PageChoice {
    index: usize,
    label: String,
}

impl std::fmt::Display for PageChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewerMode {
    Page,
    Report,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PillKind {
    Ready,
    Running,
    Editing,
    Done,
    Failed,
}

/// Events sent from the layout worker thread. `Arc<RunOutcome>` keeps messages cheap to clone
/// (`Message` must be `Clone` for `text_input`/`pick_list`); the outcome is never cloned.
#[derive(Clone)]
enum JobEvent {
    Progress {
        job_id: u64,
        stage: String,
        message: String,
        completed: usize,
        total: usize,
        fraction: f32,
    },
    Finished {
        job_id: u64,
        outcome: Arc<RunOutcome>,
    },
    Failed {
        job_id: u64,
        message: String,
    },
    TouchupFinished {
        job_id: u64,
        sheet_index: usize,
        outcome: Arc<RunOutcome>,
    },
    TouchupFailed {
        job_id: u64,
        message: String,
    },
}

#[derive(Clone)]
enum Message {
    SourceChanged(String),
    BrowseFolder,
    SourcePicked(Option<PathBuf>),
    EdgeClearanceChanged(String),
    GapMultiplierChanged(String),
    NestHolesToggled(bool),
    MirrorToggled(bool),
    RotationsSelected(RotationChoice),
    EffortSelected(EffortChoice),
    StockBorderSelected(StockBorderChoice),
    Create,
    Job(JobEvent),
    Tick,
    PrevPage,
    NextPage,
    PageSelected(PageChoice),
    ViewMode(ViewerMode),
    OpenFolder,
    OpenPdf,
    OpenDxfFolder,
    ExportDxfs,
    DxfsPicked(Option<PathBuf>),
    EnterEditor,
    EditorPressed {
        local: [f32; 2],
        sheet: [f64; 2],
        scale: f64,
    },
    EditorMoved {
        local: [f32; 2],
        sheet: [f64; 2],
    },
    EditorReleased,
    EditorZoom {
        zoom: f64,
        centre: [f64; 2],
    },
    EditorRotate(i8),
    EditorAutoRotateToggled(bool),
    EditorUndo,
    EditorReset,
    EditorCancel,
    EditorApply,
}

// ---------------------------------------------------------------------------------------------
// Application state
// ---------------------------------------------------------------------------------------------

struct PageState {
    label: String,
    #[allow(dead_code)]
    path: PathBuf,
    handle: Option<ImageHandle>,
    error: Option<String>,
    info: Option<PreviewPageInfo>,
}

#[derive(Clone, Copy)]
struct PanDrag {
    pointer_start: [f32; 2],
    centre_start: [f64; 2],
    scale: f64,
    moved: bool,
}

struct App {
    // ---- form ----
    source: String,
    edge_clearance: String,
    gap_multiplier: String,
    nest_holes: bool,
    allow_mirror: bool,
    rotations: RotationChoice,
    effort: EffortChoice,
    stock_border: StockBorderChoice,
    error: Option<String>,

    // ---- run in flight ----
    running: bool,
    job_seq: u64,
    active_job: u64,
    progress: f32,
    stage: String,
    status: String,
    started_at: Option<Instant>,
    elapsed_s: f64,

    // ---- last successful result ----
    result: Option<Arc<RunOutcome>>,
    pages: Vec<PageState>,
    page: usize,
    viewer: ViewerMode,

    // ---- manual sheet editor ----
    editor: Option<EditorSession>,
    editor_zoom: f64,
    editor_centre: [f64; 2],
    editor_pan: Option<PanDrag>,
}

impl App {
    fn new() -> Self {
        Self {
            source: String::new(),
            edge_clearance: DEFAULT_EDGE_CLEARANCE.to_owned(),
            gap_multiplier: DEFAULT_GAP_MULTIPLIER.to_owned(),
            nest_holes: true,
            allow_mirror: true,
            rotations: RotationChoice::Steps90,
            effort: EffortChoice::Balanced,
            stock_border: StockBorderChoice::Cut,
            error: None,
            running: false,
            job_seq: 0,
            active_job: 0,
            progress: 0.0,
            stage: "idle".to_owned(),
            status: "Ready. Choose a DXF folder and press Create layouts.".to_owned(),
            started_at: None,
            elapsed_s: 0.0,
            result: None,
            pages: Vec::new(),
            page: 0,
            viewer: ViewerMode::Page,
            editor: None,
            editor_zoom: 1.0,
            editor_centre: [STOCK_WIDTH_MM / 2.0, STOCK_LENGTH_MM / 2.0],
            editor_pan: None,
        }
    }

    /// `iced::application(boot, update, view)`: `boot` returns `(State, Task)` so the autorun
    /// smoke hook can start the pipeline immediately. With `LASERNEST_AUTORUN` unset this is
    /// exactly `App::new()` with `Task::none()`.
    fn boot() -> (Self, Task<Message>) {
        let mut app = Self::new();
        if autorun_enabled() {
            if let Some(source) = std::env::var_os("LASERNEST_AUTORUN_SOURCE") {
                let source = source.to_string_lossy();
                let source = source.trim();
                if !source.is_empty() {
                    app.source = source.to_owned();
                }
            }
            eprintln!("[lasernest-autorun] starting source={}", app.source);
            let task = app.begin();
            (app, task)
        } else {
            (app, Task::none())
        }
    }

    fn theme(_state: &Self) -> Theme {
        Theme::custom(
            "LaserNest",
            Palette {
                background: Color::from_rgb8(0xF3, 0xF5, 0xF9),
                text: Color::from_rgb8(0x1F, 0x29, 0x37),
                primary: Color::from_rgb8(0x1E, 0x66, 0xD6),
                success: COLOR_SUCCESS,
                warning: Color::from_rgb8(0xD9, 0x77, 0x06),
                danger: COLOR_DANGER,
            },
        )
    }

    fn subscription(state: &Self) -> Subscription<Message> {
        if state.running {
            iced::time::every(Duration::from_millis(100)).map(|_| Message::Tick)
        } else {
            Subscription::none()
        }
    }

    fn validate(&self) -> Result<LayoutConfig, String> {
        validate_form(
            &self.source,
            &self.edge_clearance,
            &self.gap_multiplier,
            self.nest_holes,
            self.rotations,
            self.effort,
        )
        .map(|mut config| {
            config.allow_mirror = self.allow_mirror;
            config
        })
    }

    /// Drops the displayed result because the chosen source folder changed.
    fn clear_stale_result(&mut self) {
        self.result = None;
        self.pages.clear();
        self.page = 0;
        self.viewer = ViewerMode::Page;
        self.editor = None;
        self.editor_pan = None;
        self.editor_zoom = 1.0;
        self.editor_centre = [STOCK_WIDTH_MM / 2.0, STOCK_LENGTH_MM / 2.0];
        if !self.running {
            self.progress = 0.0;
            self.stage = "idle".to_owned();
            self.elapsed_s = 0.0;
            self.status = "Source changed. Press Create layouts to generate previews.".to_owned();
        }
    }

    fn select_page(&mut self, page: usize) {
        if page < self.pages.len() {
            self.page = page;
        }
    }

    fn step_page(&mut self, delta: isize) {
        let count = self.pages.len();
        if count == 0 {
            self.page = 0;
            return;
        }
        let last = count as isize - 1;
        self.page = (self.page as isize + delta).clamp(0, last) as usize;
    }

    /// Starts the layout run on a worker thread. Keeps the previous result visible until the new
    /// result arrives; returns a stream task for progress/completion messages.
    fn begin(&mut self) -> Task<Message> {
        if self.running || self.editor.is_some() {
            return Task::none();
        }
        match self.validate() {
            Ok(config) => {
                self.error = None;
                self.running = true;
                self.job_seq = self.job_seq.wrapping_add(1);
                self.active_job = self.job_seq;
                self.progress = 0.0;
                self.stage = "starting".to_owned();
                self.status = "Starting layout run…".to_owned();
                self.started_at = Some(Instant::now());
                self.elapsed_s = 0.0;

                let job_id = self.active_job;
                let source = PathBuf::from(self.source.trim());
                let stock_border = self.stock_border.mode();
                let (sender, receiver) = mpsc::unbounded::<JobEvent>();
                std::thread::spawn(move || run_job(job_id, source, config, stock_border, sender));

                Task::stream(receiver).map(Message::Job)
            }
            Err(message) => {
                self.error = Some(message);
                if !self.running {
                    self.status = "Fix the highlighted settings and try again.".to_owned();
                }
                Task::none()
            }
        }
    }

    fn close_editor(&mut self) {
        self.editor = None;
        self.editor_pan = None;
        self.editor_zoom = 1.0;
        self.editor_centre = [STOCK_WIDTH_MM / 2.0, STOCK_LENGTH_MM / 2.0];
    }

    /// Opens the touch-up editor on the sheet page currently shown.
    fn open_editor(&mut self) -> Task<Message> {
        if self.running || self.editor.is_some() {
            return Task::none();
        }
        let Some(outcome) = self.result.clone() else {
            return Task::none();
        };
        let Some(sheet_index) = self.page.checked_sub(1) else {
            self.status = "Open a sheet page first; the summary page cannot be edited.".to_owned();
            return Task::none();
        };
        let Some(sheet) = outcome.layout.sheets.get(sheet_index) else {
            return Task::none();
        };
        let sheet = sheet.clone();
        let step_deg = 360.0 / outcome.layout.config.rotations as f64;
        let centre = [sheet.width / 2.0, sheet.height / 2.0];
        let sheet_label = format!(
            "{} sheet {}/{}",
            sheet.group_label(),
            sheet.sheet_index,
            sheet.sheet_count
        );
        let session = EditorSession::new(sheet_index, sheet, step_deg, &outcome.layout.specs);
        self.editor = Some(session);
        self.editor_zoom = 1.0;
        self.editor_centre = centre;
        self.editor_pan = None;
        self.viewer = ViewerMode::Page;
        self.error = None;
        self.status = format!(
            "Touch-up editor: {sheet_label}. Click a part to select; drag to move; drag empty space to pan; mouse wheel to zoom."
        );
        Task::none()
    }

    /// Starts applying the edit on a worker thread (validation + full re-export).
    fn apply_editor(&mut self) -> Task<Message> {
        if self.running {
            return Task::none();
        }
        let Some(outcome) = self.result.clone() else {
            return Task::none();
        };
        let Some(session) = self.editor.as_ref() else {
            return Task::none();
        };
        let problem = if session.has_drag() {
            Some("Release the drag before applying the touch-up.".to_owned())
        } else if !session.is_dirty() {
            Some("No changes to apply.".to_owned())
        } else if !session.check.valid {
            Some("Fix the clearance violation before applying.".to_owned())
        } else {
            None
        };
        if let Some(problem) = problem {
            if let Some(editor) = self.editor.as_mut() {
                editor.message = Some(problem.clone());
            }
            self.status = problem;
            return Task::none();
        }
        let sheet_index = session.sheet_index;
        let edited = session.sheet.clone();
        self.running = true;
        self.job_seq = self.job_seq.wrapping_add(1);
        self.active_job = self.job_seq;
        self.progress = 0.0;
        self.stage = "touch-up".to_owned();
        self.status = "Applying touch-up: re-validating and regenerating the package…".to_owned();
        self.started_at = Some(Instant::now());
        self.elapsed_s = 0.0;
        self.error = None;
        let job_id = self.active_job;
        let (sender, receiver) = mpsc::unbounded::<JobEvent>();
        std::thread::spawn(move || run_touchup_job(job_id, outcome, sheet_index, edited, sender));
        Task::stream(receiver).map(Message::Job)
    }

    fn update(state: &mut Self, message: Message) -> Task<Message> {
        match message {
            Message::SourceChanged(value) => {
                if state.running || state.editor.is_some() {
                    return Task::none();
                }
                state.source = value;
                state.error = None;
                state.clear_stale_result();
                Task::none()
            }
            Message::BrowseFolder => {
                if state.running || state.editor.is_some() {
                    return Task::none();
                }
                let start = {
                    let candidate = PathBuf::from(state.source.trim());
                    candidate.is_dir().then_some(candidate)
                };
                // rfd 0.18: the AsyncFileDialog future is Send on native, so Task::perform can
                // drive it without blocking the UI thread (same pattern as rfd 0.15).
                Task::perform(
                    async move {
                        let mut dialog =
                            rfd::AsyncFileDialog::new().set_title("Choose DXF source folder");
                        if let Some(directory) = start {
                            dialog = dialog.set_directory(directory);
                        }
                        dialog
                            .pick_folder()
                            .await
                            .map(|handle| handle.path().to_path_buf())
                    },
                    Message::SourcePicked,
                )
            }
            Message::SourcePicked(Some(path)) => {
                if state.running || state.editor.is_some() {
                    return Task::none();
                }
                state.source = path.display().to_string();
                state.error = None;
                state.clear_stale_result();
                Task::none()
            }
            Message::SourcePicked(None) => Task::none(),
            Message::EdgeClearanceChanged(value) => {
                if state.running || state.editor.is_some() {
                    return Task::none();
                }
                state.edge_clearance = filter_decimal(&value);
                state.error = None;
                Task::none()
            }
            Message::GapMultiplierChanged(value) => {
                if state.running || state.editor.is_some() {
                    return Task::none();
                }
                state.gap_multiplier = filter_decimal(&value);
                state.error = None;
                Task::none()
            }
            Message::NestHolesToggled(value) => {
                if state.running || state.editor.is_some() {
                    return Task::none();
                }
                state.nest_holes = value;
                Task::none()
            }
            Message::MirrorToggled(value) => {
                if state.running || state.editor.is_some() {
                    return Task::none();
                }
                state.allow_mirror = value;
                Task::none()
            }
            Message::RotationsSelected(choice) => {
                if state.running || state.editor.is_some() {
                    return Task::none();
                }
                state.rotations = choice;
                Task::none()
            }
            Message::EffortSelected(choice) => {
                if state.running || state.editor.is_some() {
                    return Task::none();
                }
                state.effort = choice;
                Task::none()
            }
            Message::StockBorderSelected(choice) => {
                if state.running || state.editor.is_some() {
                    return Task::none();
                }
                state.stock_border = choice;
                state.error = None;
                Task::none()
            }
            Message::Create => state.begin(),
            Message::Job(JobEvent::Progress {
                job_id,
                stage,
                message,
                completed,
                total,
                fraction,
            }) => {
                if job_id != state.active_job || !state.running {
                    return Task::none();
                }
                let _ = (completed, total);
                state.progress = fraction.clamp(0.0, 1.0);
                state.stage = stage;
                state.status = message;
                if let Some(started) = state.started_at {
                    state.elapsed_s = started.elapsed().as_secs_f64();
                }
                Task::none()
            }
            Message::Job(JobEvent::Finished { job_id, outcome }) => {
                if job_id != state.active_job {
                    return Task::none();
                }
                let pages = build_pages(outcome.as_ref());
                state.page = parse_page_choice(
                    std::env::var("LASERNEST_AUTORUN_PAGE").ok().as_deref(),
                    pages.len(),
                    autorun_enabled(),
                );
                state.pages = pages;
                state.result = Some(outcome.clone());
                state.viewer = autorun_viewer();
                state.running = false;
                state.started_at = None;
                state.progress = 1.0;
                state.stage = "done".to_owned();
                state.elapsed_s = outcome.elapsed_s;
                state.status = format!(
                    "Done: {} sheet(s), {} piece(s), {:.1}% net material utilisation.",
                    outcome.layout.total_sheets(),
                    outcome.layout.total_pieces(),
                    outcome.layout.utilization() * 100.0
                );
                state.error = None;
                if autorun_enabled() {
                    eprintln!(
                        "[lasernest-autorun] finished sheets={} pieces={} nested={} warnings={} pages={} page={} output={}",
                        outcome.layout.total_sheets(),
                        outcome.layout.total_pieces(),
                        outcome.layout.metrics.nested_parts,
                        outcome.warnings.len(),
                        state.pages.len(),
                        state.page + 1,
                        outcome.paths.output_folder.display()
                    );
                    return autorun_editor_action(state);
                }
                Task::none()
            }
            Message::Job(JobEvent::Failed { job_id, message }) => {
                if job_id != state.active_job {
                    return Task::none();
                }
                state.running = false;
                state.started_at = None;
                state.stage = "error".to_owned();
                state.status = format!("Failed: {message}");
                state.error = Some(message.clone());
                if autorun_enabled() {
                    eprintln!("[lasernest-autorun] failed: {message}");
                }
                Task::none()
            }
            Message::Job(JobEvent::TouchupFinished {
                job_id,
                sheet_index,
                outcome,
            }) => {
                if job_id != state.active_job || !state.running {
                    return Task::none();
                }
                let pages = build_pages(outcome.as_ref());
                let target_page = (sheet_index + 1).min(pages.len().saturating_sub(1));
                let sheet_label = outcome
                    .layout
                    .sheets
                    .get(sheet_index)
                    .map(|sheet| {
                        format!(
                            "{} sheet {}/{}",
                            sheet.group_label(),
                            sheet.sheet_index,
                            sheet.sheet_count
                        )
                    })
                    .unwrap_or_else(|| format!("sheet {}", sheet_index + 1));
                state.pages = pages;
                state.page = target_page;
                state.result = Some(outcome.clone());
                state.viewer = ViewerMode::Page;
                state.close_editor();
                state.running = false;
                state.started_at = None;
                state.progress = 1.0;
                state.stage = "done".to_owned();
                state.elapsed_s = outcome.elapsed_s;
                state.error = None;
                state.status = format!(
                    "Manual touch-up applied on {sheet_label} — package re-validated and regenerated ({} sheet(s), {} piece(s), {:.1}% net utilisation).",
                    outcome.layout.total_sheets(),
                    outcome.layout.total_pieces(),
                    outcome.layout.utilization() * 100.0
                );
                if autorun_enabled() {
                    eprintln!(
                        "[lasernest-autorun] touchup-applied sheet={} output={}",
                        sheet_index + 1,
                        outcome.paths.output_folder.display()
                    );
                }
                Task::none()
            }
            Message::Job(JobEvent::TouchupFailed { job_id, message }) => {
                if job_id != state.active_job {
                    return Task::none();
                }
                state.running = false;
                state.started_at = None;
                state.progress = 0.0;
                state.stage = "touch-up".to_owned();
                state.status = format!("Touch-up not applied: {message}");
                state.error = Some(message.clone());
                if let Some(editor) = state.editor.as_mut() {
                    editor.message = Some(format!("Apply failed — {message}"));
                }
                if autorun_enabled() {
                    eprintln!("[lasernest-autorun] touchup-failed: {message}");
                }
                Task::none()
            }
            Message::Tick => {
                if state.running {
                    if let Some(started) = state.started_at {
                        state.elapsed_s = started.elapsed().as_secs_f64();
                    }
                }
                Task::none()
            }
            Message::PrevPage => {
                if state.editor.is_none() {
                    state.step_page(-1);
                }
                Task::none()
            }
            Message::NextPage => {
                if state.editor.is_none() {
                    state.step_page(1);
                }
                Task::none()
            }
            Message::PageSelected(choice) => {
                if state.editor.is_none() {
                    state.select_page(choice.index);
                }
                Task::none()
            }
            Message::ViewMode(mode) => {
                if state.result.is_some() && state.editor.is_none() {
                    state.viewer = mode;
                }
                Task::none()
            }
            Message::OpenFolder => {
                if let Some(outcome) = state.result.as_deref() {
                    open_in_shell(&outcome.paths.output_folder);
                }
                Task::none()
            }
            Message::OpenPdf => {
                if let Some(outcome) = state.result.as_deref() {
                    open_in_shell(&outcome.paths.preview_pdf);
                }
                Task::none()
            }
            Message::OpenDxfFolder => {
                if let Some(outcome) = state.result.as_deref() {
                    open_in_shell(&outcome.paths.dxf_dir);
                }
                Task::none()
            }
            Message::ExportDxfs => {
                if state.running || state.editor.is_some() {
                    return Task::none();
                }
                let Some(outcome) = state.result.as_deref() else {
                    return Task::none();
                };
                let start = outcome.paths.output_folder.clone();
                Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title("Choose a folder for the exported DXF sheets")
                            .set_directory(start)
                            .pick_folder()
                            .await
                            .map(|handle| handle.path().to_path_buf())
                    },
                    Message::DxfsPicked,
                )
            }
            Message::DxfsPicked(Some(destination)) => {
                if state.running || state.editor.is_some() {
                    return Task::none();
                }
                let Some(outcome) = state.result.clone() else {
                    return Task::none();
                };
                match export_dxf_set(&outcome, &destination) {
                    Ok((target, count)) => {
                        state.error = None;
                        let outline = if outcome.stock_border.layer().is_some() {
                            "with stock outline"
                        } else {
                            "parts only, no stock outline"
                        };
                        state.status = format!(
                            "Exported {count} DXF sheet(s) {outline} to {}",
                            target.display()
                        );
                        open_in_shell(&target);
                    }
                    Err(error) => {
                        state.error = Some(error.clone());
                        state.status = format!("DXF export failed: {error}");
                    }
                }
                Task::none()
            }
            Message::DxfsPicked(None) => Task::none(),
            Message::EnterEditor => state.open_editor(),
            Message::EditorPressed {
                local,
                sheet,
                scale,
            } => {
                if state.running {
                    return Task::none();
                }
                let Some(outcome) = state.result.clone() else {
                    return Task::none();
                };
                let hit = state
                    .editor
                    .as_ref()
                    .and_then(|editor| touchup::hit_test(&editor.sheet, sheet));
                match hit {
                    Some(index) => {
                        state.editor_pan = None;
                        if let Some(editor) = state.editor.as_mut() {
                            if editor.begin_move(index, sheet, &outcome.layout.specs) {
                                let part_no = editor.sheet.placements[index].part_no;
                                state.status = format!(
                                    "Moving part #{part_no}: drag to reposition; release to place."
                                );
                            }
                        }
                    }
                    None => {
                        if state.editor.is_some() {
                            state.editor_pan = Some(PanDrag {
                                pointer_start: local,
                                centre_start: state.editor_centre,
                                scale: scale.max(1e-6),
                                moved: false,
                            });
                            state.status =
                                "Drag to pan the sheet, or click to clear the selection."
                                    .to_owned();
                        }
                    }
                }
                Task::none()
            }
            Message::EditorMoved { local, sheet } => {
                if state.running {
                    return Task::none();
                }
                let Some(outcome) = state.result.clone() else {
                    return Task::none();
                };
                if let Some(pan) = state.editor_pan {
                    let dx = local[0] - pan.pointer_start[0];
                    let dy = local[1] - pan.pointer_start[1];
                    let moved = pan.moved || dx.hypot(dy) > 3.0;
                    if moved {
                        if let Some(active) = state.editor_pan.as_mut() {
                            active.moved = true;
                        }
                        let (width, height) = state
                            .editor
                            .as_ref()
                            .map(|editor| (editor.sheet.width, editor.sheet.height))
                            .unwrap_or((STOCK_WIDTH_MM, STOCK_LENGTH_MM));
                        if state.editor_zoom > 1.0 + 1e-6 {
                            state.editor_centre = [
                                (pan.centre_start[0] - dx as f64 / pan.scale).clamp(0.0, width),
                                (pan.centre_start[1] + dy as f64 / pan.scale).clamp(0.0, height),
                            ];
                        }
                    }
                    return Task::none();
                }
                if let Some(editor) = state.editor.as_mut() {
                    editor.drag_to(sheet, &outcome.layout.specs);
                }
                Task::none()
            }
            Message::EditorReleased => {
                if state.running {
                    return Task::none();
                }
                if let Some(pan) = state.editor_pan.take() {
                    if !pan.moved {
                        let Some(outcome) = state.result.clone() else {
                            return Task::none();
                        };
                        if let Some(editor) = state.editor.as_mut() {
                            editor.select(None, &outcome.layout.specs);
                        }
                        state.status = "Selection cleared.".to_owned();
                    }
                    return Task::none();
                }
                let Some(outcome) = state.result.clone() else {
                    return Task::none();
                };
                if let Some(editor) = state.editor.as_mut() {
                    let status = match editor.end_move(&outcome.layout.specs) {
                        ReleaseOutcome::Committed => match (
                            editor.info.selected_part,
                            editor.info.selected_bbox.map(|bbox| bbox[0]),
                            editor.info.selected_bbox.map(|bbox| bbox[1]),
                        ) {
                            (Some(part), Some(x), Some(y)) => format!(
                                "Placed part #{part} at X {x:.1}, Y {y:.1} mm — position is valid{}.",
                                editor
                                    .snap_label
                                    .as_deref()
                                    .filter(|label| label.starts_with("auto-rotated"))
                                    .map(|label| format!(" ({label})"))
                                    .unwrap_or_default()
                            ),
                            _ => "Move placed.".to_owned(),
                        },
                        ReleaseOutcome::Rejected => editor
                            .message
                            .clone()
                            .unwrap_or_else(|| "Move rejected.".to_owned()),
                        ReleaseOutcome::Clicked => match editor.info.selected_part {
                            Some(part) => format!(
                                "Selected part #{part}. Rotate it with the buttons or drag it to move."
                            ),
                            None => "No part selected.".to_owned(),
                        },
                        ReleaseOutcome::NoDrag => {
                            return Task::none();
                        }
                    };
                    state.status = status;
                }
                Task::none()
            }
            Message::EditorZoom { zoom, centre } => {
                if state.running || state.editor.is_none() {
                    return Task::none();
                }
                let (width, height) = state
                    .editor
                    .as_ref()
                    .map(|editor| (editor.sheet.width, editor.sheet.height))
                    .unwrap_or((STOCK_WIDTH_MM, STOCK_LENGTH_MM));
                state.editor_zoom = zoom.clamp(1.0, 12.0);
                state.editor_centre = [centre[0].clamp(0.0, width), centre[1].clamp(0.0, height)];
                Task::none()
            }
            Message::EditorRotate(sign) => {
                if state.running {
                    return Task::none();
                }
                let Some(outcome) = state.result.clone() else {
                    return Task::none();
                };
                if let Some(editor) = state.editor.as_mut() {
                    let delta = editor.step_deg * sign as f64;
                    if editor.rotate(delta, &outcome.layout.specs) {
                        state.status = format!(
                            "Rotated the selected part by {:.0}° — position is valid.",
                            delta
                        );
                    } else if let Some(message) = editor.message.clone() {
                        state.status = message;
                    }
                }
                Task::none()
            }
            Message::EditorAutoRotateToggled(value) => {
                if state.running {
                    return Task::none();
                }
                if let Some(editor) = state.editor.as_mut() {
                    if editor.has_drag() {
                        return Task::none();
                    }
                    editor.auto_rotate = value;
                    state.status = if value {
                        "Auto-rotate on drag enabled.".to_owned()
                    } else {
                        "Auto-rotate on drag disabled.".to_owned()
                    };
                }
                Task::none()
            }
            Message::EditorUndo => {
                if state.running {
                    return Task::none();
                }
                let Some(outcome) = state.result.clone() else {
                    return Task::none();
                };
                if let Some(editor) = state.editor.as_mut() {
                    let undone = editor.undo(&outcome.layout.specs);
                    state.status = if undone {
                        "Undid the last committed touch-up step.".to_owned()
                    } else {
                        "Nothing to undo.".to_owned()
                    };
                }
                Task::none()
            }
            Message::EditorReset => {
                if state.running {
                    return Task::none();
                }
                let Some(outcome) = state.result.clone() else {
                    return Task::none();
                };
                if let Some(editor) = state.editor.as_mut() {
                    let reset = editor.reset(&outcome.layout.specs);
                    state.status = if reset {
                        "Sheet reset to the generated layout.".to_owned()
                    } else {
                        "Already at the generated layout.".to_owned()
                    };
                }
                Task::none()
            }
            Message::EditorCancel => {
                if state.running {
                    return Task::none();
                }
                if state.editor.is_some() {
                    state.close_editor();
                    state.status =
                        "Touch-up cancelled; the generated layout is unchanged.".to_owned();
                }
                Task::none()
            }
            Message::EditorApply => state.apply_editor(),
        }
    }

    fn view(state: &Self) -> Element<'_, Message> {
        let header = build_header(state);
        let warning_banner = build_warning_banner(state);
        let sidebar = build_sidebar(state);
        let preview_panel = build_preview_panel(state);
        let footer = build_footer(state);

        let mut root = column![header].spacing(12);
        if let Some(banner) = warning_banner {
            root = root.push(banner);
        }
        root = root.push(row![sidebar, preview_panel].spacing(14).height(Fill));
        root = root.push(footer);
        root.width(Fill).height(Fill).padding(16).into()
    }
}

// ---------------------------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------------------------

/// Runs the LaserNest desktop GUI (blocks until the window is closed).
pub fn run() -> iced::Result {
    iced::application(App::boot, App::update, App::view)
        .title("LaserNest")
        .theme(App::theme)
        .subscription(App::subscription)
        .window(window::Settings {
            size: Size::new(1500.0, 1000.0),
            min_size: Some(Size::new(1180.0, 760.0)),
            position: window::Position::Centered,
            icon: app_icon(),
            ..window::Settings::default()
        })
        // Fira Sans Regular + Bold (OFL), bundled so rendering does not depend on installed fonts.
        .font(include_bytes!("../assets/FiraSans-Regular.ttf").as_slice())
        .font(include_bytes!("../assets/FiraSans-Bold.ttf").as_slice())
        .default_font(Font::with_name("Fira Sans"))
        .antialiasing(true)
        .run()
}

fn app_icon() -> Option<window::Icon> {
    let decoded = image::load_from_memory(include_bytes!("../assets/icon.png"))
        .ok()?
        .to_rgba8();
    let (width, height) = decoded.dimensions();
    window::icon::from_rgba(decoded.into_raw(), width, height).ok()
}

// ---------------------------------------------------------------------------------------------
// Worker thread
// ---------------------------------------------------------------------------------------------

fn run_job(
    job_id: u64,
    source_folder: PathBuf,
    config: LayoutConfig,
    stock_border: StockBorderMode,
    sender: mpsc::UnboundedSender<JobEvent>,
) {
    let options = RunOptions {
        source_folder,
        output_folder: None,
        config,
        stock_border,
    };
    // catch_unwind turns a worker panic into a `Failed` message so the UI never stays "Running".
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut progress = |update: ProgressUpdate| {
            let _ = sender.unbounded_send(JobEvent::Progress {
                job_id,
                stage: update.stage,
                message: update.message,
                completed: update.completed,
                total: update.total,
                fraction: update.fraction,
            });
        };
        run_layout(&options, &mut progress)
    }));

    match outcome {
        Ok(Ok(result)) => {
            let _ = sender.unbounded_send(JobEvent::Finished {
                job_id,
                outcome: Arc::new(result),
            });
        }
        Ok(Err(error)) => {
            let _ = sender.unbounded_send(JobEvent::Failed {
                job_id,
                message: error.to_string(),
            });
        }
        Err(payload) => {
            let detail = payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".to_owned());
            let _ = sender.unbounded_send(JobEvent::Failed {
                job_id,
                message: format!("The layout worker panicked: {detail}"),
            });
        }
    }
}

/// Worker for an applied manual touch-up.  Validation and all file writes happen
/// inside `apply_manual_touchup`; a panic or error leaves the editor open and is
/// reported through `TouchupFailed`.
fn run_touchup_job(
    job_id: u64,
    outcome: Arc<RunOutcome>,
    sheet_index: usize,
    edited: SheetPlan,
    sender: mpsc::UnboundedSender<JobEvent>,
) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut progress = |update: ProgressUpdate| {
            let _ = sender.unbounded_send(JobEvent::Progress {
                job_id,
                stage: update.stage,
                message: update.message,
                completed: update.completed,
                total: update.total,
                fraction: update.fraction,
            });
        };
        apply_manual_touchup(&outcome, sheet_index, edited, &mut progress)
    }));
    match result {
        Ok(Ok(outcome)) => {
            let _ = sender.unbounded_send(JobEvent::TouchupFinished {
                job_id,
                sheet_index,
                outcome: Arc::new(outcome),
            });
        }
        Ok(Err(error)) => {
            let _ = sender.unbounded_send(JobEvent::TouchupFailed {
                job_id,
                message: error.to_string(),
            });
        }
        Err(payload) => {
            let detail = payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".to_owned());
            let _ = sender.unbounded_send(JobEvent::TouchupFailed {
                job_id,
                message: format!("The touch-up worker panicked: {detail}"),
            });
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Pages / autorun helpers
// ---------------------------------------------------------------------------------------------

/// Builds the GUI page list: Summary.png first, then one page per sheet in `outcome.previews`
/// order. Missing/empty files are tolerated and reported on the page itself.
fn build_pages(outcome: &RunOutcome) -> Vec<PageState> {
    let mut pages = Vec::with_capacity(1 + outcome.previews.len());
    pages.push(make_page(
        "Summary".to_owned(),
        outcome.paths.previews_dir.join("Summary.png"),
        None,
    ));
    for info in &outcome.previews {
        let label = format!(
            "{} mm {} — Sheet {:02}/{:02}",
            fmt_num(info.thickness_mm),
            info.material,
            info.sheet_index,
            info.sheet_count
        );
        pages.push(make_page(label, info.path.clone(), Some(info.clone())));
    }
    pages
}

fn make_page(label: String, path: PathBuf, info: Option<PreviewPageInfo>) -> PageState {
    match std::fs::metadata(&path) {
        Ok(metadata) if metadata.len() > 0 => PageState {
            label,
            handle: Some(ImageHandle::from_path(&path)),
            path,
            error: None,
            info,
        },
        Ok(_) => {
            let error = format!("Preview file is empty: {}", path.display());
            PageState {
                label,
                handle: None,
                path,
                error: Some(error),
                info,
            }
        }
        Err(error) => {
            let message = format!("Preview missing: {} ({error})", path.display());
            PageState {
                label,
                handle: None,
                path,
                error: Some(message),
                info,
            }
        }
    }
}

fn autorun_enabled() -> bool {
    std::env::var("LASERNEST_AUTORUN").ok().as_deref() == Some("1")
}

/// In autorun mode `LASERNEST_AUTORUN_VIEW=report` opens the text-report panel instead of the
/// page image (useful for smoke-testing the report view). Ignored outside autorun.
fn autorun_viewer() -> ViewerMode {
    if autorun_enabled()
        && std::env::var("LASERNEST_AUTORUN_VIEW").ok().as_deref() == Some("report")
    {
        ViewerMode::Report
    } else {
        ViewerMode::Page
    }
}

/// Smoke-test hook for the touch-up editor.  Active only under
/// `LASERNEST_AUTORUN=1`; it exercises the same [`EditorSession`] API the
/// canvas uses so the real release executable can be screenshotted in the
/// editor.  Normal GUI use never reads these variables.
///
/// * `LASERNEST_AUTORUN_EDIT` — `1`/`true` opens the current page in the editor;
///   a number greater than 1 opens that 1-based page first;
/// * `LASERNEST_AUTORUN_EDIT_SELECT` — part number to select;
/// * `LASERNEST_AUTORUN_EDIT_ROTATE` — rotation in degrees to apply;
/// * `LASERNEST_AUTORUN_EDIT_MOVE` — `x,y` target for the selected part's
///   material bounding-box lower-left corner (a scripted drag with snapping);
/// * `LASERNEST_AUTORUN_EDIT_APPLY=1` — apply the edit and regenerate the
///   package, as the Apply button does.
fn autorun_editor_action(state: &mut App) -> Task<Message> {
    if !autorun_enabled() {
        return Task::none();
    }
    let Ok(mode) = std::env::var("LASERNEST_AUTORUN_EDIT") else {
        return Task::none();
    };
    let mode = mode.trim();
    if mode.is_empty() || mode == "0" {
        return Task::none();
    }
    if let Ok(page) = mode.parse::<usize>() {
        if page >= 2 {
            state.page = (page - 1).min(state.pages.len().saturating_sub(1));
        }
    }
    let _ = state.open_editor();
    let Some(outcome) = state.result.clone() else {
        return Task::none();
    };
    let Some(editor) = state.editor.as_mut() else {
        return Task::none();
    };
    if let Ok(value) = std::env::var("LASERNEST_AUTORUN_EDIT_SELECT") {
        if let Ok(part_no) = value.trim().parse::<usize>() {
            if let Some(index) = editor
                .sheet
                .placements
                .iter()
                .position(|placement| placement.part_no == part_no)
            {
                editor.select(Some(index), &outcome.layout.specs);
            } else {
                eprintln!("[lasernest-autorun] editor-select-missing part={part_no}");
            }
        }
    }
    if let Ok(value) = std::env::var("LASERNEST_AUTORUN_EDIT_ROTATE") {
        if let Ok(degrees) = value.trim().parse::<f64>() {
            if !editor.rotate(degrees, &outcome.layout.specs) {
                eprintln!(
                    "[lasernest-autorun] editor-rotate-rejected message={:?}",
                    editor.message
                );
            } else {
                eprintln!(
                    "[lasernest-autorun] editor-rotated degrees={degrees} bbox={:?} snap={:?}",
                    editor.info.selected_bbox, editor.snap_label
                );
            }
        }
    }
    if let Ok(value) = std::env::var("LASERNEST_AUTORUN_EDIT_MOVE") {
        let parts: Vec<&str> = value.split(',').collect();
        if parts.len() == 2 {
            if let (Ok(target_x), Ok(target_y)) = (
                parts[0].trim().parse::<f64>(),
                parts[1].trim().parse::<f64>(),
            ) {
                if let Some(index) = editor.selected {
                    let bbox = editor.sheet.placements[index].bbox;
                    let start = [(bbox[0] + bbox[2]) / 2.0, (bbox[1] + bbox[3]) / 2.0];
                    let delta = [target_x - bbox[0], target_y - bbox[1]];
                    if editor.begin_move(index, start, &outcome.layout.specs) {
                        editor.drag_to(
                            [start[0] + delta[0], start[1] + delta[1]],
                            &outcome.layout.specs,
                        );
                        let release = editor.end_move(&outcome.layout.specs);
                        eprintln!(
                            "[lasernest-autorun] editor-move result={release:?} bbox={:?} snap={:?} valid={} message={:?}",
                            editor.info.selected_bbox,
                            editor.snap_label,
                            editor.check.valid,
                            editor.message
                        );
                    }
                }
            }
        }
    }
    let scrap = editor.info.scrap;
    let remnant = editor.info.clean_end.as_ref();
    eprintln!(
        "[lasernest-autorun] editor sheet={} page={} pieces={} selected_part={:?} dirty={} valid={} min_edge={:?} min_gap={:?} nearest={:?} snap={:?} clean_end={:?} largest_rect={:?} largest_square={:?}",
        editor.sheet_index + 1,
        state.page + 1,
        editor.sheet.placements.len(),
        editor.info.selected_part,
        editor.is_dirty(),
        editor.check.valid,
        editor.check.min_edge_mm,
        editor.check.min_gap_mm,
        editor.check.nearest_part,
        editor.snap_label,
        remnant.map(|remnant| (
            remnant.edge.clone(),
            remnant.edge_length_mm,
            remnant.depth_mm,
            remnant.area_m2
        )),
        scrap.map(|scrap| (
            scrap.rectangle.width_mm,
            scrap.rectangle.height_mm,
            scrap.rectangle.area_m2
        )),
        scrap.map(|scrap| (scrap.square.width_mm, scrap.square.height_mm))
    );
    if std::env::var("LASERNEST_AUTORUN_EDIT_APPLY")
        .ok()
        .as_deref()
        == Some("1")
    {
        return state.apply_editor();
    }
    Task::none()
}

/// Chooses the page shown after a finished run.
///
/// Without autorun this is always page 0 (Summary). In autorun mode the optional
/// `LASERNEST_AUTORUN_PAGE` value selects `summary`/`1` (default), `first`, `last`, or a 1-based
/// page number (`2` = first sheet page). Values are clamped to the available pages.
fn parse_page_choice(value: Option<&str>, page_count: usize, autorun: bool) -> usize {
    if !autorun || page_count == 0 {
        return 0;
    }
    let Some(value) = value else {
        return 0;
    };
    let last = page_count - 1;
    match value.trim().to_ascii_lowercase().as_str() {
        "summary" | "1" | "" => 0,
        "first" => 1.min(last),
        "last" => last,
        other => other
            .parse::<usize>()
            .map(|page| page.saturating_sub(1).min(last))
            .unwrap_or(0),
    }
}

// ---------------------------------------------------------------------------------------------
// View builders
// ---------------------------------------------------------------------------------------------

fn build_header(state: &App) -> Element<'_, Message> {
    let (label, kind) = if state.running {
        ("Running", PillKind::Running)
    } else if state.editor.is_some() {
        ("Editing", PillKind::Editing)
    } else if state.error.is_some() {
        ("Needs attention", PillKind::Failed)
    } else if state.result.is_some() {
        ("Done", PillKind::Done)
    } else {
        ("Ready", PillKind::Ready)
    };

    container(
        row![
            column![
                text("LaserNest")
                    .size(26)
                    .font(heading_font())
                    .color(Color::WHITE),
                text("PDMFABEXPORT DXF nesting · 1500 × 3000 mm stock · true-shape & hole nesting")
                    .size(12)
                    .color(COLOR_SUBTITLE),
            ]
            .spacing(1),
            space().width(Fill),
            container(
                text(label)
                    .size(12)
                    .font(heading_font())
                    .color(Color::WHITE)
            )
            .padding([6, 12])
            .style(pill_style(kind)),
        ]
        .align_y(Alignment::Center),
    )
    .padding([13, 18])
    .style(header_style)
    .into()
}

fn build_warning_banner(state: &App) -> Option<Element<'_, Message>> {
    let outcome = state.result.as_deref()?;
    if outcome.warnings.is_empty() {
        return None;
    }
    let mut messages = column![text("Attention — source files with nested cut islands")
        .size(13)
        .font(heading_font())
        .color(COLOR_WARN_TITLE)]
    .spacing(3);
    for warning in &outcome.warnings {
        messages = messages.push(
            text(warning.as_str())
                .size(12)
                .color(COLOR_INK)
                .width(Fill)
                .wrapping(Wrapping::WordOrGlyph),
        );
    }
    Some(
        container(messages)
            .padding([10, 14])
            .width(Fill)
            .style(warning_style)
            .into(),
    )
}

fn build_sidebar(state: &App) -> Element<'_, Message> {
    let mut sidebar = column![build_input_card(state), build_settings_card(state)].spacing(10);
    if let Some(result_card) = build_result_card(state) {
        sidebar = sidebar.push(result_card);
    }
    container(scrollable(sidebar.width(Fill)).width(Fill).height(Fill))
        .width(Length::Fixed(412.0))
        .height(Fill)
        .into()
}

fn build_input_card(state: &App) -> Element<'_, Message> {
    let locked = state.running || state.editor.is_some();
    let on_source: Option<fn(String) -> Message> = if locked {
        None
    } else {
        Some(Message::SourceChanged)
    };
    let browse = button(text("Browse…").size(13))
        .on_press_maybe((!locked).then_some(Message::BrowseFolder))
        .padding([9, 12])
        .style(secondary_button);

    card(
        column![
            section_label("INPUT"),
            row![
                text_input("C:\\path\\to\\PDMFABEXPORT folder", &state.source)
                    .on_input_maybe(on_source)
                    .padding([9, 11])
                    .size(13)
                    .style(input_style),
                browse,
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            hint("DXF files directly in this folder (PDM FABEXPORT names: Item_Description_4mm_S235JR_4stk.dxf)."),
        ]
        .spacing(8),
    )
}

fn build_settings_card(state: &App) -> Element<'_, Message> {
    let locked = state.running || state.editor.is_some();
    let on_edge: Option<fn(String) -> Message> = if locked {
        None
    } else {
        Some(Message::EdgeClearanceChanged)
    };
    let on_gap: Option<fn(String) -> Message> = if locked {
        None
    } else {
        Some(Message::GapMultiplierChanged)
    };
    let on_holes: Option<fn(bool) -> Message> = if locked {
        None
    } else {
        Some(Message::NestHolesToggled)
    };
    let on_mirror: Option<fn(bool) -> Message> = if locked {
        None
    } else {
        Some(Message::MirrorToggled)
    };

    let edge_field = column![
        text("Edge clearance (mm)").size(12).color(COLOR_MUTED),
        text_input("10", &state.edge_clearance)
            .on_input_maybe(on_edge)
            .padding([9, 11])
            .size(14)
            .style(input_style),
    ]
    .spacing(4)
    .width(Fill);

    let gap_field = column![
        text("Part spacing (× thickness)")
            .size(12)
            .color(COLOR_MUTED),
        text_input("1.0", &state.gap_multiplier)
            .on_input_maybe(on_gap)
            .padding([9, 11])
            .size(14)
            .style(input_style),
    ]
    .spacing(4)
    .width(Fill);

    let mut settings = column![
        section_label("NESTING SETTINGS"),
        row![edge_field, gap_field].spacing(10),
        hint("Spacing = multiplier × material thickness (0.5–2.0)."),
        checkbox(state.nest_holes)
            .label("Nest smaller parts inside cutouts")
            .on_toggle_maybe(on_holes)
            .size(19)
            .spacing(8)
            .text_size(13)
            .style(checkbox_style),
        checkbox(state.allow_mirror)
            .label("Allow mirrored flat-pattern parts")
            .on_toggle_maybe(on_mirror)
            .size(19)
            .spacing(8)
            .text_size(13)
            .style(checkbox_style),
        hint("The true-shape search may reflect a flat part when that gives a tighter layout. Mirrored pieces are flagged in packing_report.csv."),
        row![
            text("Allowed rotations").size(13),
            space().width(Fill),
            pick_list(
                RotationChoice::ALL,
                Some(state.rotations),
                Message::RotationsSelected
            )
            .padding([7, 10])
            .text_size(13)
            .width(205)
            .style(pick_list_style),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        row![
            text("Search effort").size(13),
            space().width(Fill),
            pick_list(
                EffortChoice::ALL,
                Some(state.effort),
                Message::EffortSelected
            )
            .padding([7, 10])
            .text_size(13)
            .width(135)
            .style(pick_list_style),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        row![
            text("Stock outline in DXF").size(13),
            space().width(Fill),
            pick_list(
                StockBorderChoice::ALL,
                Some(state.stock_border),
                Message::StockBorderSelected
            )
            .padding([7, 10])
            .text_size(13)
            .width(205)
            .style(pick_list_style),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        hint("Closed 1500 × 3000 mm stock rectangle in every sheet DXF: cut on layer 0, reference on layer STOCK, or omitted."),
        button(
            text(if state.running {
                "Creating layouts…"
            } else if state.editor.is_some() {
                "Editing sheet — finish or cancel touch-up"
            } else {
                "Create layouts"
            })
            .size(15)
            .font(heading_font())
        )
        .on_press_maybe((!locked).then_some(Message::Create))
        .width(Fill)
        .padding([10, 16])
        .style(primary_button),
    ]
    .spacing(9);

    if let Some(error) = &state.error {
        settings = settings.push(
            container(
                text(error.as_str())
                    .size(12)
                    .color(COLOR_DANGER)
                    .width(Fill)
                    .wrapping(Wrapping::WordOrGlyph),
            )
            .padding([7, 9])
            .width(Fill)
            .style(error_style),
        );
    }

    card(settings)
}

fn build_result_card(state: &App) -> Option<Element<'_, Message>> {
    let outcome = state.result.as_deref()?;
    let layout = &outcome.layout;
    let metrics = &layout.metrics;

    let stats = column![
        row![
            stat("SHEETS", layout.total_sheets().to_string()),
            stat("PIECES", thousands(layout.total_pieces())),
            stat(
                "NET UTILISATION",
                format!("{:.1}%", layout.utilization() * 100.0)
            ),
        ]
        .spacing(8),
        row![
            stat("NESTED IN CUTOUTS", metrics.nested_parts.to_string()),
            stat("MIN CLEARANCE", fmt_mm(metrics.min_clearance_mm)),
            stat("MIN PART-TO-EDGE", fmt_mm(metrics.min_edge_margin_mm)),
        ]
        .spacing(8),
    ]
    .spacing(8);

    let result = column![
        row![
            section_label("RESULT"),
            space().width(Fill),
            text(format!(
                "{} · {:.1} s",
                outcome.generated_at, outcome.elapsed_s
            ))
            .size(10)
            .color(COLOR_MUTED),
        ]
        .align_y(Alignment::Center),
        stats,
        rule::horizontal(1),
        section_label("DXF SHEETS"),
        text(format!(
            "{} DXF file(s) · {}",
            layout.total_sheets(),
            outcome
                .stock_border
                .description(layout.config.stock_width, layout.config.stock_length)
        ))
        .size(10)
        .color(COLOR_MUTED)
        .width(Fill)
        .wrapping(Wrapping::WordOrGlyph),
        row![
            button(text("Open DXF folder").size(13))
                .on_press(Message::OpenDxfFolder)
                .padding([7, 11])
                .style(secondary_button),
            button(text("Save DXF set…").size(13))
                .on_press(Message::ExportDxfs)
                .padding([7, 11])
                .style(primary_button),
        ]
        .spacing(8),
        rule::horizontal(1),
        section_label("OUTPUT FOLDER"),
        text(outcome.paths.output_folder.display().to_string())
            .size(10)
            .color(COLOR_MUTED)
            .width(Fill)
            .wrapping(Wrapping::WordOrGlyph),
        row![
            button(text("Open folder").size(13))
                .on_press(Message::OpenFolder)
                .padding([7, 11])
                .style(secondary_button),
            button(text("Open preview PDF").size(13))
                .on_press(Message::OpenPdf)
                .padding([7, 11])
                .style(secondary_button),
        ]
        .spacing(8),
    ]
    .spacing(8);

    Some(card(result))
}

fn build_preview_panel(state: &App) -> Element<'_, Message> {
    if state.editor.is_some() {
        return build_editor_panel(state);
    }
    let mut title_row = row![
        text("Preview").size(17).font(heading_font()),
        space().width(Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if let Some(outcome) = state.result.as_deref() {
        let page_style: fn(&Theme, button::Status) -> button::Style =
            if state.viewer == ViewerMode::Page {
                primary_button
            } else {
                secondary_button
            };
        let report_style: fn(&Theme, button::Status) -> button::Style =
            if state.viewer == ViewerMode::Report {
                primary_button
            } else {
                secondary_button
            };
        title_row = title_row.push(
            button(text("Page image").size(12))
                .on_press(Message::ViewMode(ViewerMode::Page))
                .padding([6, 10])
                .style(page_style),
        );
        title_row = title_row.push(
            button(text("Text report").size(12))
                .on_press(Message::ViewMode(ViewerMode::Report))
                .padding([6, 10])
                .style(report_style),
        );
        let can_edit = state.viewer == ViewerMode::Page
            && state.page >= 1
            && state.page - 1 < outcome.layout.sheets.len();
        if can_edit {
            title_row = title_row.push(
                button(text("Edit sheet").size(12))
                    .on_press(Message::EnterEditor)
                    .padding([6, 10])
                    .style(primary_button),
            );
        }
    }

    let mut panel = column![title_row].spacing(10).height(Fill);

    if let Some(outcome) = state.result.as_deref() {
        if state.viewer == ViewerMode::Report {
            panel = panel.push(
                container(
                    scrollable(
                        text(outcome.summary_text.as_str())
                            .size(12)
                            .color(COLOR_INK)
                            .width(Fill)
                            .wrapping(Wrapping::WordOrGlyph),
                    )
                    .width(Fill)
                    .height(Fill),
                )
                .padding(10)
                .width(Fill)
                .height(Fill)
                .style(report_style_frame),
            );
        } else {
            let page_count = state.pages.len();
            let page_options: Vec<PageChoice> = state
                .pages
                .iter()
                .enumerate()
                .map(|(index, page)| PageChoice {
                    index,
                    label: page.label.clone(),
                })
                .collect();
            let selected_page: Option<PageChoice> =
                state.pages.get(state.page).map(|page| PageChoice {
                    index: state.page,
                    label: page.label.clone(),
                });

            let prev = button(text("Prev").size(13))
                .on_press_maybe((state.page > 0).then_some(Message::PrevPage))
                .padding([7, 12])
                .style(secondary_button);
            let next = button(text("Next").size(13))
                .on_press_maybe(
                    (page_count > 0 && state.page + 1 < page_count).then_some(Message::NextPage),
                )
                .padding([7, 12])
                .style(secondary_button);

            panel = panel.push(
                row![
                    prev,
                    pick_list(page_options, selected_page, Message::PageSelected)
                        .placeholder("Page")
                        .padding([7, 10])
                        .text_size(13)
                        .width(300)
                        .style(pick_list_style),
                    next,
                    space().width(Fill),
                    text(if page_count > 0 {
                        format!("Page {} of {}", state.page + 1, page_count)
                    } else {
                        "No pages".to_owned()
                    })
                    .size(12)
                    .color(COLOR_MUTED),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );

            let current = state.pages.get(state.page);
            let preview_area: Element<'_, Message> = match current {
                Some(page) => {
                    if let Some(handle) = &page.handle {
                        container(
                            iced::widget::image(handle.clone())
                                .content_fit(ContentFit::Contain)
                                .width(Fill)
                                .height(Fill),
                        )
                        .width(Fill)
                        .height(Fill)
                        .padding(8)
                        .style(preview_style)
                        .into()
                    } else {
                        let message = page
                            .error
                            .clone()
                            .unwrap_or_else(|| "No preview image for this page.".to_owned());
                        container(
                            text(message)
                                .size(13)
                                .color(COLOR_DANGER)
                                .width(Fill)
                                .wrapping(Wrapping::WordOrGlyph),
                        )
                        .center(Fill)
                        .into()
                    }
                }
                None => placeholder(
                    "No preview yet",
                    "Press Create layouts to generate the preview pages.",
                ),
            };
            panel = panel.push(preview_area);

            let metadata = match current {
                Some(page) => match &page.info {
                    Some(info) => format!(
                        "{} · Sheet {:02}/{:02} · {} pcs · {} · {:.1}% util · edge {} mm",
                        info.group_label,
                        info.sheet_index,
                        info.sheet_count,
                        info.parts,
                        engine_label(&info.engine),
                        info.utilization * 100.0,
                        fmt_num(info.edge_clearance),
                    ),
                    None => format!(
                        "Summary page · {} sheet(s) · {} piece(s) · {:.1}% net utilisation",
                        outcome.layout.total_sheets(),
                        thousands(outcome.layout.total_pieces()),
                        outcome.layout.utilization() * 100.0,
                    ),
                },
                None => "No page selected".to_owned(),
            };
            panel = panel.push(
                text(metadata)
                    .size(12)
                    .color(COLOR_MUTED)
                    .width(Fill)
                    .wrapping(Wrapping::WordOrGlyph),
            );
        }
    } else {
        panel = panel.push(placeholder(
            "No preview yet",
            "Choose a folder of PDMFABEXPORT DXFs and press Create layouts. Summary and sheet pages appear here for inspection.",
        ));
    }

    container(panel)
        .padding(16)
        .style(card_style)
        .width(Fill)
        .height(Fill)
        .into()
}

// ---------------------------------------------------------------------------------------------
// Sheet editor panel (interactive canvas + live clearance / scrap report)
// ---------------------------------------------------------------------------------------------

fn build_editor_panel(state: &App) -> Element<'_, Message> {
    if state.result.is_none() {
        return placeholder(
            "No layout to edit",
            "Run Create layouts first, open a sheet page, then press Edit sheet.",
        );
    }
    let Some(editor) = state.editor.as_ref() else {
        return placeholder("Editor closed", "Open a sheet page and press Edit sheet.");
    };
    let sheet = &editor.sheet;
    let step_label = fmt_num(editor.step_deg);
    let can_undo = !editor.undo.is_empty() && !state.running;
    let can_reset = editor.is_dirty() && !state.running;
    let can_apply = !state.running && editor.is_dirty() && editor.check.valid && !editor.has_drag();
    let has_selection = editor.selected.is_some();

    let title = row![
        text("Sheet editor").size(17).font(heading_font()),
        text(format!(
            "{} · Sheet {:02}/{:02} · {} piece(s)",
            sheet.group_label(),
            sheet.sheet_index,
            sheet.sheet_count,
            sheet.placements.len()
        ))
        .size(12)
        .color(COLOR_MUTED),
        space().width(Fill),
        button(text("Undo").size(12))
            .on_press_maybe(can_undo.then_some(Message::EditorUndo))
            .padding([6, 10])
            .style(secondary_button),
        button(text("Reset").size(12))
            .on_press_maybe(can_reset.then_some(Message::EditorReset))
            .padding([6, 10])
            .style(secondary_button),
        button(text("Cancel").size(12))
            .on_press_maybe((!state.running).then_some(Message::EditorCancel))
            .padding([6, 10])
            .style(secondary_button),
        button(
            text(if state.running {
                "Applying…"
            } else {
                "Apply & regenerate"
            })
            .size(12)
            .font(heading_font())
        )
        .on_press_maybe(can_apply.then_some(Message::EditorApply))
        .padding([6, 12])
        .style(primary_button),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    let rotate_enabled = !state.running && has_selection;
    let toolbar = row![
        button(text(format!("Rotate {step_label}° left")).size(12))
            .on_press_maybe(rotate_enabled.then_some(Message::EditorRotate(1)))
            .padding([5, 9])
            .style(secondary_button),
        button(text(format!("Rotate {step_label}° right")).size(12))
            .on_press_maybe(rotate_enabled.then_some(Message::EditorRotate(-1)))
            .padding([5, 9])
            .style(secondary_button),
        button(text("Fit view").size(12))
            .on_press_maybe((!state.running).then_some(Message::EditorZoom {
                zoom: 1.0,
                centre: [sheet.width / 2.0, sheet.height / 2.0],
            }))
            .padding([5, 9])
            .style(secondary_button),
        text(format!("Zoom ×{:.1}", state.editor_zoom))
            .size(11)
            .color(COLOR_MUTED),
        checkbox(editor.auto_rotate)
            .label("Auto-rotate on drag")
            .on_toggle_maybe(
                (!state.running && !editor.has_drag()).then_some(Message::EditorAutoRotateToggled),
            )
            .size(16)
            .spacing(6)
            .text_size(12)
            .style(checkbox_style),
        space().width(Fill),
        text("Drag a part · empty space to pan · wheel to zoom")
            .size(11)
            .color(COLOR_MUTED),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let program = SheetEditorProgram {
        editor,
        zoom: state.editor_zoom,
        centre: state.editor_centre,
        drag_active: state.editor_pan.is_some() || editor.has_drag(),
    };
    let canvas = iced::widget::Canvas::new(program).width(Fill).height(Fill);
    let canvas_area = container(canvas)
        .padding(4)
        .width(Fill)
        .height(Fill)
        .style(preview_style);
    let side = build_editor_info(editor);
    let main = row![canvas_area, side].spacing(10).height(Fill);
    container(column![title, toolbar, main].spacing(8).height(Fill))
        .padding(16)
        .style(card_style)
        .width(Fill)
        .height(Fill)
        .into()
}

fn info_line<'a>(label: &str, value: String, color: Color) -> Element<'a, Message> {
    row![
        text(label.to_owned())
            .size(11)
            .color(COLOR_MUTED)
            .width(Length::Fixed(96.0)),
        text(value)
            .size(12)
            .color(color)
            .width(Fill)
            .wrapping(Wrapping::WordOrGlyph),
    ]
    .spacing(8)
    .align_y(Alignment::Start)
    .into()
}

fn build_editor_info<'a>(editor: &'a EditorSession) -> Element<'a, Message> {
    let info: &EditorInfo = &editor.info;
    let sheet = &editor.sheet;
    let edge_required = sheet.edge_clearance;
    let gap_required = sheet.gap_mm;
    let edge_ok = info
        .min_edge_mm
        .is_none_or(|value| value + touchup::BOUNDS_TOL_MM >= edge_required);
    let gap_ok = info
        .min_gap_mm
        .is_none_or(|value| value + touchup::GAP_TOL_MM >= gap_required);

    let rejecting = editor.message.as_deref().is_some_and(|message| {
        message.starts_with("Move rejected")
            || message.starts_with("Rotation rejected")
            || message.starts_with("Apply failed")
            || message.starts_with("Fix ")
            || message.starts_with("Release ")
            || message.starts_with("No ")
    });
    let status_good = editor.check.valid && !rejecting;
    let status_text = if let Some(message) = editor.message.as_deref() {
        message.to_owned()
    } else if editor.is_dragging() {
        if editor.check.valid {
            "Dragging — release to place at this valid position.".to_owned()
        } else {
            format!(
                "Invalid position — release reverts the move. {}",
                editor.check.message.clone().unwrap_or_default()
            )
        }
    } else if editor.check.valid {
        "Valid — every edge and part-spacing limit is satisfied.".to_owned()
    } else {
        editor
            .check
            .message
            .clone()
            .unwrap_or_else(|| "Invalid position.".to_owned())
    };
    let status_style: fn(&Theme) -> container::Style = if status_good {
        editor_ok_style
    } else {
        error_style
    };
    let status_banner = container(
        text(status_text)
            .size(12)
            .color(if status_good {
                EDITOR_OK_TEXT
            } else {
                COLOR_DANGER
            })
            .width(Fill)
            .wrapping(Wrapping::WordOrGlyph),
    )
    .padding([8, 10])
    .width(Fill)
    .style(status_style);

    let mut selected_rows: Vec<Element<'_, Message>> = Vec::new();
    if let Some(part) = info.selected_part {
        selected_rows.push(
            text(format!(
                "#{part} · {}",
                info.selected_item.as_deref().unwrap_or("")
            ))
            .size(15)
            .font(heading_font())
            .color(COLOR_INK)
            .into(),
        );
        if let Some(description) = info.selected_description.as_deref() {
            selected_rows.push(
                text(description.to_owned())
                    .size(11)
                    .color(COLOR_MUTED)
                    .width(Fill)
                    .wrapping(Wrapping::WordOrGlyph)
                    .into(),
            );
        }
        if let Some(size) = info.selected_size_mm {
            selected_rows.push(info_line(
                "Size",
                format!("{:.1} × {:.1} mm", size[0], size[1]),
                COLOR_INK,
            ));
        }
        if let Some(rotation) = info.selected_rotation_deg {
            selected_rows.push(info_line(
                "Rotation",
                format!("{rotation:.1}° (step {:.0}°)", editor.step_deg),
                COLOR_INK,
            ));
        }
        if let Some(mirrored) = info.selected_mirrored {
            selected_rows.push(info_line(
                "Mirrored",
                if mirrored { "yes (flat pattern)" } else { "no" }.to_owned(),
                if mirrored { EDITOR_GUIDE } else { COLOR_INK },
            ));
        }
        if let Some(auto) = info.auto_rotation_deg {
            selected_rows.push(info_line(
                "Auto-rotated",
                format!("{auto:+.0}° during drag"),
                EDITOR_GUIDE,
            ));
        }
        if let Some(bbox) = info.selected_bbox {
            let (x, y) = (bbox[0], bbox[1]);
            selected_rows.push(info_line(
                "Position",
                format!("X {x:.2} · Y {y:.2} mm"),
                COLOR_MUTED,
            ));
        }
    } else {
        selected_rows.push(hint(
            "Click a part on the sheet to select it. Parts nested in a cutout move and rotate with their host.",
        ));
    }

    let mut clearance_rows: Vec<Element<'_, Message>> = Vec::new();
    if let Some(edges) = info.edge_distances {
        clearance_rows.push(info_line(
            "Edge (closest)",
            format!(
                "{:.2} / {:.2} mm required",
                info.min_edge_mm.unwrap_or(f64::NAN),
                edge_required
            ),
            if edge_ok {
                EDITOR_OK_TEXT
            } else {
                COLOR_DANGER
            },
        ));
        clearance_rows.push(info_line(
            "Left · Right",
            format!("{:.2} · {:.2} mm", edges.left, edges.right),
            COLOR_INK,
        ));
        clearance_rows.push(info_line(
            "Bottom · Top",
            format!("{:.2} · {:.2} mm", edges.bottom, edges.top),
            COLOR_INK,
        ));
    } else {
        clearance_rows.push(info_line(
            "Sheet edge",
            format!(
                "{:.2} / {:.2} mm required",
                info.min_edge_mm.unwrap_or(f64::NAN),
                edge_required
            ),
            if edge_ok {
                EDITOR_OK_TEXT
            } else {
                COLOR_DANGER
            },
        ));
    }
    let gap_value = match (info.min_gap_mm, info.nearest_part) {
        (Some(value), Some(part)) => {
            format!("{value:.2} mm to #{part} / {gap_required:.2} mm required")
        }
        (Some(value), None) => format!("{value:.2} mm / {gap_required:.2} mm required"),
        (None, _) => "No other part on this sheet".to_owned(),
    };
    clearance_rows.push(info_line(
        "Nearest part",
        gap_value,
        if gap_ok { EDITOR_OK_TEXT } else { COLOR_DANGER },
    ));
    if let Some(snap) = editor.snap_label.as_deref() {
        clearance_rows.push(info_line("Snap", snap.to_owned(), EDITOR_GUIDE));
    } else if editor.is_dragging() {
        clearance_rows.push(hint(
            "Snap: free movement — no edge or gap target within 24 mm of the pointer position.",
        ));
    } else {
        clearance_rows.push(hint(
            "Snap targets: exact stock-edge clearance, stock centre, part alignments and exact gap contact.",
        ));
    }
    clearance_rows.push(hint(if editor.auto_rotate {
        "Auto-rotate is on: if the current orientation cannot be placed while dragging, the allowed rotations are tried and the nearest valid snapped position is used."
    } else {
        "Auto-rotate is off: drag keeps the current orientation; use the rotate buttons to change it."
    }));

    let mut scrap_rows: Vec<Element<'_, Message>> = Vec::new();
    match &info.clean_end {
        Some(remnant) => {
            scrap_rows.push(info_line(
                "Clean end offcut",
                format!(
                    "{} strip {} × {} mm",
                    title_case(&remnant.edge),
                    trim_1(remnant.edge_length_mm),
                    trim_1(remnant.depth_mm)
                ),
                COLOR_INK,
            ));
            scrap_rows.push(info_line(
                "Offcut area",
                format!("{:.2} m² removable", remnant.area_m2),
                COLOR_MUTED,
            ));
        }
        None => scrap_rows.push(hint(
            "No clean full-width or full-length end offcut at least 100 mm deep.",
        )),
    }
    if let Some(scrap) = info.scrap {
        scrap_rows.push(info_line(
            "Largest rectangle",
            format!(
                "{} × {} mm · {:.2} m²",
                trim_1(scrap.rectangle.width_mm),
                trim_1(scrap.rectangle.height_mm),
                scrap.rectangle.area_m2
            ),
            COLOR_INK,
        ));
        scrap_rows.push(info_line(
            "Largest square",
            format!(
                "{} × {} mm · {:.2} m²",
                trim_1(scrap.square.width_mm),
                trim_1(scrap.square.height_mm),
                scrap.square.area_m2
            ),
            COLOR_INK,
        ));
    }
    if editor.sheet.placements.len() > 80 && editor.is_dragging() {
        scrap_rows.push(hint(
            "Scrap measurements refresh when the part is dropped on this large sheet.",
        ));
    }
    scrap_rows.push(hint(
        "Clean scrap is measured on part boxes kept the configured edge clearance away from every part.",
    ));

    let mut content = column![status_banner].spacing(10);
    content = content.push(section_label("SELECTED PART"));
    content = content.push(column(selected_rows).spacing(5));
    content = content.push(rule::horizontal(1));
    content = content.push(section_label("CLEARANCES — LIVE EXACT CHECK"));
    content = content.push(column(clearance_rows).spacing(5));
    content = content.push(rule::horizontal(1));
    content = content.push(section_label("USABLE SCRAP — LIVE"));
    content = content.push(column(scrap_rows).spacing(5));
    content = content.push(rule::horizontal(1));
    content = content.push(section_label("SHEET"));
    content = content.push(info_line(
        "Utilisation",
        format!(
            "{:.1}% · {} piece(s)",
            sheet.utilization() * 100.0,
            sheet.placements.len()
        ),
        COLOR_INK,
    ));
    content = content.push(info_line(
        "Stock",
        format!(
            "{} × {} mm · edge {} · gap {} mm",
            trim_1(sheet.width),
            trim_1(sheet.height),
            trim_1(sheet.edge_clearance),
            trim_1(sheet.gap_mm)
        ),
        COLOR_MUTED,
    ));
    content = content.push(info_line(
        "Undo steps",
        format!("{} committed change(s)", editor.undo.len()),
        COLOR_MUTED,
    ));
    content = content.push(hint(
        "A move or rotation is committed only when the exact check passes; invalid drops and rotations are reverted. Cancel discards edits. Apply re-validates the whole layout and regenerates every output file; source DXFs are never modified.",
    ));
    container(scrollable(content.width(Fill)).width(Fill).height(Fill))
        .width(Length::Fixed(322.0))
        .height(Fill)
        .padding(10)
        .style(report_style_frame)
        .into()
}

fn title_case(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn trim_1(value: f64) -> String {
    let text = format!("{value:.1}");
    if let Some(stripped) = text.strip_suffix(".0") {
        stripped.to_owned()
    } else {
        text
    }
}

// ---- canvas view transform -----------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct EditorView {
    left: f32,
    top: f32,
    scale: f32,
}

fn fit_scale(bounds: Rectangle, sheet: &SheetPlan) -> f64 {
    let pad = 14.0_f64;
    let available_w = (bounds.width as f64 - 2.0 * pad).max(20.0);
    let available_h = (bounds.height as f64 - 2.0 * pad).max(20.0);
    (available_w / sheet.width.max(1.0)).min(available_h / sheet.height.max(1.0))
}

impl EditorView {
    fn new(bounds: Rectangle, sheet: &SheetPlan, zoom: f64, centre: [f64; 2]) -> Self {
        let scale = fit_scale(bounds, sheet) * zoom.clamp(1.0, 12.0);
        let cx = centre[0].clamp(0.0, sheet.width);
        let cy = centre[1].clamp(0.0, sheet.height);
        let left = bounds.width as f64 / 2.0 - cx * scale;
        let top = bounds.height as f64 / 2.0 - (sheet.height - cy) * scale;
        Self {
            left: left as f32,
            top: top as f32,
            scale: scale.max(1e-9) as f32,
        }
    }

    fn to_screen(&self, sheet_height: f64, point: [f64; 2]) -> Point {
        Point::new(
            self.left + point[0] as f32 * self.scale,
            self.top + (sheet_height - point[1]) as f32 * self.scale,
        )
    }

    fn to_sheet(&self, sheet_height: f64, point: [f32; 2]) -> [f64; 2] {
        [
            ((point[0] - self.left) / self.scale) as f64,
            sheet_height - ((point[1] - self.top) / self.scale) as f64,
        ]
    }
}

/// Zooms around the cursor, keeping the sheet point under the pointer fixed.
fn editor_zoom_at(
    editor: &EditorSession,
    zoom: f64,
    centre: [f64; 2],
    bounds: Rectangle,
    local: [f32; 2],
    factor: f64,
) -> (f64, [f64; 2]) {
    let sheet = &editor.sheet;
    let view = EditorView::new(bounds, sheet, zoom, centre);
    let anchor = view.to_sheet(sheet.height, local);
    let new_zoom = (zoom * factor).clamp(1.0, 12.0);
    if new_zoom <= 1.0 + 1e-9 {
        return (1.0, [sheet.width / 2.0, sheet.height / 2.0]);
    }
    let new_scale = fit_scale(bounds, sheet) * new_zoom;
    let cx = anchor[0] - (local[0] as f64 - bounds.width as f64 / 2.0) / new_scale;
    let cy = anchor[1] + (local[1] as f64 - bounds.height as f64 / 2.0) / new_scale;
    (
        new_zoom,
        [cx.clamp(0.0, sheet.width), cy.clamp(0.0, sheet.height)],
    )
}

// ---- canvas program ------------------------------------------------------------------------

#[derive(Clone, PartialEq, Eq)]
struct StaticKey {
    id: u64,
    revision: u64,
    selected: Vec<usize>,
    dynamic: Vec<usize>,
    width: u32,
    height: u32,
    zoom: u64,
    centre_x: u64,
    centre_y: u64,
}

#[derive(Default)]
struct EditorCanvasState {
    cache: canvas::Cache,
    key: RefCell<Option<StaticKey>>,
    order: RefCell<Vec<usize>>,
}

struct SheetEditorProgram<'a> {
    editor: &'a EditorSession,
    zoom: f64,
    centre: [f64; 2],
    drag_active: bool,
}

impl canvas::Program<Message> for SheetEditorProgram<'_> {
    type State = EditorCanvasState;

    fn update(
        &self,
        _state: &mut EditorCanvasState,
        event: &CanvasEvent,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        match event {
            CanvasEvent::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let local = cursor.position_in(bounds)?;
                let view = EditorView::new(bounds, &self.editor.sheet, self.zoom, self.centre);
                let sheet = view.to_sheet(self.editor.sheet.height, [local.x, local.y]);
                Some(
                    canvas::Action::publish(Message::EditorPressed {
                        local: [local.x, local.y],
                        sheet,
                        scale: view.scale as f64,
                    })
                    .and_capture(),
                )
            }
            CanvasEvent::Mouse(mouse::Event::CursorMoved { .. }) => {
                if !self.drag_active {
                    return None;
                }
                let position = cursor.position()?;
                let local = [position.x - bounds.x, position.y - bounds.y];
                let view = EditorView::new(bounds, &self.editor.sheet, self.zoom, self.centre);
                let sheet = view.to_sheet(self.editor.sheet.height, local);
                Some(canvas::Action::publish(Message::EditorMoved { local, sheet }).and_capture())
            }
            CanvasEvent::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if self.drag_active {
                    Some(canvas::Action::publish(Message::EditorReleased).and_capture())
                } else {
                    None
                }
            }
            CanvasEvent::Mouse(mouse::Event::WheelScrolled { delta }) => {
                if !cursor.is_over(bounds) {
                    return None;
                }
                let local = cursor.position_in(bounds)?;
                let lines = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y as f64,
                    mouse::ScrollDelta::Pixels { y, .. } => *y as f64 / 40.0,
                };
                if lines.abs() < 1e-6 {
                    return None;
                }
                let factor = 1.25_f64.powf(lines.clamp(-4.0, 4.0));
                let (zoom, centre) = editor_zoom_at(
                    self.editor,
                    self.zoom,
                    self.centre,
                    bounds,
                    [local.x, local.y],
                    factor,
                );
                Some(canvas::Action::publish(Message::EditorZoom { zoom, centre }).and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &EditorCanvasState,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let selected = self.editor.selected_indices();
        let dynamic = touchup::dynamic_placements(&self.editor.sheet, &selected);
        let key = StaticKey {
            id: self.editor.id,
            revision: self.editor.revision,
            selected: selected.clone(),
            dynamic: dynamic.clone(),
            width: bounds.width.to_bits(),
            height: bounds.height.to_bits(),
            zoom: self.zoom.to_bits(),
            centre_x: self.centre[0].to_bits(),
            centre_y: self.centre[1].to_bits(),
        };
        if state.key.borrow().as_ref() != Some(&key) {
            state.cache.clear();
            *state.order.borrow_mut() = touchup::drawing_order(&self.editor.sheet);
            *state.key.borrow_mut() = Some(key);
        }
        let order = state.order.borrow().clone();
        let static_geometry = state.cache.draw(renderer, bounds.size(), |frame| {
            draw_static_layer(
                frame,
                bounds.size(),
                self.editor,
                self.zoom,
                self.centre,
                &dynamic,
                &order,
            );
        });
        let mut frame = CanvasFrame::new(renderer, bounds.size());
        draw_dynamic_layer(
            &mut frame,
            bounds.size(),
            self.editor,
            self.zoom,
            self.centre,
            &selected,
            &dynamic,
            &order,
        );
        vec![static_geometry, frame.into_geometry()]
    }
}

fn body_font() -> Font {
    Font::with_name("Fira Sans")
}

fn push_ring(
    builder: &mut CanvasPathBuilder,
    view: &EditorView,
    sheet_height: f64,
    ring: &LineString<f64>,
) {
    let mut first = true;
    for coord in &ring.0 {
        let point = view.to_screen(sheet_height, [coord.x, coord.y]);
        if first {
            builder.move_to(point);
            first = false;
        } else {
            builder.line_to(point);
        }
    }
    builder.close();
}

fn ring_path(view: &EditorView, sheet_height: f64, ring: &LineString<f64>) -> CanvasPath {
    CanvasPath::new(|builder| push_ring(builder, view, sheet_height, ring))
}

fn draw_canvas_label(
    frame: &mut EditorFrame,
    content: String,
    center: Point,
    size: f32,
    color: Color,
    background: Option<Color>,
) {
    if let Some(background) = background {
        let width = content.chars().count() as f32 * size * 0.58 + 6.0;
        let height = size + 5.0;
        frame.fill_rectangle(
            Point::new(center.x - width / 2.0, center.y - height / 2.0),
            Size::new(width, height),
            background,
        );
    }
    frame.fill_text(CanvasText {
        content,
        position: center,
        max_width: f32::INFINITY,
        color,
        size: size.into(),
        line_height: LineHeight::Relative(1.1),
        font: body_font(),
        align_x: Alignment::Center.into(),
        align_y: iced::alignment::Vertical::Center,
        shaping: Shaping::Basic,
    });
}

fn draw_dimension(
    frame: &mut EditorFrame,
    view: &EditorView,
    sheet_height: f64,
    from: [f64; 2],
    to: [f64; 2],
    label: String,
) {
    let a = view.to_screen(sheet_height, from);
    let b = view.to_screen(sheet_height, to);
    frame.stroke(
        &CanvasPath::line(a, b),
        canvas::Stroke::default()
            .with_width(1.2)
            .with_color(EDITOR_GUIDE),
    );
    for point in [a, b] {
        frame.fill(
            &CanvasPath::circle(point, 2.2),
            Color::from_rgb8(0xFF, 0xFF, 0xFF),
        );
        frame.stroke(
            &CanvasPath::circle(point, 2.2),
            canvas::Stroke::default()
                .with_width(1.0)
                .with_color(EDITOR_GUIDE),
        );
    }
    let midpoint = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    draw_canvas_label(
        frame,
        label,
        midpoint,
        10.0,
        EDITOR_GUIDE,
        Some(Color::from_rgb8(0xFF, 0xFF, 0xFF)),
    );
}

fn draw_sheet_frame(
    frame: &mut EditorFrame,
    size: Size,
    editor: &EditorSession,
    zoom: f64,
    centre: [f64; 2],
) -> EditorView {
    let sheet = &editor.sheet;
    let height = sheet.height;
    let bounds = Rectangle::new(Point::ORIGIN, size);
    let view = EditorView::new(bounds, sheet, zoom, centre);
    frame.fill_rectangle(Point::ORIGIN, size, EDITOR_BG);
    let sheet_top_left = view.to_screen(height, [0.0, sheet.height]);
    let sheet_bottom_right = view.to_screen(height, [sheet.width, 0.0]);
    let sheet_size = Size::new(
        (sheet_bottom_right.x - sheet_top_left.x).max(1.0),
        (sheet_bottom_right.y - sheet_top_left.y).max(1.0),
    );
    frame.fill_rectangle(sheet_top_left, sheet_size, Color::WHITE);
    frame.stroke_rectangle(
        sheet_top_left,
        sheet_size,
        canvas::Stroke::default()
            .with_width(1.2)
            .with_color(EDITOR_PART_EDGE),
    );
    if sheet.edge_clearance > 0.0 {
        let usable_top_left = view.to_screen(
            height,
            [sheet.edge_clearance, sheet.height - sheet.edge_clearance],
        );
        let usable_bottom_right = view.to_screen(
            height,
            [sheet.width - sheet.edge_clearance, sheet.edge_clearance],
        );
        let mut usable_stroke = canvas::Stroke::default()
            .with_width(1.0)
            .with_color(Color::from_rgba(0.118, 0.4, 0.839, 0.55));
        usable_stroke.line_dash = canvas::LineDash {
            segments: &[5.0, 4.0],
            offset: 0,
        };
        frame.stroke_rectangle(
            usable_top_left,
            Size::new(
                (usable_bottom_right.x - usable_top_left.x).max(1.0),
                (usable_bottom_right.y - usable_top_left.y).max(1.0),
            ),
            usable_stroke,
        );
    }
    draw_canvas_label(
        frame,
        format!(
            "{} · {} piece(s) · edge {} mm · gap {} mm",
            sheet.group_label(),
            sheet.placements.len(),
            trim_1(sheet.edge_clearance),
            trim_1(sheet.gap_mm)
        ),
        Point::new(size.width / 2.0, 14.0),
        11.0,
        COLOR_MUTED,
        None,
    );
    view
}

fn draw_part_shape(
    frame: &mut EditorFrame,
    view: &EditorView,
    height: f64,
    placement: &SheetPlacement,
    selected: bool,
    invalid_selection: bool,
) {
    let fill = if selected {
        if invalid_selection {
            EDITOR_INVALID_FILL
        } else {
            EDITOR_SELECTED_FILL
        }
    } else {
        EDITOR_PART_FILL
    };
    let edge = if selected {
        if invalid_selection {
            EDITOR_INVALID_EDGE
        } else {
            EDITOR_SELECTED_EDGE
        }
    } else {
        EDITOR_PART_EDGE
    };
    frame.fill(&ring_path(view, height, placement.polygon.exterior()), fill);
    for hole in placement.polygon.interiors() {
        frame.fill(&ring_path(view, height, hole), Color::WHITE);
    }
    let outline = CanvasPath::new(|builder| {
        push_ring(builder, view, height, placement.polygon.exterior());
        for ring in placement.polygon.interiors() {
            push_ring(builder, view, height, ring);
        }
    });
    frame.stroke(
        &outline,
        canvas::Stroke::default()
            .with_width(if selected { 2.2 } else { 1.0 })
            .with_color(edge),
    );
}

fn draw_part_label(
    frame: &mut EditorFrame,
    view: &EditorView,
    height: f64,
    placement: &SheetPlacement,
    selected: bool,
) {
    let top_left = view.to_screen(height, [placement.bbox[0], placement.bbox[3]]);
    let bottom_right = view.to_screen(height, [placement.bbox[2], placement.bbox[1]]);
    let pixel_width = bottom_right.x - top_left.x;
    let pixel_height = bottom_right.y - top_left.y;
    if !selected && (pixel_width < 14.0 || pixel_height < 9.0) {
        return;
    }
    let center = Point::new(
        (top_left.x + bottom_right.x) / 2.0,
        (top_left.y + bottom_right.y) / 2.0,
    );
    let label_size = if selected {
        11.5
    } else if pixel_width < 24.0 || pixel_height < 14.0 {
        8.5
    } else {
        10.0
    };
    draw_canvas_label(
        frame,
        if placement.mirrored {
            format!("#{}M", placement.part_no)
        } else {
            format!("#{}", placement.part_no)
        },
        center,
        label_size,
        if selected {
            EDITOR_SELECTED_EDGE
        } else {
            COLOR_INK
        },
        None,
    );
}

/// Cached layer: background, stock outline, usable boundary, all parts outside
/// the current selection/dynamic set and their labels.  It is reused for every
/// drag frame; only the selected part and guides are redrawn live.
fn draw_static_layer(
    frame: &mut EditorFrame,
    size: Size,
    editor: &EditorSession,
    zoom: f64,
    centre: [f64; 2],
    dynamic: &[usize],
    order: &[usize],
) {
    let view = draw_sheet_frame(frame, size, editor, zoom, centre);
    let sheet = &editor.sheet;
    let height = sheet.height;
    let dynamic_set: HashSet<usize> = dynamic.iter().copied().collect();
    for &index in order {
        if dynamic_set.contains(&index) {
            continue;
        }
        draw_part_shape(frame, &view, height, &sheet.placements[index], false, false);
    }
    for &index in order {
        if dynamic_set.contains(&index) {
            continue;
        }
        draw_part_label(frame, &view, height, &sheet.placements[index], false);
    }
}

fn draw_dynamic_layer(
    frame: &mut EditorFrame,
    size: Size,
    editor: &EditorSession,
    zoom: f64,
    centre: [f64; 2],
    selected: &[usize],
    dynamic: &[usize],
    order: &[usize],
) {
    let sheet = &editor.sheet;
    let height = sheet.height;
    let bounds = Rectangle::new(Point::ORIGIN, size);
    let view = EditorView::new(bounds, sheet, zoom, centre);
    let selected_set: HashSet<usize> = selected.iter().copied().collect();
    let dynamic_set: HashSet<usize> = dynamic.iter().copied().collect();
    let invalid_selection = !editor.check.valid && !selected_set.is_empty();
    for &index in order {
        if !dynamic_set.contains(&index) {
            continue;
        }
        draw_part_shape(
            frame,
            &view,
            height,
            &sheet.placements[index],
            selected_set.contains(&index),
            invalid_selection,
        );
    }
    for &index in order {
        if !dynamic_set.contains(&index) {
            continue;
        }
        draw_part_label(
            frame,
            &view,
            height,
            &sheet.placements[index],
            selected_set.contains(&index),
        );
    }
    if selected_set.is_empty() {
        return;
    }
    if let Some(edges) = editor.info.edge_distances {
        let left = edges.left;
        let bottom = edges.bottom;
        let right = sheet.width - edges.right;
        let top = sheet.height - edges.top;
        // Place dimension labels a quarter of the way along the edge so they
        // do not sit on the part-number column at the part centre.
        let label_x = left + (right - left) * 0.25;
        let label_y = bottom + (top - bottom) * 0.25;
        let bbox_top_left = view.to_screen(height, [left, top]);
        let bbox_bottom_right = view.to_screen(height, [right, bottom]);
        let mut bbox_stroke = canvas::Stroke::default()
            .with_width(1.0)
            .with_color(Color::from_rgba(0.118, 0.4, 0.839, 0.75));
        bbox_stroke.line_dash = canvas::LineDash {
            segments: &[4.0, 3.0],
            offset: 0,
        };
        frame.stroke_rectangle(
            bbox_top_left,
            Size::new(
                (bbox_bottom_right.x - bbox_top_left.x).max(1.0),
                (bbox_bottom_right.y - bbox_top_left.y).max(1.0),
            ),
            bbox_stroke,
        );
        draw_dimension(
            frame,
            &view,
            height,
            [0.0, label_y],
            [left, label_y],
            format!("L {left:.2}"),
        );
        draw_dimension(
            frame,
            &view,
            height,
            [right, label_y],
            [sheet.width, label_y],
            format!("R {:.2}", edges.right),
        );
        draw_dimension(
            frame,
            &view,
            height,
            [label_x, 0.0],
            [label_x, bottom],
            format!("B {bottom:.2}"),
        );
        draw_dimension(
            frame,
            &view,
            height,
            [label_x, top],
            [label_x, sheet.height],
            format!("T {:.2}", edges.top),
        );
    }
    if let (Some(nearest), Some(closest), Some(selected_part)) = (
        editor.info.nearest_part,
        editor.info.closest,
        editor.info.selected_part,
    ) {
        if let Some(other) = sheet
            .placements
            .iter()
            .find(|placement| placement.part_no == nearest)
        {
            frame.stroke(
                &ring_path(&view, height, other.polygon.exterior()),
                canvas::Stroke::default()
                    .with_width(2.0)
                    .with_color(EDITOR_NEAREST),
            );
        }
        let a = view.to_screen(height, closest.selected);
        let b = view.to_screen(height, closest.other);
        frame.stroke(
            &CanvasPath::line(a, b),
            canvas::Stroke::default()
                .with_width(1.6)
                .with_color(EDITOR_NEAREST),
        );
        for point in [a, b] {
            frame.fill(&CanvasPath::circle(point, 3.0), EDITOR_NEAREST);
        }
        let mut midpoint = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        let span = (a.x - b.x).abs().max((a.y - b.y).abs());
        if span < 40.0 {
            midpoint.x += 64.0;
            midpoint.y -= 28.0;
        } else if (a.x - b.x).abs() >= (a.y - b.y).abs() {
            midpoint.y -= 12.0;
        } else {
            midpoint.x += 14.0;
        }
        draw_canvas_label(
            frame,
            format!(
                "{:.2} mm · #{selected_part} to #{nearest}",
                editor.info.min_gap_mm.unwrap_or(closest.distance_mm)
            ),
            midpoint,
            10.0,
            EDITOR_NEAREST,
            Some(Color::from_rgb8(0xFF, 0xFF, 0xFF)),
        );
    }
}

fn build_footer(state: &App) -> Element<'_, Message> {
    let footer = column![
        row![
            progress_bar(0.0..=1.0, state.progress)
                .girth(9)
                .length(Fill)
                .style(progress_style),
            text(format!("{:>3.0}%", state.progress * 100.0))
                .size(12)
                .color(COLOR_MUTED)
                .width(44),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
        row![
            text(state.status.as_str())
                .size(12)
                .color(COLOR_INK)
                .width(Fill)
                .wrapping(Wrapping::WordOrGlyph),
            text(format!("{} · {:.1} s", state.stage, state.elapsed_s))
                .size(11)
                .color(COLOR_MUTED),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    ]
    .spacing(6);
    container(footer)
        .padding([10, 14])
        .style(card_style)
        .width(Fill)
        .into()
}

// ---------------------------------------------------------------------------------------------
// Small view helpers
// ---------------------------------------------------------------------------------------------

fn card<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .padding(14)
        .width(Fill)
        .style(card_style)
        .into()
}

fn section_label<'a>(label: &str) -> Element<'a, Message> {
    text(label.to_owned())
        .size(11)
        .font(heading_font())
        .color(COLOR_MUTED)
        .into()
}

fn hint<'a>(message: &str) -> Element<'a, Message> {
    text(message.to_owned())
        .size(11)
        .color(COLOR_MUTED)
        .width(Fill)
        .wrapping(Wrapping::WordOrGlyph)
        .into()
}

fn stat<'a>(label: &str, value: String) -> Element<'a, Message> {
    container(
        column![
            text(label.to_owned())
                .size(9.5)
                .font(heading_font())
                .color(COLOR_MUTED),
            text(value).size(18).font(heading_font()).color(COLOR_INK),
        ]
        .spacing(1),
    )
    .padding([6, 7])
    .width(Fill)
    .style(stat_style)
    .into()
}

fn placeholder<'a>(title: &str, message: &str) -> Element<'a, Message> {
    container(
        column![
            text(title.to_owned())
                .size(17)
                .font(heading_font())
                .color(COLOR_INK),
            text(message.to_owned())
                .size(13)
                .color(COLOR_MUTED)
                .width(Fill)
                .wrapping(Wrapping::WordOrGlyph),
        ]
        .spacing(6)
        .align_x(Alignment::Center)
        .max_width(520.0),
    )
    .center(Fill)
    .into()
}

// ---------------------------------------------------------------------------------------------
// Styles (flat cards: no drop shadows)
// ---------------------------------------------------------------------------------------------

fn heading_font() -> Font {
    Font {
        weight: iced::font::Weight::Bold,
        ..Font::with_name("Fira Sans")
    }
}

fn card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::WHITE)),
        border: Border {
            color: COLOR_GRID,
            width: 1.0,
            radius: border::radius(10),
        },
        ..container::Style::default()
    }
}

fn header_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(COLOR_BAND)),
        text_color: Some(Color::WHITE),
        border: border::rounded(12),
        ..container::Style::default()
    }
}

fn warning_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(COLOR_WARN_BG)),
        text_color: Some(COLOR_INK),
        border: Border {
            color: COLOR_WARN_BORDER,
            width: 1.0,
            radius: border::radius(10),
        },
        ..container::Style::default()
    }
}

fn stat_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(COLOR_STAT_BG)),
        text_color: Some(COLOR_INK),
        border: Border {
            color: COLOR_STAT_BORDER,
            width: 1.0,
            radius: border::radius(8),
        },
        ..container::Style::default()
    }
}

fn preview_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(COLOR_PREVIEW)),
        border: Border {
            color: COLOR_GRID,
            width: 1.0,
            radius: border::radius(8),
        },
        ..container::Style::default()
    }
}

fn report_style_frame(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::WHITE)),
        border: Border {
            color: COLOR_GRID,
            width: 1.0,
            radius: border::radius(8),
        },
        ..container::Style::default()
    }
}

fn error_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(0xFD, 0xEC, 0xEC))),
        text_color: Some(COLOR_DANGER),
        border: Border {
            color: Color::from_rgb8(0xF3, 0xB8, 0xB8),
            width: 1.0,
            radius: border::radius(8),
        },
        ..container::Style::default()
    }
}

fn editor_ok_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(EDITOR_OK_BG)),
        text_color: Some(EDITOR_OK_TEXT),
        border: Border {
            color: EDITOR_OK_BORDER,
            width: 1.0,
            radius: border::radius(8),
        },
        ..container::Style::default()
    }
}

fn pill_style(kind: PillKind) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(match kind {
            PillKind::Ready => Color::from_rgba(1.0, 1.0, 1.0, 0.14),
            PillKind::Running => Color::from_rgba(1.0, 1.0, 1.0, 0.24),
            PillKind::Editing => Color::from_rgb8(0xD9, 0x77, 0x06),
            PillKind::Done => COLOR_SUCCESS,
            PillKind::Failed => COLOR_DANGER,
        })),
        text_color: Some(Color::WHITE),
        border: border::rounded(20),
        ..container::Style::default()
    }
}

fn primary_button(theme: &Theme, status: button::Status) -> button::Style {
    let palette = theme.extended_palette();
    let active = button::Style {
        background: Some(Background::Color(palette.primary.base.color)),
        text_color: palette.primary.base.text,
        border: border::rounded(8),
        shadow: Shadow::default(),
        snap: true,
    };
    match status {
        button::Status::Active => active,
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(palette.primary.strong.color)),
            ..active
        },
        button::Status::Pressed => button::Style {
            background: Some(Background::Color(palette.primary.strong.color)),
            text_color: palette.primary.strong.text,
            ..active
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(palette.background.strong.color)),
            text_color: palette.background.strong.text,
            ..active
        },
    }
}

fn secondary_button(theme: &Theme, status: button::Status) -> button::Style {
    let palette = theme.extended_palette();
    let active = button::Style {
        background: Some(Background::Color(palette.background.base.color)),
        text_color: palette.background.base.text,
        border: Border {
            color: palette.background.strong.color,
            width: 1.0,
            radius: border::radius(8),
        },
        shadow: Shadow::default(),
        snap: true,
    };
    match status {
        button::Status::Active => active,
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(palette.background.weak.color)),
            ..active
        },
        button::Status::Pressed => button::Style {
            background: Some(Background::Color(palette.background.strong.color)),
            ..active
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(palette.background.weak.color)),
            text_color: palette.background.weak.text,
            border: Border {
                color: palette.background.weak.color,
                ..active.border
            },
            ..active
        },
    }
}

fn input_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let palette = theme.extended_palette();
    let base = text_input::Style {
        background: Background::Color(palette.background.base.color),
        border: Border {
            color: palette.background.strong.color,
            width: 1.0,
            radius: border::radius(8),
        },
        icon: palette.background.weak.text,
        placeholder: palette.background.weak.text,
        value: palette.background.base.text,
        selection: palette.primary.weak.color,
    };
    match status {
        text_input::Status::Active => base,
        text_input::Status::Hovered => text_input::Style {
            border: Border {
                color: palette.background.base.text,
                ..base.border
            },
            ..base
        },
        text_input::Status::Focused { .. } => text_input::Style {
            border: Border {
                color: palette.primary.base.color,
                width: 2.0,
                ..base.border
            },
            ..base
        },
        text_input::Status::Disabled => text_input::Style {
            background: Background::Color(palette.background.weak.color),
            border: Border {
                color: palette.background.strong.color,
                ..base.border
            },
            ..base
        },
    }
}

fn checkbox_style(theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let palette = theme.extended_palette();
    let is_checked = match status {
        checkbox::Status::Active { is_checked }
        | checkbox::Status::Hovered { is_checked }
        | checkbox::Status::Disabled { is_checked } => is_checked,
    };
    checkbox::Style {
        background: if is_checked {
            Background::Color(palette.primary.base.color)
        } else {
            Background::Color(palette.background.base.color)
        },
        icon_color: palette.primary.base.text,
        border: Border {
            color: if is_checked {
                palette.primary.base.color
            } else {
                palette.background.strong.color
            },
            width: 1.0,
            radius: border::radius(5),
        },
        text_color: Some(palette.background.base.text),
    }
}

fn pick_list_style(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let palette = theme.extended_palette();
    let active = pick_list::Style {
        text_color: palette.background.base.text,
        placeholder_color: palette.background.weak.text,
        handle_color: palette.background.weak.text,
        background: Background::Color(palette.background.base.color),
        border: Border {
            color: palette.background.strong.color,
            width: 1.0,
            radius: border::radius(8),
        },
    };
    match status {
        pick_list::Status::Active => active,
        pick_list::Status::Hovered => pick_list::Style {
            border: Border {
                color: palette.background.base.text,
                ..active.border
            },
            ..active
        },
        pick_list::Status::Opened { .. } => pick_list::Style {
            border: Border {
                color: palette.primary.base.color,
                ..active.border
            },
            ..active
        },
    }
}

fn progress_style(theme: &Theme) -> progress_bar::Style {
    let palette = theme.extended_palette();
    progress_bar::Style {
        background: Background::Color(palette.background.strong.color),
        bar: Background::Color(palette.primary.base.color),
        border: border::rounded(6),
    }
}

// ---------------------------------------------------------------------------------------------
// Formatting / OS helpers
// ---------------------------------------------------------------------------------------------

/// Copy the current run's DXF sheet set into a new timestamped folder under `destination` and
/// write a short manifest describing the stock outline and sheet list.  The generated DXFs are
/// copied unchanged (so the chosen stock-outline mode is preserved).
fn export_dxf_set(outcome: &RunOutcome, destination: &Path) -> Result<(PathBuf, usize), String> {
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let mut target = destination.join(format!("LaserNest_DXF_{stamp}"));
    let mut suffix = 2;
    while target.exists() {
        target = destination.join(format!("LaserNest_DXF_{stamp}_{suffix}"));
        suffix += 1;
    }
    std::fs::create_dir_all(&target)
        .map_err(|error| format!("Cannot create {}: {error}", target.display()))?;
    let mut files: Vec<PathBuf> = std::fs::read_dir(&outcome.paths.dxf_dir)
        .map_err(|error| format!("Cannot read {}: {error}", outcome.paths.dxf_dir.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("dxf"))
        })
        .collect();
    files.sort_by_key(|path| path.file_name().map(|name| name.to_os_string()));
    let mut copied = 0usize;
    for file in &files {
        let Some(name) = file.file_name() else {
            continue;
        };
        std::fs::copy(file, target.join(name))
            .map_err(|error| format!("Cannot copy {}: {error}", file.display()))?;
        copied += 1;
    }
    let config = &outcome.layout.config;
    let mut manifest = String::new();
    manifest.push_str("LaserNest DXF sheet export\n");
    manifest.push_str(&format!("Generated: {}\n", outcome.generated_at));
    manifest.push_str(&format!(
        "Source folder: {}\n",
        outcome.layout.source_folder.display()
    ));
    manifest.push_str(&format!(
        "Stock: {:.0} x {:.0} mm\n",
        config.stock_width, config.stock_length
    ));
    manifest.push_str(&format!(
        "Stock outline: {}\n",
        outcome
            .stock_border
            .description(config.stock_width, config.stock_length)
    ));
    manifest.push_str(&format!("Sheets: {copied}\n"));
    manifest.push_str(
        "Parts and part cut contours are on layer 0. The stock outline, when present, is a closed rectangle; its layer and inclusion are stated above.\n\n",
    );
    manifest.push_str("Sheets in this export:\n");
    for sheet in &outcome.layout.sheets {
        manifest.push_str(&format!(
            "- {} — {} {} mm, sheet {:02}/{:02}, {} piece(s)\n",
            sheet.filename(),
            sheet.material,
            fmt_num(sheet.thickness_mm),
            sheet.sheet_index,
            sheet.sheet_count,
            sheet.placements.len()
        ));
    }
    std::fs::write(target.join("DXF_README.txt"), manifest)
        .map_err(|error| format!("Cannot write DXF manifest: {error}"))?;
    Ok((target, copied))
}

fn open_in_shell(path: &Path) {
    #[cfg(target_os = "windows")]
    let program = "explorer.exe";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";

    if let Err(error) = std::process::Command::new(program).arg(path).spawn() {
        eprintln!("failed to open {} with {program}: {error}", path.display());
    }
}

/// Only digits and a single decimal point survive typing; validation still runs on Create.
fn filter_decimal(input: &str) -> String {
    let mut seen_dot = false;
    input
        .chars()
        .filter(|character| {
            if *character == '.' {
                if seen_dot {
                    false
                } else {
                    seen_dot = true;
                    true
                }
            } else {
                character.is_ascii_digit()
            }
        })
        .collect()
}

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

fn fmt_mm(value: Option<f64>) -> String {
    match value {
        None => "—".to_owned(),
        Some(value) => format!("{value:.2} mm").replace(".00 mm", " mm"),
    }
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

/// Friendly engine names for display (mirrors the preview renderer).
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
        "true-shape (staircase comb)" => "True-shape (staircase comb)".to_owned(),
        other => other.to_owned(),
    }
}

// ---------------------------------------------------------------------------------------------
// Unit tests for logic that does not need to open a window
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LayoutMetrics;
    use crate::pipeline::OutputPaths;
    use serde_json::Value;

    fn dummy_page(index: usize) -> PageState {
        PageState {
            label: format!("Page {index}"),
            path: PathBuf::from(format!("page-{index}.png")),
            handle: None,
            error: None,
            info: None,
        }
    }

    fn dummy_outcome() -> RunOutcome {
        RunOutcome {
            layout: crate::model::LayoutResult {
                config: LayoutConfig::default(),
                source_folder: PathBuf::from("source"),
                output_folder: PathBuf::from("out"),
                specs: Vec::new(),
                sheets: Vec::new(),
                groups: Vec::new(),
                metrics: LayoutMetrics {
                    min_clearance_mm: None,
                    min_edge_margin_mm: None,
                    nested_parts: 0,
                    nested_island_files: Vec::new(),
                },
                elapsed_s: 0.1,
            },
            paths: OutputPaths {
                output_folder: PathBuf::from("out"),
                dxf_dir: PathBuf::from("out/dxf"),
                previews_dir: PathBuf::from("out/previews"),
                packing_report: PathBuf::from("out/packing_report.csv"),
                sheet_summary: PathBuf::from("out/sheet_summary.csv"),
                summary_txt: PathBuf::from("out/summary.txt"),
                run_info_json: PathBuf::from("out/run_info.json"),
                preview_pdf: PathBuf::from("out/LaserNest_Preview.pdf"),
            },
            previews: Vec::new(),
            pages: Value::Array(Vec::new()),
            summary_text: "summary".to_owned(),
            group_details: Vec::new(),
            warnings: vec!["nested islands".to_owned()],
            generated_at: "2026-01-01 00:00:00".to_owned(),
            elapsed_s: 0.1,
            stock_border: StockBorderMode::Cut,
        }
    }

    #[test]
    fn decimal_filter_keeps_digits_and_a_single_dot() {
        assert_eq!(filter_decimal("1.2.3 mm"), "1.23");
        assert_eq!(filter_decimal("-5"), "5");
        assert_eq!(filter_decimal("abc"), "");
        assert_eq!(filter_decimal("12.5"), "12.5");
        assert_eq!(filter_decimal("10"), "10");
    }

    #[test]
    fn prev_next_clamp_at_both_ends_and_picker_selection_is_bounded() {
        let mut app = App::new();
        assert_eq!(app.page, 0);
        // No pages: stepping is a no-op.
        app.step_page(1);
        assert_eq!(app.page, 0);
        app.step_page(-1);
        assert_eq!(app.page, 0);

        app.pages = vec![dummy_page(0), dummy_page(1), dummy_page(2)];
        app.step_page(-1);
        assert_eq!(app.page, 0, "Prev at the first page must stay put");
        app.step_page(1);
        assert_eq!(app.page, 1);
        app.step_page(1);
        assert_eq!(app.page, 2);
        app.step_page(1);
        assert_eq!(app.page, 2, "Next at the last page must stay put");
        app.step_page(-1);
        assert_eq!(app.page, 1);
        // Picker selection.
        app.select_page(2);
        assert_eq!(app.page, 2);
        app.select_page(2);
        assert_eq!(app.page, 2);
        app.select_page(99);
        assert_eq!(app.page, 2, "out-of-range picker index is ignored");
        app.select_page(0);
        assert_eq!(app.page, 0);
    }

    #[test]
    fn page_choice_from_autorun_env_is_one_based_and_clamped() {
        assert_eq!(parse_page_choice(None, 5, true), 0);
        assert_eq!(parse_page_choice(Some("summary"), 5, true), 0);
        assert_eq!(parse_page_choice(Some("1"), 5, true), 0);
        assert_eq!(parse_page_choice(Some("2"), 5, true), 1);
        assert_eq!(parse_page_choice(Some("5"), 5, true), 4);
        assert_eq!(parse_page_choice(Some("99"), 5, true), 4);
        assert_eq!(parse_page_choice(Some("first"), 5, true), 1);
        assert_eq!(parse_page_choice(Some("last"), 5, true), 4);
        assert_eq!(parse_page_choice(Some("bogus"), 5, true), 0);
        assert_eq!(parse_page_choice(Some("2"), 0, true), 0);
        // Outside autorun mode the env value is ignored entirely.
        assert_eq!(parse_page_choice(Some("2"), 5, false), 0);
    }

    #[test]
    fn changing_source_clears_stale_result_but_keeps_settings() {
        let mut app = App::new();
        app.source = "C:\\old".to_owned();
        app.result = Some(Arc::new(dummy_outcome()));
        app.pages = vec![dummy_page(0), dummy_page(1)];
        app.page = 1;
        app.progress = 1.0;
        app.edge_clearance = "12".to_owned();

        let _ = App::update(&mut app, Message::SourceChanged("C:\\new".to_owned()));
        assert_eq!(app.source, "C:\\new");
        assert!(
            app.result.is_none(),
            "stale result is cleared when the source changes"
        );
        assert!(app.pages.is_empty());
        assert_eq!(app.page, 0);
        assert_eq!(app.progress, 0.0);
        assert_eq!(app.edge_clearance, "12", "settings are kept");
    }

    #[test]
    fn source_change_is_ignored_while_running() {
        let mut app = App::new();
        app.source = "C:\\old".to_owned();
        app.running = true;
        let _ = App::update(&mut app, Message::SourceChanged("C:\\new".to_owned()));
        assert_eq!(app.source, "C:\\old");
    }

    #[test]
    fn mirror_setting_reaches_the_layout_config_and_is_locked_while_running() {
        let dir =
            std::env::temp_dir().join(format!("lasernest-mirror-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("dummy.dxf"), b"0\nEOF\n").unwrap();
        let mut app = App::new();
        app.source = dir.display().to_string();
        assert!(
            app.validate().expect("default form").allow_mirror,
            "mirroring is on by default"
        );
        app.allow_mirror = false;
        assert!(
            !app.validate().expect("mirror off").allow_mirror,
            "the checkbox must reach LayoutConfig"
        );
        app.running = true;
        let _ = App::update(&mut app, Message::MirrorToggled(true));
        assert!(!app.allow_mirror, "running jobs lock the setting");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validation_failure_does_not_start_a_run() {
        let mut app = App::new();
        app.source = "C:\\definitely\\missing\\folder\\for-lasernest-test".to_owned();
        let _ = App::update(&mut app, Message::Create);
        assert!(!app.running, "invalid form must not spawn a worker");
        assert!(app.error.is_some());
        assert!(app.result.is_none());
    }

    #[test]
    fn mm_and_thousands_formatting() {
        assert_eq!(fmt_num(2.0), "2");
        assert_eq!(fmt_num(1.5), "1.5");
        assert_eq!(fmt_mm(None), "—");
        assert_eq!(fmt_mm(Some(10.0)), "10 mm");
        assert_eq!(fmt_mm(Some(3.25)), "3.25 mm");
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(1234), "1,234");
        assert_eq!(thousands(1234567), "1,234,567");
    }

    #[test]
    fn export_dxf_set_copies_all_sheets_and_writes_manifest() {
        let base =
            std::env::temp_dir().join(format!("lasernest-dxf-export-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dxf_dir = base.join("out").join("dxf");
        std::fs::create_dir_all(&dxf_dir).unwrap();
        std::fs::write(
            dxf_dir.join("LaserNest_1mm_S235JR_Sheet_01_of_02.dxf"),
            b"sheet 1",
        )
        .unwrap();
        std::fs::write(
            dxf_dir.join("LaserNest_1mm_S235JR_Sheet_02_of_02.dxf"),
            b"sheet 2",
        )
        .unwrap();
        std::fs::write(dxf_dir.join("notes.txt"), b"not a dxf").unwrap();

        let mut outcome = dummy_outcome();
        outcome.paths.dxf_dir = dxf_dir;
        outcome.stock_border = StockBorderMode::Reference;
        let destination = base.join("handoff");
        std::fs::create_dir_all(&destination).unwrap();

        let (first, copied) = export_dxf_set(&outcome, &destination).expect("export DXF set");
        assert_eq!(copied, 2, "only DXF files are copied");
        assert_eq!(first.parent(), Some(destination.as_path()));
        assert!(first
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("LaserNest_DXF_"));
        assert_eq!(
            std::fs::read(first.join("LaserNest_1mm_S235JR_Sheet_01_of_02.dxf")).unwrap(),
            b"sheet 1"
        );
        assert_eq!(
            std::fs::read(first.join("LaserNest_1mm_S235JR_Sheet_02_of_02.dxf")).unwrap(),
            b"sheet 2"
        );
        assert!(
            !first.join("notes.txt").exists(),
            "non-DXF files are not exported"
        );
        let manifest = std::fs::read_to_string(first.join("DXF_README.txt")).unwrap();
        assert!(manifest.contains("Stock: 1500 x 3000 mm"), "{manifest}");
        assert!(
            manifest.contains(
                "Stock outline: closed 1500 x 3000 mm stock outline on reference layer STOCK"
            ),
            "{manifest}"
        );
        assert!(manifest.contains("Sheets: 2"), "{manifest}");

        let (second, _) = export_dxf_set(&outcome, &destination).expect("second export");
        assert_ne!(
            second, first,
            "a second export must not overwrite the first"
        );
        assert!(second.is_dir() && first.is_dir());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn engine_labels_cover_pipeline_names() {
        assert_eq!(engine_label("envelope"), "Envelope");
        assert_eq!(engine_label("envelope+holes"), "Envelope + hole nesting");
        assert_eq!(
            engine_label("true-shape (NFP)"),
            "True-shape (u-nesting NFP)"
        );
        assert_eq!(
            engine_label("true-shape (BLF)"),
            "True-shape (u-nesting BLF)"
        );
        assert_eq!(
            engine_label("true-shape (staircase comb)"),
            "True-shape (staircase comb)"
        );
        assert_eq!(engine_label("custom"), "custom");
        assert_eq!(
            engine_label("envelope + manual touch-up"),
            "Envelope + manual touch-up"
        );
    }

    fn dummy_editor_outcome() -> RunOutcome {
        use crate::model::{GroupSummary, PartGeometry, PartSpec, SheetPlacement, SheetPlan};
        use geo::{Coord, LineString, Polygon};

        fn rect(x: f64, y: f64) -> LineString<f64> {
            LineString::new(vec![
                Coord { x, y },
                Coord { x: x + 20.0, y },
                Coord {
                    x: x + 20.0,
                    y: y + 20.0,
                },
                Coord { x, y: y + 20.0 },
                Coord { x, y },
            ])
        }

        let polygon = Polygon::new(rect(0.0, 0.0), vec![]);
        let spec = PartSpec {
            source: PathBuf::from("10001_Test_1mm_S235JR_2stk.dxf"),
            item: "10001".into(),
            description: "Test".into(),
            material: "S235JR".into(),
            source_material: "S235JR".into(),
            thickness_mm: 1.0,
            quantity: 2,
            geometry: PartGeometry {
                material: polygon.clone(),
                silhouette: polygon,
                net_area: 400.0,
                width: 20.0,
                height: 20.0,
                primitives: Vec::new(),
                has_nested_islands: false,
            },
            source_sha256: String::new(),
            index: 0,
            orientation_correction_deg: 0.0,
        };
        let placement = |part_no: usize, x: f64, y: f64, copy_index: usize| SheetPlacement {
            spec_index: 0,
            copy_index,
            x,
            y,
            rotation_deg: 0.0,
            mirrored: false,
            polygon: Polygon::new(rect(x, y), vec![]),
            bbox: [x, y, x + 20.0, y + 20.0],
            inside_hole: false,
            part_no,
        };
        let sheet = SheetPlan {
            material: "S235JR".into(),
            thickness_mm: 1.0,
            sheet_index: 1,
            sheet_count: 1,
            width: 200.0,
            height: 200.0,
            edge_clearance: 10.0,
            gap_mm: 1.0,
            engine: "test".into(),
            placements: vec![placement(1, 10.0, 10.0, 0), placement(2, 120.0, 10.0, 1)],
        };
        let mut outcome = dummy_outcome();
        outcome.layout.specs = vec![spec];
        outcome.layout.sheets = vec![sheet.clone()];
        outcome.layout.groups = vec![GroupSummary {
            material: "S235JR".into(),
            thickness_mm: 1.0,
            pieces: 2,
            sheets: 1,
            net_area: sheet.parts_area(),
            stock_area: sheet.sheet_area(),
            engine: "test".into(),
            elapsed_s: 0.0,
            nested_parts: 0,
            notes: String::new(),
        }];
        outcome
    }

    #[test]
    fn editor_opens_on_a_sheet_page_and_locks_the_form_until_cancelled() {
        let mut app = App::new();
        app.result = Some(Arc::new(dummy_editor_outcome()));
        app.pages = vec![dummy_page(0), dummy_page(1)];
        app.page = 1;
        let _ = App::update(&mut app, Message::EnterEditor);
        assert!(app.editor.is_some(), "sheet page must open the editor");
        assert_eq!(app.editor.as_ref().unwrap().sheet_index, 0);
        let _ = App::update(&mut app, Message::EditorAutoRotateToggled(false));
        assert!(!app.editor.as_ref().unwrap().auto_rotate);
        let _ = App::update(&mut app, Message::SourceChanged("C:\\other".to_owned()));
        assert!(app.source.is_empty(), "form is locked while editing");
        let _ = App::update(&mut app, Message::Create);
        assert!(!app.running, "Create must not start while editing");
        let _ = App::update(&mut app, Message::EditorCancel);
        assert!(app.editor.is_none());
        assert!(!app.running);
    }

    #[test]
    fn editor_messages_snap_a_drag_and_commit_it() {
        let mut app = App::new();
        app.result = Some(Arc::new(dummy_editor_outcome()));
        app.pages = vec![dummy_page(0), dummy_page(1)];
        app.page = 1;
        let _ = App::update(&mut app, Message::EnterEditor);
        let _ = App::update(
            &mut app,
            Message::EditorPressed {
                local: [0.0, 0.0],
                sheet: [130.0, 20.0],
                scale: 1.0,
            },
        );
        {
            let editor = app.editor.as_ref().unwrap();
            assert_eq!(editor.info.selected_part, Some(2));
            assert!(editor.has_drag());
        }
        // Move the part left so its raw x would be 31.5; the exact 1 mm gap at
        // x=31 is the nearest valid snap.
        let _ = App::update(
            &mut app,
            Message::EditorMoved {
                local: [0.0, 0.0],
                sheet: [41.5, 20.0],
            },
        );
        {
            let editor = app.editor.as_ref().unwrap();
            assert_eq!(editor.sheet.placements[1].x, 31.0);
            assert!(editor.check.valid);
            assert_eq!(editor.snap_label.as_deref(), Some("1.0 mm gap to part #1"));
        }
        let _ = App::update(&mut app, Message::EditorReleased);
        let editor = app.editor.as_ref().unwrap();
        assert!(editor.is_dirty());
        assert_eq!(editor.sheet.placements[1].x, 31.0);
        assert!(!editor.has_drag());
        assert!(editor.ready_to_apply(&app.result.as_ref().unwrap().layout.specs));
    }

    #[test]
    fn zooming_keeps_the_pointer_anchor_fixed() {
        let specs = vec![];
        let sheet = crate::model::SheetPlan {
            material: "S235JR".into(),
            thickness_mm: 1.0,
            sheet_index: 1,
            sheet_count: 1,
            width: 200.0,
            height: 300.0,
            edge_clearance: 10.0,
            gap_mm: 1.0,
            engine: "test".into(),
            placements: Vec::new(),
        };
        let session = EditorSession::new(0, sheet, 90.0, &specs);
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(600.0, 800.0));
        let centre = [100.0, 150.0];
        let cursor = [420.0, 260.0];
        let view = EditorView::new(bounds, &session.sheet, 1.0, centre);
        let anchor = view.to_sheet(session.sheet.height, cursor);
        let (zoom, new_centre) = editor_zoom_at(&session, 1.0, centre, bounds, cursor, 2.0);
        let zoomed = EditorView::new(bounds, &session.sheet, zoom, new_centre);
        let after = zoomed.to_sheet(session.sheet.height, cursor);
        assert!((zoom - 2.0).abs() < 1e-9);
        assert!(
            (after[0] - anchor[0]).abs() < 1e-6,
            "{anchor:?} -> {after:?}"
        );
        assert!(
            (after[1] - anchor[1]).abs() < 1e-6,
            "{anchor:?} -> {after:?}"
        );
    }

    #[test]
    fn canvas_program_publishes_press_move_release_and_zoom() {
        use iced::widget::canvas::Program as _;

        let outcome = dummy_editor_outcome();
        let session = EditorSession::new(
            0,
            outcome.layout.sheets[0].clone(),
            90.0,
            &outcome.layout.specs,
        );
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(600.0, 800.0));
        let centre = [100.0, 100.0];
        let view = EditorView::new(bounds, &session.sheet, 1.0, centre);

        // Press on part #2 (bbox 120..140, 10..30).
        let press_point = view.to_screen(session.sheet.height, [130.0, 20.0]);
        let press_cursor = mouse::Cursor::Available(press_point);
        let idle = SheetEditorProgram {
            editor: &session,
            zoom: 1.0,
            centre,
            drag_active: false,
        };
        let mut state = EditorCanvasState::default();
        let action = idle
            .update(
                &mut state,
                &CanvasEvent::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                bounds,
                press_cursor,
            )
            .expect("press action");
        match action.into_inner().0 {
            Some(Message::EditorPressed { sheet, .. }) => {
                assert!((sheet[0] - 130.0).abs() < 1e-3, "{sheet:?}");
                assert!((sheet[1] - 20.0).abs() < 1e-3, "{sheet:?}");
            }
            _ => panic!("press must publish EditorPressed"),
        }

        // The app rebuilds the program with drag_active=true while dragging.
        let active = SheetEditorProgram {
            editor: &session,
            zoom: 1.0,
            centre,
            drag_active: true,
        };
        let move_point = view.to_screen(session.sheet.height, [41.5, 20.0]);
        let move_cursor = mouse::Cursor::Available(move_point);
        let action = active
            .update(
                &mut state,
                &CanvasEvent::Mouse(mouse::Event::CursorMoved {
                    position: move_point,
                }),
                bounds,
                move_cursor,
            )
            .expect("move action");
        match action.into_inner().0 {
            Some(Message::EditorMoved { sheet, .. }) => {
                assert!((sheet[0] - 41.5).abs() < 1e-3, "{sheet:?}");
                assert!((sheet[1] - 20.0).abs() < 1e-3, "{sheet:?}");
            }
            _ => panic!("move must publish EditorMoved"),
        }
        let action = active
            .update(
                &mut state,
                &CanvasEvent::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                bounds,
                move_cursor,
            )
            .expect("release action");
        assert!(matches!(
            action.into_inner().0,
            Some(Message::EditorReleased)
        ));

        // Moving the cursor without a drag must not publish anything.
        assert!(idle
            .update(
                &mut state,
                &CanvasEvent::Mouse(mouse::Event::CursorMoved {
                    position: move_point,
                }),
                bounds,
                move_cursor,
            )
            .is_none());

        // Wheel over the canvas publishes a zoom around the pointer.
        let action = idle
            .update(
                &mut state,
                &CanvasEvent::Mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
                }),
                bounds,
                press_cursor,
            )
            .expect("wheel action");
        match action.into_inner().0 {
            Some(Message::EditorZoom { zoom, .. }) => {
                assert!(zoom > 1.0, "wheel up must zoom in: {zoom}");
            }
            _ => panic!("wheel must publish EditorZoom"),
        }
    }
}
