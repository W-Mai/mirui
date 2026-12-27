<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useData, withBase } from 'vitepress';
import { sidebarEntries, twoDigits } from '../../lib/handbook.mjs';
import ArrowIcon from './ArrowIcon.vue';
import SidebarPages from './SidebarPages.vue';

const props = defineProps({
  chapters: Array,
  current: Object,
  position: Number,
  total: Number,
  zh: Boolean,
  drawer: Boolean,
});
const emit = defineEmits(['close', 'dismiss']);
const { theme } = useData();
const list = ref();
const open = ref(props.current.chapter);
const storage = 'mirui-sidebar-sections';
const saved = ref({});
const interactive = ref(false);
const sections = computed(() =>
  props.chapters.map((chapter) => ({ ...chapter, entries: sidebarEntries(chapter.pages, props.zh) })),
);

// A fold above the pressed heading can move it up as its own links open.
// Keep just that heading and its new rows in view, without scrolling the article.
let observer;
function stopFollowing() {
  observer?.disconnect();
  observer = undefined;
}

async function followToggle(event) {
  const button = event.target.closest('button[aria-controls]');
  if (!button) return;
  stopFollowing();
  const fold = document.getElementById(button.getAttribute('aria-controls'));
  await nextTick();
  if (!fold?.isConnected || fold.inert) return;

  const container = list.value;
  const reveal = () => {
    const box = container.getBoundingClientRect();
    const headroom = button.getBoundingClientRect().top - box.top;
    const overflow = fold.getBoundingClientRect().bottom - box.bottom;
    const shift = Math.min(headroom, Math.max(0, overflow));
    if (Math.abs(shift) >= 1) container.scrollTop += shift;
  };
  const [slide] = fold.getAnimations();
  if (!slide) return reveal();
  const tracking = new ResizeObserver(reveal);
  observer = tracking;
  tracking.observe(fold);
  await slide.finished.catch(() => {});
  if (observer === tracking) {
    stopFollowing();
    reveal();
  }
}
onBeforeUnmount(stopFollowing);

function expanded(path) {
  return saved.value['/' + path] ?? path === 'learn/';
}

function toggle(path) {
  saved.value['/' + path] = !expanded(path);
  try {
    localStorage.setItem(storage, JSON.stringify(saved.value));
  } catch {}
}

async function showCurrent() {
  // Restore the current link in its final layout before measuring scroll position.
  stopFollowing();
  interactive.value = false;
  open.value = props.current.chapter;
  for (const page of props.chapters.find((chapter) => chapter.number === open.value).pages) {
    if (
      page.path.endsWith('/') &&
      props.current.path !== page.path &&
      props.current.path.startsWith(page.path)
    ) {
      saved.value['/' + page.path] = true;
    }
  }
  await nextTick();
  const active = list.value?.querySelector('[aria-current]:not([inert] *)');
  if (!active) return;
  const box = list.value.getBoundingClientRect();
  const row = active.getBoundingClientRect();
  if (row.top < box.top || row.bottom > box.bottom)
    list.value.scrollTop += row.top - box.top - box.height * 0.4;
}

onMounted(() => {
  try {
    const value = JSON.parse(localStorage.getItem(storage));
    if (value && typeof value === 'object') saved.value = value;
  } catch {}
  showCurrent();
});
watch(() => [props.current, props.drawer], showCurrent);
</script>

<template>
  <nav id="VPSidebarNav" class="chapter-nav" aria-labelledby="sidebar-aria-label">
    <span id="sidebar-aria-label" class="visually-hidden">{{
      zh ? '文档目录' : 'Documentation index'
    }}</span>
    <div class="nav-cover">
      <a :href="withBase(zh ? '/zh/' : '/en/')" @click="emit('close')"
        ><ArrowIcon />{{ zh ? '手册封面' : 'Manual cover' }}</a
      >
      <button
        v-if="drawer"
        class="dismiss"
        :aria-label="zh ? '关闭目录' : 'Close index'"
        @click="emit('dismiss')"
      >
        ×
      </button>
      <i v-else></i>
    </div>
    <div class="nav-title">
      <strong>{{ zh ? '开发手册' : 'Manual' }}</strong>
      <span>{{ theme.version === 'dev' ? 'DEV' : 'v' + theme.version }}</span>
    </div>
    <div
      ref="list"
      class="chapter-list"
      :class="{ interactive }"
      @pointerdown="stopFollowing"
      @wheel.passive="stopFollowing"
      @keydown="stopFollowing"
      @click.capture="interactive = true"
      @click="followToggle"
    >
      <div v-for="chapter in sections" :key="chapter.number" class="chapter-group">
        <button
          class="chapter-toggle"
          :aria-expanded="open === chapter.number"
          :aria-controls="'chapter-' + chapter.number + '-pages'"
          @click="open = open === chapter.number ? 0 : chapter.number"
        >
          <span>{{ twoDigits(chapter.number) }}</span
          >{{ chapter.title }}
          <svg
            viewBox="0 0 16 16"
            width="14"
            height="14"
            fill="none"
            stroke="currentColor"
            aria-hidden="true"
          >
            <path d="m6 4 4 4-4 4" />
          </svg>
        </button>
        <SidebarPages
          :id="'chapter-' + chapter.number + '-pages'"
          :open="open === chapter.number"
          :entries="chapter.entries"
          :current="current.path"
          :expanded="expanded"
          @toggle="toggle"
          @close="emit('close')"
        />
      </div>
    </div>
    <div class="nav-count">
      <svg width="65" height="22" viewBox="298 144 879 296" fill="currentColor" aria-label="mirui">
        <use href="#manual-signature" />
      </svg>
      <span>{{ twoDigits(position) }} &nbsp;/&nbsp; {{ total }}</span>
    </div>
    <div v-if="!drawer" class="binding" aria-hidden="true"></div>
  </nav>
</template>
