//! Flagship cross-backend Ops Workbench Studio exercising `Spinner`, `Divider` (horizontal &
//! vertical), nested focusable `SplitPane`s (`RatioChanged`), `TreeProjection` + `TreeGuides` +
//! `TreeNavigation` (`nav_right` / `nav_left` + click & `ListActivated`), virtualized multi-select
//! `Table` (`ColumnWidth::{Fill, Percent, Px}`, `SortChanged`, `ListSelection::multi()`,
//! `Scrollbar::both()`), `Dimension::Em` proportional metrics, auto-growing `TextInput`
//! (`max_rows: 3`), anchored `Popover::at_entity` & `Popover::at_point`, `FocusScope::modal()`
//! command palette (`PickerFilter`), scoped `KeymapPlugin` (`KeyBinding::scoped`) + live
//! `HelpBar`, and `AppLayer::Top` `ToastQueue` notifications.

extern crate alloc;

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

use crate::app::plugins::{
    ArrowFocus, KeyBinding, KeyChord, KeyStroke, KeyboardFocusPlugin, KeymapPlugin, KeymapState,
    KeymapTriggered,
};
use crate::app::{App, AppLayer, RendererFactory};
use crate::ecs::{DeltaTimeMs, Entity, MonoClock};
use crate::input::event::contract::Event;
use crate::input::event::focus::{FocusScope, Focusable, InitialFocus, PointerFocus};
use crate::input::event::gesture::Tap;
use crate::input::event::input::{Key, PhysicalKey};
use crate::prelude::*;
use crate::surface::Surface;
use crate::ui::IgnoreHitTest;
use crate::ui::theme::ColorToken;
use crate::ui::widgets::lazy_list::CreateCell;
use crate::ui::widgets::{
    ButtonSize, ListItem, ParagraphStyle, Placeholder, TextAlign, TextDocument, TextEditing,
    TextOverflow, TreeNavAction,
};

/// Preferred desktop showcase viewport.
pub const VIEWPORT: (u16, u16) = (680, 440);

/// Supported responsive size bounds across mobile, compact desktop, widescreen, and TUI.
pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_least(320, 220);

const MAX_TOASTS: usize = 3;
const SERVICE_COUNT: usize = 36;
const TREE_NODE_COUNT: usize = 16;
const PALETTE_COMMAND_COUNT: usize = 12;

const LABEL_CENTER: ParagraphStyle = ParagraphStyle::label().with_overflow(TextOverflow::Ellipsis);
const LABEL_START: ParagraphStyle =
    ParagraphStyle::label_start().with_overflow(TextOverflow::Ellipsis);
const LABEL_END: ParagraphStyle = ParagraphStyle::label_end().with_overflow(TextOverflow::Ellipsis);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Region {
    UsEast,
    EuWest,
    ApSouth,
}

impl Region {
    const fn label(self) -> &'static str {
        match self {
            Self::UsEast => "us-east",
            Self::EuWest => "eu-west",
            Self::ApSouth => "ap-south",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ServiceHealth {
    Degraded,
    Warn,
    Run,
    Muted,
    Idle,
}

impl ServiceHealth {
    const fn label(self) -> &'static str {
        match self {
            Self::Degraded => "DEG",
            Self::Warn => "WARN",
            Self::Run => "RUN",
            Self::Muted => "MUTE",
            Self::Idle => "IDLE",
        }
    }

    const fn color(self) -> ColorToken {
        match self {
            Self::Degraded => ColorToken::Error,
            Self::Warn => ColorToken::Tertiary,
            Self::Run => ColorToken::Success,
            Self::Muted | Self::Idle => ColorToken::OnSurfaceVariant,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HealthFilter {
    All,
    Run,
    Alerts,
    Idle,
}

impl HealthFilter {
    const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Run => "RUN",
            Self::Alerts => "WARN/DEG",
            Self::Idle => "IDLE/MUTE",
        }
    }

    const fn matches(self, health: ServiceHealth) -> bool {
        match self {
            Self::All => true,
            Self::Run => matches!(health, ServiceHealth::Run),
            Self::Alerts => matches!(health, ServiceHealth::Warn | ServiceHealth::Degraded),
            Self::Idle => matches!(health, ServiceHealth::Idle | ServiceHealth::Muted),
        }
    }
}

#[derive(Clone, Copy)]
struct ServiceSpec {
    name: &'static str,
    region: Region,
    tier: &'static str,
    health: ServiceHealth,
    cpu: u8,
    p99_ms: u16,
    rps: u16,
    version: &'static str,
}

#[derive(Clone, Copy)]
struct ServiceLive {
    health: ServiceHealth,
    prev_health: ServiceHealth,
    cpu: u8,
    p99_ms: u16,
    rps: u16,
}

const SERVICE_SPECS: [ServiceSpec; SERVICE_COUNT] = [
    // us-east (0..12)
    ServiceSpec {
        name: "api-gateway",
        region: Region::UsEast,
        tier: "Edge",
        health: ServiceHealth::Run,
        cpu: 42,
        p99_ms: 14,
        rps: 4820,
        version: "v2.14.2",
    },
    ServiceSpec {
        name: "auth-worker",
        region: Region::UsEast,
        tier: "Core",
        health: ServiceHealth::Run,
        cpu: 28,
        p99_ms: 9,
        rps: 3190,
        version: "v2.9.0",
    },
    ServiceSpec {
        name: "edge-proxy",
        region: Region::UsEast,
        tier: "Edge",
        health: ServiceHealth::Run,
        cpu: 51,
        p99_ms: 7,
        rps: 9400,
        version: "v3.4.1",
    },
    ServiceSpec {
        name: "billing-svc",
        region: Region::UsEast,
        tier: "Core",
        health: ServiceHealth::Warn,
        cpu: 81,
        p99_ms: 64,
        rps: 890,
        version: "v1.18.4",
    },
    ServiceSpec {
        name: "checkout-api",
        region: Region::UsEast,
        tier: "Core",
        health: ServiceHealth::Run,
        cpu: 37,
        p99_ms: 22,
        rps: 1420,
        version: "v2.6.1",
    },
    ServiceSpec {
        name: "session-cache",
        region: Region::UsEast,
        tier: "Data",
        health: ServiceHealth::Run,
        cpu: 63,
        p99_ms: 4,
        rps: 12400,
        version: "v7.2.4",
    },
    ServiceSpec {
        name: "ledger-db",
        region: Region::UsEast,
        tier: "Data",
        health: ServiceHealth::Run,
        cpu: 74,
        p99_ms: 19,
        rps: 2150,
        version: "v16.3.0",
    },
    ServiceSpec {
        name: "event-broker",
        region: Region::UsEast,
        tier: "Data",
        health: ServiceHealth::Warn,
        cpu: 86,
        p99_ms: 48,
        rps: 6800,
        version: "v3.8.0",
    },
    ServiceSpec {
        name: "webhook-fanout",
        region: Region::UsEast,
        tier: "Edge",
        health: ServiceHealth::Run,
        cpu: 33,
        p99_ms: 31,
        rps: 1140,
        version: "v1.11.2",
    },
    ServiceSpec {
        name: "rate-limiter",
        region: Region::UsEast,
        tier: "Edge",
        health: ServiceHealth::Run,
        cpu: 24,
        p99_ms: 3,
        rps: 15200,
        version: "v2.2.0",
    },
    ServiceSpec {
        name: "metrics-ingest",
        region: Region::UsEast,
        tier: "Obs",
        health: ServiceHealth::Run,
        cpu: 45,
        p99_ms: 12,
        rps: 7300,
        version: "v4.1.0",
    },
    ServiceSpec {
        name: "slo-watchdog",
        region: Region::UsEast,
        tier: "Obs",
        health: ServiceHealth::Idle,
        cpu: 9,
        p99_ms: 6,
        rps: 180,
        version: "v1.5.1",
    },
    // eu-west (12..24)
    ServiceSpec {
        name: "eu-gateway",
        region: Region::EuWest,
        tier: "Edge",
        health: ServiceHealth::Run,
        cpu: 39,
        p99_ms: 16,
        rps: 3910,
        version: "v2.14.2",
    },
    ServiceSpec {
        name: "cache-redis",
        region: Region::EuWest,
        tier: "Data",
        health: ServiceHealth::Run,
        cpu: 58,
        p99_ms: 3,
        rps: 10900,
        version: "v7.2.4",
    },
    ServiceSpec {
        name: "db-primary",
        region: Region::EuWest,
        tier: "Data",
        health: ServiceHealth::Warn,
        cpu: 84,
        p99_ms: 41,
        rps: 2740,
        version: "v16.3.0",
    },
    ServiceSpec {
        name: "search-idx",
        region: Region::EuWest,
        tier: "Data",
        health: ServiceHealth::Idle,
        cpu: 14,
        p99_ms: 27,
        rps: 620,
        version: "v8.12.1",
    },
    ServiceSpec {
        name: "orders-api",
        region: Region::EuWest,
        tier: "Core",
        health: ServiceHealth::Run,
        cpu: 46,
        p99_ms: 24,
        rps: 1880,
        version: "v2.11.0",
    },
    ServiceSpec {
        name: "identity-idp",
        region: Region::EuWest,
        tier: "Core",
        health: ServiceHealth::Run,
        cpu: 22,
        p99_ms: 11,
        rps: 2410,
        version: "v2.9.0",
    },
    ServiceSpec {
        name: "fraud-scorer",
        region: Region::EuWest,
        tier: "Core",
        health: ServiceHealth::Degraded,
        cpu: 93,
        p99_ms: 138,
        rps: 760,
        version: "v1.7.3",
    },
    ServiceSpec {
        name: "asset-cdn",
        region: Region::EuWest,
        tier: "Edge",
        health: ServiceHealth::Run,
        cpu: 31,
        p99_ms: 8,
        rps: 8200,
        version: "v3.1.0",
    },
    ServiceSpec {
        name: "queue-worker",
        region: Region::EuWest,
        tier: "Data",
        health: ServiceHealth::Run,
        cpu: 52,
        p99_ms: 19,
        rps: 3320,
        version: "v2.4.5",
    },
    ServiceSpec {
        name: "audit-vault",
        region: Region::EuWest,
        tier: "Data",
        health: ServiceHealth::Idle,
        cpu: 11,
        p99_ms: 15,
        rps: 290,
        version: "v1.9.0",
    },
    ServiceSpec {
        name: "trace-collector",
        region: Region::EuWest,
        tier: "Obs",
        health: ServiceHealth::Run,
        cpu: 48,
        p99_ms: 13,
        rps: 6100,
        version: "v4.1.0",
    },
    ServiceSpec {
        name: "alert-router",
        region: Region::EuWest,
        tier: "Obs",
        health: ServiceHealth::Run,
        cpu: 17,
        p99_ms: 5,
        rps: 410,
        version: "v2.0.8",
    },
    // ap-south (24..36)
    ServiceSpec {
        name: "ap-gateway",
        region: Region::ApSouth,
        tier: "Edge",
        health: ServiceHealth::Run,
        cpu: 44,
        p99_ms: 18,
        rps: 3540,
        version: "v2.14.2",
    },
    ServiceSpec {
        name: "ingest-bus",
        region: Region::ApSouth,
        tier: "Data",
        health: ServiceHealth::Degraded,
        cpu: 91,
        p99_ms: 112,
        rps: 5400,
        version: "v3.8.0",
    },
    ServiceSpec {
        name: "metrics-agg",
        region: Region::ApSouth,
        tier: "Obs",
        health: ServiceHealth::Run,
        cpu: 36,
        p99_ms: 15,
        rps: 4900,
        version: "v4.1.0",
    },
    ServiceSpec {
        name: "trace-sink",
        region: Region::ApSouth,
        tier: "Obs",
        health: ServiceHealth::Run,
        cpu: 41,
        p99_ms: 17,
        rps: 4120,
        version: "v4.1.0",
    },
    ServiceSpec {
        name: "payments-core",
        region: Region::ApSouth,
        tier: "Core",
        health: ServiceHealth::Run,
        cpu: 55,
        p99_ms: 29,
        rps: 1310,
        version: "v2.18.1",
    },
    ServiceSpec {
        name: "catalog-svc",
        region: Region::ApSouth,
        tier: "Core",
        health: ServiceHealth::Run,
        cpu: 29,
        p99_ms: 12,
        rps: 2890,
        version: "v2.5.0",
    },
    ServiceSpec {
        name: "replica-ro",
        region: Region::ApSouth,
        tier: "Data",
        health: ServiceHealth::Run,
        cpu: 49,
        p99_ms: 11,
        rps: 3650,
        version: "v16.3.0",
    },
    ServiceSpec {
        name: "kv-store",
        region: Region::ApSouth,
        tier: "Data",
        health: ServiceHealth::Warn,
        cpu: 79,
        p99_ms: 35,
        rps: 8700,
        version: "v5.4.2",
    },
    ServiceSpec {
        name: "notify-push",
        region: Region::ApSouth,
        tier: "Edge",
        health: ServiceHealth::Run,
        cpu: 26,
        p99_ms: 21,
        rps: 1940,
        version: "v1.14.0",
    },
    ServiceSpec {
        name: "geo-router",
        region: Region::ApSouth,
        tier: "Edge",
        health: ServiceHealth::Run,
        cpu: 19,
        p99_ms: 4,
        rps: 11300,
        version: "v3.4.1",
    },
    ServiceSpec {
        name: "batch-etl",
        region: Region::ApSouth,
        tier: "Data",
        health: ServiceHealth::Idle,
        cpu: 12,
        p99_ms: 54,
        rps: 240,
        version: "v1.3.7",
    },
    ServiceSpec {
        name: "canary-probe",
        region: Region::ApSouth,
        tier: "Obs",
        health: ServiceHealth::Run,
        cpu: 15,
        p99_ms: 8,
        rps: 520,
        version: "v1.5.1",
    },
];

const SERVICE_COLUMNS_GUI: &[TableColumn] = &[
    TableColumn::const_fill("Service", Fixed::ONE)
        .with_min_width_fixed(Fixed::from_int(114))
        .sortable(),
    TableColumn::const_percent("Region", Fixed::from_int(18))
        .with_min_width_fixed(Fixed::from_int(56))
        .sortable(),
    TableColumn::const_px("State", Fixed::from_int(44)).sortable(),
    TableColumn::const_px("CPU", Fixed::from_int(40))
        .with_align(TextAlign::End)
        .sortable(),
    TableColumn::const_px("P99", Fixed::from_int(46))
        .with_align(TextAlign::End)
        .sortable(),
    TableColumn::const_px("Act", Fixed::from_int(28)).with_align(TextAlign::Center),
];

const SERVICE_COLUMNS_TUI: &[TableColumn] = &[
    TableColumn::const_fill("Service", Fixed::ONE)
        .with_min_width_fixed(Fixed::from_int(14))
        .sortable(),
    TableColumn::const_percent("Region", Fixed::from_int(18))
        .with_min_width_fixed(Fixed::from_int(8))
        .sortable(),
    TableColumn::const_px("State", Fixed::from_int(5)).sortable(),
    TableColumn::const_px("CPU", Fixed::from_int(4))
        .with_align(TextAlign::End)
        .sortable(),
    TableColumn::const_px("P99", Fixed::from_int(5))
        .with_align(TextAlign::End)
        .sortable(),
    TableColumn::const_px("Act", Fixed::from_int(3)).with_align(TextAlign::Center),
];

#[derive(Clone, Copy)]
enum TreeNodeKind {
    Cluster {
        label: &'static str,
        region: Option<Region>,
    },
    Service {
        service_idx: usize,
    },
}

const TREE_NODES: [TreeNodeKind; TREE_NODE_COUNT] = [
    TreeNodeKind::Cluster {
        label: "prod-mesh/",
        region: None,
    },
    TreeNodeKind::Cluster {
        label: "us-east/",
        region: Some(Region::UsEast),
    },
    TreeNodeKind::Service { service_idx: 0 }, // api-gateway
    TreeNodeKind::Service { service_idx: 1 }, // auth-worker
    TreeNodeKind::Service { service_idx: 3 }, // billing-svc
    TreeNodeKind::Service { service_idx: 7 }, // event-broker
    TreeNodeKind::Cluster {
        label: "eu-west/",
        region: Some(Region::EuWest),
    },
    TreeNodeKind::Service { service_idx: 13 }, // cache-redis
    TreeNodeKind::Service { service_idx: 14 }, // db-primary
    TreeNodeKind::Service { service_idx: 18 }, // fraud-scorer
    TreeNodeKind::Service { service_idx: 16 }, // orders-api
    TreeNodeKind::Cluster {
        label: "ap-south/",
        region: Some(Region::ApSouth),
    },
    TreeNodeKind::Service { service_idx: 25 }, // ingest-bus
    TreeNodeKind::Service { service_idx: 28 }, // payments-core
    TreeNodeKind::Cluster {
        label: "observability/",
        region: None,
    },
    TreeNodeKind::Service { service_idx: 23 }, // alert-router
];

fn tree_node_label(id: TreeNodeId) -> &'static str {
    match TREE_NODES.get(id.0 as usize).copied() {
        Some(TreeNodeKind::Cluster { label, .. }) => label,
        Some(TreeNodeKind::Service { service_idx }) => SERVICE_SPECS[service_idx].name,
        None => "node",
    }
}

struct FleetTree {
    expanded: [bool; TREE_NODE_COUNT],
}

impl TreeSource for FleetTree {
    fn root_count(&self) -> usize {
        1
    }

