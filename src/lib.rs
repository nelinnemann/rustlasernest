//! LaserNest — pure Rust nesting of PDMFABEXPORT DXF cut files.
//!
//! The library is shared by the desktop (Iced) application and the command-line
//! interface.  Everything that touches geometry, nesting, validation, DXF
//! export and reports lives here so the GUI only renders state.

pub mod app;
pub mod cli;
pub mod dxf_io;
pub mod editor;
pub mod envelope;
pub mod filenames;
pub mod geometry;
pub mod model;
pub mod nestbolt;
pub mod nesting;
pub mod pipeline;
pub mod quality;
pub mod rectpack;
pub mod render;
pub mod staircase;
pub mod touchup;
pub mod validate;
