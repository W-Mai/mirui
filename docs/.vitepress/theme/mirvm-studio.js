import { ref } from 'vue';
import { DEVICE_FRAMES } from './device-frames.js';

const LANG_KEY = 'mirui-language';
const PROJECTS_KEY = 'mirui-studio-projects-v1';
const PRESET_DRAFTS_KEY = 'mirui-studio-preset-drafts-v1';
const LAST_SESSION_KEY = 'mirui-studio-last-session-v1';
const STUDIO_PREFS_KEY = 'mirui-studio-prefs-v1';

export const STUDIO_STARTERS = [
  {
    id: 'blank',
    theme: 'minimal',
    en: 'Blank Starter',
    zh: '空白起步',
    descEn: 'Minimal #[preview] starter ready for your own UI',
    descZh: '最简 #[preview] 模板 · 直接开始写组件',
    code: `use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text};

#[model(export)]
pub struct State {
    #[observe]
    pub count: i32,
}

#[model]
impl State {
    pub fn new() -> Self {
        Self { count: 0 }
    }

    pub fn inc(&mut self) {
        self.count += 1;
    }
}

#[compose(export)]
pub fn panel(state: model!(State)) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            grow: 1,
            padding: 20,
            gap: 12,
            align: AlignItems::Center,
            justify: JustifyContent::Center,
            bg_color: ColorToken::Surface,
            border: (ColorToken::Outline, 1),
            border_radius: 10
        ) {
            Text (font_size: 18, text_color: ColorToken::OnSurface, "Hello mirui")
            Text (
                font_size: 13,
                text_color: ColorToken::OnSurfaceVariant,
                \${ format_args!("Count: {}", state.count()) }
            )
            Button (frame: (112, 34), border_radius: 8, "Tap me") on Tap { state.inc(); }
        }
    }
}

#[preview(name = "Default", size = (340, 220), theme = "dark")]
#[preview(name = "Light", size = (340, 220), theme = "light")]
pub fn starter_preview(state: model!(State)) -> Entity {
    ui! {
        panel (state)
    }
}`,
  },
  {
    id: 'canvas-starter',
    theme: 'minimal',
    en: 'Canvas 2D Sketch',
    zh: 'Canvas 2D 画板',
    descEn: 'Minimal retained Canvas 2D surface with live paint system',
    descZh: '极简保留式 Canvas 2D 绘图起步模板',
    code: `use mirui::prelude::*;
use mirui::ui::ComputedRect;
use mirui::ui::widgets::{Canvas, Text};

#[model(export)]
pub struct Sketch {
    #[observe]
    pub phase: i32,
}

#[model]
impl Sketch {
    pub fn new() -> Self {
        Self { phase: 0 }
    }

    pub fn tick(&mut self) {
        self.phase = (self.phase + 4) % 360;
    }
}

#[component]
struct SketchScope;

#[timer(every = 33, export)]
fn step_sketch(state: model!(Sketch)) {
    state.tick();
}

#[system(order = Animation, export)]
fn paint_sketch(
    state: model!(Sketch),
    theme: res!(Theme),
    rows: query!(mut Canvas, ComputedRect; with SketchScope;),
) {
    let angle: Fixed = state.phase().into();
    let primary = theme.resolve(ColorToken::Primary);
    let outline = theme.resolve(ColorToken::Outline);
    let surface = theme.resolve(ColorToken::SurfaceVariant);

    for (mut canvas, rect) in rows {
        let w = rect.0.w;
        let h = rect.0.h;
        let cx = w / 2;
        let cy = h / 2;
        let r = (w.min(h) / 3).max(20.into());
        let px = cx + Fixed::cos_deg(angle) * r;
        let py = cy + Fixed::sin_deg(angle) * r;

        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 8, surface);
        canvas.stroke_circle(cx, cy, r, 1, outline);
        canvas.line(cx, cy, px, py, 2, primary);
        canvas.fill_circle(cx, cy, 5, outline);
        canvas.fill_circle(px, py, 8, primary);
    }
}

#[install(export)]
fn setup(app: &mut Setup<'_>, state: model!(Sketch)) {
    app.add_timer(step_sketch::timer(state.clone()));
    app.add_system(paint_sketch::system(state));
}

#[compose(export)]
pub fn panel() -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            grow: 1,
            padding: 14,
            gap: 10,
            bg_color: ColorToken::Surface,
            border: (ColorToken::Outline, 1),
            border_radius: 10
        ) {
            Text (font_size: 12, text_color: ColorToken::OnSurfaceVariant, "CANVAS 2D SKETCH")
            Canvas (id: "sketch", width: Dimension::FULL, grow: 1) [
                SketchScope,
            ]
        }
    }
}

#[preview(name = "Sketch · Dark", size = (320, 220), theme = "dark")]
#[preview(name = "Sketch · Light", size = (320, 220), theme = "light")]
pub fn canvas_preview() -> Entity {
    ui! {
        panel ()
    }
}`,
  },
];

