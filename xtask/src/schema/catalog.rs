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
    ("ComputedRect", "Resolved layout geometry."),
    ("Diamond", "Gallery diamond demo widget."),
    (
        "EntityPresence",
        "Runtime presence transition configuration.",
    ),
    ("EntityTransitions", "Runtime property transition state."),
    ("FillRules", "Gallery fill-rule demo widget."),
    ("FlipCard", "Gallery book-flip page state."),
    ("FpsReadout", "Gallery performance readout."),
    ("Gradient", "Gallery gradient demo widget."),
    (
        "InteractionState",
        "Derived input state managed by the framework.",
    ),
    ("LayoutBinding", "Runtime layout subscription state."),
    ("LifeBoard", "Gallery cellular automaton widget."),
    ("ModalAnim", "Gallery modal animation state."),
    ("NamedId", "Widget ID map bookkeeping."),
    ("OffscreenGeneration", "Offscreen cache invalidation state."),
    ("OverlayCursor", "Input feedback cursor state."),
    ("OverlayRotary", "Input feedback rotary state."),
    ("Page", "Gallery book-flip page content."),
    ("PanelTarget", "Gallery panel animation target."),
    ("Parent", "ECS widget topology."),
    ("RenderShowcase", "Gallery render showcase widget."),
    ("ScrollBounds", "Resolved scroll geometry."),
    ("Shapes", "Gallery vector shapes widget."),
    ("Spinner", "Gallery spinner animation."),
    ("SpringBall", "Gallery spring animation state."),
    ("StaticGlyphRun", "Native pre-shaped glyph data."),
    ("StrokeStyles", "Gallery stroke rules demo widget."),
    ("Style", "Managed through the style and property schema."),
    (
        "TextEditing",
        "Native document and selection state managed by TextInput.",
    ),
    ("TextLayoutHandle", "Cached native text layout handle."),
    ("TextPath", "Native path geometry configuration."),
    ("ThemeChoice", "Gallery theme selection state."),
    ("Timer", "Native scheduler registration."),
    ("TransformState", "Runtime snapshot of resolved transforms."),
    ("VectorMandala", "Gallery mandala demo widget."),
    ("Widget", "Framework widget identity marker."),
];

pub(super) const INTERNAL_OR_NON_VM_EVENTS: &[(&str, &str)] = &[
    ("ClipboardFinished", "Host clipboard completion payload."),
    ("CompositionEnded", "Native IME session notification."),
    ("CompositionStarted", "Native IME session notification."),
    ("CompositionUpdated", "Native IME preedit notification."),
    ("CopySelection", "Host clipboard copy request."),
    ("CutSelection", "Host clipboard cut request."),
    ("DragCancelled", "ProgressBar-specific drag notification."),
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
    ("MemoryWarning", "Host memory pressure notification."),
    ("PasteSelection", "Host clipboard paste request."),
    ("Rotary", "Host rotary input payload."),
    ("SafeAreaChanged", "Host safe-area notification."),
    ("SelectAll", "Native editor selection command."),
    ("SizeChanged", "Framework layout observer notification."),
    ("TextCommitted", "Host committed text input payload."),
    ("TextInputChanged", "Native IME input state notification."),
    ("ViewportChanged", "Host viewport lifecycle notification."),
    ("Wheel", "Host wheel and trackpad input payload."),
];

pub(super) const NON_VM_PROPS: &[(&str, &str)] = &[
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

pub(super) const EVENTS_WITHOUT_OWN_CORE_TYPE: &[(&str, &str)] =
    &[("DoubleTap", "Tap uses tap-count options for double taps.")];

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
];

pub(super) const PROPS_OUTSIDE_PROP_MODULE: &[(&str, &str)] = &[
    (
        "AlignItems",
        "A layout style field applied by apply_align_items.",
    ),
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
        "JustifyContent",
        "A layout style field applied by apply_justify_content.",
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
        "TabBarCount",
        "A TabBar field applied by apply_tab_bar_count.",
    ),
    (
        "TabBarSelected",
        "A TabBar field applied by apply_tab_bar_selected.",
    ),
    (
        "TabBarIndicatorColor",
        "A TabBar style field applied by apply_tab_bar_indicator_color.",
    ),
    (
        "TabBarIndicatorHeight",
        "A TabBar style field applied by apply_tab_bar_indicator_height.",
    ),
    (
        "SliderMin",
        "A Slider range field applied by apply_slider_min.",
    ),
    (
        "SliderMax",
        "A Slider range field applied by apply_slider_max.",
    ),
    (
        "SliderTrackColor",
        "A Slider style field applied by apply_slider_track_color.",
    ),
    (
        "SliderFillColor",
        "A Slider style field applied by apply_slider_fill_color.",
    ),
    (
        "SliderThumbColor",
        "A Slider style field applied by apply_slider_thumb_color.",
    ),
    (
        "CheckboxUncheckedColor",
        "A Checkbox style field applied by apply_checkbox_unchecked_color.",
    ),
    (
        "CheckboxCheckedColor",
        "A Checkbox style field applied by apply_checkbox_checked_color.",
    ),
    (
        "SwitchOffColor",
        "A Switch style field applied by apply_switch_off_color.",
    ),
    (
        "SwitchOnColor",
        "A Switch style field applied by apply_switch_on_color.",
    ),
    (
        "IconPath",
        "An Icon vector path applied by apply_icon_path.",
    ),
    (
        "ImageCompositeMode",
        "An Image composite mode applied by apply_image_composite_mode.",
    ),
];
