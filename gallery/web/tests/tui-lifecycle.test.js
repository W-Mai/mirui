import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { applyFixedGridLayout, computeDragGridSize, computeFitGridSize, pickFontSize } from '../tui-terminal/layout.js';

const INDEX_HTML = readFileSync(new URL('../index.html', import.meta.url), 'utf8');

function extractBlock(source, startMarker, endMarker) {
  const start = source.indexOf(startMarker);
  if (start < 0) throw new Error(`Missing start marker: ${startMarker}`);
  const end = source.indexOf(endMarker, start);
  if (end < 0) throw new Error(`Missing end marker: ${endMarker}`);
  return source.slice(start, end);
}

/**
 * Execute the exact TUI lifecycle functions from `gallery/web/index.html` inside
 * a deterministic stub harness with spy WASM bindings and a spy terminal whose
 * `setPreset` deliberately fires `onResize` synchronously if dimensions change.
 */
function buildLifecycleHarness({ initialMode = 'home', initialSlug = 'workbench' } = {}) {
  const tuiBlock = extractBlock(
    INDEX_HTML,
    '        function stopTuiLoop() {',
    '        tuiViewport.addEventListener("pointerdown"',
  );
  const navBlock = extractBlock(
    INDEX_HTML,
    '        function switchDemo(slug) {',
    '        const reducedMotionQuery =',
  );
  const openDemoBlock = extractBlock(
    INDEX_HTML,
    '        function openDemo(slug, push, sourceOpen = false, trigger = null) {',
    '        function openHome(push) {',
  );
  const i18nBlock = extractBlock(
    INDEX_HTML,
    '        function refreshLocalizedControls() {',
    '        document.addEventListener("mirui-language-change"',
  );

  const demos = [
    { slug: 'workbench', label: 'Workbench', isTui: false },
    { slug: 'tui_workbench', label: 'TUI Workbench', isTui: true, preferredWidth: 100, preferredHeight: 30 },
    { slug: 'tui_ops', label: 'TUI Ops', isTui: true, preferredWidth: 100, preferredHeight: 30 },
    { slug: 'tui_agent', label: 'TUI Agent', isTui: true, preferredWidth: 100, preferredHeight: 30 },
    { slug: 'tui_editor', label: 'TUI Code Studio', isTui: true, preferredWidth: 100, preferredHeight: 30 },
  ];
  const demosBySlug = new Map(demos.map((d) => [d.slug, d]));

  const calls = [];
  let wasmSessionSlug = null;
  let forceStartFailSlug = null;
  let forceQuitOnNextTick = false;
  let forceOnResizeInsideSetPreset = false;
  let rafId = 0;
  const rafQueue = new Map();
  let lang = 'en';

  const translations = {
    en: {
      'tui.cells': 'cells',
      'gallery.copied': 'Copied',
      'gallery.copy': 'Copy',
      'gallery.backHome': 'Home',
      'catalog.count': '{n} demos',
      'wb.arm': 'Arm',
    },
    zh: {
      'tui.cells': '格',
      'gallery.copied': '已复制',
      'gallery.copy': '复制',
      'gallery.backHome': '返回首页',
      'catalog.count': '{n} 个示例',
      'wb.arm': '就绪',
    },
  };

  const tuiCardSizeNodes = [
    { dataset: { tuiCells: '100 × 30' }, textContent: '100 × 30 cells' },
    { dataset: { tuiCells: '100 × 30' }, textContent: '100 × 30 cells' },
  ];

  const makeClassList = () => {
    const set = new Set();
    return {
      set,
      add: (...xs) => xs.forEach((x) => set.add(x)),
      remove: (...xs) => xs.forEach((x) => set.delete(x)),
      toggle: (x, on) => (on ? set.add(x) : set.delete(x)),
      contains: (x) => set.has(x),
    };
  };

  const stage = { classList: makeClassList() };
  const tuiStage = { hidden: true };
  const focusStageHost = { appendChild() {} };
  const homeStageHost = { appendChild() {} };
  const stageName = { textContent: '' };
  const focusTitle = { textContent: '' };
  const copyLabel = { textContent: '' };
  const copyBtn = { classList: makeClassList() };
  const resetBtn = { disabled: false, title: '' };
  const homeButton = { title: '', setAttribute() {} };
  const canvas = { focus() {} };

  const wasmBindings = {
    canvas_set_paused(paused) {
      calls.push({ op: 'canvas_set_paused', paused });
    },
    switch_demo(slug) {
      calls.push({ op: 'switch_demo', slug });
    },
    render_canvas_now() {
      calls.push({ op: 'render_canvas_now' });
    },
    tui_start(slug, cols, rows, dark, color, graphics) {
      wasmSessionSlug = null;
      calls.push({ op: 'tui_start', slug, cols, rows, dark, color, graphics });
      if (slug === forceStartFailSlug || !demosBySlug.get(slug)?.isTui) {
        return '';
      }
      wasmSessionSlug = slug;
      return `ANSI:${slug}:${cols}x${rows}`;
    },
    tui_is_active() {
      return wasmSessionSlug !== null;
    },
    tui_stop() {
      calls.push({ op: 'tui_stop', prev: wasmSessionSlug });
      wasmSessionSlug = null;
    },
    tui_resize(cols, rows) {
      calls.push({ op: 'tui_resize', activeSession: wasmSessionSlug, cols, rows });
      return wasmSessionSlug ? `RESIZE:${wasmSessionSlug}:${cols}x${rows}` : '';
    },
    tui_tick() {
      calls.push({ op: 'tui_tick', activeSession: wasmSessionSlug });
      if (forceQuitOnNextTick) {
        forceQuitOnNextTick = false;
        wasmSessionSlug = null;
      }
      return '';
    },
  };

  const tuiState = {
    term: null,
    active: false,
    slug: null,
    preset: '100x30',
    cols: 100,
    rows: 30,
    color: 'truecolor',
    graphics: 'halfblock',
    raf: 0,
    pendingStartSlug: null,
  };

  const termWritten = [];
  const onResizeCb = (cols, rows) => {
    tuiState.cols = cols;
    tuiState.rows = rows;
    if (!tuiState.active) return;
    const out = wasmBindings.tui_resize(cols, rows);
    if (out) termWritten.push(out);
  };

  const fakeTerm = {
    setTheme(dark) { calls.push({ op: 'term.setTheme', dark }); },
    resetSession() { calls.push({ op: 'term.resetSession' }); },
    setPreset(preset) {
      calls.push({ op: 'term.setPreset', preset });
      if (forceOnResizeInsideSetPreset) {
        onResizeCb(tuiState.cols, tuiState.rows);
      }
    },
    size() { return { cols: tuiState.cols, rows: tuiState.rows }; },
    write(chunk) {
      calls.push({ op: 'term.write', chunk });
      termWritten.push(chunk);
    },
    relayout() { calls.push({ op: 'term.relayout' }); },
    focus() { calls.push({ op: 'term.focus' }); },
  };

  const env = {
    stage,
    tuiStage,
    focusStageHost,
    homeStageHost,
    stageName,
    focusTitle,
    copyLabel,
    copyBtn,
    resetBtn,
    canvas,
    wasmBindings,
    tuiState,
    demosBySlug,
    siteMode: initialMode,
    activeSlug: initialSlug,
    activeDemo: demosBySlug.get(initialSlug),
    hostExtraWidth: 0,
    demoContract: null,
    homeTransitionTarget: stage,
    currentSize: null,
    loupeOn: false,
    syncTuiControlButtons: () => {},
    ensureTuiTerminal: () => {
      tuiState.term = fakeTerm;
      return fakeTerm;
    },
    isDark: () => true,
    updateTuiTelemetry: () => {},
    syncPrompterLink: () => {},
    syncSimulationControl: () => {},
    syncModeSwitchControl: () => {},
    syncAudioControl: () => {},
    sizeContract: () => null,
    loadSource: () => {},
    renderSource: () => {},
    adoptPortraitOrientation: () => {},
    applyCanvasSize: () => {},
    resolveCanvasSize: () => null,
    applyStoredAudioPreference: () => {},
    openHome: (push) => { calls.push({ op: 'openHome', push }); },
    setDrawer: () => {},
    homeOriginFor: () => stage,
    runViewTransition: (update) => {
      calls.push({ op: 'viewTransition:start' });
      update();
      calls.push({ op: 'viewTransition:end' });
    },
    applyTheme: () => {},
    setLoupe: () => {},
    updatePresetButtons: () => {},
    requestAnimationFrame: (fn) => {
      const id = ++rafId;
      rafQueue.set(id, fn);
      return id;
    },
    cancelAnimationFrame: (id) => {
      rafQueue.delete(id);
    },
    document: {
      hidden: false,
      title: '',
      documentElement: { dataset: {} },
      dispatchEvent() {},
      getElementById: (id) => (id === 'focus-back' ? homeButton : null),
      querySelectorAll: (sel) => {
        if (sel === '.catalog-card [data-tui-cells]') return tuiCardSizeNodes;
        return [];
      },
    },
    window: {
      scrollY: 0,
      scrollTo() {},
      addEventListener() {},
      miruiLanguage: {
        t: (key) => translations[lang][key] || key,
      },
    },
    history: {
      replaceState() {},
      pushState() {},
    },
    location: {
      pathname: '/',
      hash: '',
      search: '',
    },
    CustomEvent: class CustomEvent {
      constructor(type, init) {
        this.type = type;
        this.detail = init?.detail;
      }
    },
    console: { error() {} },
  };

  const fn = new Function(
    'env',
    `
    with (env) {
      ${tuiBlock}
      ${navBlock}
      ${openDemoBlock}
      ${i18nBlock}
      return {
        activateTuiStage,
        deactivateTuiStage,
        switchDemo,
        applySiteMode,
        openDemo,
        refreshLocalizedControls,
        getSiteMode: () => siteMode,
        getActiveSlug: () => activeSlug,
      };
    }
    `,
  );

  const api = fn(env);
  return {
    api,
    calls,
    tuiState,
    termWritten,
    tuiCardSizeNodes,
    rafQueue,
    setLanguage(next) { lang = next; },
    setForceStartFailSlug(slug) { forceStartFailSlug = slug; },
    setForceQuitOnNextTick() { forceQuitOnNextTick = true; },
    setForceOnResizeInsideSetPreset(on) { forceOnResizeInsideSetPreset = on; },
    getWasmSessionSlug: () => wasmSessionSlug,
  };
}

