//! Explicit classifications for core types without a corresponding schema entry.

pub(super) const INTERNAL_OR_NON_ENCHANT_COMPONENTS: &[(&str, &str)] = &[
    ("BarState", "Gallery bar demo state."),
    ("BlurFilter", "Procedural blur renderer configuration."),
    ("Butterfly", "Gallery butterfly demo widget."),
    ("Carousel", "Gallery carousel container."),
    ("CarouselCard", "Gallery carousel card state."),
    ("Children", "ECS widget topology."),
    ("ClipPath", "Native path clipping requires path geometry."),
    ("ColorFlash", "Gallery color flash animation."),
    ("ColorPicker", "Native RGBA/HSV color picker widget."),
    ("ComputedRect", "Resolved layout geometry."),
    ("ContextMenu", "Native right-click context menu widget."),
    (
        "CornerReticle",
        "Gallery AfterChildren overlay demo widget.",
    ),
    ("Dialog", "Native modal dialog widget."),
    ("Diamond", "Gallery diamond demo widget."),
    (
        "Disclosure",
        "Native collapsible disclosure section widget.",
    ),
    (
        "EntityPresence",
        "Runtime presence transition configuration.",
    ),
    ("EntityTransitions", "Runtime property transition state."),
    ("FillRules", "Gallery fill-rule demo widget."),
    ("FlipCard", "Gallery book-flip page state."),
    ("FloatingPanel", "Native draggable floating panel widget."),
    ("FpsReadout", "Gallery performance readout."),
    ("Gradient", "Gallery gradient demo widget."),
    (
        "GridConfig",
        "Sparse Grid container configuration managed by Grid properties.",
    ),
    (
        "GridItem",
        "Sparse Grid child placement managed by col_span.",
    ),
    (
        "InteractionState",
        "Derived input state managed by the framework.",
    ),
    ("LayoutBinding", "Runtime layout subscription state."),
    ("LifeBoard", "Gallery cellular automaton widget."),
    ("ModalAnim", "Gallery modal animation state."),
    ("NamedId", "Widget ID map bookkeeping."),
    ("NumberInput", "Native scrub and edit numeric input widget."),
    ("OffscreenGeneration", "Offscreen cache invalidation state."),
    ("OverlayCursor", "Input feedback cursor state."),
    ("OverlayRotary", "Input feedback rotary state."),
    ("Page", "Gallery book-flip page content."),
    ("PanelTarget", "Gallery panel animation target."),
    ("Parent", "ECS widget topology."),
    ("RenderShowcase", "Gallery render showcase widget."),
    (
        "ResolvedColumns",
        "Resolved column widths managed by Table.",
    ),
    ("ScrollBounds", "Resolved scroll geometry."),
    (
        "ScrollbarState",
        "Runtime hover and drag state managed by Scrollbar.",
    ),
    ("Select", "Native dropdown selection widget."),
    ("Shapes", "Gallery vector shapes widget."),
    ("SpringBall", "Gallery spring animation state."),
    ("StaticGlyphRun", "Native pre-shaped glyph data."),
    ("StrokeStyles", "Gallery stroke rules demo widget."),
    ("Style", "Managed through the style and property schema."),
    (
        "SuppressFocusRing",
        "Zero-size marker suppressing automatic focus ring rendering.",
    ),
    (
        "TextEditing",
        "Native document and selection state managed by TextInput.",
    ),
    ("TextInputCaret", "Native editor caret and IME descriptor."),
    ("TextPath", "Native path geometry configuration."),
    ("ThemeChoice", "Gallery theme selection state."),
    ("Timer", "Native scheduler registration."),
    ("Tooltip", "Native delayed hover tooltip widget."),
    ("TransformState", "Runtime snapshot of resolved transforms."),
    ("VectorMandala", "Gallery mandala demo widget."),
    ("Widget", "Framework widget identity marker."),
];

pub(super) const INTERNAL_OR_NON_VM_EVENTS: &[(&str, &str)] = &[
    ("ClipboardFinished", "Host clipboard completion payload."),
    ("Closed", "Native overlay and dialog close notification."),
    ("Committed", "Native numeric input commit notification."),
    ("CompositionEnded", "Native IME session notification."),
    ("CompositionStarted", "Native IME session notification."),
    ("CompositionUpdated", "Native IME preedit notification."),
    ("CopySelection", "Host clipboard copy request."),
    ("CutSelection", "Host clipboard cut request."),
    (
        "DisplayRotationChanged",
        "Host display-rotation notification.",
    ),
    ("DragCancelled", "ProgressBar-specific drag notification."),
    ("EditCancelled", "Native numeric input cancel notification."),
    ("FileDropped", "Host OS file-drop payload."),
    (
        "FileHoverCancelled",
        "Host OS file-hover cancel notification.",
    ),
    ("FileHovered", "Host OS file-hover notification."),
    ("HostFocusChanged", "Host window focus notification."),
    (
        "HostInteraction",
        "Host interaction lifecycle notification.",
    ),
    (
        "HostVisibilityChanged",
        "Host window visibility notification.",
    ),
    ("Initialize", "Framework view attachment hook."),
    ("InspectSelection", "Native editor selection request."),
    (
        "ItemSelected",
        "Native context menu item selection notification.",
    ),
    ("Magnify", "Host magnification input payload."),
    ("MemoryWarning", "Host memory pressure notification."),
    ("Moved", "Native floating panel move notification."),
    ("Opened", "Native overlay and dialog open notification."),
    ("PasteSelection", "Host clipboard paste request."),
    ("PointerCancel", "Host raw pointer cancel input payload."),
    ("PointerDown", "Host raw pointer down input payload."),
    ("PointerMove", "Host raw pointer move input payload."),
    ("PointerUp", "Host raw pointer up input payload."),
    (
        "PowerLevelChanged",
        "Host power-level lifecycle notification.",
    ),
    ("Rotary", "Host rotary input payload."),
    ("SafeAreaChanged", "Host safe-area notification."),
    (
        "ScreenRadiusChanged",
        "Host display corner-radius notification.",
    ),
    ("SelectAll", "Native editor selection command."),
    ("SizeChanged", "Framework layout observer notification."),
    ("TextCommitted", "Host committed text input payload."),
    ("TextInputChanged", "Native IME input state notification."),
    ("ViewportChanged", "Host viewport lifecycle notification."),
    ("Wheel", "Host wheel and trackpad input payload."),
];