export const studioLang = ref('en');

export function setStudioLang(next) {
  const normalized = next === 'zh' ? 'zh' : 'en';
  studioLang.value = normalized;
  if (typeof window !== 'undefined') {
    try {
      window.localStorage.setItem(LANG_KEY, normalized);
    } catch {
      // ignore
    }
  }
}

function getStorage(customStorage) {
  if (customStorage) return customStorage;
  if (typeof window === 'undefined') return null;
  try {
    return window.localStorage;
  } catch {
    // The storage getter itself can throw when site data is disabled.
    return null;
  }
}

function readJson(storage, key, fallback) {
  if (!storage) return fallback;
  try {
    const raw = storage.getItem(key);
    return raw ? JSON.parse(raw) : fallback;
  } catch {
    return fallback;
  }
}

function writeJson(storage, key, value) {
  if (!storage) return;
  try {
    storage.setItem(key, JSON.stringify(value));
  } catch {
    // ignore quota errors
  }
}

export function normalizeProjectFiles(input) {
  if (input && typeof input === 'object' && input.files && typeof input.files === 'object') {
    const out = {};
    for (const [k, v] of Object.entries(input.files)) {
      if (typeof v === 'string') out[k] = v;
    }
    if (Object.keys(out).length > 0) return out;
  }
  if (typeof input === 'string') {
    return { 'lib.rs': input };
  }
  if (input && typeof input.code === 'string') {
    return { 'lib.rs': input.code };
  }
  return { 'lib.rs': '' };
}

export function isMultiFileMap(files) {
  return Boolean(files && typeof files === 'object' && Object.keys(files).length > 1);
}

export function primarySourceOf(files) {
  if (!files || typeof files !== 'object') return '';
  return files['lib.rs'] ?? files['module.rs'] ?? Object.values(files)[0] ?? '';
}

export function orderProjectFiles(files) {
  const keys = Object.keys(files || {});
  const rank = name => {
    if (name === 'lib.rs' || name === 'module.rs') return 0;
    if (name.endsWith('.rs')) return 1;
    if (name === 'mirvm.toml') return 2;
    return 3;
  };
  return keys.sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
}

export function normalizeBinaryAssetsMap(input) {
  const src = input && typeof input === 'object' ? (input.binaryAssets || input) : null;
  if (!src || typeof src !== 'object' || Array.isArray(src)) return {};
  const out = {};
  for (const [k, v] of Object.entries(src)) {
    if (typeof v === 'string' && v.length > 0 && k.startsWith('assets/')) {
      out[k] = v;
    }
  }
  return out;
}

export function normalizeExtensionApisMap(input) {
  const src = input && typeof input === 'object' ? (input.extensionApis || input) : null;
  if (!src || typeof src !== 'object' || Array.isArray(src)) return {};
  const out = {};
  for (const [k, v] of Object.entries(src)) {
    if (typeof v === 'string' && v.length > 0 && k.startsWith('extensions/') && k.endsWith('.mrapi')) {
      out[k] = v;
    }
  }
  return out;
}

export function bytesToBase64(bytes) {
  if (!bytes || !bytes.length) return '';
  let bin = '';
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    bin += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(bin);
}

export function base64ToBytes(b64) {
  if (!b64 || typeof b64 !== 'string') return new Uint8Array(0);
  try {
    const bin = atob(b64);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  } catch {
    return new Uint8Array(0);
  }
}

