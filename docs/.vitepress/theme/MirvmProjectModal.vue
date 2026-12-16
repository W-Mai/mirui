<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';

// Module-level persistent thumbnail cache (survives modal close/reopen -> 0ms instant on 2nd open!)
const THUMB_CACHE = new Map();

function serializePayload(item) {
  if (item && typeof item === 'object' && item.files && typeof item.files === 'object') {
    const entries = Object.entries(item.files).sort(([a], [b]) => a.localeCompare(b));
    return JSON.stringify(entries);
  }
  return typeof item === 'string' ? item : (item?.code || '');
}

function hashSource(theme, payload) {
  let h = 2166136261;
  const str = `${theme}\0${serializePayload(payload)}`;
  for (let i = 0; i < str.length; i++) {
    h ^= str.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return `${props.dark ? 'dark' : 'light'}:${theme}:${str.length}:${(h >>> 0).toString(36)}`;
}

function fileCountOf(item) {
  if (item?.files && typeof item.files === 'object') {
    return Object.keys(item.files).length;
  }
  return 1;
}

const props = defineProps({
  open: { type: Boolean, default: false },
  ready: { type: Boolean, default: false },
  isStudio: { type: Boolean, default: false },
  zh: { type: Boolean, default: true },
  dark: { type: Boolean, default: true },
  presets: { type: Array, default: () => [] },
  categories: { type: Array, default: () => [] },
  starters: { type: Array, default: () => [] },
  projects: { type: Array, default: () => [] },
  presetDrafts: { type: Object, default: () => ({}) },
  activePresetId: { type: String, default: '' },
  activeProjectId: { type: String, default: null },
  faultMode: { type: Boolean, default: false },
  challengeDone: { type: Object, default: () => new Set() },
  renderThumb: { type: Function, default: null },
});

const emit = defineEmits([
  'close',
  'select-preset',
  'select-project',
  'create-starter',
  'fork-current',
  'rename-project',
  'duplicate-project',
  'delete-project',
]);

const searchInput = ref(null);
const query = ref('');
const activeFilter = ref('all'); // 'all' | 'projects' | category.id
const modalView = ref('gallery'); // 'gallery' | 'templates'
const renamingId = ref(null);
const renameDraft = ref('');
const thumbMap = ref(new Map());
const thumbFailed = ref(new Set());

let queueCancel = false;
let queueTimer = null;

const filterTabs = computed(() => {
  const tabs = [{ id: 'all', zh: '全部', en: 'All', count: props.presets.length + (props.isStudio ? props.projects.length : 0) }];
  if (props.isStudio) {
    tabs.push({ id: 'projects', zh: '我的项目', en: 'My Projects', count: props.projects.length });
  }
  for (const cat of props.categories) {
    const count = props.presets.filter(p => p.category === cat.id).length;
    tabs.push({ id: cat.id, zh: cat.zh, en: cat.en, count });
  }
  return tabs;
});

const filteredProjects = computed(() => {
  if (!props.isStudio) return [];
  if (activeFilter.value !== 'all' && activeFilter.value !== 'projects') return [];
  const q = query.value.trim().toLowerCase();
  if (!q) return props.projects;
  return props.projects.filter(p => p.name.toLowerCase().includes(q));
});

const filteredPresets = computed(() => {
  if (activeFilter.value === 'projects') return [];
  const q = query.value.trim().toLowerCase();
  return props.presets.filter(p => {
    if (activeFilter.value !== 'all' && p.category !== activeFilter.value) return false;
    if (!q) return true;
    return (
      p.en.toLowerCase().includes(q)
      || p.zh.toLowerCase().includes(q)
      || p.descEn.toLowerCase().includes(q)
      || p.descZh.toLowerCase().includes(q)
      || p.id.toLowerCase().includes(q)
    );
  });
});

const showMyProjectsSection = computed(() => {
  if (!props.isStudio) return false;
  if (activeFilter.value !== 'all' && activeFilter.value !== 'projects') return false;
  return !query.value.trim() || filteredProjects.value.length > 0;
});

function payloadForProject(proj) {
  if (proj?.files && Object.keys(proj.files).length > 1) return { files: proj.files };
  return proj?.files?.['lib.rs'] ?? proj?.code ?? '';
}

function payloadForPreset(preset) {
  const draft = props.isStudio ? props.presetDrafts?.[preset.id] : null;
  if (draft?.files && Object.keys(draft.files).length > 1) return { files: draft.files };
  if (draft?.code) return draft.code;
  if (preset?.files && Object.keys(preset.files).length > 1) return { files: preset.files };
  return preset.code;
}

function thumbKeyForProject(proj) {
  return hashSource(proj.theme || 'minimal', payloadForProject(proj));
}

function thumbKeyForStarter(starter) {
  return hashSource(starter.theme || 'minimal', starter.code);
}

function thumbKeyForPreset(preset) {
  return hashSource(preset.theme || 'minimal', payloadForPreset(preset));
}

function getThumbUrl(key) {
  return thumbMap.value.get(key) || THUMB_CACHE.get(key) || null;
}

function formatRelativeTime(ts) {
  if (!ts) return '';
  const diffSec = Math.max(0, Math.round((Date.now() - ts) / 1000));
  if (diffSec < 60) return props.zh ? '刚刚' : 'just now';
  const min = Math.floor(diffSec / 60);
  if (min < 60) return props.zh ? `${min} 分钟前` : `${min}m ago`;
  const hr = Math.floor(min / 60);
  if (hr < 24) return props.zh ? `${hr} 小时前` : `${hr}h ago`;
  const day = Math.floor(hr / 24);
  return props.zh ? `${day} 天前` : `${day}d ago`;
}

function categoryLabel(catId) {
  const cat = props.categories.find(c => c.id === catId);
  if (!cat) return '';
  return props.zh ? cat.zh : cat.en;
}

function startRename(proj, event) {
  event.stopPropagation();
  renamingId.value = proj.id;
  renameDraft.value = proj.name;
}

function commitRename(proj) {
  const next = renameDraft.value.trim();
  renamingId.value = null;
  if (next && next !== proj.name) {
    emit('rename-project', { id: proj.id, name: next });
  }
}

function stopQueue() {
  queueCancel = true;
  if (queueTimer != null) {
    clearTimeout(queueTimer);
    queueTimer = null;
  }
}

function scheduleThumbnails() {
  stopQueue();
  if (!props.open || !props.ready || typeof props.renderThumb !== 'function') return;
  queueCancel = false;

  // Build ordered render queue: visible templates (if in template view), then projects, then presets
  const jobs = [];
  if (modalView.value === 'templates') {
    for (const starter of props.starters) {
      const key = thumbKeyForStarter(starter);
      if (!THUMB_CACHE.has(key) && !thumbFailed.value.has(key)) {
        jobs.push({ key, code: starter.code, theme: starter.theme || 'minimal' });
      }
    }
  } else {
    for (const proj of filteredProjects.value) {
      const payload = payloadForProject(proj);
      const key = hashSource(proj.theme || 'minimal', payload);
      if (!THUMB_CACHE.has(key) && !thumbFailed.value.has(key)) {
        jobs.push({ key, payload, theme: proj.theme || 'minimal' });
      }
    }
    for (const preset of filteredPresets.value) {
      const payload = payloadForPreset(preset);
      const key = hashSource(preset.theme || 'minimal', payload);
      if (preset.id === 'unsafe') {
        thumbFailed.value.add(key);
        continue;
      }
      if (!THUMB_CACHE.has(key) && !thumbFailed.value.has(key)) {
        jobs.push({ key, payload, theme: preset.theme || 'minimal' });
      }
    }
  }

  let idx = 0;
  const runNext = () => {
    if (queueCancel || idx >= jobs.length) {
      queueTimer = null;
      return;
    }
    const job = jobs[idx++];
    if (!THUMB_CACHE.has(job.key)) {
      try {
        const dataUrl = props.renderThumb(job.payload ?? job.code, job.theme);
        if (dataUrl) {
          THUMB_CACHE.set(job.key, dataUrl);
          const nextMap = new Map(thumbMap.value);
          nextMap.set(job.key, dataUrl);
          thumbMap.value = nextMap;
        } else {
          const nextFail = new Set(thumbFailed.value);
          nextFail.add(job.key);
          thumbFailed.value = nextFail;
        }
      } catch {
        const nextFail = new Set(thumbFailed.value);
        nextFail.add(job.key);
        thumbFailed.value = nextFail;
      }
    }
    // Yield back to browser painting between cards so modal interactions stay silky smooth
    queueTimer = setTimeout(runNext, 24);
  };

  // Wait for the 180ms modal enter animation to finish before running WASM thumbnail renders
  queueTimer = setTimeout(runNext, 200);
}

function openTemplatePicker() {
  modalView.value = 'templates';
  nextTick(() => scheduleThumbnails());
}

function backToGallery() {
  modalView.value = 'gallery';
  nextTick(() => {
    searchInput.value?.focus();
    scheduleThumbnails();
  });
}

function onKeydown(e) {
  if (!props.open) return;
  if (e.key === 'Escape') {
    if (renamingId.value) {
      renamingId.value = null;
      return;
    }
    if (modalView.value === 'templates') {
      e.preventDefault();
      backToGallery();
      return;
    }
    e.preventDefault();
    emit('close');
  }
}

watch(() => props.open, isOpen => {
  if (isOpen) {
    query.value = '';
    activeFilter.value = 'all';
    modalView.value = 'gallery';
    renamingId.value = null;
    // Sync already-cached thumbnails into reactive map
    thumbMap.value = new Map(THUMB_CACHE);
    nextTick(() => {
      searchInput.value?.focus();
      scheduleThumbnails();
    });
  } else {
    stopQueue();
  }
});

watch([filteredProjects, filteredPresets, modalView, () => props.ready, () => props.dark], () => {
  if (props.open && props.ready) scheduleThumbnails();
});

onMounted(() => {
  window.addEventListener('keydown', onKeydown);
});

onBeforeUnmount(() => {
  stopQueue();
  window.removeEventListener('keydown', onKeydown);
});
</script>

<template>
  <Teleport to="body">
    <Transition name="mv-gal" :duration="{ enter: 180, leave: 140 }">
      <div
        v-if="open"
        class="mvg-backdrop"
        :class="{ light: !dark }"
        role="dialog"
        aria-modal="true"
        :aria-label="zh ? '项目与示例库' : 'Projects & Examples Gallery'"
        @pointerdown.self="emit('close')"
      >
        <div class="mvg-modal">
          <!-- Top Bar: Gallery Search OR Template Picker Breadcrumb -->
          <header class="mvg-head">
            <template v-if="modalView === 'templates'">
              <div class="mvg-tpl-head">
                <button type="button" class="mvg-back-btn" @click="backToGallery">
                  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                    <path d="M10 3.5L5.5 8L10 12.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
                  </svg>
                  <span>{{ zh ? '返回' : 'Back' }}</span>
                </button>
                <span class="mvg-tpl-sep" aria-hidden="true">/</span>
                <strong class="mvg-tpl-title">{{ zh ? '选择起步模板' : 'Choose a starter template' }}</strong>
              </div>
              <div class="mvg-head-actions">
                <button
                  type="button"
                  class="mvg-close-btn"
                  :title="zh ? '关闭 (Esc)' : 'Close (Esc)'"
                  aria-label="Close"
                  @click="emit('close')"
                >×</button>
              </div>
            </template>

            <template v-else>
              <div class="mvg-search-box">
                <svg class="mvg-search-ic" width="15" height="15" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                  <circle cx="7.2" cy="7.2" r="4.8" stroke="currentColor" stroke-width="1.5" />
                  <path d="M11 11l3 3" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
                </svg>
                <input
                  ref="searchInput"
                  v-model="query"
                  type="text"
                  class="mvg-search-input"
                  :placeholder="isStudio
                    ? (zh ? '搜索项目、示例或特性（如 Canvas、3D、ECS）…' : 'Search projects, examples, or features (Canvas, 3D, ECS)…')
                    : (zh ? '搜索示例（如 Canvas、3D、ECS、TabBar）…' : 'Search examples (Canvas, 3D, ECS, TabBar)…')"
                />
                <button
                  v-if="query"
                  type="button"
                  class="mvg-clear-btn"
                  aria-label="Clear search"
                  @click="query = ''"
                >×</button>
              </div>

              <div class="mvg-head-actions">
                <button
                  v-if="isStudio"
                  type="button"
                  class="mvg-action-btn accent"
                  :title="zh ? '将当前代码另存为我的项目' : 'Fork current code to My Projects'"
                  @click="emit('fork-current')"
                >
                  {{ zh ? '另存副本' : 'Fork' }}
                </button>
                <button
                  type="button"
                  class="mvg-close-btn"
                  :title="zh ? '关闭 (Esc)' : 'Close (Esc)'"
                  aria-label="Close"
                  @click="emit('close')"
                >×</button>
              </div>
            </template>
          </header>

          <!-- Category Filter Strip (gallery view only) -->
          <div v-if="modalView === 'gallery'" class="mvg-filters" role="tablist">
            <button
              v-for="tab in filterTabs"
              :key="tab.id"
              type="button"
              role="tab"
              class="mvg-filter-pill"
              :class="{ active: activeFilter === tab.id }"
              @click="activeFilter = tab.id"
            >
              <span>{{ zh ? tab.zh : tab.en }}</span>
              <span class="mvg-filter-count">{{ tab.count }}</span>
            </button>
          </div>

          <!-- Modal Body with smooth view switch between Gallery & Template Picker -->
          <div class="mvg-body">
            <Transition name="mv-view" mode="out-in" :duration="140">
              <!-- VIEW A: Starter Template Picker (opened by clicking the '+' New Project card) -->
              <div v-if="modalView === 'templates'" key="templates" class="mvg-view-wrap">
                <section class="mvg-section">
                  <div class="mvg-sec-head">
                    <span class="mvg-sec-dot project"></span>
                    <h3>{{ zh ? '从模板新建本地项目' : 'Start a new local project' }}</h3>
                    <span class="mvg-sec-sub">{{ zh ? '均采用 #[compose] + #[preview] 标准结构' : 'Built with idiomatic #[compose] + #[preview]' }}</span>
                  </div>
                  <div class="mvg-grid mvg-tpl-grid">
                    <button
                      v-for="starter in starters"
                      :key="starter.id"
                      type="button"
                      class="mvg-card mvg-tpl-card"
                      @click="emit('create-starter', starter)"
                    >
                      <div class="mvg-thumb">
                        <img
                          v-if="getThumbUrl(thumbKeyForStarter(starter))"
                          :src="getThumbUrl(thumbKeyForStarter(starter))"
                          :alt="zh ? starter.zh : starter.en"
                          class="mvg-thumb-img"
                        />
                        <div v-else class="mvg-thumb-shimmer"></div>
                      </div>
                      <div class="mvg-card-meta">
                        <div class="mvg-card-title-row">
                          <strong class="mvg-card-title">{{ zh ? starter.zh : starter.en }}</strong>
                        </div>
                        <span class="mvg-card-desc">{{ zh ? starter.descZh : starter.descEn }}</span>
                      </div>
                    </button>

                    <!-- Fork Current Editor Buffer as New Project -->
                    <button
                      type="button"
                      class="mvg-card mvg-tpl-card mvg-fork-card"
                      @click="emit('fork-current')"
                    >
                      <div class="mvg-thumb mvg-fork-thumb">
                        <span class="mvg-fork-icon" aria-hidden="true">
                          <svg width="26" height="26" viewBox="0 0 24 24" fill="none">
                            <circle cx="7" cy="6" r="2.2" stroke="currentColor" stroke-width="1.6" />
                            <circle cx="17" cy="6" r="2.2" stroke="currentColor" stroke-width="1.6" />
                            <circle cx="12" cy="18" r="2.2" stroke="currentColor" stroke-width="1.6" />
                            <path d="M7 8.2v2.3a3 3 0 0 0 3 3h4a3 3 0 0 0 3-3V8.2M12 13.5v2.3" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
                          </svg>
                        </span>
                      </div>
                      <div class="mvg-card-meta">
                        <div class="mvg-card-title-row">
                          <strong class="mvg-card-title">{{ zh ? '复制当前编辑内容' : 'Fork current editor' }}</strong>
                        </div>
                        <span class="mvg-card-desc">
                          {{ zh ? '基于你正在编辑的源码创建一份独立的本地项目副本' : 'Create an independent local project from your current code' }}
                        </span>
                      </div>
                    </button>
                  </div>
                </section>
              </div>

              <!-- VIEW B: Main Gallery (My Projects with '+' Placeholder Card + Official Examples) -->
              <div v-else key="gallery" class="mvg-view-wrap">
                <!-- Section 1: My Local Studio Projects -->
                <section v-if="showMyProjectsSection" class="mvg-section">
                  <div class="mvg-sec-head">
                    <span class="mvg-sec-dot project"></span>
                    <h3>{{ zh ? '我的项目' : 'My Projects' }}</h3>
                    <span class="mvg-sec-sub">{{ zh ? '浏览器本地自动保存' : 'Auto-saved in browser' }}</span>
                  </div>
                  <div class="mvg-grid">
                    <!-- '+' New Project Placeholder Card -->
                    <button
                      type="button"
                      class="mvg-card mvg-new-card"
                      @click="openTemplatePicker"
                    >
                      <div class="mvg-new-inner">
                        <span class="mvg-new-plus" aria-hidden="true">
                          <svg width="22" height="22" viewBox="0 0 24 24" fill="none">
                            <path d="M12 5v14M5 12h14" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" />
                          </svg>
                        </span>
                        <strong class="mvg-new-title">{{ zh ? '新建项目' : 'New Project' }}</strong>
                        <span class="mvg-new-sub">{{ zh ? '选择起步模板或 Fork 当前代码' : 'Pick a template or fork current' }}</span>
                      </div>
                    </button>

                    <div
                      v-for="proj in filteredProjects"
                      :key="proj.id"
                      class="mvg-card project"
                      :class="{ active: activeProjectId === proj.id }"
                      @click="renamingId !== proj.id && emit('select-project', proj)"
                    >
                      <div class="mvg-thumb">
                        <img
                          v-if="getThumbUrl(thumbKeyForProject(proj))"
                          :src="getThumbUrl(thumbKeyForProject(proj))"
                          :alt="proj.name"
                          class="mvg-thumb-img"
                        />
                        <div v-else-if="thumbFailed.has(thumbKeyForProject(proj))" class="mvg-thumb-fallback">
                          <span class="mvg-fb-badge">DRAFT</span>
                          <small>{{ zh ? '存在语法错误或无 #[preview]' : 'Syntax error or no #[preview]' }}</small>
                        </div>
                        <div v-else class="mvg-thumb-shimmer"></div>

                        <div class="mvg-card-tools">
                          <button
                            type="button"
                            class="mvg-tool-btn"
                            :title="zh ? '重命名' : 'Rename'"
                            @click="startRename(proj, $event)"
                          >✎</button>
                          <button
                            type="button"
                            class="mvg-tool-btn"
                            :title="zh ? '复制' : 'Duplicate'"
                            @click.stop="emit('duplicate-project', proj)"
                          >⧉</button>
                          <button
                            type="button"
                            class="mvg-tool-btn danger"
                            :title="zh ? '删除' : 'Delete'"
                            @click.stop="emit('delete-project', proj)"
                          >×</button>
                        </div>
                      </div>

                      <div class="mvg-card-meta">
                        <input
                          v-if="renamingId === proj.id"
                          v-model="renameDraft"
                          type="text"
                          class="mvg-rename-input"
                          @click.stop
                          @keydown.enter.prevent="commitRename(proj)"
                          @keydown.esc.prevent="renamingId = null"
                          @blur="commitRename(proj)"
                        />
                        <template v-else>
                          <div class="mvg-card-title-row">
                            <strong class="mvg-card-title">{{ proj.name }}</strong>
                            <span class="mvg-card-time">{{ formatRelativeTime(proj.updatedAt) }}</span>
                          </div>
                          <span class="mvg-card-desc">{{ zh ? '本地 Studio 项目' : 'Local Studio project' }}</span>
                        </template>
                      </div>
                    </div>
                  </div>
                </section>

                <!-- Section 2: Official Examples -->
                <section v-if="filteredPresets.length" class="mvg-section">
                  <div class="mvg-sec-head">
                    <span class="mvg-sec-dot"></span>
                    <h3>{{ zh ? '官方示例' : 'Examples' }}</h3>
                    <span class="mvg-sec-sub">{{ zh ? '由 mircc + mirvm 实时渲染缩略图' : 'Live thumbnails rendered by mircc + mirvm' }}</span>
                  </div>
                  <div class="mvg-grid">
                    <button
                      v-for="preset in filteredPresets"
                      :key="preset.id"
                      type="button"
                      class="mvg-card"
                      :class="{ active: !faultMode && !activeProjectId && activePresetId === preset.id }"
                      @click="emit('select-preset', preset)"
                    >
                      <div class="mvg-thumb">
                        <img
                          v-if="getThumbUrl(thumbKeyForPreset(preset))"
                          :src="getThumbUrl(thumbKeyForPreset(preset))"
                          :alt="zh ? preset.zh : preset.en"
                          class="mvg-thumb-img"
                        />
                        <div v-else-if="preset.id === 'unsafe'" class="mvg-thumb-fallback unsafe">
                          <span class="mvg-fb-badge warn">SANDBOX DENYLIST</span>
                          <code>unsafe { ... }</code>
                          <small>{{ zh ? '编译期拦截 · 零 panic 隔离' : 'Blocked at compile time' }}</small>
                        </div>
                        <div v-else-if="thumbFailed.has(thumbKeyForPreset(preset))" class="mvg-thumb-fallback">
                          <span class="mvg-fb-badge">PREVIEW</span>
                        </div>
                        <div v-else class="mvg-thumb-shimmer"></div>

                        <span v-if="isStudio && presetDrafts[preset.id]" class="mvg-status-pill draft">
                          {{ zh ? '已修改' : 'Edited' }}
                        </span>
                        <span v-else-if="fileCountOf(preset) > 1" class="mvg-status-pill multi">
                          {{ fileCountOf(preset) }} {{ zh ? '文件' : 'files' }}
                        </span>
                        <span v-else-if="challengeDone.has(preset.id)" class="mvg-status-pill done">✓</span>
                      </div>

                      <div class="mvg-card-meta">
                        <div class="mvg-card-title-row">
                          <strong class="mvg-card-title">{{ zh ? preset.zh : preset.en }}</strong>
                        </div>
                        <span class="mvg-card-desc">{{ zh ? preset.descZh : preset.descEn }}</span>
                      </div>
                    </button>
                  </div>
                </section>

                <div v-if="!showMyProjectsSection && !filteredPresets.length" class="mvg-empty">
                  {{ zh ? '没有匹配的项目或示例。' : 'No matching projects or examples.' }}
                </div>
              </div>
            </Transition>
          </div>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.mvg-backdrop {
  position: fixed;
  inset: 0;
  z-index: 9999;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 24px 16px;
  background: rgba(7, 9, 14, 0.72);
  backdrop-filter: blur(8px);
  --g-bg: #15171d;
  --g-bg-2: #1c1f27;
  --g-card: #181b22;
  --g-border: rgba(255, 255, 255, 0.11);
  --g-border-soft: rgba(255, 255, 255, 0.07);
  --g-ink: #f1f5f9;
  --g-muted: #94a3b8;
  --g-accent: #6f82ff;
  --g-dot: rgba(255, 255, 255, 0.08);
}

.mvg-backdrop.light {
  background: rgba(15, 23, 42, 0.34);
  --g-bg: #ffffff;
  --g-bg-2: #f4f6fa;
  --g-card: #ffffff;
  --g-border: rgba(15, 23, 42, 0.13);
  --g-border-soft: rgba(15, 23, 42, 0.08);
  --g-ink: #0f172a;
  --g-muted: #64748b;
  --g-accent: #3452ff;
  --g-dot: rgba(15, 23, 42, 0.08);
}

.mvg-modal {
  width: min(940px, 94vw);
  max-height: min(760px, 86dvh);
  display: flex;
  flex-direction: column;
  border-radius: 16px;
  border: 1px solid var(--g-border);
  background: var(--g-bg);
  color: var(--g-ink);
  box-shadow: 0 28px 80px rgba(0, 0, 0, 0.56);
  overflow: hidden;
  font-family: var(--font-ui, system-ui, -apple-system, sans-serif);
}

.mvg-head {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 12px 14px;
  border-bottom: 1px solid var(--g-border-soft);
  flex-wrap: wrap;
}

.mvg-search-box {
  flex: 1 1 240px;
  display: flex;
  align-items: center;
  gap: 8px;
  height: 36px;
  padding: 0 11px;
  border-radius: 10px;
  border: 1px solid var(--g-border);
  background: var(--g-bg-2);
}

.mvg-search-box:focus-within {
  border-color: var(--g-accent);
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--g-accent) 22%, transparent);
}