describe('TUI grid layout calculations', () => {
  test('never calls term.resize when fixed cols/rows are unchanged across container resizes', () => {
    const resizeCalls = [];
    const term = {
      cols: 100,
      rows: 30,
      options: { fontSize: 13.5 },
      resize(c, r) {
        resizeCalls.push([c, r]);
        this.cols = c;
        this.rows = r;
      },
    };

    expect(applyFixedGridLayout(term, 100, 30, 1200, 760)).toBe(false);
    expect(applyFixedGridLayout(term, 100, 30, 860, 760)).toBe(false);
    expect(resizeCalls).toEqual([]);
    expect(term.options.fontSize).toBe(pickFontSize(100, 30, 860, 760));

    expect(applyFixedGridLayout(term, 80, 24, 860, 760)).toBe(true);
    expect(resizeCalls).toEqual([[80, 24]]);
  });

  test('computeDragGridSize converts dragged viewport pixels to clamped cols and rows', () => {
    expect(computeDragGridSize(824, 500, 8, 16)).toEqual({ cols: 100, rows: 30 });
    expect(computeDragGridSize(100, 100, 8, 16)).toEqual({ cols: 48, rows: 16 });
    expect(computeDragGridSize(4000, 2000, 8, 16)).toEqual({ cols: 180, rows: 56 });
  });

  test('computeFitGridSize fills available viewport pixels and clamps cleanly on shrink/grow', () => {
    expect(computeFitGridSize(1280, 680, 8, 16)).toEqual({ cols: 160, rows: 42 });
    expect(computeFitGridSize(640, 384, 8, 16)).toEqual({ cols: 80, rows: 24 });
    expect(computeFitGridSize(200, 120, 8, 16)).toEqual({ cols: 48, rows: 16 });
    expect(computeFitGridSize(4000, 2000, 8, 16)).toEqual({ cols: 220, rows: 72 });
  });
});