pub(super) const NON_VM_PROPS: &[(&str, &str)] = &[
    (
        "DimensionPair",
        "Host value for paired dimension properties (frame, gap, inset).",
    ),
    ("Scale", "Authoring shorthand for ScaleX and ScaleY."),
    (
        "TransformPair",
        "Host value for paired transform properties.",
    ),
    (
        "Translate",
        "Authoring shorthand for TranslateX and TranslateY.",
    ),
];

pub(super) const EVENTS_WITHOUT_OWN_CORE_TYPE: &[(&str, &str)] = &[
    ("SingleTap", "Tap uses tap-count options for single taps."),
    ("DoubleTap", "Tap uses tap-count options for double taps."),
];

// Button carries its style fields directly. Text stores a whole ParagraphStyle
// and exposes select members under the paragraph descriptor's DSL aliases.
pub(super) const PARAGRAPH_STYLE_ALIASES: &[(&str, &str)] = &[
    ("line_height", "line_height"),
    ("text_align", "align"),
    ("text_wrap", "wrap"),
    ("overflow", "overflow"),
    ("max_lines", "max_lines"),
];

pub(super) const NON_SCHEMA_STYLE_FIELDS: &[(&str, &str, &str)] = &[
    (
        "Style",
        "layout",
        "Fields are classified individually as LayoutStyle.",
    ),
    ("Button", "size", "Widget property handled by ButtonSize."),
    (
        "ParagraphStyle",
        "vertical_align",
        "Native paragraph alignment.",
    ),
    (
        "ParagraphStyle",
        "letter_spacing",
        "Native typography setting.",
    ),
    (
        "ParagraphStyle",
        "word_spacing",
        "Native typography setting.",
    ),
    ("ParagraphStyle", "direction", "Native text direction."),
    ("ParagraphStyle", "language", "Native language tag."),
    ("ParagraphStyle", "shaping", "Native shaping policy."),
    (
        "ParagraphStyle",
        "features",
        "Native font feature selection.",
    ),
    (
        "ParagraphStyle",
        "tab_size",
        "Native tab-stop width setting.",
    ),
    (
        "ParagraphStyle",
        "text_style",
        "Native text emphasis and decoration style.",
    ),
];

pub(super) const PROPS_OUTSIDE_PROP_MODULE: &[(&str, &str)] = &[
    (
        "ButtonPressedColor",
        "A Button style field applied by apply_button_pressed_color.",
    ),
    (
        "FontFamily",
        "A typography style field applied by apply_font_family.",
    ),
    (
        "Interactive",
        "A widget input setting applied by apply_interactive.",
    ),
    (
        "MirrorFade",
        "A MirrorOf field applied by apply_mirror_fade.",
    ),
    (
        "MirrorSource",
        "A MirrorOf field applied by apply_mirror_source.",
    ),
    ("Page", "A page selection applied by apply_page."),
    (
        "PageTransition",
        "Native navigation configuration applied by apply_page_transition.",
    ),
    (
        "TextInputCursorColor",
        "A TextInput style field applied when a dynamic module builds the widget.",
    ),
    (
        "TextInputFocusBorderColor",
        "A TextInput style field applied when a dynamic module builds the widget.",
    ),
    (
        "TextInputPreeditUnderlineColor",
        "A TextInput style field applied when a dynamic module builds the widget.",
    ),
    (
        "TextInputSelectionColor",
        "A TextInput style field applied when a dynamic module builds the widget.",
    ),
    (
        "TextInputLines",
        "A TextInput style field applied when a dynamic module builds the widget.",
    ),
    (
        "TextInputMaxRows",
        "A TextInput style field applied when a dynamic module builds the widget.",
    ),
    (
        "TextInputPlaceholderColor",
        "A TextInput style field applied when a dynamic module builds the widget.",
    ),
];

// `ui!` writes these route-generic fields without a `prop` type.
pub(super) const TYPED_FIELD_PROPS: &[&str] = &["Page", "PageTransition"];