.mvg-search-ic {
  color: var(--g-muted);
  flex: 0 0 auto;
}

.mvg-search-input {
  flex: 1 1 auto;
  min-width: 0;
  border: 0;
  background: transparent;
  color: var(--g-ink);
  font-size: 13px;
  outline: none;
}

.mvg-clear-btn {
  width: 20px;
  height: 20px;
  border: 0;
  border-radius: 50%;
  background: color-mix(in srgb, var(--g-muted) 20%, transparent);
  color: var(--g-muted);
  font-size: 13px;
  cursor: pointer;
}

.mvg-head-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.mvg-action-btn {
  height: 30px;
  padding: 0 10px;
  border-radius: 8px;
  border: 1px solid var(--g-border);
  background: var(--g-bg-2);
  color: var(--g-ink);
  font-size: 12px;
  font-weight: 550;
  cursor: pointer;
  white-space: nowrap;
  transition: border-color 120ms ease, background-color 120ms ease;
}

.mvg-action-btn:hover {
  border-color: var(--g-accent);
}

.mvg-action-btn.accent {
  color: var(--g-accent);
  border-color: color-mix(in srgb, var(--g-accent) 45%, transparent);
  background: color-mix(in srgb, var(--g-accent) 10%, transparent);
}

.mvg-close-btn {
  width: 30px;
  height: 30px;
  border-radius: 8px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--g-muted);
  font-size: 19px;
  line-height: 1;
  cursor: pointer;
}