export function loadStudioProjects(customStorage) {
  const list = readJson(getStorage(customStorage), PROJECTS_KEY, []);
  if (!Array.isArray(list)) return [];
  return list.map(item => {
    const files = normalizeProjectFiles(item);
    return {
      ...item,
      files,
      binaryAssets: normalizeBinaryAssetsMap(item.binaryAssets),
      extensionApis: normalizeExtensionApisMap(item.extensionApis),
      code: primarySourceOf(files),
    };
  });
}

export function saveStudioProjects(projects, customStorage) {
  writeJson(getStorage(customStorage), PROJECTS_KEY, projects);
}

export function createStudioProject({ name, code, files, binaryAssets, extensionApis, theme = 'minimal', basePreset = null }, customStorage) {
  const projects = loadStudioProjects(customStorage);
  const now = Date.now();
  const id = `proj_${now.toString(36)}_${Math.random().toString(36).slice(2, 6)}`;
  const normalizedFiles = normalizeProjectFiles(files ? { files } : { code });
  const normalizedBin = normalizeBinaryAssetsMap(binaryAssets);
  const normalizedExt = normalizeExtensionApisMap(extensionApis);
  const project = {
    id,
    name: (name || 'Untitled Sketch').trim(),
    files: normalizedFiles,
    binaryAssets: normalizedBin,
    extensionApis: normalizedExt,
    code: primarySourceOf(normalizedFiles),
    theme,
    basePreset,
    createdAt: now,
    updatedAt: now,
  };
  const next = [project, ...projects];
  saveStudioProjects(next, customStorage);
  return { project, projects: next };
}

export function updateStudioProject(id, patch, customStorage) {
  const projects = loadStudioProjects(customStorage);
  const now = Date.now();
  const next = projects.map(p => {
    if (p.id !== id) return p;
    const merged = { ...p, ...patch, updatedAt: now };
    if (patch.files) {
      merged.files = normalizeProjectFiles({ files: patch.files });
      merged.code = primarySourceOf(merged.files);
    } else if (typeof patch.code === 'string') {
      merged.files = { ...(p.files || {}), 'lib.rs': patch.code };
      merged.code = patch.code;
    }
    if (patch.binaryAssets !== undefined) {
      merged.binaryAssets = normalizeBinaryAssetsMap(patch.binaryAssets);
    }
    if (patch.extensionApis !== undefined) {
      merged.extensionApis = normalizeExtensionApisMap(patch.extensionApis);
    }
    return merged;
  });
  saveStudioProjects(next, customStorage);
  return next;
}

export function deleteStudioProject(id, customStorage) {
  const projects = loadStudioProjects(customStorage).filter(p => p.id !== id);
  saveStudioProjects(projects, customStorage);
  return projects;
}

export function duplicateStudioProject(id, suffix = ' Copy', customStorage) {
  const projects = loadStudioProjects(customStorage);
  const src = projects.find(p => p.id === id);
  if (!src) return { project: null, projects };
  return createStudioProject(
    {
      name: `${src.name}${suffix}`,
      files: src.files,
      binaryAssets: src.binaryAssets,
      extensionApis: src.extensionApis,
      code: src.code,
      theme: src.theme,
      basePreset: src.basePreset,
    },
    customStorage,
  );
}

export function loadPresetDrafts(customStorage) {
  const obj = readJson(getStorage(customStorage), PRESET_DRAFTS_KEY, {});
  if (!obj || typeof obj !== 'object') return {};
  const out = {};
  for (const [id, entry] of Object.entries(obj)) {
    if (!entry || typeof entry !== 'object') continue;
    const files = normalizeProjectFiles(entry);
    out[id] = {
      ...entry,
      files,
      binaryAssets: normalizeBinaryAssetsMap(entry.binaryAssets),
      extensionApis: normalizeExtensionApisMap(entry.extensionApis),
      code: primarySourceOf(files),
    };
  }
  return out;
}