    fn root_at(&self, _index: usize) -> TreeNodeId {
        TreeNodeId(0)
    }

    fn child_count(&self, id: TreeNodeId) -> usize {
        match id.0 {
            0 => 4,
            1 | 6 => 4,
            11 => 2,
            14 => 1,
            _ => 0,
        }
    }

    fn child_at(&self, id: TreeNodeId, index: usize) -> TreeNodeId {
        match (id.0, index) {
            (0, 0) => TreeNodeId(1),
            (0, 1) => TreeNodeId(6),
            (0, 2) => TreeNodeId(11),
            (0, 3) => TreeNodeId(14),
            (1, 0) => TreeNodeId(2),
            (1, 1) => TreeNodeId(3),
            (1, 2) => TreeNodeId(4),
            (1, 3) => TreeNodeId(5),
            (6, 0) => TreeNodeId(7),
            (6, 1) => TreeNodeId(8),
            (6, 2) => TreeNodeId(9),
            (6, 3) => TreeNodeId(10),
            (11, 0) => TreeNodeId(12),
            (11, 1) => TreeNodeId(13),
            (14, 0) => TreeNodeId(15),
            _ => TreeNodeId(0),
        }
    }

    fn is_expanded(&self, id: TreeNodeId) -> bool {
        self.expanded.get(id.0 as usize).copied().unwrap_or(false)
    }
}

#[derive(Clone, Copy)]
struct PaletteCommand {
    title: &'static str,
    hint: &'static str,
    action: PaletteAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaletteAction {
    ToggleStream,
    EmitToast,
    FilterAlerts,
    FilterUsEast,
    FilterEuWest,
    FilterApSouth,
    ClearFilters,
    RestartDegraded,
    ExpandAllFolders,
    CollapseFolders,
    ResetSplits,
    SortCpuDesc,
}

const PALETTE_COMMANDS: [PaletteCommand; PALETTE_COMMAND_COUNT] = [
    PaletteCommand {
        title: "Toggle Telemetry Stream",
        hint: "g s",
        action: PaletteAction::ToggleStream,
    },
    PaletteCommand {
        title: "Emit Health Check Toast",
        hint: "g t",
        action: PaletteAction::EmitToast,
    },
    PaletteCommand {
        title: "Filter: Alerts (WARN / DEG)",
        hint: "filter",
        action: PaletteAction::FilterAlerts,
    },
    PaletteCommand {
        title: "Filter: Region us-east",
        hint: "region",
        action: PaletteAction::FilterUsEast,
    },
    PaletteCommand {
        title: "Filter: Region eu-west",
        hint: "region",
        action: PaletteAction::FilterEuWest,
    },
    PaletteCommand {
        title: "Filter: Region ap-south",
        hint: "region",
        action: PaletteAction::FilterApSouth,
    },
    PaletteCommand {
        title: "Clear All Filters",
        hint: "reset",
        action: PaletteAction::ClearFilters,
    },
    PaletteCommand {
        title: "Restart Degraded Services",
        hint: "ops",
        action: PaletteAction::RestartDegraded,
    },
    PaletteCommand {
        title: "Expand All Topology Folders",
        hint: "tree",
        action: PaletteAction::ExpandAllFolders,
    },
    PaletteCommand {
        title: "Collapse Topology Folders",
        hint: "tree",
        action: PaletteAction::CollapseFolders,
    },
    PaletteCommand {
        title: "Reset Split Pane Ratios",
        hint: "layout",
        action: PaletteAction::ResetSplits,
    },
    PaletteCommand {
        title: "Sort Services by CPU (Desc)",
        hint: "table",
        action: PaletteAction::SortCpuDesc,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MetricKind {
    Percent,
    Millis,
    Rps,
    Count,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MetricDisplay {
    value: u32,
    kind: MetricKind,
}

impl core::fmt::Display for MetricDisplay {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.kind {
            MetricKind::Percent => write!(f, "{}%", self.value),
            MetricKind::Millis => write!(f, "{}ms", self.value),
            MetricKind::Rps if self.value >= 1000 => {
                write!(f, "{}.{}k", self.value / 1000, (self.value % 1000) / 100)
            }
            MetricKind::Rps | MetricKind::Count => write!(f, "{}", self.value),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TableTitleDisplay {
    region: Option<Region>,
    health: HealthFilter,
    count: u32,
}

impl core::fmt::Display for TableTitleDisplay {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match (self.region, self.health) {
            (Some(r), HealthFilter::All) => write!(f, "Services · {} ({})", r.label(), self.count),
            (None, HealthFilter::All) => write!(f, "Services ({})", self.count),
            (Some(r), h) => write!(f, "{} · {} ({})", r.label(), h.label(), self.count),
            (None, h) => write!(f, "Services · {} ({})", h.label(), self.count),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InspectorSubDisplay {
    target: InspectedTarget,
}

impl core::fmt::Display for InspectorSubDisplay {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.target {
            InspectedTarget::Service(idx) => {
                let s = SERVICE_SPECS[idx];
                write!(f, "{} · {}", s.tier, s.version)
            }
            InspectedTarget::Cluster(id) => match TREE_NODES.get(id.0 as usize).copied() {
                Some(TreeNodeKind::Cluster {
                    region: Some(r), ..
                }) => write!(f, "region · {}", r.label()),
                _ => write!(f, "global fleet"),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InspectedTarget {
    Service(usize),
    Cluster(TreeNodeId),
}

// Marker components for zero-World typed queries inside `#[event]` callbacks.
#[crate::component]
struct TreeExplorerMarker;

#[crate::component]
struct ServiceTableMarker;

#[crate::component]
struct NoteInputMarker;

#[crate::component]
struct PaletteInputMarker;

#[crate::component]
struct PaletteListMarker;

#[crate::component]
struct RowContextMenuMarker;

/// Lightweight non-observed frame clock tracker avoiding steady-state reactive churn.
#[derive(Default)]
struct WorkbenchClock {
    fallback_ms: u32,
    last_telemetry_ms: u32,
    initialized: bool,
}

#[crate::model]
struct WorkbenchDemoState {
    #[observe]
    streaming: bool,
    #[observe]
    filter_open: bool,
    #[observe]
    palette_open: bool,
    #[observe]
    ctx_menu_open: bool,
    #[observe]
    outer_ratio_pct: i32,
    #[observe]
    inner_ratio_pct: i32,
    #[observe]
    tree_count: u32,
    #[observe]
    tree_rev: u32,
    #[observe]
    active_tree_row: u32,
    #[observe]
    service_count: u32,
    #[observe]
    service_rev: u32,
    #[observe]
    selected_count: u32,
    #[observe]
    sort_col: usize,
    #[observe]
    sort_desc: bool,
    #[observe]
    region_filter: Option<Region>,
    #[observe]
    health_filter: HealthFilter,
    #[observe]
    inspected: InspectedTarget,
    #[observe]
    inspector_rev: u32,
    #[observe]
    palette_count: u32,
    #[observe]
    palette_rev: u32,
    #[observe]
    palette_active: u32,
    #[observe]
    toast_count: u32,
    #[observe]
    toast_rev: u32,
    #[observe]
    note_count: u32,
    last_note_text: String,
    ctx_menu_point: Point,
    ctx_menu_service: usize,
    last_tap_toggle_ms: u32,
    toast_cycle: u8,
    telemetry_step: u32,
    tree_expanded: [bool; TREE_NODE_COUNT],
    projection: TreeProjection,
    services: [ServiceLive; SERVICE_COUNT],
    service_order: Vec<usize>,
    palette_filter: PickerFilter,
    toasts: ToastQueue,
}

impl WorkbenchDemoState {
    fn new(now_ms: u32) -> Self {
        let mut expanded = [false; TREE_NODE_COUNT];
        expanded[0] = true; // prod-mesh/
        expanded[1] = true; // us-east/
        expanded[6] = true; // eu-west/
        let mut projection = TreeProjection::with_capacity(TREE_NODE_COUNT);
        projection.rebuild(&FleetTree { expanded });

        let mut services = [ServiceLive {
            health: ServiceHealth::Run,
            prev_health: ServiceHealth::Run,
            cpu: 0,
            p99_ms: 0,
            rps: 0,
        }; SERVICE_COUNT];
        for (idx, spec) in SERVICE_SPECS.iter().enumerate() {
            services[idx] = ServiceLive {
                health: spec.health,
                prev_health: spec.health,
                cpu: spec.cpu,
                p99_ms: spec.p99_ms,
                rps: spec.rps,
            };
        }

        let mut palette_filter = PickerFilter::with_capacity(PALETTE_COMMAND_COUNT);
        palette_filter.filter("", PALETTE_COMMANDS.iter().map(|c| c.title));

        let mut toasts = ToastQueue::new(MAX_TOASTS);
        toasts.push(ToastTone::Success, "Cluster telemetry live", now_ms, 5500);

        let mut state = Self {
            streaming: true,
            filter_open: false,
            palette_open: false,
            ctx_menu_open: false,
            outer_ratio_pct: 30,
            inner_ratio_pct: 62,
            tree_count: projection.len() as u32,
            tree_rev: 1,
            active_tree_row: 0,
            service_count: SERVICE_COUNT as u32,
            service_rev: 1,
            selected_count: 0,
            sort_col: 0,
            sort_desc: false,
            region_filter: None,
            health_filter: HealthFilter::All,
            inspected: InspectedTarget::Service(0),
            inspector_rev: 1,
            palette_count: palette_filter.len() as u32,
            palette_rev: 1,
            palette_active: 0,
            toast_count: toasts.entries().len() as u32,
            toast_rev: 1,
            note_count: 0,
            last_note_text: String::new(),
            ctx_menu_point: Point::new(240, 120),
            ctx_menu_service: 0,
            last_tap_toggle_ms: now_ms.wrapping_sub(1000),
            toast_cycle: 0,
            telemetry_step: 0,
            tree_expanded: expanded,
            projection,
            services,
            service_order: Vec::with_capacity(SERVICE_COUNT),
            palette_filter,
            toasts,
        };
        state.rebuild_services();
        state
    }

    fn rebuild_tree(&mut self) {
        let tree = FleetTree {
            expanded: self.tree_expanded,
        };
        self.projection.rebuild(&tree);
        self.tree_count = self.projection.len() as u32;
        if self.active_tree_row >= self.tree_count && self.tree_count > 0 {
            self.active_tree_row = self.tree_count - 1;
        }
        self.tree_rev = self.tree_rev.wrapping_add(1);
    }

    fn rebuild_services(&mut self) {
        self.service_order.clear();
        for (idx, (spec, live)) in SERVICE_SPECS.iter().zip(self.services.iter()).enumerate() {
            if let Some(region) = self.region_filter {
                if spec.region != region {
                    continue;
                }
            }
            if !self.health_filter.matches(live.health) {
                continue;
            }
            self.service_order.push(idx);
        }
        let col = self.sort_col;
        let desc = self.sort_desc;
        let services = &self.services;
        self.service_order.sort_by(|&a, &b| {
            let ord = match col {
                1 => SERVICE_SPECS[a]
                    .region
                    .cmp(&SERVICE_SPECS[b].region)
                    .then_with(|| SERVICE_SPECS[a].name.cmp(SERVICE_SPECS[b].name)),
                2 => services[a]
                    .health
                    .cmp(&services[b].health)
                    .then_with(|| SERVICE_SPECS[a].name.cmp(SERVICE_SPECS[b].name)),
                3 => services[a]
                    .cpu
                    .cmp(&services[b].cpu)
                    .then_with(|| SERVICE_SPECS[a].name.cmp(SERVICE_SPECS[b].name)),
                4 => services[a]
                    .p99_ms
                    .cmp(&services[b].p99_ms)
                    .then_with(|| SERVICE_SPECS[a].name.cmp(SERVICE_SPECS[b].name)),
                _ => SERVICE_SPECS[a].name.cmp(SERVICE_SPECS[b].name),
            };
            if desc { ord.reverse() } else { ord }
        });
        self.service_count = self.service_order.len() as u32;
        self.service_rev = self.service_rev.wrapping_add(1);
    }

    fn push_toast_internal(
        &mut self,
        tone: ToastTone,
        msg: impl Into<Cow<'static, str>>,
        now_ms: u32,
    ) {
        self.toasts.push(tone, msg, now_ms, 4500);
        self.toast_count = self.toasts.entries().len() as u32;
        self.toast_rev = self.toast_rev.wrapping_add(1);
    }

    fn restart_service_idx(&mut self, idx: usize) {
        if let Some(live) = self.services.get_mut(idx) {
            let spec = SERVICE_SPECS[idx];
            live.health = ServiceHealth::Run;
            live.prev_health = ServiceHealth::Run;
            live.cpu = spec.cpu.min(38);
            live.p99_ms = spec.p99_ms.min(24);
        }
    }

    fn toggle_mute_service_idx(&mut self, idx: usize) -> bool {
        if let Some(live) = self.services.get_mut(idx) {
            if live.health == ServiceHealth::Muted {
                live.health = live.prev_health;
                return false;
            }
            live.prev_health = live.health;
            live.health = ServiceHealth::Muted;
            return true;
        }
        false
    }
}

#[crate::model]
impl WorkbenchDemoState {
    fn toggle_streaming(&mut self, now_ms: u32) {
        self.streaming = !self.streaming;
        if self.streaming {
            self.push_toast_internal(ToastTone::Success, "Telemetry stream resumed", now_ms);
        } else {
            self.push_toast_internal(ToastTone::Info, "Telemetry stream paused", now_ms);
        }
    }

    fn set_outer_ratio(&mut self, ratio: Fixed) {
        let pct = (ratio * Fixed::from_int(100))
            .round()
            .to_int()
            .clamp(10, 90);
        if self.outer_ratio_pct != pct {
            self.outer_ratio_pct = pct;
        }
    }

    fn set_inner_ratio(&mut self, ratio: Fixed) {
        let pct = (ratio * Fixed::from_int(100))
            .round()
            .to_int()
            .clamp(10, 90);
        if self.inner_ratio_pct != pct {
            self.inner_ratio_pct = pct;
        }
    }

    fn toggle_filter_popover(&mut self) {
        self.ctx_menu_open = false;
        self.filter_open = !self.filter_open;
    }

    fn close_filter_popover(&mut self) {
        self.filter_open = false;
    }

    fn open_palette(&mut self) {
        self.filter_open = false;
        self.ctx_menu_open = false;
        self.palette_filter
            .filter("", PALETTE_COMMANDS.iter().map(|c| c.title));
        self.palette_count = self.palette_filter.len() as u32;
        self.palette_active = 0;
        self.palette_rev = self.palette_rev.wrapping_add(1);
        self.palette_open = true;
    }

    fn close_palette(&mut self) {
        self.palette_open = false;
    }

    fn filter_palette(&mut self, query: &str) {
        self.palette_filter
            .filter(query, PALETTE_COMMANDS.iter().map(|c| c.title));
        self.palette_count = self.palette_filter.len() as u32;
        self.palette_active = 0;
        self.palette_rev = self.palette_rev.wrapping_add(1);
    }

    fn set_palette_active(&mut self, idx: Option<u32>) {
        if let Some(i) = idx {
            if i < self.palette_count && self.palette_active != i {
                self.palette_active = i;
                self.palette_rev = self.palette_rev.wrapping_add(1);
            }
        }
    }

    fn step_palette_active(&mut self, delta: i32) {
        if self.palette_count == 0 {
            return;
        }
        let max_idx = (self.palette_count - 1) as i32;
        let next = (self.palette_active as i32 + delta).clamp(0, max_idx) as u32;
        if next != self.palette_active {
            self.palette_active = next;
            self.palette_rev = self.palette_rev.wrapping_add(1);
        }
    }

    fn palette_row_info(&self, visible_row: u32) -> (Cow<'static, str>, Cow<'static, str>) {
        self.palette_filter
            .source_index(visible_row as usize)
            .and_then(|idx| PALETTE_COMMANDS.get(idx))
            .map_or((Cow::Borrowed(""), Cow::Borrowed("")), |cmd| {
                (Cow::Borrowed(cmd.title), Cow::Borrowed(cmd.hint))
            })
    }

    fn palette_action_at(&self, visible_row: u32) -> Option<PaletteAction> {
        self.palette_filter
            .source_index(visible_row as usize)
            .and_then(|idx| PALETTE_COMMANDS.get(idx))
            .map(|cmd| cmd.action)
    }

    fn open_ctx_menu_for_visible_row(&mut self, visible_row: u32, pt: Point) {
        let Some(&svc_idx) = self.service_order.get(visible_row as usize) else {
            return;
        };
        self.filter_open = false;
        self.ctx_menu_service = svc_idx;
        self.ctx_menu_point = pt;
        self.ctx_menu_open = true;
    }

    fn open_ctx_menu_for_inspected(&mut self, pt: Point) {
        let svc_idx = match self.inspected {
            InspectedTarget::Service(idx) => idx,
            InspectedTarget::Cluster(_) => self.service_order.first().copied().unwrap_or(0),
        };
        self.filter_open = false;
        self.ctx_menu_service = svc_idx;
        self.ctx_menu_point = pt;
        self.ctx_menu_open = true;
    }

    fn close_ctx_menu(&mut self) {
        self.ctx_menu_open = false;
    }

    fn ctx_menu_point(&self) -> Point {
        self.ctx_menu_point
    }

    fn ctx_menu_service_name(&self) -> Cow<'static, str> {
        Cow::Borrowed(
            SERVICE_SPECS
                .get(self.ctx_menu_service)
                .map_or("service", |s| s.name),
        )
    }

    fn ctx_menu_is_muted(&self) -> bool {
        self.services
            .get(self.ctx_menu_service)
            .is_some_and(|s| s.health == ServiceHealth::Muted)
    }

    fn inspect_ctx_service(&mut self) {
        self.inspected = InspectedTarget::Service(self.ctx_menu_service);
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
        self.ctx_menu_open = false;
    }

    fn restart_ctx_service(&mut self, now_ms: u32) {
        let idx = self.ctx_menu_service;
        self.restart_service_idx(idx);
        self.rebuild_services();
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
        self.ctx_menu_open = false;
        let msg = alloc::format!("Restarted {}", SERVICE_SPECS[idx].name);
        self.push_toast_internal(ToastTone::Success, msg, now_ms);
    }

    fn toggle_mute_ctx_service(&mut self, now_ms: u32) {
        let idx = self.ctx_menu_service;
        let muted = self.toggle_mute_service_idx(idx);
        self.rebuild_services();
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
        self.ctx_menu_open = false;
        let msg = if muted {
            alloc::format!("Muted alerts on {}", SERVICE_SPECS[idx].name)
        } else {
            alloc::format!("Unmuted {}", SERVICE_SPECS[idx].name)
        };
        self.push_toast_internal(
            if muted {
                ToastTone::Warning
            } else {
                ToastTone::Info
            },
            msg,
            now_ms,
        );
    }

    fn emit_demo_toast(&mut self, now_ms: u32) {
        let (tone, msg) = match self.toast_cycle % 4 {
            0 => (ToastTone::Info, "Snapshot synced across 3 regions"),
            1 => (ToastTone::Success, "Canary probe passed (p99 8ms)"),
            2 => (ToastTone::Warning, "event-broker queue depth elevated"),
            _ => (ToastTone::Error, "fraud-scorer p99 exceeded 120ms SLO"),
        };
        self.toast_cycle = self.toast_cycle.wrapping_add(1);
        self.push_toast_internal(tone, msg, now_ms);
    }

    fn push_toast(&mut self, tone: ToastTone, msg: Cow<'static, str>, now_ms: u32) {
        self.push_toast_internal(tone, msg, now_ms);
    }

    fn dismiss_toast_slot(&mut self, slot: usize) {
        if let Some(entry) = self.toasts.entries().get(slot) {
            let id = entry.id;
            if self.toasts.dismiss(id) {
                self.toast_count = self.toasts.entries().len() as u32;
                self.toast_rev = self.toast_rev.wrapping_add(1);
            }
        }
    }

    fn expire_toasts(&mut self, now_ms: u32) {
        if self.toasts.is_empty() {
            return;
        }
        if self.toasts.expire(now_ms) {
            self.toast_count = self.toasts.entries().len() as u32;
            self.toast_rev = self.toast_rev.wrapping_add(1);
        }
    }

    fn toast_slot_info(&self, slot: usize) -> Option<(ToastTone, Cow<'static, str>)> {
        self.toasts
            .entries()
            .get(slot)
            .map(|e| (e.tone, e.message.clone()))
    }

    fn tick_telemetry(&mut self) {
        if !self.streaming {
            return;
        }
        self.telemetry_step = self.telemetry_step.wrapping_add(1);
        let step = self.telemetry_step as usize;
        // Deterministically nudge 3 active services per tick (zero heap alloc).
        for offset in 0..3 {
            let idx = (step * 5 + offset * 11) % SERVICE_COUNT;
            let spec = SERVICE_SPECS[idx];
            let live = &mut self.services[idx];
            if matches!(live.health, ServiceHealth::Idle | ServiceHealth::Muted) {
                continue;
            }
            let wave = ((step + idx) % 7) as i16 - 3;
            let next_cpu = (i16::from(spec.cpu) + wave * 2).clamp(4, 98) as u8;
            let next_p99 = (spec.p99_ms as i16 + wave * 3).clamp(2, 240) as u16;
            live.cpu = next_cpu;
            live.p99_ms = next_p99;
        }
        self.service_rev = self.service_rev.wrapping_add(1);
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
    }

    fn set_sort(&mut self, col: usize, desc: bool) {
        self.sort_col = col;
        self.sort_desc = desc;
        self.rebuild_services();
    }

    fn set_region_filter(&mut self, region: Option<Region>) {
        if self.region_filter != region {
            self.region_filter = region;
            self.rebuild_services();
        }
    }

    fn set_health_filter(&mut self, filter: HealthFilter) {
        if self.health_filter != filter {
            self.health_filter = filter;
            self.rebuild_services();
        }
    }

    fn clear_filters(&mut self, now_ms: u32) {
        self.region_filter = None;
        self.health_filter = HealthFilter::All;
        self.filter_open = false;
        self.rebuild_services();
        self.push_toast_internal(ToastTone::Info, "Cleared service filters", now_ms);
    }

    fn set_selected_count(&mut self, count: usize) {
        let c = count as u32;
        if self.selected_count != c {
            self.selected_count = c;
        }
    }

    fn batch_restart_mask(&mut self, visible_mask: u64, now_ms: u32) {
        let mut restarted = 0u32;
        for vis in 0..SERVICE_COUNT {
            if (visible_mask & (1u64 << vis)) != 0 {
                if let Some(&svc_idx) = self.service_order.get(vis) {
                    self.restart_service_idx(svc_idx);
                    restarted += 1;
                }
            }
        }
        if restarted > 0 {
            self.rebuild_services();
            self.inspector_rev = self.inspector_rev.wrapping_add(1);
            let msg = alloc::format!("Restarted {restarted} service(s)");
            self.push_toast_internal(ToastTone::Success, msg, now_ms);
        }
    }

    fn batch_mute_mask(&mut self, visible_mask: u64, now_ms: u32) {
        let mut changed = 0u32;
        for vis in 0..SERVICE_COUNT {
            if (visible_mask & (1u64 << vis)) != 0 {
                if let Some(&svc_idx) = self.service_order.get(vis) {
                    let _ = self.toggle_mute_service_idx(svc_idx);
                    changed += 1;
                }
            }
        }
        if changed > 0 {
            self.rebuild_services();
            self.inspector_rev = self.inspector_rev.wrapping_add(1);
            let msg = alloc::format!("Toggled mute on {changed} service(s)");
            self.push_toast_internal(ToastTone::Warning, msg, now_ms);
        }
    }

    fn restart_all_degraded(&mut self, now_ms: u32) {
        let mut count = 0u32;
        for idx in 0..SERVICE_COUNT {
            if matches!(
                self.services[idx].health,
                ServiceHealth::Degraded | ServiceHealth::Warn
            ) {
                self.restart_service_idx(idx);
                count += 1;
            }
        }
        self.rebuild_services();
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
        let msg = if count > 0 {
            alloc::format!("Recovered {count} degraded/warn service(s)")
        } else {
            String::from("All services already healthy")
        };
        self.push_toast_internal(ToastTone::Success, msg, now_ms);
    }

    fn expand_all_tree(&mut self, now_ms: u32) {
        for flag in &mut self.tree_expanded {
            *flag = true;
        }
        self.rebuild_tree();
        self.push_toast_internal(ToastTone::Info, "Expanded topology tree", now_ms);
    }

    fn collapse_all_tree(&mut self, now_ms: u32) {
        for flag in &mut self.tree_expanded {
            *flag = false;
        }
        self.tree_expanded[0] = true; // Keep root visible
        self.rebuild_tree();
        self.push_toast_internal(ToastTone::Info, "Collapsed topology branches", now_ms);
    }

    fn handle_tree_nav_right(&mut self, visible_idx: u32) {
        match self.projection.nav_right(visible_idx as usize) {
            TreeNavAction::Expand(id) => {
                let idx = id.0 as usize;
                if idx < self.tree_expanded.len() && !self.tree_expanded[idx] {
                    self.tree_expanded[idx] = true;
                    self.rebuild_tree();
                }
            }
            TreeNavAction::FocusRow(child_row) => {
                self.select_tree_visible_row(child_row);
            }
            TreeNavAction::Collapse(_) | TreeNavAction::None => {}
        }
    }

    fn handle_tree_nav_left(&mut self, visible_idx: u32) {
        match self.projection.nav_left(visible_idx as usize) {
            TreeNavAction::Collapse(id) => {
                let idx = id.0 as usize;
                if idx < self.tree_expanded.len() && self.tree_expanded[idx] {
                    self.tree_expanded[idx] = false;
                    self.rebuild_tree();
                }
            }
            TreeNavAction::FocusRow(parent_row) => {
                self.select_tree_visible_row(parent_row);
            }
            TreeNavAction::Expand(_) | TreeNavAction::None => {}
        }
    }

    fn select_tree_visible_row(&mut self, visible_idx: u32) {
        let Some(row) = self.projection.get(visible_idx as usize) else {
            return;
        };
        self.active_tree_row = visible_idx;
        match TREE_NODES.get(row.id.0 as usize).copied() {
            Some(TreeNodeKind::Service { service_idx }) => {
                self.inspected = InspectedTarget::Service(service_idx);
            }
            Some(TreeNodeKind::Cluster { .. }) => {
                self.inspected = InspectedTarget::Cluster(row.id);
            }
            None => {}
        }
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
    }

    fn tap_tree_row(&mut self, visible_idx: u32, now_ms: u32) {
        let Some(row) = self.projection.get(visible_idx as usize) else {
            return;
        };
        self.active_tree_row = visible_idx;
        if row.has_children {
            let id = row.id.0 as usize;
            self.tree_expanded[id] = !self.tree_expanded[id];
            self.last_tap_toggle_ms = now_ms;
            self.rebuild_tree();
            self.inspected = InspectedTarget::Cluster(row.id);
        } else if let Some(TreeNodeKind::Service { service_idx }) =
            TREE_NODES.get(row.id.0 as usize).copied()
        {
            self.inspected = InspectedTarget::Service(service_idx);
        }
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
    }

    fn activate_tree_row(&mut self, visible_idx: u32, now_ms: u32) {
        let Some(row) = self.projection.get(visible_idx as usize) else {
            return;
        };
        if row.has_children {
            // Avoid double-toggling when a mouse double-tap already toggled via `tap_tree_row`.
            if now_ms.wrapping_sub(self.last_tap_toggle_ms) > 360 {
                let id = row.id.0 as usize;
                self.tree_expanded[id] = !self.tree_expanded[id];
                self.rebuild_tree();
            }
            self.inspected = InspectedTarget::Cluster(row.id);
        } else if let Some(TreeNodeKind::Service { service_idx }) =
            TREE_NODES.get(row.id.0 as usize).copied()
        {
            self.inspected = InspectedTarget::Service(service_idx);
            let msg = alloc::format!("Inspecting {}", SERVICE_SPECS[service_idx].name);
            self.push_toast_internal(ToastTone::Info, msg, now_ms);
        }
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
    }

    fn inspect_table_visible_row(&mut self, visible_idx: Option<u32>) {
        if let Some(i) = visible_idx {
            if let Some(&svc_idx) = self.service_order.get(i as usize) {
                self.inspected = InspectedTarget::Service(svc_idx);
                self.inspector_rev = self.inspector_rev.wrapping_add(1);
            }
        }
    }

    fn activate_table_visible_row(&mut self, visible_idx: u32, now_ms: u32) {
        if let Some(&svc_idx) = self.service_order.get(visible_idx as usize) {
            self.inspected = InspectedTarget::Service(svc_idx);
            self.inspector_rev = self.inspector_rev.wrapping_add(1);
            let spec = SERVICE_SPECS[svc_idx];
            let live = self.services[svc_idx];
            let msg = alloc::format!(
                "{} [{}] {}% {}ms",
                spec.name,
                live.health.label(),
                live.cpu,
                live.p99_ms
            );
            self.push_toast_internal(ToastTone::Info, msg, now_ms);
        }
    }

    fn log_ops_note(&mut self, note: &str, now_ms: u32) {
        let trimmed = note.trim();
        if trimmed.is_empty() {
            return;
        }
        self.note_count = self.note_count.wrapping_add(1);
        self.last_note_text.clear();
        self.last_note_text.push_str(trimmed);
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
        let target = self.inspector_title();
        let msg = alloc::format!("Note logged to {target}");
        self.push_toast_internal(ToastTone::Info, msg, now_ms);
    }

    fn tree_row_data(&self, visible_idx: u32) -> (TreeRow, Cow<'static, str>) {
        let row = self
            .projection
            .get(visible_idx as usize)
            .unwrap_or(TreeRow {
                id: TreeNodeId(0),
                parent: None,
                depth: 0,
                has_children: false,
                expanded: false,
                is_last: true,
                guides_mask: 0,
            });
        (row, Cow::Borrowed(tree_node_label(row.id)))
    }

    fn service_row_data(&self, visible_idx: u32) -> Option<(ServiceSpec, ServiceLive)> {
        let &idx = self.service_order.get(visible_idx as usize)?;
        Some((SERVICE_SPECS[idx], self.services[idx]))
    }

    fn service_cpu(&self, visible_idx: u32) -> u8 {
        self.service_order
            .get(visible_idx as usize)
            .map_or(0, |&idx| self.services[idx].cpu)
    }

    fn service_p99(&self, visible_idx: u32) -> u16 {
        self.service_order
            .get(visible_idx as usize)
            .map_or(0, |&idx| self.services[idx].p99_ms)
    }

    fn table_title_display(&self) -> TableTitleDisplay {
        TableTitleDisplay {
            region: self.region_filter,
            health: self.health_filter,
            count: self.service_count,
        }
    }

    fn metric_label(&self, slot: u8) -> Cow<'static, str> {
        match (self.inspected, slot) {
            (InspectedTarget::Service(_), 0) => Cow::Borrowed("CPU"),
            (InspectedTarget::Service(_), 1) => Cow::Borrowed("P99"),
            (InspectedTarget::Service(_), _) => Cow::Borrowed("RPS"),
            (InspectedTarget::Cluster(_), 0) => Cow::Borrowed("Nodes"),
            (InspectedTarget::Cluster(_), 1) => Cow::Borrowed("Alerts"),
            (InspectedTarget::Cluster(_), _) => Cow::Borrowed("Avg%"),
        }
    }

    fn metric_display(&self, slot: u8) -> MetricDisplay {
        match self.inspected {
            InspectedTarget::Service(idx) => {
                let live = self.services[idx];
                match slot {
                    0 => MetricDisplay {
                        value: u32::from(live.cpu),
                        kind: MetricKind::Percent,
                    },
                    1 => MetricDisplay {
                        value: u32::from(live.p99_ms),
                        kind: MetricKind::Millis,
                    },
                    _ => MetricDisplay {
                        value: u32::from(live.rps),
                        kind: MetricKind::Rps,
                    },
                }
            }
            InspectedTarget::Cluster(id) => {
                let region_match = match TREE_NODES.get(id.0 as usize).copied() {
                    Some(TreeNodeKind::Cluster { region, .. }) => region,
                    _ => None,
                };
                let mut total = 0u32;
                let mut alerts = 0u32;
                let mut cpu_sum = 0u32;
                for (spec, live) in SERVICE_SPECS.iter().zip(self.services.iter()) {
                    if region_match.is_some_and(|r| spec.region != r) {
                        continue;
                    }
                    total += 1;
                    cpu_sum += u32::from(live.cpu);
                    if matches!(live.health, ServiceHealth::Warn | ServiceHealth::Degraded) {
                        alerts += 1;
                    }
                }
                let avg_cpu = cpu_sum.checked_div(total).unwrap_or(0);
                match slot {
                    0 => MetricDisplay {
                        value: total,
                        kind: MetricKind::Count,
                    },
                    1 => MetricDisplay {
                        value: alerts,
                        kind: MetricKind::Count,
                    },
                    _ => MetricDisplay {
                        value: avg_cpu,
                        kind: MetricKind::Percent,
                    },
                }
            }
        }
    }

    fn inspector_title(&self) -> Cow<'static, str> {
        Cow::Borrowed(match self.inspected {
            InspectedTarget::Service(idx) => SERVICE_SPECS[idx].name,
            InspectedTarget::Cluster(id) => tree_node_label(id),
        })
    }

    fn inspector_subtitle_display(&self) -> InspectorSubDisplay {
        InspectorSubDisplay {
            target: self.inspected,
        }
    }

    fn inspector_badge(&self) -> (Cow<'static, str>, ColorToken) {
        match self.inspected {
            InspectedTarget::Service(idx) => {
                let h = self.services[idx].health;
                (Cow::Borrowed(h.label()), h.color())
            }
            InspectedTarget::Cluster(_) => (Cow::Borrowed("CLUSTER"), ColorToken::Primary),
        }
    }

    fn has_active_filter(&self) -> bool {
        self.region_filter.is_some() || self.health_filter != HealthFilter::All
    }
}

fn current_ms(clock: Option<&MonoClock>, fallback: Option<&WorkbenchClock>) -> u32 {
    if let Some(c) = clock {
        let ms = c.now_ms();
        if ms > 0 || fallback.is_none() {
            return ms;
        }
    }
    fallback.map_or(0, |f| f.fallback_ms)
}

#[crate::system(order = PreRender)]
fn tick_workbench(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    dt: res!(optional DeltaTimeMs),
    tick: res!(mut WorkbenchClock),
) {
    let dt_ms = u32::from(dt.map_or(16, |d| d.0));
    tick.fallback_ms = tick.fallback_ms.wrapping_add(dt_ms);
    let now_ms = current_ms(clock.as_deref(), Some(&tick));

    if !tick.initialized {
        tick.initialized = true;
        tick.last_telemetry_ms = now_ms;
    }

    state.expire_toasts(now_ms);

    if state.streaming() && now_ms.wrapping_sub(tick.last_telemetry_ms) >= 650 {
        tick.last_telemetry_ms = now_ms;
        state.tick_telemetry();
    }
}

fn execute_palette_action(
    action: PaletteAction,
    state: &<WorkbenchDemoState as crate::core::model::BindType>::Shared,
    now_ms: u32,
    reset_splits: &mut bool,
) {
    match action {
        PaletteAction::ToggleStream => state.toggle_streaming(now_ms),
        PaletteAction::EmitToast => state.emit_demo_toast(now_ms),
        PaletteAction::FilterAlerts => {
            state.set_health_filter(HealthFilter::Alerts);
            state.push_toast(
                ToastTone::Warning,
                Cow::Borrowed("Filtered to WARN / DEG services"),
                now_ms,
            );
        }
        PaletteAction::FilterUsEast => {
            state.set_region_filter(Some(Region::UsEast));
            state.push_toast(
                ToastTone::Info,
                Cow::Borrowed("Scoped table to us-east"),
                now_ms,
            );
        }
        PaletteAction::FilterEuWest => {
            state.set_region_filter(Some(Region::EuWest));
            state.push_toast(
                ToastTone::Info,
                Cow::Borrowed("Scoped table to eu-west"),
                now_ms,
            );
        }
        PaletteAction::FilterApSouth => {
            state.set_region_filter(Some(Region::ApSouth));
            state.push_toast(
                ToastTone::Info,
                Cow::Borrowed("Scoped table to ap-south"),
                now_ms,
            );
        }
        PaletteAction::ClearFilters => state.clear_filters(now_ms),
        PaletteAction::RestartDegraded => state.restart_all_degraded(now_ms),
        PaletteAction::ExpandAllFolders => state.expand_all_tree(now_ms),
        PaletteAction::CollapseFolders => state.collapse_all_tree(now_ms),
        PaletteAction::ResetSplits => {
            *reset_splits = true;
            state.set_outer_ratio(Fixed::from_f32(0.30));
            state.set_inner_ratio(Fixed::from_f32(0.62));
            state.push_toast(
                ToastTone::Info,
                Cow::Borrowed("Split pane ratios reset"),
                now_ms,
            );
        }
        PaletteAction::SortCpuDesc => {
            state.set_sort(3, true);
            state.push_toast(
                ToastTone::Info,
                Cow::Borrowed("Sorted services by CPU descending"),
                now_ms,
            );
        }
    }
}

#[crate::event]
fn on_toggle_stream(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.toggle_streaming(now_ms);
}

#[crate::event]
fn on_emit_toast(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.emit_demo_toast(now_ms);
}

#[crate::event]
fn on_open_palette(
    state: model!(WorkbenchDemoState),
    keymap: res!(mut KeymapState),
    palette_editors: query!(mut TextEditing; with PaletteInputMarker;),
) {
    for mut editing in palette_editors {
        let _ = editing.set_text("");
    }
    state.open_palette();
    keymap.set_scope("palette");
}

#[crate::event]
fn on_close_palette(state: model!(WorkbenchDemoState), keymap: res!(mut KeymapState)) {
    state.close_palette();
    keymap.set_scope("workbench");
}

#[crate::event]
fn on_palette_query_changed(state: model!(WorkbenchDemoState), doc: model!(TextDocument)) {
    let query = doc.read_str(|s| String::from(s));
    state.filter_palette(query.trim());
}

#[crate::event]
fn on_palette_input_key(
    ev: event!(Key),
    state: model!(WorkbenchDemoState),
    lists: query!(mut ListSelection; with PaletteListMarker;),
) -> bool {
    if !ev.pressed {
        return false;
    }
    let delta = match ev.physical {
        Some(PhysicalKey::ArrowDown) => 1,
        Some(PhysicalKey::ArrowUp) => -1,
        _ => return false,
    };
    state.step_palette_active(delta);
    let next = state.palette_active();
    for mut sel in lists {
        let _ = sel.set_active(Some(ListKey::Index(next)));
    }
    true
}

#[crate::event]
fn on_palette_submit(
    state: model!(WorkbenchDemoState),
    keymap: res!(mut KeymapState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    splits: query!(mut SplitPane),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    let row = state.palette_active();
    if let Some(action) = state.palette_action_at(row) {
        let mut reset_splits = false;
        execute_palette_action(action, state, now_ms, &mut reset_splits);
        if reset_splits {
            for mut split in splits {
                split.ratio = split.default_ratio;
            }
        }
    }
    state.close_palette();
    keymap.set_scope("workbench");
}

#[crate::event]
fn on_palette_row_tap(
    item: model!(ListItem),
    state: model!(WorkbenchDemoState),
    keymap: res!(mut KeymapState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    splits: query!(mut SplitPane),
) -> bool {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    if let Some(action) = state.palette_action_at(item.index()) {
        let mut reset_splits = false;
        execute_palette_action(action, state, now_ms, &mut reset_splits);
        if reset_splits {
            for mut split in splits {
                split.ratio = split.default_ratio;
            }
        }
    }
    state.close_palette();
    keymap.set_scope("workbench");
    true
}

#[crate::event]
fn on_palette_activated(
    ev: event!(ListActivated),
    state: model!(WorkbenchDemoState),
    keymap: res!(mut KeymapState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    splits: query!(mut SplitPane),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    if let Some(action) = state.palette_action_at(ev.index) {
        let mut reset_splits = false;
        execute_palette_action(action, state, now_ms, &mut reset_splits);
        if reset_splits {
            for mut split in splits {
                split.ratio = split.default_ratio;
            }
        }
    }
    state.close_palette();
    keymap.set_scope("workbench");
}

#[crate::event]
fn on_tree_expand(
    ev: event!(TreeExpandRequested),
    state: model!(WorkbenchDemoState),
    trees: query!(mut ListSelection; with TreeExplorerMarker;),
) {
    let before = state.active_tree_row();
    state.handle_tree_nav_right(ev.index);
    let after = state.active_tree_row();
    if after != before {
        for mut sel in trees {
            let _ = sel.set_active(Some(ListKey::Index(after)));
        }
    }
}

#[crate::event]
fn on_tree_collapse(
    ev: event!(TreeCollapseRequested),
    state: model!(WorkbenchDemoState),
    trees: query!(mut ListSelection; with TreeExplorerMarker;),
) {
    let before = state.active_tree_row();
    state.handle_tree_nav_left(ev.index);
    let after = state.active_tree_row();
    if after != before {
        for mut sel in trees {
            let _ = sel.set_active(Some(ListKey::Index(after)));
        }
    }
}

#[crate::event]
fn on_tree_row_tap(
    item: model!(ListItem),
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) -> bool {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.tap_tree_row(item.index(), now_ms);
    // Return `false` so `ListSelection` also sets active focus on the tapped row.
    false
}

#[crate::event]
fn on_tree_activated(
    ev: event!(ListActivated),
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.activate_tree_row(ev.index, now_ms);
}

#[crate::event]
fn on_table_sort(
    ev: event!(SortChanged),
    state: model!(WorkbenchDemoState),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    for mut sel in tables {
        let _ = sel.clear_selection();
    }
    state.set_selected_count(0);
    state.set_sort(ev.column, ev.descending);
}

#[crate::event]
fn on_table_activated(
    ev: event!(ListActivated),
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.activate_table_visible_row(ev.index, now_ms);
}

#[crate::event]
fn on_row_ctx_button_tap(
    ev: event!(Tap),
    item: model!(ListItem),
    state: model!(WorkbenchDemoState),
    menus: query!(mut Popover; with RowContextMenuMarker;),
) -> bool {
    let pt = Point::new(ev.x, ev.y);
    state.open_ctx_menu_for_visible_row(item.index(), pt);
    if state.ctx_menu_open() {
        for mut pop in menus {
            pop.anchor = AnchorTarget::Point(pt);
        }
    }
    // Consume tap so clicking the row's action trigger does not toggle multi-selection.
    true
}

#[crate::event]
fn on_inspector_ctx_tap(
    ev: event!(Tap),
    state: model!(WorkbenchDemoState),
    menus: query!(mut Popover; with RowContextMenuMarker;),
) -> bool {
    let pt = Point::new(ev.x, ev.y);
    state.open_ctx_menu_for_inspected(pt);
    for mut pop in menus {
        pop.anchor = AnchorTarget::Point(pt);
    }
    true
}

#[crate::event]
fn on_ctx_restart(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.restart_ctx_service(now_ms);
}

#[crate::event]
fn on_ctx_mute(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.toggle_mute_ctx_service(now_ms);
}

#[crate::event]
fn on_batch_restart(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    let mut mask = 0u64;
    for sel in tables {
        for &key in sel.selected_keys() {
            if let ListKey::Index(i) = key {
                if (i as usize) < SERVICE_COUNT {
                    mask |= 1u64 << i;
                }
            }
        }
    }
    state.batch_restart_mask(mask, now_ms);
}

#[crate::event]
fn on_batch_mute(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    let mut mask = 0u64;
    for sel in tables {
        for &key in sel.selected_keys() {
            if let ListKey::Index(i) = key {
                if (i as usize) < SERVICE_COUNT {
                    mask |= 1u64 << i;
                }
            }
        }
    }
    state.batch_mute_mask(mask, now_ms);
}

#[crate::event]
fn on_batch_clear(
    state: model!(WorkbenchDemoState),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    for mut sel in tables {
        let _ = sel.clear_selection();
    }
    state.set_selected_count(0);
}

#[crate::event]
fn on_set_region_filter(
    region: Option<Region>,
    state: model!(WorkbenchDemoState),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    for mut sel in tables {
        let _ = sel.clear_selection();
    }
    state.set_selected_count(0);
    state.set_region_filter(region);
}

#[crate::event]
fn on_set_health_filter(
    filter: HealthFilter,
    state: model!(WorkbenchDemoState),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    for mut sel in tables {
        let _ = sel.clear_selection();
    }
    state.set_selected_count(0);
    state.set_health_filter(filter);
}

#[crate::event]
fn on_clear_filters(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    for mut sel in tables {
        let _ = sel.clear_selection();
    }
    state.set_selected_count(0);
    state.clear_filters(now_ms);
}

#[crate::event]
fn on_log_note(
    state: model!(WorkbenchDemoState),
    note_doc: model!(TextDocument),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    editors: query!(mut TextEditing; with NoteInputMarker;),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    let text = note_doc.read_str(|s| String::from(s));
    if text.trim().is_empty() {
        return;
    }
    state.log_ops_note(&text, now_ms);
    for mut editing in editors {
        let _ = editing.set_text("");
    }
}

#[crate::event]
fn on_workbench_keymap(
    ev: event!(KeymapTriggered),
    state: model!(WorkbenchDemoState),
    keymap: res!(mut KeymapState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    palette_editors: query!(mut TextEditing; with PaletteInputMarker;),
    menus: query!(mut Popover; with RowContextMenuMarker;),
    splits: query!(mut SplitPane),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    match ev.action {
        "workbench.stream" => state.toggle_streaming(now_ms),
        "workbench.toast" => state.emit_demo_toast(now_ms),
        "workbench.filter" => state.toggle_filter_popover(),
        "workbench.ctx" => {
            let pt = Point::new(260, 140);
            state.open_ctx_menu_for_inspected(pt);
            for mut pop in menus {
                pop.anchor = AnchorTarget::Point(pt);
            }
        }
        "workbench.palette" => {
            for mut editing in palette_editors {
                let _ = editing.set_text("");
            }
            state.open_palette();
            keymap.set_scope("palette");
        }
        "palette.close" => {
            state.close_palette();
            keymap.set_scope("workbench");
        }
        "palette.run" => {
            let row = state.palette_active();
            if let Some(action) = state.palette_action_at(row) {
                let mut reset_splits = false;
                execute_palette_action(action, state, now_ms, &mut reset_splits);
                if reset_splits {
                    for mut split in splits {
                        split.ratio = split.default_ratio;
                    }
                }
            }
            state.close_palette();
            keymap.set_scope("workbench");
        }
        _ => {}
    }
}

#[crate::compose]
fn tree_row_cell(
    item: model!(ListItem),
    state: model!(WorkbenchDemoState),
    cell_native: bool,
) -> Entity {
    let row_h = if cell_native { 1 } else { 22 };
    let pad = if cell_native {
        Padding::ZERO
    } else {
        Padding::horizontal(6)
    };
    let gap = if cell_native { 0 } else { 4 };
    crate::ui! {
        Row (
            height: row_h,
            padding: pad,
            gap: gap,
            align: AlignItems::Center,
            bg_color: ${
                if state.active_tree_row() == item.index() {
                    ColorToken::SurfaceVariant
                } else {
                    ColorToken::Surface
                }
            }
        ) {
            TreeGuides (
                depth: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.depth
                    }
                },
                has_children: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.has_children
                    }
                },
                expanded: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.expanded
                    }
                },
                is_last: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.is_last
                    }
                },
                guides_mask: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.guides_mask
                    }
                },
                color: ${
                    if state.active_tree_row() == item.index() {
                        ColorToken::Primary
                    } else {
                        ColorToken::OnSurfaceVariant
                    }
                }
            )
            Text (
                ${
                    let _ = state.tree_rev();
                    state.tree_row_data(item.index()).1
                },
                grow: Fixed::ONE,
                font_size: 11,
                paragraph: LABEL_START,
                text_color: ${
                    if state.active_tree_row() == item.index() {
                        ColorToken::Primary
                    } else {
                        ColorToken::OnSurface
                    }
                }
            )
        } on Tap(on_tree_row_tap::callback(item.clone(), state.clone()))
    }
}

#[crate::event]
fn make_tree_row(
    state: model!(WorkbenchDemoState),
    cell_native: bool,
    event: event!(CreateCell),
) -> Entity {
    crate::ui! {
        tree_row_cell (event.item.clone(), state.clone(), cell_native)
    }
}

#[crate::compose]
fn service_table_row(
    item: model!(ListItem),
    state: model!(WorkbenchDemoState),
    cell_native: bool,
) -> Entity {
    let act_h = if cell_native { 1 } else { 18 };
    let act_pad = if cell_native {
        Padding::ZERO
    } else {
        Padding::hv_px(4, 0)
    };
    let act_rad = if cell_native { 0 } else { 4 };
    crate::ui! {
        Row (
            align: AlignItems::Center,
            bg_color: ${
                if item.is_selected() || item.is_active() {
                    ColorToken::SurfaceVariant
                } else {
                    ColorToken::Surface
                }
            }
        ) {
            Row (gap: if cell_native { 1 } else { 5 }, align: AlignItems::Center) {
                Text (
                    ${ if item.is_selected() { Cow::Borrowed("●") } else { Cow::Borrowed("·") } },
                    font_size: 10,
                    paragraph: LABEL_CENTER,
                    text_color: ${ if item.is_selected() { ColorToken::Primary } else { ColorToken::OnSurfaceVariant } }
                )
                Text (
                    ${
                        let _ = state.service_rev();
                        let name = state.service_row_data(item.index()).map_or("", |(spec, _)| spec.name);
                        Cow::Borrowed(name)
                    },
                    grow: Fixed::ONE,
                    font_size: 11,
                    paragraph: LABEL_START,
                    text_color: ${
                        if item.is_selected() || item.is_active() {
                            ColorToken::Primary
                        } else {
                            ColorToken::OnSurface
                        }
                    }
                )
            }
            Text (
                ${
                    let _ = state.service_rev();
                    let reg = state
                        .service_row_data(item.index())
                        .map_or("", |(spec, _)| spec.region.label());
                    Cow::Borrowed(reg)
                },
                font_size: 10,
                paragraph: LABEL_START,
                text_color: ColorToken::OnSurfaceVariant
            )
            Text (
                ${
                    let _ = state.service_rev();
                    let st = state
                        .service_row_data(item.index())
                        .map_or("", |(_, live)| live.health.label());
                    Cow::Borrowed(st)
                },
                font_size: 10,
                paragraph: LABEL_START,
                text_color: ${
                    let _ = state.service_rev();
                    state
                        .service_row_data(item.index())
                        .map_or(ColorToken::OnSurfaceVariant, |(_, live)| live.health.color())
                }
            )
            Text (
                text: ${
                    let _ = state.service_rev();
                    format_args!("{}%", state.service_cpu(item.index()))
                },
                capacity: 8,
                font_size: 10,
                paragraph: LABEL_END,
                text_color: ColorToken::OnSurface
            )
            Text (
                text: ${
                    let _ = state.service_rev();
                    format_args!("{}ms", state.service_p99(item.index()))
                },
                capacity: 10,
                font_size: 10,
                paragraph: LABEL_END,
                text_color: ColorToken::OnSurfaceVariant
            )
            Button (
                size: ButtonSize::Custom,
                height: act_h,
                padding: act_pad,
                border_radius: act_rad,
                normal_color: ColorToken::SurfaceVariant,
                pressed_color: ColorToken::Primary,
                style: StylePreset::CENTER
            ) [
                PointerFocus::Preserve,
            ] {
                Text (
                    "...",
                    font_size: 10,
                    text_color: ColorToken::OnSurface,
                    paragraph: LABEL_CENTER
                ) [
                    IgnoreHitTest,
                ]
            } on Tap(on_row_ctx_button_tap::callback(item.clone(), state.clone()))
        }
    }
}

#[crate::event]
fn make_service_row(
    state: model!(WorkbenchDemoState),
    cell_native: bool,
    event: event!(CreateRow),
) -> Entity {
    crate::ui! {
        service_table_row (event.item.clone(), state.clone(), cell_native)
    }
}

#[crate::compose]
fn palette_row_cell(
    item: model!(ListItem),
    state: model!(WorkbenchDemoState),
    cell_native: bool,
) -> Entity {
    let row_h = if cell_native { 1 } else { 24 };
    let pad = if cell_native {
        Padding::horizontal(1)
    } else {
        Padding::horizontal(8)
    };
    crate::ui! {
        Row (
            height: row_h,
            padding: pad,
            gap: if cell_native { 1 } else { 8 },
            align: AlignItems::Center,
            bg_color: ${
                if state.palette_active() == item.index() || item.is_active() {
                    ColorToken::SurfaceVariant
                } else {
                    ColorToken::Surface
                }
            }
        ) {
            Text (
                ${
                    let _ = state.palette_rev();
                    state.palette_row_info(item.index()).0
                },
                grow: Fixed::ONE,
                font_size: 11,
                paragraph: LABEL_START,
                text_color: ${
                    if state.palette_active() == item.index() || item.is_active() {
                        ColorToken::Primary
                    } else {
                        ColorToken::OnSurface
                    }
                }
            )
            Text (
                ${
                    let _ = state.palette_rev();
                    state.palette_row_info(item.index()).1
                },
                font_size: 10,
                paragraph: LABEL_END,
                text_color: ColorToken::OnSurfaceVariant
            )
        } on Tap(on_palette_row_tap::callback(item.clone(), state.clone()))
    }
}

#[crate::event]
fn make_palette_row(
    state: model!(WorkbenchDemoState),
    cell_native: bool,
    event: event!(CreateCell),
) -> Entity {
    crate::ui! {
        palette_row_cell (event.item.clone(), state.clone(), cell_native)
    }
}

#[crate::compose]
fn metric_badge(label_idx: u8, state: model!(WorkbenchDemoState), cell_native: bool) -> Entity {
    let pad = if cell_native {
        Padding::hv(1.em(), 0.em())
    } else {
        Padding::hv(0.5_f32.em(), 0.2_f32.em())
    };
    let radius = if cell_native { 0 } else { 4 };
    crate::ui! {
        Row (
            grow: Fixed::ONE,
            min_width: if cell_native { 7.em() } else { 4.2_f32.em() },
            padding: pad,
            gap: 0.35_f32.em(),
            align: AlignItems::Center,
            justify: JustifyContent::SpaceBetween,
            bg_color: ColorToken::SurfaceVariant,
            border: (ColorToken::Outline, 1),
            border_radius: radius
        ) {
            Text (
                ${
                    let _ = state.inspector_rev();
                    state.metric_label(label_idx)
                },
                font_size: 10,
                paragraph: LABEL_START,
                text_color: ColorToken::OnSurfaceVariant
            )
            Text (
                text: ${
                    let _ = state.inspector_rev();
                    format_args!("{}", state.metric_display(label_idx))
                },
                capacity: 10,
                font_size: 10,
                paragraph: LABEL_END,
                text_color: ColorToken::OnSurface
            )
        }
    }
}

#[crate::compose]
fn filter_chip_region(
    label: &'static str,
    region: Option<Region>,
    state: model!(WorkbenchDemoState),
    cell_native: bool,
) -> Entity {
    let h = if cell_native { 1 } else { 22 };
    let pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(6, 0)
    };
    let rad = if cell_native { 0 } else { 4 };
    crate::ui! {
        Button (
            size: ButtonSize::Custom,
            grow: Fixed::ONE,
            height: h,
            padding: pad,
            border: (ColorToken::Outline, 1),
            border_radius: rad,
            normal_color: ${
                if state.region_filter() == region {
                    ColorToken::Primary
                } else {
                    ColorToken::SurfaceVariant
                }
            },
            pressed_color: ColorToken::Primary,
            style: StylePreset::CENTER
        ) [
            Focusable,
            PointerFocus::Preserve,
        ] {
            Text (
                label,
                font_size: 10,
                paragraph: LABEL_CENTER,
                text_color: ${
                    if state.region_filter() == region {
                        ColorToken::OnPrimary
                    } else {
                        ColorToken::OnSurface
                    }
                }
            ) [
                IgnoreHitTest,
            ]
        } on Tap(on_set_region_filter::callback(region, state.clone()))
    }
}

#[crate::compose]
fn filter_chip_health(
    filter: HealthFilter,
    state: model!(WorkbenchDemoState),
    cell_native: bool,
) -> Entity {
    let h = if cell_native { 1 } else { 22 };
    let pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(6, 0)
    };
    let rad = if cell_native { 0 } else { 4 };
    crate::ui! {
        Button (
            size: ButtonSize::Custom,
            grow: Fixed::ONE,
            height: h,
            padding: pad,
            border: (ColorToken::Outline, 1),
            border_radius: rad,
            normal_color: ${
                if state.health_filter() == filter {
                    ColorToken::Primary
                } else {
                    ColorToken::SurfaceVariant
                }
            },
            pressed_color: ColorToken::Primary,
            style: StylePreset::CENTER
        ) [
            Focusable,
            PointerFocus::Preserve,
        ] {
            Text (
                filter.label(),
                font_size: 10,
                paragraph: LABEL_CENTER,
                text_color: ${
                    if state.health_filter() == filter {
                        ColorToken::OnPrimary
                    } else {
                        ColorToken::OnSurface
                    }
                }
            ) [
                IgnoreHitTest,
            ]
        } on Tap(on_set_health_filter::callback(filter, state.clone()))
    }
}

//~focus-start
#[crate::compose]
fn workbench_view(
    state: model!(WorkbenchDemoState),
    note_doc: model!(TextDocument),
    cell_native: bool,
) {
    let note_editing = TextEditing::new(note_doc.clone());
    let header_h = if cell_native { 1 } else { 32 };
    let pane_hdr_h = if cell_native { 1 } else { 22 };
    let footer_h = if cell_native { 1 } else { 22 };
    let btn_h = if cell_native { 1 } else { 22 };
    let btn_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(6, 0)
    };
    let small_btn_h = if cell_native { 1 } else { 19 };
    let radius = if cell_native { 0 } else { 6 };
    let btn_radius = if cell_native { 0 } else { 5 };
    let outer_pad = if cell_native {
        Padding::ZERO
    } else {
        Padding::all(6)
    };
    let hdr_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(8, 0)
    };
    let pill_pad = if cell_native {
        Padding::ZERO
    } else {
        Padding::hv_px(5, 1)
    };
    let outer_gap = if cell_native { 0 } else { 6 };

    crate::ui! {
        Column (
            id: "wb_shell",
            grow: Fixed::ONE,
            bg_color: ColorToken::Surface
        ) {
            // Top Studio Header Bar
            Row (
                height: header_h,
                padding: hdr_pad,
                gap: if cell_native { 1 } else { 5 },
                align: AlignItems::Center,
                bg_color: ColorToken::SurfaceVariant
            ) {
                Spinner (
                    id: "wb_spinner",
                    active: ${ state.streaming() },
                    color: ${ if state.streaming() { ColorToken::Success } else { ColorToken::OnSurfaceVariant } }
                )
                Text (
                    "Workbench",
                    font: FontToken::Heading,
                    font_size: 11,
                    paragraph: LABEL_START,
                    text_color: ColorToken::OnSurface
                )
                Row (
                    padding: pill_pad,
                    border_radius: if cell_native { 0 } else { 8 },
                    border: (ColorToken::Outline, 1),
                    align: AlignItems::Center,
                    bg_color: ${ if state.streaming() { ColorToken::Primary } else { ColorToken::Surface } }
                ) {
                    Text (
                        ${ if state.streaming() { Cow::Borrowed("LIVE") } else { Cow::Borrowed("PAUSED") } },
                        font_size: 9,
                        paragraph: LABEL_CENTER,
                        text_color: ${ if state.streaming() { ColorToken::OnPrimary } else { ColorToken::OnSurfaceVariant } }
                    )
                }
                Divider (
                    orientation: DividerOrientation::Vertical,
                    height: if cell_native { 1 } else { 16 },
                    color: ColorToken::Outline
                )
                Spacer ()
                Button (
                    id: "wb_stream_btn",
                    size: ButtonSize::Custom,
                    height: btn_h,
                    padding: btn_pad,
                    border: (ColorToken::Outline, 1),
                    border_radius: btn_radius,
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    Focusable,
                    PointerFocus::Preserve,
                ] {
                    Text (
                        ${ if state.streaming() { Cow::Borrowed("Pause") } else { Cow::Borrowed("Stream") } },
                        font_size: 10,
                        text_color: ColorToken::OnSurface,
                        paragraph: LABEL_CENTER
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap(on_toggle_stream::callback(state.clone()))
                Button (
                    id: "wb_palette_btn",
                    size: ButtonSize::Custom,
                    height: btn_h,
                    padding: btn_pad,
                    border: (ColorToken::Outline, 1),
                    border_radius: btn_radius,
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    Focusable,
                    PointerFocus::Preserve,
                ] {
                    Text (
                        "Palette",
                        font_size: 10,
                        text_color: ColorToken::Primary,
                        paragraph: LABEL_CENTER
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap(on_open_palette::callback(state.clone()))
                Button (
                    id: "wb_toast_btn",
                    size: ButtonSize::Custom,
                    height: btn_h,
                    padding: btn_pad,
                    border: (ColorToken::Outline, 1),
                    border_radius: btn_radius,
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    Focusable,
                    PointerFocus::Preserve,
                ] {
                    Text (
                        "Toast",
                        font_size: 10,
                        text_color: ColorToken::OnSurface,
                        paragraph: LABEL_CENTER
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap(on_emit_toast::callback(state.clone()))
                Button (
                    id: "wb_filter_btn",
                    size: ButtonSize::Custom,
                    height: btn_h,
                    padding: btn_pad,
                    border: (ColorToken::Outline, 1),
                    border_radius: btn_radius,
                    normal_color: ${
                        if state.has_active_filter() || state.filter_open() {
                            ColorToken::Primary
                        } else {
                            ColorToken::Surface
                        }
                    },
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    Focusable,
                    PointerFocus::Preserve,
                ] {
                    Text (
                        "Filter",
                        font_size: 10,
                        text_color: ${
                            if state.has_active_filter() || state.filter_open() {
                                ColorToken::OnPrimary
                            } else {
                                ColorToken::OnSurface
                            }
                        },
                        paragraph: LABEL_CENTER
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap { state.toggle_filter_popover(); }
            }
            Divider (color: ColorToken::Outline)

            // Main Nested SplitPane Workspace
            Column (
                grow: Fixed::ONE,
                padding: outer_pad,
                gap: outer_gap
            ) {
                SplitPane (
                    id: "wb_outer_split",
                    grow: Fixed::ONE,
                    orientation: SplitDirection::Horizontal,
                    ratio: Fixed::from_f32(0.30),
                    default_ratio: Fixed::from_f32(0.30),
                    min_first: if cell_native { 16 } else { 96 },
                    min_second: if cell_native { 26 } else { 196 }
                ) [
                    Focusable,
                ] {
                    // Left Pane: Interactive Fleet Topology TreeView
                    Column (
                        grow: Fixed::ONE,
                        bg_color: ColorToken::Surface,
                        border: (ColorToken::Outline, 1),
                        border_radius: radius,
                        clip_children: true
                    ) {
                        Row (
                            height: pane_hdr_h,
                            padding: hdr_pad,
                            gap: 4,
                            align: AlignItems::Center,
                            justify: JustifyContent::SpaceBetween,
                            bg_color: ColorToken::SurfaceVariant
                        ) {
                            Text (
                                "Explorer",
                                grow: Fixed::ONE,
                                font_size: 10,
                                paragraph: LABEL_START,
                                text_color: ColorToken::OnSurface
                            )
                            Text (
                                text: ${ format_args!("{}%", state.outer_ratio_pct()) },
                                capacity: 8,
                                id: "wb_outer_ratio_readout",
                                font_size: 10,
                                paragraph: LABEL_END,
                                text_color: ColorToken::OnSurfaceVariant
                            )
                        }
                        Divider (color: ColorToken::Outline)
                        LazyList (
                            id: "wb_tree",
                            grow: Fixed::ONE,
                            items: ${ state.tree_count() },
                            item_extent: if cell_native { 1 } else { 22 }
                        ) [
                            Focusable,
                            TreeExplorerMarker,
                            ListSelection::single().with_active(Some(ListKey::Index(0))),
                            TreeNavigation,
                            Scrollbar::vertical(),
                        ]
                            on CreateCell(make_tree_row::callback(state.clone(), cell_native))
                            on ListActiveChanged {
                                if let Some(idx) = event.index {
                                    state.select_tree_visible_row(idx);
                                }
                            }
                            on TreeExpandRequested(on_tree_expand::callback(state.clone()))
                            on TreeCollapseRequested(on_tree_collapse::callback(state.clone()))
                            on ListActivated(on_tree_activated::callback(state.clone()))
                    }

                    // Right Pane: Inner Vertical SplitPane (Table + Inspector)
                    SplitPane (
                        id: "wb_inner_split",
                        grow: Fixed::ONE,
                        orientation: SplitDirection::Vertical,
                        ratio: Fixed::from_f32(0.62),
                        default_ratio: Fixed::from_f32(0.62),
                        min_first: if cell_native { 5 } else { 96 },
                        min_second: if cell_native { 5 } else { 88 }
                    ) [
                        Focusable,
                    ] {
                        // Top: Virtualized Multi-Select Telemetry Table
                        Column (
                            grow: Fixed::ONE,
                            bg_color: ColorToken::Surface,
                            border: (ColorToken::Outline, 1),
                            border_radius: radius,
                            clip_children: true
                        ) {
                            Row (
                                height: pane_hdr_h,
                                padding: hdr_pad,
                                gap: 6,
                                align: AlignItems::Center,
                                bg_color: ColorToken::SurfaceVariant
                            ) {
                                Text (
                                    text: ${
                                        let _ = state.service_rev();
                                        format_args!("{}", state.table_title_display())
                                    },
                                    capacity: 40,
                                    grow: Fixed::ONE,
                                    font_size: 10,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::OnSurface
                                )
                                Text (
                                    text: ${ format_args!("{}/{}", state.inner_ratio_pct(), 100 - state.inner_ratio_pct()) },
                                    capacity: 8,
                                    id: "wb_inner_ratio_readout",
                                    font_size: 10,
                                    paragraph: LABEL_END,
                                    text_color: ColorToken::OnSurfaceVariant
                                )
                            }
                            if ${ state.selected_count() > 0 } {
                                Divider (color: ColorToken::Outline)
                                Row (
                                    id: "wb_batch_strip",
                                    height: if cell_native { 1 } else { 24 },
                                    padding: hdr_pad,
                                    gap: if cell_native { 1 } else { 5 },
                                    align: AlignItems::Center,
                                    bg_color: ColorToken::SurfaceVariant
                                ) {
                                    Text (
                                        text: ${ format_args!("{} selected", state.selected_count()) },
                                        capacity: 18,
                                        font_size: 10,
                                        paragraph: LABEL_START,
                                        text_color: ColorToken::Primary
                                    )
                                    Spacer ()
                                    Button (
                                        id: "wb_batch_restart",
                                        size: ButtonSize::Custom,
                                        height: small_btn_h,
                                        padding: btn_pad,
                                        border: (ColorToken::Outline, 1),
                                        border_radius: btn_radius,
                                        normal_color: ColorToken::Surface,
                                        pressed_color: ColorToken::Primary,
                                        style: StylePreset::CENTER
                                    ) [
                                        Focusable,
                                        PointerFocus::Preserve,
                                    ] {
                                        Text (
                                            "Restart",
                                            font_size: 10,
                                            text_color: ColorToken::Success,
                                            paragraph: LABEL_CENTER
                                        ) [
                                            IgnoreHitTest,
                                        ]
                                    } on Tap(on_batch_restart::callback(state.clone()))
                                    Button (
                                        id: "wb_batch_mute",
                                        size: ButtonSize::Custom,
                                        height: small_btn_h,
                                        padding: btn_pad,
                                        border: (ColorToken::Outline, 1),
                                        border_radius: btn_radius,
                                        normal_color: ColorToken::Surface,
                                        pressed_color: ColorToken::Primary,
                                        style: StylePreset::CENTER
                                    ) [
                                        Focusable,
                                        PointerFocus::Preserve,
                                    ] {
                                        Text (
                                            "Mute",
                                            font_size: 10,
                                            text_color: ColorToken::Tertiary,
                                            paragraph: LABEL_CENTER
                                        ) [
                                            IgnoreHitTest,
                                        ]
                                    } on Tap(on_batch_mute::callback(state.clone()))
                                    Button (
                                        id: "wb_batch_clear",
                                        size: ButtonSize::Custom,
                                        height: small_btn_h,
                                        padding: btn_pad,
                                        border: (ColorToken::Outline, 1),
                                        border_radius: btn_radius,
                                        normal_color: ColorToken::Surface,
                                        pressed_color: ColorToken::Primary,
                                        style: StylePreset::CENTER
                                    ) [
                                        Focusable,
                                        PointerFocus::Preserve,
                                    ] {
                                        Text (
                                            "Clear",
                                            font_size: 10,
                                            text_color: ColorToken::OnSurfaceVariant,
                                            paragraph: LABEL_CENTER
                                        ) [
                                            IgnoreHitTest,
                                        ]
                                    } on Tap(on_batch_clear::callback(state.clone()))
                                }
                            }
                            Table (
                                id: "wb_table",
                                grow: Fixed::ONE,
                                font_size: 11,
                                column_gap: if cell_native { 1 } else { 6 },
                                columns: Cow::Borrowed(if cell_native { SERVICE_COLUMNS_TUI } else { SERVICE_COLUMNS_GUI }),
                                items: ${ state.service_count() },
                                row_height: Fixed::ZERO,
                                header_height: Fixed::ZERO,
                                sort: ${
                                    Some(TableSort {
                                        column: state.sort_col(),
                                        descending: state.sort_desc(),
                                    })
                                }
                            ) [
                                Focusable,
                                ServiceTableMarker,
                                ListSelection::multi().with_active(Some(ListKey::Index(0))),
                                Scrollbar::both(),
                            ]
                                on CreateRow(make_service_row::callback(state.clone(), cell_native))
                                on SortChanged(on_table_sort::callback(state.clone()))
                                on ListActiveChanged { state.inspect_table_visible_row(event.index); }
                                on ListSelectionChanged { state.set_selected_count(event.count); }
                                on ListActivated(on_table_activated::callback(state.clone()))
                        }

                        // Bottom: Live Detail Inspector & Dimension::Em Metrics Strip
                        Column (
                            id: "wb_inspector",
                            grow: Fixed::ONE,
                            padding: if cell_native {
                                Padding::hv(1.em(), 0.em())
                            } else {
                                Padding::hv(0.6_f32.em(), 0.35_f32.em())
                            },
                            gap: if cell_native { 0.em() } else { 0.3_f32.em() },
                            bg_color: ColorToken::Surface,
                            border: (ColorToken::Outline, 1),
                            border_radius: radius,
                            clip_children: true
                        ) {
                            Divider (
                                label: "Inspector",
                                color: ColorToken::Outline,
                                font_size: 10
                            )
                            Row (
                                gap: 0.4_f32.em(),
                                align: AlignItems::Center
                            ) {
                                Text (
                                    ${
                                        let _ = state.inspector_rev();
                                        state.inspector_title()
                                    },
                                    grow: Fixed::ONE,
                                    font: FontToken::Heading,
                                    font_size: 11,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::OnSurface
                                )
                                Text (
                                    text: ${
                                        let _ = state.inspector_rev();
                                        format_args!("{}", state.inspector_subtitle_display())
                                    },
                                    capacity: 24,
                                    font_size: 10,
                                    paragraph: LABEL_END,
                                    text_color: ColorToken::OnSurfaceVariant
                                )
                                Text (
                                    ${
                                        let _ = state.inspector_rev();
                                        state.inspector_badge().0
                                    },
                                    font_size: 10,
                                    paragraph: LABEL_CENTER,
                                    text_color: ${
                                        let _ = state.inspector_rev();
                                        state.inspector_badge().1
                                    }
                                )
                                Button (
                                    id: "wb_inspector_actions",
                                    size: ButtonSize::Custom,
                                    height: small_btn_h,
                                    padding: btn_pad,
                                    border: (ColorToken::Outline, 1),
                                    border_radius: btn_radius,
                                    normal_color: ColorToken::SurfaceVariant,
                                    pressed_color: ColorToken::Primary,
                                    style: StylePreset::CENTER
                                ) [
                                    Focusable,
                                    PointerFocus::Preserve,
                                ] {
                                    Text (
                                        "Menu",
                                        font_size: 10,
                                        text_color: ColorToken::OnSurface,
                                        paragraph: LABEL_CENTER
                                    ) [
                                        IgnoreHitTest,
                                    ]
                                } on Tap(on_inspector_ctx_tap::callback(state.clone()))
                            }
                            Row (
                                gap: if cell_native { 1.em() } else { 0.45_f32.em() },
                                align: AlignItems::Center
                            ) {
                                metric_badge (0, state.clone(), cell_native)
                                metric_badge (1, state.clone(), cell_native)
                                metric_badge (2, state.clone(), cell_native)
                            }
                            Row (
                                gap: if cell_native { 1 } else { 6 },
                                align: AlignItems::Center
                            ) {
                                TextInput (
                                    id: "wb_note_input",
                                    grow: Fixed::ONE,
                                    lines: 1,
                                    max_rows: 3,
                                    font_size: 10,
                                    padding: if cell_native { Padding::ZERO } else { Padding::hv_px(6, 3) },
                                    bg_color: ColorToken::SurfaceVariant,
                                    border: (ColorToken::Outline, 1),
                                    border_radius: btn_radius
                                ) [
                                    NoteInputMarker,
                                    note_editing,
                                    TextInputCaret::new(),
                                    Placeholder::new("Add ops note (auto-grows 1..3 rows)..."),
                                ]
                                Button (
                                    id: "wb_note_log_btn",
                                    size: ButtonSize::Custom,
                                    height: small_btn_h,
                                    padding: btn_pad,
                                    border: (ColorToken::Outline, 1),
                                    border_radius: btn_radius,
                                    normal_color: ColorToken::SurfaceVariant,
                                    pressed_color: ColorToken::Primary,
                                    style: StylePreset::CENTER
                                ) [
                                    Focusable,
                                    PointerFocus::Preserve,
                                ] {
                                    Text (
                                        "Log",
                                        font_size: 10,
                                        text_color: ColorToken::Primary,
                                        paragraph: LABEL_CENTER
                                    ) [
                                        IgnoreHitTest,
                                    ]
                                } on Tap(on_log_note::callback(state.clone(), note_doc))
                            }
                        }
                    } on SplitPane::RatioChanged { state.set_inner_ratio(event.new); }
                } on SplitPane::RatioChanged { state.set_outer_ratio(event.new); }
            }

            // Bottom Keymap HelpBar Footer
            Divider (color: ColorToken::Outline)
            Row (
                height: footer_h,
                padding: hdr_pad,
                gap: if cell_native { 1 } else { 8 },
                align: AlignItems::Center,
                bg_color: ColorToken::SurfaceVariant
            ) {
                HelpBar (
                    id: "wb_help_bar",
                    grow: Fixed::ONE,
                    font_size: 10,
                    max_items: 6
                )
                Text (
                    text: ${ format_args!("{} notes", state.note_count()) },
                    capacity: 14,
                    font_size: 10,
                    paragraph: LABEL_END,
                    text_color: ColorToken::OnSurfaceVariant
                )
            }
        }
    };
}
//~focus-end

#[crate::compose]
fn toast_card(slot: usize, state: model!(WorkbenchDemoState), cell_native: bool) -> Entity {
    let pad = if cell_native {
        Padding::horizontal(1)
    } else {
        Padding::hv_px(8, 5)
    };
    let dismiss_pad = if cell_native {
        Padding::ZERO
    } else {
        Padding::hv_px(4, 0)
    };
    let radius = if cell_native { 0 } else { 6 };
    let dismiss_h = if cell_native { 1 } else { 18 };
    crate::ui! {
        Row (
            padding: pad,
            gap: if cell_native { 1 } else { 6 },
            align: AlignItems::Center,
            bg_color: ColorToken::Surface,
            border_width: 1,
            border_color: ${
                let _ = state.toast_rev();
                state
                    .toast_slot_info(slot)
                    .map_or(ThemedColor::Token(ColorToken::Outline), |(t, _)| t.accent_color())
            },
            border_radius: radius
        ) {
            Text (
                ${
                    let _ = state.toast_rev();
                    let sym = state
                        .toast_slot_info(slot)
                        .map_or(
                            "i",
                            |(tone, _)| {
                                if cell_native {
                                    tone.badge_icon()
                                } else {
                                    match tone {
                                        ToastTone::Info => "i",
                                        ToastTone::Success => "●",
                                        ToastTone::Warning => "!",
                                        ToastTone::Error => "×",
                                    }
                                }
                            },
                        );
                    Cow::Borrowed(sym)
                },
                font_size: 10,
                paragraph: LABEL_CENTER,
                text_color: ${
                    let _ = state.toast_rev();
                    state
                        .toast_slot_info(slot)
                        .map_or(ThemedColor::Token(ColorToken::Primary), |(t, _)| t.accent_color())
                }
            )
            Text (
                ${
                    let _ = state.toast_rev();
                    state.toast_slot_info(slot).map_or(Cow::Borrowed(""), |(_, msg)| msg)
                },
                grow: Fixed::ONE,
                font_size: 10,
                paragraph: LABEL_START,
                text_color: ColorToken::OnSurface
            )
            Button (
                size: ButtonSize::Custom,
                height: dismiss_h,
                padding: dismiss_pad,
                border_radius: if cell_native { 0 } else { 4 },
                normal_color: ColorToken::SurfaceVariant,
                pressed_color: ColorToken::Primary,
                style: StylePreset::CENTER
            ) [
                PointerFocus::Preserve,
            ] {
                Text (
                    "×",
                    font_size: 10,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: LABEL_CENTER
                ) [
                    IgnoreHitTest,
                ]
            } on Tap { state.dismiss_toast_slot(slot); }
        }
    }
}

#[crate::compose]
fn overlay_layer(
    state: model!(WorkbenchDemoState),
    palette_doc: model!(TextDocument),
    cell_native: bool,
) {
    let palette_editing = TextEditing::new(palette_doc.clone());
    let radius = if cell_native { 0 } else { 8 };
    let btn_radius = if cell_native { 0 } else { 5 };
    let btn_h = if cell_native { 1 } else { 22 };
    let btn_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(8, 0)
    };
    let filter_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::all(8)
    };
    let ctx_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::all(6)
    };
    let modal_outer_pad = if cell_native {
        Padding::all(1)
    } else {
        Padding::all(16)
    };
    let modal_card_pad = if cell_native {
        Padding::all(1)
    } else {
        Padding::all(10)
    };
    let close_btn_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(6, 0)
    };
    let toast_margin = if cell_native {
        Padding {
            top: Dimension::px(2),
            right: Dimension::px(1),
            bottom: Dimension::ZERO,
            left: Dimension::ZERO,
        }
    } else {
        Padding {
            top: Dimension::px(38),
            right: Dimension::px(10),
            bottom: Dimension::ZERO,
            left: Dimension::ZERO,
        }
    };

    crate::ui! {
        Stack (grow: Fixed::ONE) {
            // 1. Floating AppLayer::Top ToastQueue Stack (top-right)
            Column (
                grow: Fixed::ONE,
                padding: toast_margin,
                align: AlignItems::FlexEnd
            ) [
                IgnoreHitTest,
            ] {
                Column (
                    id: "wb_toast_stack",
                    width: if cell_native { 30 } else { 216 },
                    gap: if cell_native { 0 } else { 4 }
                ) [
                    IgnoreHitTest,
                ] {
                    walk 0..MAX_TOASTS with slot {
                        if ${
                            let _ = state.toast_rev();
                            state.toast_slot_info(slot).is_some()
                        } {
                            toast_card (slot, state.clone(), cell_native)
                        }
                    }
                }
            }

            // 2. Header-Anchored Filter Popover (`Popover::at_entity`)
            if ${ state.filter_open() } {
                Column (
                    id: "wb_filter_popover",
                    width: if cell_native { 34 } else { 216 },
                    padding: filter_pad,
                    gap: if cell_native { 0 } else { 6 },
                    bg_color: ColorToken::Surface,
                    border: (ColorToken::Primary, 1),
                    border_radius: radius
                ) [
                    Popover::at_entity(id("wb_filter_btn"))
                        .with_placement(Placement::BottomEnd)
                        .with_offset(if cell_native { 1 } else { 4 }),
                ] {
                    Text (
                        "Filter Fleet",
                        font: FontToken::Heading,
                        font_size: 11,
                        paragraph: LABEL_START,
                        text_color: ColorToken::Primary
                    )
                    Divider (color: ColorToken::Outline)
                    Text (
                        "Region",
                        font_size: 10,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                    Row (gap: if cell_native { 1 } else { 4 }) {
                        filter_chip_region ("All", None, state.clone(), cell_native)
                        filter_chip_region (
                            "us-east",
                            Some(Region::UsEast),
                            state.clone(),
                            cell_native
                        )
                    }
                    Row (gap: if cell_native { 1 } else { 4 }) {
                        filter_chip_region (
                            "eu-west",
                            Some(Region::EuWest),
                            state.clone(),
                            cell_native
                        )
                        filter_chip_region (
                            "ap-south",
                            Some(Region::ApSouth),
                            state.clone(),
                            cell_native
                        )
                    }
                    Text (
                        "Health",
                        font_size: 10,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                    Row (gap: if cell_native { 1 } else { 4 }) {
                        filter_chip_health (HealthFilter::All, state.clone(), cell_native)
                        filter_chip_health (HealthFilter::Run, state.clone(), cell_native)
                    }
                    Row (gap: if cell_native { 1 } else { 4 }) {
                        filter_chip_health (HealthFilter::Alerts, state.clone(), cell_native)
                        filter_chip_health (HealthFilter::Idle, state.clone(), cell_native)
                    }
                    Divider (color: ColorToken::Outline)
                    Button (
                        id: "wb_filter_reset",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        border: (ColorToken::Outline, 1),
                        border_radius: btn_radius,
                        normal_color: ColorToken::SurfaceVariant,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                    ] {
                        Text (
                            "Reset Filters",
                            font_size: 10,
                            text_color: ColorToken::OnSurface,
                            paragraph: LABEL_CENTER
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_clear_filters::callback(state.clone()))
                } on PopoverDismissed { state.close_filter_popover(); }
            }

            // 3. Pointer-Anchored Row Context Menu (`Popover::at_point`)
            if ${ state.ctx_menu_open() } {
                Column (
                    id: "wb_ctx_menu",
                    width: if cell_native { 22 } else { 154 },
                    padding: ctx_pad,
                    gap: if cell_native { 0 } else { 4 },
                    bg_color: ColorToken::Surface,
                    border: (ColorToken::Primary, 1),
                    border_radius: radius
                ) [
                    RowContextMenuMarker,
                    Popover::at_point(state.ctx_menu_point())
                        .with_placement(Placement::BottomEnd)
                        .with_offset(if cell_native { 0 } else { 2 }),
                ] {
                    Text (
                        ${
                            let _ = state.service_rev();
                            state.ctx_menu_service_name()
                        },
                        font: FontToken::Heading,
                        font_size: 10,
                        paragraph: LABEL_START,
                        text_color: ColorToken::Primary
                    )
                    Divider (color: ColorToken::Outline)
                    Button (
                        id: "wb_ctx_inspect",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        border_radius: btn_radius,
                        normal_color: ColorToken::SurfaceVariant,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                    ] {
                        Text (
                            "Inspect",
                            font_size: 10,
                            text_color: ColorToken::OnSurface,
                            paragraph: LABEL_CENTER
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap { state.inspect_ctx_service(); }
                    Button (
                        id: "wb_ctx_restart",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        border_radius: btn_radius,
                        normal_color: ColorToken::SurfaceVariant,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                    ] {
                        Text (
                            "Restart",
                            font_size: 10,
                            text_color: ColorToken::Success,
                            paragraph: LABEL_CENTER
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_ctx_restart::callback(state.clone()))
                    Button (
                        id: "wb_ctx_mute",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        border_radius: btn_radius,
                        normal_color: ColorToken::SurfaceVariant,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                    ] {
                        Text (
                            ${
                                let _ = state.service_rev();
                                if state.ctx_menu_is_muted() {
                                    Cow::Borrowed("Unmute")
                                } else {
                                    Cow::Borrowed("Toggle Mute")
                                }
                            },
                            font_size: 10,
                            text_color: ColorToken::Tertiary,
                            paragraph: LABEL_CENTER
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_ctx_mute::callback(state.clone()))
                } on PopoverDismissed { state.close_ctx_menu(); }
            }

            // 4. Modal Command Palette (`FocusScope::modal()` + `PickerFilter`)
            if ${ state.palette_open() } {
                Stack (grow: Fixed::ONE) {
                    View (
                        grow: Fixed::ONE,
                        bg_color: ColorToken::Shadow,
                        opacity: 110
                    ) on Tap(on_close_palette::callback(state.clone()))
                    Column (
                        grow: Fixed::ONE,
                        padding: modal_outer_pad,
                        justify: JustifyContent::Center,
                        align: AlignItems::Center
                    ) [
                        IgnoreHitTest,
                    ] {
                        Column (
                            id: "wb_palette_modal",
                            width: if cell_native { 46 } else { 296 },
                            max_width: Dimension::FULL,
                            padding: modal_card_pad,
                            gap: if cell_native { 1 } else { 6 },
                            bg_color: ColorToken::Surface,
                            border: (ColorToken::Focus, 2),
                            border_radius: radius
                        ) [
                            FocusScope::modal(),
                        ] {
                            Row (align: AlignItems::Center, gap: 6) {
                                Text (
                                    "Command Palette",
                                    grow: Fixed::ONE,
                                    font: FontToken::Heading,
                                    font_size: 11,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::Primary
                                )
                                Text (
                                    text: ${ format_args!("{}/{}", state.palette_count(), PALETTE_COMMAND_COUNT) },
                                    capacity: 12,
                                    font_size: 10,
                                    paragraph: LABEL_END,
                                    text_color: ColorToken::OnSurfaceVariant
                                )
                                Button (
                                    id: "wb_palette_close",
                                    size: ButtonSize::Custom,
                                    height: if cell_native { 1 } else { 20 },
                                    padding: close_btn_pad,
                                    border: (ColorToken::Outline, 1),
                                    border_radius: btn_radius,
                                    normal_color: ColorToken::SurfaceVariant,
                                    pressed_color: ColorToken::Primary,
                                    style: StylePreset::CENTER
                                ) [
                                    Focusable,
                                ] {
                                    Text (
                                        "Esc",
                                        font_size: 10,
                                        text_color: ColorToken::OnSurfaceVariant,
                                        paragraph: LABEL_CENTER
                                    ) [
                                        IgnoreHitTest,
                                    ]
                                } on Tap(on_close_palette::callback(state.clone()))
                            }
                            TextInput (
                                id: "wb_palette_input",
                                lines: 1,
                                font_size: 11,
                                padding: if cell_native { Padding::ZERO } else { Padding::hv_px(8, 5) },
                                bg_color: ColorToken::SurfaceVariant,
                                border: (ColorToken::Outline, 1),
                                border_radius: btn_radius
                            ) [
                                PaletteInputMarker,
                                Focusable,
                                InitialFocus,
                                palette_editing,
                                TextInputCaret::new(),
                                Placeholder::new("Filter commands (fuzzy)..."),
                            ]
                                on Key(on_palette_input_key::callback(state.clone()))
                                on TextEditing::Changed(on_palette_query_changed::callback(state.clone(), palette_doc))
                                on TextEditing::Submitted(on_palette_submit::callback(state.clone()))
                            LazyList (
                                id: "wb_palette_list",
                                height: if cell_native { 6 } else { 132 },
                                items: ${ state.palette_count() },
                                item_extent: if cell_native { 1 } else { 24 }
                            ) [
                                Focusable,
                                PaletteListMarker,
                                ListSelection::single().with_active(Some(ListKey::Index(0))),
                                Scrollbar::vertical(),
                            ]
                                on CreateCell(make_palette_row::callback(state.clone(), cell_native))
                                on ListActiveChanged { state.set_palette_active(event.index); }
                                on ListActivated(on_palette_activated::callback(state.clone()))
                        }
                    }
                }
            }
        }
    };
}

/// Mount the flagship cross-backend Ops Workbench Studio into `app` under `parent`.
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    crate::gallery::showcase_theme::install(app);
    let tui_fonts = app.factory.default_fonts();
    let cell_native = tui_fonts
        .as_ref()
        .is_some_and(|fm| fm.resolve(FontToken::Default.cache_key()).get().size <= 1);
    if tui_fonts.is_none() {
        app.add_plugin(crate::gallery::play::font::PlayFontPlugin);
    }
    app.compose(parent, crate::gallery::demos::clock::ensure_clock());

    let state = app.add_model(WorkbenchDemoState::new(0)).finish();
    let note_doc = app.add_model(TextDocument::new()).finish();
    let palette_doc = app.add_model(TextDocument::new()).finish();

    app.add_resource(WorkbenchClock::default());
    app.add_system(tick_workbench::system(state.clone()));

    app.add_plugin(
        KeymapPlugin::new()
            .with_scope("workbench")
            .bind(KeyBinding::scoped(
                "workbench",
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyK)),
                "workbench.palette",
                "Palette",
            ))
            .bind(KeyBinding::scoped(
                "workbench",
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyP),
                ),
                "workbench.palette",
                "Palette",
            ))
            .bind(KeyBinding::scoped(
                "workbench",
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyS),
                ),
                "workbench.stream",
                "Stream",
            ))
            .bind(KeyBinding::scoped(
                "workbench",
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyT),
                ),
                "workbench.toast",
                "Toast",
            ))
            .bind(KeyBinding::scoped(
                "workbench",
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyF),
                ),
                "workbench.filter",
                "Filter",
            ))
            .bind(KeyBinding::scoped(
                "workbench",
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyC),
                ),
                "workbench.ctx",
                "RowMenu",
            ))
            .bind(KeyBinding::scoped(
                "palette",
                KeyChord::single(KeyStroke::key(PhysicalKey::Escape)),
                "palette.close",
                "Close",
            ))
            .bind(KeyBinding::scoped(
                "palette",
                KeyChord::single(KeyStroke::key(PhysicalKey::Enter)),
                "palette.run",
                "Run",
            )),
    );
    app.on_event(
        KeymapTriggered::EVENT,
        on_workbench_keymap::callback(state.clone()),
    );
    app.add_plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback));

    app.compose(parent, workbench_view(state.clone(), note_doc, cell_native));

    let top_root = app.spawn_layer(AppLayer::Top).id();
    app.compose(top_root, overlay_layer(state, palette_doc, cell_native));
}

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/workbench.rs"]
mod tests;