.mvg-close-btn:hover {
  background: var(--g-bg-2);
  color: var(--g-ink);
}

.mvg-filters {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 9px 14px;
  border-bottom: 1px solid var(--g-border-soft);
  overflow-x: auto;
  scrollbar-width: none;
}

.mvg-filters::-webkit-scrollbar {
  display: none;
}

.mvg-filter-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 27px;
  padding: 0 10px;
  border-radius: 999px;
  border: 1px solid var(--g-border-soft);
  background: transparent;
  color: var(--g-muted);
  font-size: 11.5px;
  font-weight: 550;
  white-space: nowrap;
  cursor: pointer;
  transition: all 120ms ease;
}

.mvg-filter-pill:hover {
  color: var(--g-ink);
  background: var(--g-bg-2);
}

.mvg-filter-pill.active {
  background: color-mix(in srgb, var(--g-accent) 16%, transparent);
  border-color: color-mix(in srgb, var(--g-accent) 45%, transparent);
  color: var(--g-accent);
}

.mvg-filter-count {
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
  font-size: 10px;
  opacity: 0.78;
}

.mvg-body {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  padding: 14px 16px 20px;
  display: flex;
  flex-direction: column;
  gap: 20px;
}

.mvg-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.mvg-sec-head {
  display: flex;
  align-items: center;
  gap: 7px;
}

