#![no_std]

extern crate alloc;

pub mod math;
pub mod presentation;
pub mod sim;
pub mod world;

pub use presentation::{CarLivery, ModelBank};

pub use sim::{
    CameraMode, CarState, ContinuumSim, DriveInput, FieldJournal, HoverPhase, HoverRig,
    JournalEntry, StyleId, StyleTransition,
};
pub use world::{
    LiquidKind, PropKind, ROAD_HALF_WIDTH, ROAD_RING_CAP, ROAD_STEP_M, RoadNetwork, RoadSample,
    RoadStructure, SkyMood, SurveyorPin, TerrainMaterial, WorldBlend, WorldId, WorldPalette,
    WorldProp, WorldSchedule, WorldSpec,
};
