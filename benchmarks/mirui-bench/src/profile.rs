//! Canonical viewport tiers, benchmark categories, and static benchmark descriptors.

use mirui::app::AppConfig;
use mirui::render::texture::ColorFormat;
use mirui::text::TextLayoutLimits;

/// Three canonical viewport tiers covering resource-constrained MCUs through desktop displays.
///
/// Scores are strictly tier-scoped (`Compact Score` / `Embedded Score` / `Rich Score`) so
/// differing pixel counts are never mixed on a single comparison axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BenchProfile {
    /// `128×128` `RGB565Swapped` in on-chip SRAM (`AppConfig::mcu_standard()` + `.affine()`).
    Compact,
    /// `360×360` `RGB565Swapped` (`AppConfig::mcu_standard()` + `.affine()`).
    Embedded,
    /// `800×480` `RGBA8888` (`AppConfig::desktop()` + `.projective()` + 64 MiB offscreen pool).
    Rich,
}

impl BenchProfile {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Embedded, Self::Rich];

    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Embedded => "embedded",
            Self::Rich => "rich",
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact (128×128)",
            Self::Embedded => "Embedded (360×360)",
            Self::Rich => "Rich (800×480)",
        }
    }

    #[inline]
    pub const fn dimensions(self) -> (u16, u16) {
        match self {
            Self::Compact => (128, 128),
            Self::Embedded => (360, 360),
            Self::Rich => (800, 480),
        }
    }

    #[inline]
    pub const fn width(self) -> u16 {
        self.dimensions().0
    }

    #[inline]
    pub const fn height(self) -> u16 {
        self.dimensions().1
    }

    #[inline]
    pub const fn pixel_count(self) -> u32 {
        (self.width() as u32) * (self.height() as u32)
    }

    #[inline]
    pub const fn format(self) -> ColorFormat {
        match self {
            Self::Compact | Self::Embedded => ColorFormat::RGB565Swapped,
            Self::Rich => ColorFormat::RGBA8888,
        }
    }

    #[inline]
    pub const fn format_name(self) -> &'static str {
        match self {
            Self::Compact | Self::Embedded => "RGB565Swapped",
            Self::Rich => "RGBA8888",
        }
    }

    #[inline]
    pub const fn use_projective(self) -> bool {
        matches!(self, Self::Rich)
    }

    #[inline]
    pub fn app_config(self) -> AppConfig {
        match self {
            Self::Compact => AppConfig::mcu_standard()
                .text_layout_limits(TextLayoutLimits::EMBEDDED.with_cache_bytes(48 * 1024)),
            Self::Embedded => AppConfig::mcu_standard()
                .text_layout_limits(TextLayoutLimits::EMBEDDED.with_cache_bytes(128 * 1024)),
            Self::Rich => AppConfig::desktop(),
        }
    }

    /// Default warmup frames before Pass 1 measurement.
    #[inline]
    pub const fn default_warmup_frames(self) -> u32 {
        match self {
            Self::Compact => 6,
            Self::Embedded => 6,
            Self::Rich => 8,
        }
    }

    /// Default Pass 1 timed frames (zero probes).
    #[inline]
    pub const fn default_measure_frames(self) -> u32 {
        match self {
            Self::Compact => 40,
            Self::Embedded => 40,
            Self::Rich => 48,
        }
    }

    /// Default Pass 2 phase-profiled frames.
    #[inline]
    pub const fn default_phase_frames(self) -> u32 {
        match self {
            Self::Compact => 16,
            Self::Embedded => 16,
            Self::Rich => 20,
        }
    }
}

/// Top-level functional grouping for filtering and UI presentation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BenchCategory {
    CoreEcs,
    Graphics,
    TextLayout,
    Composite,
    Extended,
    Diagnostics,
    VmParity,
}

impl BenchCategory {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CoreEcs => "core_ecs",
            Self::Graphics => "graphics",
            Self::TextLayout => "text_layout",
            Self::Composite => "composite",
            Self::Extended => "extended",
            Self::Diagnostics => "diagnostics",
            Self::VmParity => "vm_parity",
        }
    }
}