.mvg-sec-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--g-accent);
}

.mvg-sec-dot.project {
  background: #a855f7;
}

.mvg-sec-head h3 {
  margin: 0;
  font-size: 12.5px;
  font-weight: 650;
  color: var(--g-ink);
}

.mvg-sec-sub {
  font-size: 11px;
  color: var(--g-muted);
}

.mvg-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(215px, 1fr));
  gap: 12px;
}

.mvg-card {
  display: flex;
  flex-direction: column;
  text-align: left;
  padding: 0;
  border-radius: 12px;
  border: 1px solid var(--g-border-soft);
  background: var(--g-card);
  color: var(--g-ink);
  overflow: hidden;
  cursor: pointer;
  transition: transform 140ms ease, border-color 140ms ease, box-shadow 140ms ease;
}

.mvg-card:hover {
  transform: translateY(-2px);
  border-color: color-mix(in srgb, var(--g-accent) 55%, var(--g-border));
  box-shadow: 0 12px 26px rgba(0, 0, 0, 0.22);
}

.mvg-card.active {
  border-color: var(--g-accent);
  box-shadow: 0 0 0 1px var(--g-accent), 0 10px 24px color-mix(in srgb, var(--g-accent) 18%, transparent);
}

.mvg-card.project.active {
  border-color: #a855f7;
  box-shadow: 0 0 0 1px #a855f7;
}