export function savePresetDraft(presetId, payload, customStorage, binaryAssets, extensionApis) {
  const drafts = loadPresetDrafts(customStorage);
  const files = normalizeProjectFiles(typeof payload === 'string' ? { code: payload } : { files: payload });
  drafts[presetId] = {
    files,
    binaryAssets: normalizeBinaryAssetsMap(binaryAssets),
    extensionApis: normalizeExtensionApisMap(extensionApis),
    code: primarySourceOf(files),
    updatedAt: Date.now(),
  };
  writeJson(getStorage(customStorage), PRESET_DRAFTS_KEY, drafts);
  return drafts;
}

export function clearPresetDraft(presetId, customStorage) {
  const drafts = loadPresetDrafts(customStorage);
  delete drafts[presetId];
  writeJson(getStorage(customStorage), PRESET_DRAFTS_KEY, drafts);
  return drafts;
}

export function loadLastStudioSession(customStorage) {
  return readJson(getStorage(customStorage), LAST_SESSION_KEY, null);
}

export function saveLastStudioSession(session, customStorage) {
  writeJson(getStorage(customStorage), LAST_SESSION_KEY, session);
}

const VALID_DOCKS = new Set(['right', 'bottom']);
const VALID_DRAWER_TABS = new Set(['state', 'theme', 'entity', 'inspect']);
const VALID_DEVICE_FRAMES = new Set(Object.keys(DEVICE_FRAMES));
const VALID_PREVIEW_THEMES = new Set(['dark', 'light']);
const VALID_RENDER_MODES = new Set([
  'web',
  'sw:rgba8888',
  'sw:bgra8888',
  'sw:rgb888',
  'sw:rgb565',
  'sw:rgb565_swapped',
]);

function clampInt(value, min, max) {
  if (typeof value !== 'number' || !Number.isFinite(value)) return undefined;
  return Math.max(min, Math.min(max, Math.round(value)));
}

export function loadStudioPrefs(customStorage) {
  const raw = readJson(getStorage(customStorage), STUDIO_PREFS_KEY, null);
  if (!raw || typeof raw !== 'object') return {};
  const prefs = {};
  if (VALID_DOCKS.has(raw.studioDock)) prefs.studioDock = raw.studioDock;
  if (typeof raw.drawerOpen === 'boolean') prefs.drawerOpen = raw.drawerOpen;
  if (VALID_DRAWER_TABS.has(raw.drawerTab)) prefs.drawerTab = raw.drawerTab;
  const split = clampInt(raw.split, 30, 72);
  if (split !== undefined) prefs.split = split;
  const inspectorWidth = clampInt(raw.inspectorWidth, 240, 720);
  if (inspectorWidth !== undefined) prefs.inspectorWidth = inspectorWidth;
  const drawerHeight = clampInt(raw.drawerHeight, 140, 520);
  if (drawerHeight !== undefined) prefs.drawerHeight = drawerHeight;
  if (typeof raw.autoReload === 'boolean') prefs.autoReload = raw.autoReload;
  if (VALID_DEVICE_FRAMES.has(raw.deviceFrame)) prefs.deviceFrame = raw.deviceFrame;
  if (VALID_RENDER_MODES.has(raw.renderMode)) prefs.renderMode = raw.renderMode;
  if (VALID_PREVIEW_THEMES.has(raw.previewTheme)) prefs.previewTheme = raw.previewTheme;
  if (typeof raw.themeId === 'string' && raw.themeId.trim()) prefs.themeId = raw.themeId.trim();
  if (typeof raw.fileTreeOpen === 'boolean') prefs.fileTreeOpen = raw.fileTreeOpen;
  const fileTreeWidth = clampInt(raw.fileTreeWidth, 132, 280);
  if (fileTreeWidth !== undefined) prefs.fileTreeWidth = fileTreeWidth;
  return prefs;
}

export function saveStudioPrefs(patch, customStorage) {
  if (!patch || typeof patch !== 'object') return {};
  const current = loadStudioPrefs(customStorage);
  const next = { ...current };
  for (const [key, val] of Object.entries(patch)) {
    if (val === null || val === undefined) {
      delete next[key];
    } else {
      next[key] = val;
    }
  }
  writeJson(getStorage(customStorage), STUDIO_PREFS_KEY, next);
  return next;
}