/// Four core pillars contributing to `mirui Score v1`, plus optional `Extended` & non-scored groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScorePillar {
    CoreEcs,
    Graphics,
    TextLayout,
    RealWorldUi,
    Extended,
    Diagnostic,
}

impl ScorePillar {
    pub const CORE_PILLARS: [(Self, f64); 4] = [
        (Self::CoreEcs, 0.15),
        (Self::Graphics, 0.35),
        (Self::TextLayout, 0.20),
        (Self::RealWorldUi, 0.30),
    ];

    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CoreEcs => "core_ecs",
            Self::Graphics => "graphics",
            Self::TextLayout => "text_layout",
            Self::RealWorldUi => "real_world_ui",
            Self::Extended => "extended",
            Self::Diagnostic => "diagnostic",
        }
    }

    #[inline]
    pub const fn label_en(self) -> &'static str {
        match self {
            Self::CoreEcs => "Core & ECS",
            Self::Graphics => "Graphics",
            Self::TextLayout => "Text & Layout",
            Self::RealWorldUi => "Real-World UI",
            Self::Extended => "Extended 3D / Effects",
            Self::Diagnostic => "Diagnostics",
        }
    }

    #[inline]
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::CoreEcs => "核心与 ECS",
            Self::Graphics => "图形光栅",
            Self::TextLayout => "排版与布局",
            Self::RealWorldUi => "综合体验",
            Self::Extended => "进阶 3D 与特效",
            Self::Diagnostic => "底层诊断",
        }
    }
}

/// Capability tier gate required to execute a benchmark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BenchTierGate {
    /// Included on every target (`Compact`, `Embedded`, `Rich`).
    Base,
    /// Requires `tier-projective` (3D perspective projection).
    Projective,
    /// Requires `tier-effects` (offscreen render pool >= 512 KiB).
    Effects,
    /// Requires both `tier-effects` and `tier-projective`.
    EffectsAndProjective,
    /// Requires `mirvm` feature.
    Mirvm,
}

impl BenchTierGate {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Projective => "tier-projective",
            Self::Effects => "tier-effects",
            Self::EffectsAndProjective => "tier-effects+tier-projective",
            Self::Mirvm => "mirvm",
        }
    }

    #[inline]
    pub const fn is_enabled_in_build(self) -> bool {
        match self {
            Self::Base => true,
            Self::Projective => cfg!(feature = "tier-projective"),
            Self::Effects => cfg!(feature = "tier-effects"),
            Self::EffectsAndProjective => {
                cfg!(all(feature = "tier-effects", feature = "tier-projective"))
            }
            Self::Mirvm => cfg!(feature = "mirvm"),
        }
    }

    /// Whether this workload can execute on a strip-by-strip `BandSurface`
    /// without requiring full-framebuffer readback (`BackgroundBlur`).
    #[inline]
    pub const fn supports_banded(self) -> bool {
        !matches!(self, Self::Effects | Self::EffectsAndProjective)
    }
}

/// Static descriptor for one benchmark in the standard suite.
#[derive(Clone, Copy, Debug)]
pub struct BenchSpec {
    pub id: &'static str,
    pub title_en: &'static str,
    pub title_zh: &'static str,
    pub summary_en: &'static str,
    pub summary_zh: &'static str,
    pub category: BenchCategory,
    pub pillar: ScorePillar,
    /// Reference anchor time `T_ref_i` in microseconds for `mirui Score v1` (`1,000` pts).
    /// `0` for diagnostic-only benchmarks excluded from scoring.
    pub ref_us: u32,
    /// Whether strong perceptual jitter/tail weighting applies (true for composite UI scenes).
    pub strong_perception: bool,
    /// Whether this benchmark writes framebuffer pixels (false for pure `Core & ECS` & memory wall).
    pub visual: bool,
    pub tier_gate: BenchTierGate,
    pub throughput_unit: &'static str,
    /// Frame index captured for the golden PNG & framebuffer hash check.
    pub snapshot_frame: u32,
}

