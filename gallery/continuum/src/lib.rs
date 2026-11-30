#![no_std]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod app;
pub mod math;
pub mod presentation;
pub mod sim;
pub mod world;

pub use app::{
    COMPACT_VIEWPORT, ContinuumApp, ContinuumAppHandle, HudSnapshot, MenuTab, VIEWPORT, setup_app,
    setup_compact_app,
};
pub use presentation::{CarLivery, ModelBank, audio_bank};
pub use sim::{
    CameraMode, CarState, ContinuumSim, DriveInput, FieldJournal, HoverPhase, HoverRig,
    JournalEntry, SpeedUnit, StyleId, StyleTransition, UiLang,
};
pub use world::{
    LiquidKind, PropKind, ROAD_HALF_WIDTH, ROAD_RING_CAP, ROAD_STEP_M, RoadNetwork, RoadSample,
    RoadStructure, SkyMood, SurveyorPin, TerrainMaterial, WorldBlend, WorldId, WorldPalette,
    WorldProp, WorldSchedule, WorldSpec,
};
