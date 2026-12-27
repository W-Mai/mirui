//! Static catalogs, display formatters, and typed marker components for the Ops Workbench demo.

use crate::prelude::*;
use crate::ui::theme::ColorToken;
use crate::ui::widgets::{ParagraphStyle, TextAlign, TextOverflow};

pub(super) const MAX_TOASTS: usize = 3;
pub(super) const SERVICE_COUNT: usize = 36;
pub(super) const TREE_NODE_COUNT: usize = 16;
pub(super) const PALETTE_COMMAND_COUNT: usize = 12;

pub(super) const LABEL_CENTER: ParagraphStyle =
    ParagraphStyle::label().with_overflow(TextOverflow::Ellipsis);
pub(super) const LABEL_START: ParagraphStyle =
    ParagraphStyle::label_start().with_overflow(TextOverflow::Ellipsis);
pub(super) const LABEL_END: ParagraphStyle =
    ParagraphStyle::label_end().with_overflow(TextOverflow::Ellipsis);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Region {
    UsEast,
    EuWest,
    ApSouth,
}

impl Region {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::UsEast => "us-east",
            Self::EuWest => "eu-west",
            Self::ApSouth => "ap-south",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ServiceHealth {
    Degraded,
    Warn,
    Run,
    Muted,
    Idle,
}

impl ServiceHealth {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Degraded => "DEG",
            Self::Warn => "WARN",
            Self::Run => "RUN",
            Self::Muted => "MUTE",
            Self::Idle => "IDLE",
        }
    }

    pub(super) const fn color(self) -> ColorToken {
        match self {
            Self::Degraded => ColorToken::Error,
            Self::Warn => ColorToken::Tertiary,
            Self::Run => ColorToken::Success,
            Self::Muted | Self::Idle => ColorToken::OnSurfaceVariant,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HealthFilter {
    All,
    Run,
    Alerts,
    Idle,
}

impl HealthFilter {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Run => "RUN",
            Self::Alerts => "WARN/DEG",
            Self::Idle => "IDLE/MUTE",
        }
    }

    pub(super) const fn matches(self, health: ServiceHealth) -> bool {
        match self {
            Self::All => true,
            Self::Run => matches!(health, ServiceHealth::Run),
            Self::Alerts => matches!(health, ServiceHealth::Warn | ServiceHealth::Degraded),
            Self::Idle => matches!(health, ServiceHealth::Idle | ServiceHealth::Muted),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ServiceSpec {
    pub(super) name: &'static str,
    pub(super) region: Region,
    pub(super) tier: &'static str,
    pub(super) health: ServiceHealth,
    pub(super) cpu: u8,
    pub(super) p99_ms: u16,
    pub(super) rps: u16,
    pub(super) version: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ServiceLive {
    pub(super) health: ServiceHealth,
    pub(super) prev_health: ServiceHealth,
    pub(super) cpu: u8,
    pub(super) p99_ms: u16,
    pub(super) rps: u16,
}

pub(super) const SERVICE_SPECS: [ServiceSpec; SERVICE_COUNT] = [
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

pub(super) const SERVICE_COLUMNS_GUI: &[TableColumn] = &[
    TableColumn::const_fill("Service", Fixed::ONE)
        .with_min_width_fixed(Fixed::from_int(120))
        .sortable(),
    TableColumn::const_percent("Region", Fixed::from_int(17))
        .with_min_width_fixed(Fixed::from_int(64))
        .sortable(),
    TableColumn::const_px("State", Fixed::from_int(58)).sortable(),
    TableColumn::const_px("CPU", Fixed::from_int(46))
        .with_align(TextAlign::End)
        .sortable(),
    TableColumn::const_px("P99", Fixed::from_int(54))
        .with_align(TextAlign::End)
        .sortable(),
    TableColumn::const_px("Act", Fixed::from_int(30)).with_align(TextAlign::Center),
];

pub(super) const SERVICE_COLUMNS_TUI: &[TableColumn] = &[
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
pub(super) enum TreeNodeKind {
    Cluster {
        label: &'static str,
        region: Option<Region>,
    },
    Service {
        service_idx: usize,
    },
}

pub(super) const TREE_NODES: [TreeNodeKind; TREE_NODE_COUNT] = [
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

pub(super) fn tree_node_label(id: TreeNodeId) -> &'static str {
    match TREE_NODES.get(id.0 as usize).copied() {
        Some(TreeNodeKind::Cluster { label, .. }) => label,
        Some(TreeNodeKind::Service { service_idx }) => SERVICE_SPECS[service_idx].name,
        None => "node",
    }
}

pub(super) struct FleetTree {
    pub(super) expanded: [bool; TREE_NODE_COUNT],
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
pub(super) struct PaletteCommand {
    pub(super) title: &'static str,
    pub(super) hint: &'static str,
    pub(super) action: PaletteAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PaletteAction {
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

pub(super) const PALETTE_COMMANDS: [PaletteCommand; PALETTE_COMMAND_COUNT] = [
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
pub(super) enum MetricKind {
    Percent,
    Millis,
    Rps,
    Count,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MetricDisplay {
    pub(super) value: u32,
    pub(super) kind: MetricKind,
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
pub(super) struct TableTitleDisplay {
    pub(super) region: Option<Region>,
    pub(super) health: HealthFilter,
    pub(super) count: u32,
}

impl core::fmt::Display for TableTitleDisplay {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match (self.region, self.health) {
            (Some(r), HealthFilter::All) => write!(f, "Services / {} ({})", r.label(), self.count),
            (None, HealthFilter::All) => write!(f, "Services ({})", self.count),
            (Some(r), h) => write!(f, "{} / {} ({})", r.label(), h.label(), self.count),
            (None, h) => write!(f, "Services / {} ({})", h.label(), self.count),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct InspectorSubDisplay {
    pub(super) target: InspectedTarget,
}

impl core::fmt::Display for InspectorSubDisplay {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.target {
            InspectedTarget::Service(idx) => {
                let s = SERVICE_SPECS[idx];
                write!(f, "{} / {}", s.tier, s.version)
            }
            InspectedTarget::Cluster(id) => match TREE_NODES.get(id.0 as usize).copied() {
                Some(TreeNodeKind::Cluster {
                    region: Some(r), ..
                }) => write!(f, "Region {}", r.label()),
                _ => write!(f, "Global Fleet"),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FleetCounts {
    pub(super) healthy: u32,
    pub(super) alerts: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InspectedTarget {
    Service(usize),
    Cluster(TreeNodeId),
}

// Marker components for zero-World typed queries inside `#[event]` callbacks.
#[crate::component]
pub(super) struct TreeExplorerMarker;

#[crate::component]
pub(super) struct ServiceTableMarker;

#[crate::component]
pub(super) struct NoteInputMarker;

#[crate::component]
pub(super) struct PaletteInputMarker;

#[crate::component]
pub(super) struct PaletteListMarker;

#[crate::component]
pub(super) struct RowContextMenuMarker;