.mvg-thumb {
  position: relative;
  aspect-ratio: 16 / 10;
  width: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 8px;
  background: radial-gradient(circle, var(--g-dot) 1px, transparent 1px) 0 0 / 10px 10px var(--g-bg-2);
  border-bottom: 1px solid var(--g-border-soft);
  overflow: hidden;
}

.mvg-thumb-img {
  max-width: 100%;
  max-height: 100%;
  object-fit: contain;
  border-radius: 6px;
  box-shadow: 0 6px 16px rgba(0, 0, 0, 0.28);
}

.mvg-thumb-shimmer {
  width: 78%;
  height: 76%;
  border-radius: 8px;
  background: linear-gradient(
    90deg,
    color-mix(in srgb, var(--g-muted) 10%, transparent) 25%,
    color-mix(in srgb, var(--g-muted) 20%, transparent) 50%,
    color-mix(in srgb, var(--g-muted) 10%, transparent) 75%
  );
  background-size: 200% 100%;
  animation: mvg-shimmer 1.1s linear infinite;
}

@keyframes mvg-shimmer {
  from { background-position: 200% 0; }
  to { background-position: -200% 0; }
}

.mvg-thumb-fallback {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 5px;
  text-align: center;
  padding: 8px;
  color: var(--g-muted);
  font-size: 11px;
}