describe('Homepage targets section & unified TUI stage markup', () => {
  test('all 7 platform targets including Terminal (TUI) have non-empty actions and valid doc slugs', () => {
    const targetsSection = extractBlock(
      INDEX_HTML,
      '<section class="home-section" id="targets">',
      '<section class="home-section" id="showcase">',
    );
    const actionMatches = [...targetsSection.matchAll(/<span class="target-actions"[^>]*>(.*?)<\/span>/g)];
    expect(actionMatches).toHaveLength(7);
    for (const match of actionMatches) {
      expect(match[1].trim().length).toBeGreaterThan(0);
    }
    expect(targetsSection).toContain('data-open-demo="tui_workbench"');
    expect(targetsSection).toContain('data-docs-slug="tui-backend.html"');
    expect(targetsSection).toContain('templates/ios');
    expect(targetsSection).toContain('templates/android');
  });

  test('TUI stage reuses the GUI .stage outer card and keeps #resize-ring and #reset-btn active', () => {
    const tuiCss = readFileSync(new URL('../tui-terminal/style.css', import.meta.url), 'utf8')
      .replace(/\/\*[\s\S]*?\*\//g, '');
    expect(tuiCss).not.toContain('#resize-ring');
    expect(tuiCss).not.toContain('#reset-btn');
    const viewportPos = INDEX_HTML.indexOf('id="tui-viewport"');
    const chromePos = INDEX_HTML.indexOf('class="tui-chrome"');
    expect(viewportPos).toBeGreaterThan(0);
    expect(chromePos).toBeGreaterThan(viewportPos);
  });
});

describe('Web Gallery TUI session lifecycle', () => {
  test('focus-mode GUI -> TUI transition activates tui_start exactly once', () => {
    const h = buildLifecycleHarness({ initialMode: 'focus', initialSlug: 'workbench' });
    h.api.openDemo('tui_ops', true);

    const starts = h.calls.filter((c) => c.op === 'tui_start');
    expect(starts).toHaveLength(1);
    expect(starts[0].slug).toBe('tui_ops');
    expect(h.tuiState.active).toBe(true);
    expect(h.tuiState.slug).toBe('tui_ops');
  });

  test('TUI -> TUI switch tears down old session before reset/setPreset and never leaks stale ANSI', () => {
    const h = buildLifecycleHarness({ initialMode: 'focus', initialSlug: 'tui_workbench' });
    h.setForceOnResizeInsideSetPreset(true);
    h.api.applySiteMode('focus', false);
    h.calls.length = 0;
    h.termWritten.length = 0;

    h.api.openDemo('tui_agent', true);

    const ops = h.calls.map((c) => c.op);
    expect(ops.filter((o) => o === 'tui_start')).toHaveLength(1);
    expect(ops.indexOf('tui_stop')).toBeGreaterThanOrEqual(0);
    expect(ops.indexOf('tui_stop')).toBeLessThan(ops.indexOf('term.resetSession'));
    expect(ops.indexOf('tui_stop')).toBeLessThan(ops.indexOf('term.setPreset'));
    expect(h.calls.filter((c) => c.op === 'tui_resize')).toHaveLength(0);
    expect(h.termWritten).toEqual(['ANSI:tui_agent:100x30']);
  });

  test('re-opening the already active TUI slug preserves live session state', () => {
    const h = buildLifecycleHarness({ initialMode: 'focus', initialSlug: 'tui_agent' });
    h.api.applySiteMode('focus', false);
    h.calls.length = 0;

    h.api.openDemo('tui_agent', false);

    expect(h.calls.filter((c) => c.op === 'tui_start')).toHaveLength(0);
    expect(h.calls.filter((c) => c.op === 'tui_stop')).toHaveLength(0);
    expect(h.tuiState.active).toBe(true);
    expect(h.tuiState.slug).toBe('tui_agent');
  });

  test('failed or unknown tui_start clears previous session and does not start RAF loop', () => {
    const h = buildLifecycleHarness({ initialMode: 'focus', initialSlug: 'tui_workbench' });
    h.api.applySiteMode('focus', false);
    expect(h.tuiState.active).toBe(true);
    h.calls.length = 0;

    h.setForceStartFailSlug('tui_agent');
    h.api.activateTuiStage('tui_agent');

    expect(h.getWasmSessionSlug()).toBeNull();
    expect(h.tuiState.active).toBe(false);
    expect(h.tuiState.slug).toBeNull();
    expect(h.tuiState.raf).toBe(0);
  });

  test('app StepOutcome::Quit inside tui_tick returns cleanly to gallery home', () => {
    const h = buildLifecycleHarness({ initialMode: 'focus', initialSlug: 'tui_workbench' });
    h.api.applySiteMode('focus', false);
    h.calls.length = 0;

    h.setForceQuitOnNextTick();
    // Run the queued RAF step callback.
    const stepFn = [...h.rafQueue.values()][0];
    expect(typeof stepFn).toBe('function');
    stepFn();

    expect(h.calls.some((c) => c.op === 'openHome')).toBe(true);
  });

  test('TUI -> GUI switch runs deactivateTuiStage and render_canvas_now inside runViewTransition', () => {
    const h = buildLifecycleHarness({ initialMode: 'focus', initialSlug: 'tui_ops' });
    h.api.applySiteMode('focus', false);
    h.calls.length = 0;

    h.api.openDemo('workbench', true);

    const ops = h.calls.map((c) => c.op);
    const vtStart = ops.indexOf('viewTransition:start');
    const vtEnd = ops.indexOf('viewTransition:end');
    const stopIdx = ops.indexOf('tui_stop');
    const renderIdx = ops.indexOf('render_canvas_now');
    expect(vtStart).toBeGreaterThanOrEqual(0);
    expect(stopIdx).toBeGreaterThan(vtStart);
    expect(stopIdx).toBeLessThan(vtEnd);
    expect(renderIdx).toBeGreaterThan(stopIdx);
    expect(renderIdx).toBeLessThan(vtEnd);
  });

  test('switching language refreshes TUI catalog card cell labels live', () => {
    const h = buildLifecycleHarness();
    h.setLanguage('zh');
    h.api.refreshLocalizedControls();
    expect(h.tuiCardSizeNodes.map((n) => n.textContent)).toEqual([
      '100 × 30 格',
      '100 × 30 格',
    ]);

    h.setLanguage('en');
    h.api.refreshLocalizedControls();
    expect(h.tuiCardSizeNodes.map((n) => n.textContent)).toEqual([
      '100 × 30 cells',
      '100 × 30 cells',
    ]);
  });
});