/// Authoritative catalog of every benchmark in the `mirui` standard suite.
pub const ALL_BENCHMARKS: &[BenchSpec] = &[
    // --- Layer 1O: Core Runtime & ECS (fixed scale across all tiers) ---
    BenchSpec {
        id: "core_ecs_iter_mutate",
        title_en: "ECS Multi-Component Query & Mutate",
        title_zh: "ECS 多组件查询与批量变更",
        summary_en: "200 entities multi-component query iteration, in-place mutation, and conditional deferred commands.",
        summary_zh: "固定 200 实体多组件查询遍历、原地变更与条件延迟命令提交，剥离渲染纯测 ECS 引擎。",
        category: BenchCategory::CoreEcs,
        pillar: ScorePillar::CoreEcs,
        ref_us: 500,
        strong_perception: false,
        visual: false,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "M Entities/s",
        snapshot_frame: 0,
    },
    BenchSpec {
        id: "core_ecs_spawn_despawn",
        title_en: "ECS Entity Lifecycle & Hierarchy Churn",
        title_zh: "ECS 实体生命周期与层级周转",
        summary_en: "64-entity spawn, Parent/Children tree attachment, bulk despawn, and generation slot reuse with zero leak.",
        summary_zh: "每轮 64 实体批量创建、父子层级挂载、销毁与 generation 槽位回收，校验零泄漏。",
        category: BenchCategory::CoreEcs,
        pillar: ScorePillar::CoreEcs,
        ref_us: 1_000,
        strong_perception: false,
        visual: false,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "k Entities/s",
        snapshot_frame: 0,
    },
    BenchSpec {
        id: "core_reactive_graph",
        title_en: "Reactive Diamond DAG Propagation",
        title_zh: "响应式钻石图扇出传播",
        summary_en: "4-layer 64-node Signal -> Computed -> converging Computed glitch-free topological flush.",
        summary_zh: "4 层 64 节点钻石 DAG 拓扑扇出与汇聚传播，验证无毛刺刷新与零热分配。",
        category: BenchCategory::CoreEcs,
        pillar: ScorePillar::CoreEcs,
        ref_us: 400,
        strong_perception: false,
        visual: false,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "k Nodes/s",
        snapshot_frame: 0,
    },
    BenchSpec {
        id: "core_event_and_anim",
        title_en: "Spring Physics, Timers & Event Dispatch",
        title_zh: "64 路弹簧、定时器与事件管线",
        summary_en: "64 concurrent springs, periodic timers, and entity event bubbling without layout or rendering.",
        summary_zh: "零渲染纯测 64 路并发弹簧步进、定时器触发与事件冒泡派发吞吐上限。",
        category: BenchCategory::CoreEcs,
        pillar: ScorePillar::CoreEcs,
        ref_us: 600,
        strong_perception: false,
        visual: false,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "k Ops/s",
        snapshot_frame: 0,
    },
    // --- Layer 1A/1B: Graphics & Transform ---
    BenchSpec {
        id: "cap_rect_fill_blend",
        title_en: "Rect Fill, Alpha Blend & Rounded Border",
        title_zh: "矩形填充、半透明混合与圆角描边",
        summary_en: "Layered opaque fills, constant-alpha translucent tiles, and rounded stroke cards in a calibrated grid.",
        summary_zh: "轴对齐不透明填充、叠层半透明混合与圆角边框卡同帧对比，测算像素填充吞吐。",
        category: BenchCategory::Graphics,
        pillar: ScorePillar::Graphics,
        ref_us: 12_000,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "MPix/s",
        snapshot_frame: 12,
    },
    BenchSpec {
        id: "cap_lines_polylines",
        title_en: "Anti-Aliased Lines & Dynamic Polylines",
        title_zh: "抗锯齿直线星芒与动态折线",
        summary_en: "Radial multi-angle starburst vectors plus dual 64-segment animated oscilloscope polylines.",
        summary_zh: "多角度放射星芒与双轨 64 段动态示波器折线，压测抗锯齿直线光栅速度。",
        category: BenchCategory::Graphics,
        pillar: ScorePillar::Graphics,
        ref_us: 14_000,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "kLines/s",
        snapshot_frame: 12,
    },
    BenchSpec {
        id: "cap_arcs_circles",
        title_en: "Analytic Arcs & Concentric Rings",
        title_zh: "解析圆弧与同心刻度环",
        summary_en: "Concentric variable-stroke analytic arcs and circles sweeping smoothly across angular spans.",
        summary_zh: "多线宽同心解析圆弧与圆环连续扫角绘制，压测无分支弧段抗锯齿光栅器。",
        category: BenchCategory::Graphics,
        pillar: ScorePillar::Graphics,
        ref_us: 16_667,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "kArcs/s",
        snapshot_frame: 14,
    },
    BenchSpec {
        id: "cap_vector_paths",
        title_en: "Vector Path Rasterization (AET)",
        title_zh: "矢量路径光栅化（AET）",
        summary_en: "Static compile-time Bezier paths and geometric emblems animated through affine transforms.",
        summary_zh: "编译期常量贝塞尔路径与矢量图标阵列动态重绘，直击 AET 边表与扫描线累加器。",
        category: BenchCategory::Graphics,
        pillar: ScorePillar::Graphics,
        ref_us: 16_667,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "kPaths/s",
        snapshot_frame: 12,
    },
    BenchSpec {
        id: "cap_image_blit",
        title_en: "1:1 Image Blit, NineSlice, Repeat & I4",
        title_zh: "1:1 贴图、九宫格、平铺与索引色板",
        summary_en: "Opaque RGB565 fast blit, RGBA8888 alpha sprites, NineSlice bezel, tiled Repeat, and repaletted I4 emblem.",
        summary_zh: "覆盖 RGB565 快路径、RGBA8888 透明混合、NineSlice 九宫格、平铺与 I4 索引重映射。",
        category: BenchCategory::Graphics,
        pillar: ScorePillar::Graphics,
        ref_us: 10_000,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "MPix/s",
        snapshot_frame: 10,
    },
    BenchSpec {
        id: "cap_image_rotate_scale",
        title_en: "2D Image Rotation & Non-Integer Scale",
        title_zh: "图像 2D 任意角度旋转与缩放",
        summary_en: "MIRX textures continuously rotating 360 deg and scaling 0.65x-1.45x via fixed-point WidgetTransform.",
        summary_zh: "多张 MIRX 纹理持续 360° 旋转与 0.65×–1.45× 非整数缩放，压测定点仿射采样器。",
        category: BenchCategory::Graphics,
        pillar: ScorePillar::Graphics,
        ref_us: 16_667,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "MPix/s",
        snapshot_frame: 14,
    },
    BenchSpec {
        id: "cap_transform_3d",
        title_en: "3D Perspective Cards (Projective)",
        title_zh: "3D 透视翻转面板（Projective）",
        summary_en: "Textured cards rotating around X/Y axes with perspective projection via WidgetTransform3D.",
        summary_zh: "多张贴图面板经 WidgetTransform3D 持续透视翻转，衡量透视光栅与抗锯齿吞吐。",
        category: BenchCategory::Extended,
        pillar: ScorePillar::Extended,
        ref_us: 16_667,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Projective,
        throughput_unit: "MPix/s",
        snapshot_frame: 16,
    },
    // --- Layer 1C/1D: Text, Layout, Dirty & Scroll ---
    BenchSpec {
        id: "cap_text_layout",
        title_en: "Text Reflow, Word Wrap & Ellipsis",
        title_zh: "文本折行排版与缓存冷热",
        summary_en: "Mixed prose continuously reflowed across oscillating container widths with word wrap and ellipsis.",
        summary_zh: "连续变化容器宽度触发 textflow 自动折行与省略截断，分离冷排与缓存热命中耗时。",
        category: BenchCategory::TextLayout,
        pillar: ScorePillar::TextLayout,
        ref_us: 8_000,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "kChars/s",
        snapshot_frame: 12,
    },
    BenchSpec {
        id: "cap_glyph_render",
        title_en: "Glyph Rasterization (4-bit Coverage & SDF)",
        title_zh: "字形渲染（4-bit 位图与 SDF 缩放）",
        summary_en: "Dense fixed grid updating 16px 4-bit coverage text alongside 20px/44px scaled 32px SDF digits.",
        summary_zh: "固定网格逐帧刷新 16px 4-bit Coverage 文本与 20/44px 缩放 SDF 数字，纯测字形绘制。",
        category: BenchCategory::TextLayout,
        pillar: ScorePillar::TextLayout,
        ref_us: 12_000,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "kGlyphs/s",
        snapshot_frame: 12,
    },
    BenchSpec {
        id: "cap_flex_relayout",
        title_en: "Deep 5-Level Flexbox Relayout",
        title_zh: "5 层深层 Flexbox 全树重排",
        summary_en: "Deep nested Flexbox tree with oscillating outer weights forcing full-tree layout recomputation.",
        summary_zh: "深层 5 级嵌套 Flexbox 树持续扰动弹性权重，量化单节点布局微秒开销。",
        category: BenchCategory::TextLayout,
        pillar: ScorePillar::TextLayout,
        ref_us: 6_000,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "kNodes/s",
        snapshot_frame: 10,
    },
    BenchSpec {
        id: "cap_dirty_and_hit_floor",
        title_en: "Dirty Pruning, Idle & Hit-Test Floor",
        title_zh: "脏区剪枝、空转与命中底噪",
        summary_en: "80-node tree measuring 0px idle floor, single-leaf dirty update, and full-tree pointer hit-testing.",
        summary_zh: "80 节点树同测 0px 空转、单叶局部脏区剪枝与无视觉变化指针命中遍历开销。",
        category: BenchCategory::TextLayout,
        pillar: ScorePillar::TextLayout,
        ref_us: 2_000,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "FPS",
        snapshot_frame: 10,
    },
    BenchSpec {
        id: "cap_scroll_lazylist",
        title_en: "LazyList Scroll, RegionShift & Recycling",
        title_zh: "LazyList 滚动、搬移与单元复用",
        summary_en: "200-item LazyList driven through smooth RegionShift drags and fast inertial fling recycling.",
        summary_zh: "200 项 LazyList 经 SimTimeline 低速平滑滚动与高速甩动，验证区域搬移与单元池复用。",
        category: BenchCategory::TextLayout,
        pillar: ScorePillar::TextLayout,
        ref_us: 14_000,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "FPS",
        snapshot_frame: 14,
    },
    BenchSpec {
        id: "cap_offscreen_effects",
        title_en: "Offscreen Blur, DropShadow & Layer Pool",
        title_zh: "离屏模糊、投影与离屏层合成",
        summary_en: "BackgroundBlur, DropShadow, and explicit OffscreenRender layered over animated backdrop tiles.",
        summary_zh: "动态背景上叠加 BackgroundBlur、DropShadow 与显式 OffscreenRender，压测离屏池复用。",
        category: BenchCategory::Extended,
        pillar: ScorePillar::Extended,
        ref_us: 25_000,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Effects,
        throughput_unit: "MPix/s",
        snapshot_frame: 12,
    },
    // --- Layer 1E: Hardware Memory Wall ---
    BenchSpec {
        id: "diag_memory_wall",
        title_en: "Pixel Memory Wall (SRAM vs External RAM)",
        title_zh: "存储墙像素微基准（片上 vs 片外）",
        summary_en: "fill_solid, copy_blit, blend_const_alpha, and blend_coverage_4bit across 16 KiB vs 136 KiB buffers.",
        summary_zh: "16 KiB 缓存内与 136 KiB 击穿缓存四算子吞吐对照，附板级 SIMD 校验钩子。",
        category: BenchCategory::Diagnostics,
        pillar: ScorePillar::Diagnostic,
        ref_us: 0,
        strong_perception: false,
        visual: false,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "MPix/s",
        snapshot_frame: 0,
    },
    // --- Layer 2: Composite Application Scenarios ---
    BenchSpec {
        id: "scene_orbit_cockpit",
        title_en: "Orbit Telemetry Cockpit",
        title_zh: "轨道遥测中控台",
        summary_en: "Orbit-Console dark instrument UI: 2x3 metric cards, dual-channel waveform Canvas, multi-rate dirty regions.",
        summary_zh: "石墨暗色精密仪器面板：多频指标卡、双通道波形 Canvas 与状态胶囊协同压测脏区合并与扇出。",
        category: BenchCategory::Composite,
        pillar: ScorePillar::RealWorldUi,
        ref_us: 16_667,
        strong_perception: true,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "FPS",
        snapshot_frame: 18,
    },
    BenchSpec {
        id: "scene_chrono_dial",
        title_en: "Chrono Vector Dial",
        title_zh: "精密圆形矢量仪表盘",
        summary_en: "60-tick bezel, sweeping anti-aliased Arc, affine rotated vector needle, spring motion, and large SDF readout.",
        summary_zh: "60 刻度表圈、粗抗锯齿圆弧、仿射旋转矢量指针、弹簧物理与大号 SDF 读数综合压测。",
        category: BenchCategory::Composite,
        pillar: ScorePillar::RealWorldUi,
        ref_us: 16_667,
        strong_perception: true,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "FPS",
        snapshot_frame: 18,
    },
    BenchSpec {
        id: "scene_media_console",
        title_en: "Media Console & Modal Tail Latency",
        title_zh: "多页影音中控与弹窗尾延迟",
        summary_en: "Multi-tab console with LazyList covers, interactive Slider/Switch controls, and translucent modal overlay.",
        summary_zh: "LazyList 封面列表、TabBar 跨页切换、控件交互与全屏半透明弹窗压测 P95/P99 尾延迟。",
        category: BenchCategory::Composite,
        pillar: ScorePillar::RealWorldUi,
        ref_us: 16_667,
        strong_perception: true,
        visual: true,
        tier_gate: BenchTierGate::Base,
        throughput_unit: "FPS",
        snapshot_frame: 22,
    },
    BenchSpec {
        id: "scene_glass_3d_stage",
        title_en: "Aurora Glass & 3D Cover Stage",
        title_zh: "极光毛玻璃与 3D 封面展台",
        summary_en: "Flowing geometric aurora backdrop under BackgroundBlur glass card and perspective-tilted 3D gallery cards.",
        summary_zh: "流动极光背景、毛玻璃投影通知卡与 3D 透视翻转画廊卡综合压测离屏池与透视光栅。",
        category: BenchCategory::Extended,
        pillar: ScorePillar::Extended,
        ref_us: 25_000,
        strong_perception: true,
        visual: true,
        tier_gate: BenchTierGate::EffectsAndProjective,
        throughput_unit: "FPS",
        snapshot_frame: 18,
    },
    // --- Layer 3: Native vs mirvm Parity ---
    BenchSpec {
        id: "vm_parity_vector_paths",
        title_en: "Native vs mirvm: Vector Paths",
        title_zh: "Native vs mirvm：矢量路径对照",
        summary_en: "Same source executed as native Rust and verified .mirx bytecode with bit-identical FNV-64 framebuffer verification.",
        summary_zh: "同源码 Native 与预校验 .mirx 字节码同屏实测，强制断言 FNV-64 帧缓冲比特一致。",
        category: BenchCategory::VmParity,
        pillar: ScorePillar::Diagnostic,
        ref_us: 0,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Mirvm,
        throughput_unit: "ratio",
        snapshot_frame: 12,
    },
    BenchSpec {
        id: "vm_parity_orbit_cockpit",
        title_en: "Native vs mirvm: Orbit Cockpit",
        title_zh: "Native vs mirvm：轨道中控对照",
        summary_en: "Full reactive Orbit Cockpit telemetry console compared Native vs mirvm with 0 steady-state alloc verification.",
        summary_zh: "响应式轨道遥测中控台 Native vs mirvm 同屏对比，验证稳态零堆分配与 FNV-64 比特一致。",
        category: BenchCategory::VmParity,
        pillar: ScorePillar::Diagnostic,
        ref_us: 0,
        strong_perception: false,
        visual: true,
        tier_gate: BenchTierGate::Mirvm,
        throughput_unit: "ratio",
        snapshot_frame: 18,
    },
];

/// Look up a benchmark descriptor by ID.
pub fn find_spec(id: &str) -> Option<&'static BenchSpec> {
    ALL_BENCHMARKS.iter().find(|spec| spec.id == id)
}