.mvg-thumb-fallback.unsafe code {
  padding: 2px 7px;
  border-radius: 5px;
  background: rgba(239, 68, 68, 0.14);
  color: #f87171;
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
  font-size: 11.5px;
}

.mvg-fb-badge {
  padding: 2px 6px;
  border-radius: 4px;
  background: color-mix(in srgb, var(--g-muted) 18%, transparent);
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
  font-size: 9.5px;
  font-weight: 700;
  letter-spacing: 0.04em;
}

.mvg-fb-badge.warn {
  background: rgba(239, 68, 68, 0.2);
  color: #f87171;
}

.mvg-card-tools {
  position: absolute;
  top: 6px;
  right: 6px;
  display: flex;
  gap: 3px;
  padding: 2px;
  border-radius: 7px;
  background: rgba(15, 17, 23, 0.78);
  backdrop-filter: blur(6px);
  opacity: 0;
  transition: opacity 120ms ease;
}

.mvg-card:hover .mvg-card-tools,
.mvg-card:focus-within .mvg-card-tools {
  opacity: 1;
}

.mvg-tool-btn {
  width: 22px;
  height: 22px;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: #e2e8f0;
  font-size: 11px;
  cursor: pointer;
}

.mvg-tool-btn:hover {
  background: rgba(255, 255, 255, 0.14);
}

