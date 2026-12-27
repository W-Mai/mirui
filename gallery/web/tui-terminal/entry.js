import { Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { Unicode11Addon } from '@xterm/addon-unicode11';
import { applyFixedGridLayout, computeDragGridSize, computeFitGridSize } from './layout.js';

const DARK_THEME = {
  background: '#131416',
  foreground: '#ecedef',
  cursor: '#46e5d0',
  cursorAccent: '#131416',
  selectionBackground: 'rgba(70, 229, 208, 0.24)',
  black: '#131416',
  red: '#e05a4f',
  green: '#3fb950',
  yellow: '#d29922',
  blue: '#58a6ff',
  magenta: '#bc8cff',
  cyan: '#46e5d0',
  white: '#d0d7de',
  brightBlack: '#616c7b',
  brightRed: '#ff7b72',
  brightGreen: '#56d364',
  brightYellow: '#e3b341',
  brightBlue: '#79c0ff',
  brightMagenta: '#d2a8ff',
  brightCyan: '#7df4e4',
  brightWhite: '#ffffff',
};

const LIGHT_THEME = {
  background: '#f2f3f5',
  foreground: '#1c1e22',
  cursor: '#0d9488',
  cursorAccent: '#ffffff',
  selectionBackground: 'rgba(13, 148, 136, 0.20)',
  black: '#1c1e22',
  red: '#cf222e',
  green: '#1a7f37',
  yellow: '#9a6700',
  blue: '#3452ff',
  magenta: '#8250df',
  cyan: '#0d9488',
  white: '#e7ebf0',
  brightBlack: '#6b7079',
  brightRed: '#a40e26',
  brightGreen: '#116329',
  brightYellow: '#7d4e00',
  brightBlue: '#0969da',
  brightMagenta: '#6639ba',
  brightCyan: '#0f766e',
  brightWhite: '#ffffff',
};

// Enable alternate screen, normal/drag/any-event SGR-1006 mouse tracking, focus events,
// and bracketed paste inside xterm.js so real VT100/ANSI input streams flow to mirui.
const TERMINAL_INIT_SEQ =
  '\x1b[?1049h' +
  '\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h' +
  '\x1b[?1004h\x1b[?2004h' +
  '\x1b[2J\x1b[H\x1b[?25l';

const CAPTURED_CTRL_KEYS = new Set([
  'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'j', 'k', 'l',
  'm', 'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'w', 'x', 'y', 'z', ' ',
]);

const CAPTURED_NAV_KEYS = new Set([
  'Tab', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight',
  'Home', 'End', 'PageUp', 'PageDown',
]);

export function createMiruiTuiTerminal(hostElement, options = {}) {
  let dark = options.dark !== false;
  let preset = options.preset || '100x30';
  let cols = options.cols || 100;
  let rows = options.rows || 30;
  const onData = typeof options.onData === 'function' ? options.onData : () => {};
  const onResize = typeof options.onResize === 'function' ? options.onResize : () => {};

  const term = new Terminal({
    allowProposedApi: true,
    cols,
    rows,
    scrollback: 0,
    convertEol: false,
    cursorBlink: true,
    cursorStyle: 'bar',
    customGlyphs: true,
    fontFamily: '"JetBrains Mono", "SF Mono", "Cascadia Code", ui-monospace, Menlo, Consolas, monospace',
    fontSize: 13.5,
    fontWeight: '400',
    fontWeightBold: '600',
    lineHeight: 1.0,
    letterSpacing: 0,
    minimumContrastRatio: 1,
    theme: dark ? DARK_THEME : LIGHT_THEME,
  });

  const fitAddon = new FitAddon();
  const unicode11Addon = new Unicode11Addon();
  term.loadAddon(fitAddon);
  term.loadAddon(unicode11Addon);
  term.unicode.activeVersion = '11';

  term.open(hostElement);

  // Prevent browser chrome from stealing terminal chords (Tab, Ctrl+K/P/F/S/L/R/Z, arrows)
  // while keeping native Cmd+C/V/R/W/T shortcuts working on macOS.
  term.attachCustomKeyEventHandler((ev) => {
    if (ev.metaKey) return false;
    if (ev.type === 'keydown') {
      if (CAPTURED_NAV_KEYS.has(ev.key)) {
        ev.preventDefault();
        return true;
      }
      if (ev.ctrlKey && !ev.altKey) {
        const lower = ev.key.toLowerCase();
        if (lower === 'c' && term.hasSelection()) {
          return false;
        }
        if (lower === 'v') {
          return false;
        }
        if (CAPTURED_CTRL_KEYS.has(lower)) {
          ev.preventDefault();
          return true;
        }
      }
    }
    return true;
  });

  const dataDisposable = term.onData((chunk) => {
    if (chunk) onData(chunk);
  });

  const resizeDisposable = term.onResize((size) => {
    cols = size.cols;
    rows = size.rows;
    onResize(cols, rows);
  });

  let fitQueued = 0;

  function applyFixedPreset(nextCols, nextRows) {
    const stageHost = hostElement.closest('#focus-stage-host') || hostElement.parentElement;
    const hostWidth = stageHost?.clientWidth ? stageHost.clientWidth - 40 : 0;
    const hostHeight = stageHost?.clientHeight ? stageHost.clientHeight - 40 : 0;
    applyFixedGridLayout(term, nextCols, nextRows, hostWidth, hostHeight);
  }

  function measureCell() {
    const coreCell = term._core?._renderService?.dimensions?.css?.cell;
    if (coreCell && coreCell.width > 1 && coreCell.height > 1) {
      return { cellW: coreCell.width, cellH: coreCell.height };
    }
    const screen = hostElement.querySelector('.xterm-screen');
    const fontSize = term.options.fontSize || 13.5;
    const cellW = screen && term.cols > 0 && screen.clientWidth > 0
      ? screen.clientWidth / term.cols
      : fontSize * 0.605;
    const cellH = screen && term.rows > 0 && screen.clientHeight > 0
      ? screen.clientHeight / term.rows
      : fontSize * 1.18;
    return { cellW, cellH };
  }

  function applyFitPreset() {
    const targetFont = window.innerWidth < 760 ? 11.5 : 13.5;
    if (term.options.fontSize !== targetFont) {
      term.options.fontSize = targetFont;
    }
    try {
      const availW = hostElement.clientWidth;
      const availH = hostElement.clientHeight;
      if (availW > 32 && availH > 32) {
        const { cellW, cellH } = measureCell();
        const { cols: clampedCols, rows: clampedRows } = computeFitGridSize(availW, availH, cellW, cellH);
        if (term.cols !== clampedCols || term.rows !== clampedRows) {
          term.resize(clampedCols, clampedRows);
        }
        return;
      }
      const dims = fitAddon.proposeDimensions();
      if (dims && Number.isFinite(dims.cols) && Number.isFinite(dims.rows)) {
        const clampedCols = Math.max(48, Math.min(220, dims.cols));
        const clampedRows = Math.max(16, Math.min(72, dims.rows));
        if (term.cols !== clampedCols || term.rows !== clampedRows) {
          term.resize(clampedCols, clampedRows);
        }
      }
    } catch (_) {
      // Ignore transient hidden-container measurement errors.
    }
  }

  function layout() {
    if (preset === 'fit') {
      applyFitPreset();
    } else if (preset === 'custom') {
      applyFixedPreset(term.cols, term.rows);
    } else {
      const parts = preset.split('x');
      const nextCols = Number(parts[0]) || 100;
      const nextRows = Number(parts[1]) || 30;
      applyFixedPreset(nextCols, nextRows);
    }
  }

  function queueLayout() {
    if (fitQueued) cancelAnimationFrame(fitQueued);
    fitQueued = requestAnimationFrame(() => {
      fitQueued = 0;
      if (hostElement.offsetWidth > 0 && hostElement.offsetHeight > 0) {
        layout();
      }
    });
  }

  const resizeObserver = typeof ResizeObserver !== 'undefined'
    ? new ResizeObserver(queueLayout)
    : null;
  const stageHost = hostElement.closest('#focus-stage-host');
  if (resizeObserver) {
    resizeObserver.observe(hostElement);
    if (hostElement.parentElement) resizeObserver.observe(hostElement.parentElement);
    if (stageHost) resizeObserver.observe(stageHost);
  }
  window.addEventListener('resize', queueLayout);

  function resetSession() {
    term.reset();
    term.write(TERMINAL_INIT_SEQ);
  }

  resetSession();

  return {
    write(ansiChunk) {
      if (ansiChunk && ansiChunk.length > 0) {
        term.write(ansiChunk);
      }
    },
    resetSession,
    focus() {
      term.focus();
    },
    setTheme(isDark) {
      dark = Boolean(isDark);
      term.options.theme = dark ? DARK_THEME : LIGHT_THEME;
    },
    setPreset(nextPreset) {
      preset = nextPreset || '100x30';
      layout();
      if (preset === 'fit') {
        queueLayout();
      }
    },
    setCustomSize(nextCols, nextRows) {
      preset = 'custom';
      const clampedCols = Math.max(48, Math.min(180, Math.round(nextCols)));
      const clampedRows = Math.max(16, Math.min(56, Math.round(nextRows)));
      if (term.cols !== clampedCols || term.rows !== clampedRows) {
        term.resize(clampedCols, clampedRows);
      }
    },
    cellMetrics() {
      return measureCell();
    },
    relayout() {
      layout();
    },
    size() {
      return { cols: term.cols, rows: term.rows };
    },
    dispose() {
      if (fitQueued) cancelAnimationFrame(fitQueued);
      window.removeEventListener('resize', queueLayout);
      resizeObserver?.disconnect();
      dataDisposable.dispose();
      resizeDisposable.dispose();
      term.dispose();
    },
  };
}

window.miruiTuiTerminal = {
  create: createMiruiTuiTerminal,
  computeDragGridSize,
};
window.dispatchEvent(new CustomEvent('mirui-tui-terminal-ready'));
