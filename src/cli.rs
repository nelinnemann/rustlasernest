//! Command-line interface for LaserNest.
use std::path::PathBuf;

use clap::Parser;

use crate::model::{Effort, LayoutConfig, StockBorderMode};
use crate::pipeline::{run_layout, ProgressUpdate, RunOptions};

/// Nest PDMFABEXPORT DXF cut files onto stock sheets.
///
/// Run without arguments to open the desktop application.  Provide `--source`
/// (or `--cli`) for command-line batch mode.
#[derive(Debug, Parser)]
#[command(
    name = "LaserNest",
    version,
    about = "Nest PDMFABEXPORT DXF files into cut layouts on 1500 x 3000 mm stock",
    long_about = "LaserNest reads PDMFABEXPORT DXF files, parses item / description / thickness / material / quantity from the filenames, nests each material and thickness group, validates every placement exactly and writes supplier-ready cut DXFs, PNG/PDF previews and CSV/JSON reports.\n\nRun without arguments to open the desktop UI.  Passing --source (or --cli) runs the command-line batch mode."
)]
pub struct Cli {
    /// Force command-line batch mode.
    #[arg(long)]
    pub cli: bool,
    /// Folder containing the PDMFABEXPORT .dxf files (selects batch mode).
    #[arg(long)]
    pub source: Option<PathBuf>,
    /// Output folder. Must be new or empty; default is a new timestamped folder inside the source folder.
    #[arg(long)]
    pub output: Option<PathBuf>,
    /// Required clearance from every stock-sheet edge, in mm. The current manufacturer accepts 5–10 mm and prefers 10 mm.
    #[arg(long, default_value_t = 10.0)]
    pub edge: f64,
    /// Part-to-part spacing as a multiple of material thickness (0.5 to 2.0).
    #[arg(long, default_value_t = 1.0)]
    pub gap_multiplier: f64,
    /// Disable placing smaller parts inside large cutouts.
    #[arg(long)]
    pub no_hole_nesting: bool,
    /// Disable mirroring flat-pattern parts in the general true-shape search.
    #[arg(long)]
    pub no_mirror: bool,
    /// Rotation set: 4 (90-degree steps) or 8 (45-degree steps).
    #[arg(long, default_value_t = 4)]
    pub rotations: u32,
    /// Search effort: quick (envelope packer only), balanced (adds NestBolt general true-shape where it can reduce sheets), or thorough (longer NestBolt budget).
    #[arg(long, default_value = "balanced")]
    pub effort: String,
    /// Stock sheet width in mm.
    #[arg(long, default_value_t = 1500.0)]
    pub stock_width: f64,
    /// Stock sheet length in mm.
    #[arg(long, default_value_t = 3000.0)]
    pub stock_length: f64,
    /// Stock outline in each cut DXF: cut (layer 0, cut with the parts), reference (layer STOCK), or none.
    #[arg(long, default_value = "cut", value_parser = ["cut", "reference", "none"])]
    pub stock_border: String,
}

impl Cli {
    pub fn to_options(&self) -> Result<RunOptions, String> {
        let effort = Effort::from_str(&self.effort).ok_or_else(|| {
            format!(
                "invalid --effort '{}'; expected quick, balanced or thorough",
                self.effort
            )
        })?;
        let source = self
            .source
            .clone()
            .ok_or_else(|| "batch mode requires --source <folder>".to_string())?;
        let config = LayoutConfig {
            stock_width: self.stock_width,
            stock_length: self.stock_length,
            edge_clearance: self.edge,
            gap_multiplier: self.gap_multiplier,
            allow_hole_nesting: !self.no_hole_nesting,
            allow_mirror: !self.no_mirror,
            rotations: self.rotations,
            effort,
        };
        config.validate().map_err(|e| e.to_string())?;
        let stock_border = StockBorderMode::from_str(&self.stock_border).ok_or_else(|| {
            format!(
                "invalid --stock-border '{}'; expected cut, reference or none",
                self.stock_border
            )
        })?;
        Ok(RunOptions {
            source_folder: source,
            output_folder: self.output.clone(),
            config,
            stock_border,
        })
    }
}

/// Run the batch CLI and return the process exit code.
pub fn run(cli: &Cli) -> i32 {
    let options = match cli.to_options() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 2;
        }
    };
    let mut last_stage = String::new();
    let mut last_message = String::new();
    let outcome = run_layout(&options, &mut |p: ProgressUpdate| {
        // Keep the terminal output compact: show loading, group starts/finishes,
        // writing/rendering/report stage messages, and every distinct status.
        if p.message != last_message || p.stage != last_stage {
            eprintln!("[{:5.1}%] {}", p.fraction * 100.0, p.message);
            last_message = p.message;
            last_stage = p.stage;
        }
    });
    match outcome {
        Ok(outcome) => {
            println!("{}", outcome.summary_text);
            println!("Output folder: {}", outcome.paths.output_folder.display());
            println!("Cut DXFs:      {}", outcome.paths.dxf_dir.display());
            println!(
                "DXF outline:   {}",
                outcome.stock_border.description(
                    outcome.layout.config.stock_width,
                    outcome.layout.config.stock_length
                )
            );
            println!("Preview PDF:   {}", outcome.paths.preview_pdf.display());
            println!(
                "Run finished in {:.1} s; {} sheet preview(s) written.",
                outcome.elapsed_s,
                outcome.previews.len()
            );
            0
        }
        Err(e) => {
            eprintln!("ERROR: {e}");
            eprintln!("No complete output package was produced.");
            1
        }
    }
}