.mvg-tool-btn.danger:hover {
  background: rgba(239, 68, 68, 0.34);
  color: #fecaca;
}

.mvg-status-pill {
  position: absolute;
  top: 6px;
  right: 6px;
  padding: 2px 6px;
  border-radius: 999px;
  font-size: 10px;
  font-weight: 600;
}

.mvg-status-pill.draft {
  background: color-mix(in srgb, var(--g-accent) 90%, #000);
  color: #fff;
}

.mvg-status-pill.multi {
  background: rgba(15, 23, 42, 0.72);
  border: 1px solid rgba(255, 255, 255, 0.14);
  color: #e2e8f0;
  backdrop-filter: blur(4px);
}

.mvg-status-pill.done {
  background: rgba(34, 197, 94, 0.22);
  color: #4ade80;
}

.mvg-card-meta {
  padding: 9px 11px 10px;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.mvg-card-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.mvg-card-title {
  font-size: 12.5px;
  font-weight: 620;
  color: var(--g-ink);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.mvg-card-time,
.mvg-card-cat {
  flex: 0 0 auto;
  font-size: 10px;
  color: var(--g-muted);
  white-space: nowrap;
}

.mvg-card-desc {
  font-size: 11px;
  line-height: 1.4;
  color: var(--g-muted);
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.mvg-rename-input {
  width: 100%;
  height: 26px;
  padding: 0 7px;
  border-radius: 6px;
  border: 1px solid var(--g-accent);
  background: var(--g-bg-2);
  color: var(--g-ink);
  font-size: 12px;
  outline: none;
}

.mvg-empty {
  padding: 40px 16px;
  text-align: center;
  color: var(--g-muted);
  font-size: 13px;
}

.mvg-view-wrap {
  display: flex;
  flex-direction: column;
  gap: 20px;
}

.mvg-tpl-head {
  flex: 1 1 auto;
  display: flex;
  align-items: center;
  gap: 8px;
  height: 36px;
}

.mvg-back-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 28px;
  padding: 0 9px;
  border-radius: 7px;
  border: 1px solid var(--g-border);
  background: var(--g-bg-2);
  color: var(--g-ink);
  font-size: 12px;
  font-weight: 550;
  cursor: pointer;
  transition: border-color 120ms ease, background-color 120ms ease;
}

.mvg-back-btn:hover {
  border-color: var(--g-accent);
}

.mvg-tpl-sep {
  color: var(--g-muted);
  opacity: 0.5;
}

.mvg-tpl-title {
  font-size: 13.5px;
  font-weight: 620;
  color: var(--g-ink);
}

/* Dashed '+' New Project Placeholder Card */
.mvg-new-card {
  border: 1.5px dashed color-mix(in srgb, var(--g-accent) 42%, var(--g-border));
  background: color-mix(in srgb, var(--g-accent) 4%, var(--g-bg-2));
  justify-content: center;
  align-items: center;
  min-height: 178px;
}

.mvg-new-card:hover {
  border-style: solid;
  border-color: var(--g-accent);
  background: color-mix(in srgb, var(--g-accent) 10%, var(--g-bg-2));
}

.mvg-new-inner {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 7px;
  padding: 18px 14px;
  text-align: center;
}

.mvg-new-plus {
  width: 42px;
  height: 42px;
  border-radius: 12px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  background: color-mix(in srgb, var(--g-accent) 16%, transparent);
  color: var(--g-accent);
  transition: transform 160ms ease, background-color 160ms ease;
}

.mvg-new-card:hover .mvg-new-plus {
  transform: scale(1.07);
  background: color-mix(in srgb, var(--g-accent) 24%, transparent);
}

.mvg-new-title {
  font-size: 13px;
  font-weight: 620;
  color: var(--g-ink);
}

.mvg-new-sub {
  font-size: 11px;
  color: var(--g-muted);
}

.mvg-tpl-grid {
  grid-template-columns: repeat(auto-fill, minmax(250px, 1fr));
}

.mvg-fork-thumb {
  color: var(--g-accent);
}

.mvg-fork-icon {
  width: 52px;
  height: 52px;
  border-radius: 14px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  background: color-mix(in srgb, var(--g-accent) 14%, transparent);
}

/* Modal Open & Close Smooth Transitions */
.mv-gal-enter-active {
  transition: opacity 180ms ease;
}

.mv-gal-leave-active {
  transition: opacity 140ms ease;
}

.mv-gal-enter-active .mvg-modal {
  transition: transform 180ms cubic-bezier(0.22, 1, 0.36, 1), opacity 180ms ease;
}

.mv-gal-leave-active .mvg-modal {
  transition: transform 140ms cubic-bezier(0.4, 0, 1, 1), opacity 140ms ease;
}

.mv-gal-enter-from,
.mv-gal-leave-to {
  opacity: 0;
}

.mv-gal-enter-from .mvg-modal {
  opacity: 0;
  transform: scale(0.96) translateY(8px);
}

.mv-gal-leave-to .mvg-modal {
  opacity: 0;
  transform: scale(0.97) translateY(4px);
}

/* In-Modal View Drill-Down Transition (Gallery <-> Template Picker) */
.mv-view-enter-active,
.mv-view-leave-active {
  transition: opacity 140ms ease, transform 140ms ease;
}

.mv-view-enter-from {
  opacity: 0;
  transform: translateX(10px);
}

.mv-view-leave-to {
  opacity: 0;
  transform: translateX(-10px);
}
</style>
