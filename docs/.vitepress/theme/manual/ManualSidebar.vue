<script setup>
import { computed, nextTick, onMounted, ref, watch } from 'vue';
import { useData, withBase } from 'vitepress';
import { twoDigits } from '../../lib/handbook.mjs';
import ArrowIcon from './ArrowIcon.vue';

const props = defineProps({
  chapters: Array,
  current: Object,
  position: Number,
  total: Number,
  zh: Boolean,
  drawer: Boolean,
});
const emit = defineEmits(['close']);
const { theme } = useData();
const list = ref();
const open = ref(props.current.chapter);
const storage = 'mirui-sidebar-sections';
const saved = ref({});
const section = computed(() => props.chapters.find((chapter) => chapter.number === open.value));

// Directory links retain their own page as well as a collapsible list
// of descendants. The tutorial starts expanded in reading order.
const entries = computed(() => {
  const pages = section.value?.pages ?? [];
  const directories = pages.filter((page) => page.path.endsWith('/'));
  return pages.flatMap((page) => {
    const parents = directories.filter((dir) => dir !== page && page.path.startsWith(dir.path));
    if (parents.some((dir) => !expanded(dir.path))) return [];
    return [{ ...page, depth: parents.length, directory: directories.includes(page) }];
  });
});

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
  open.value = props.current.chapter;
  for (const page of section.value.pages) {
    if (
      page.path.endsWith('/') &&
      props.current.path !== page.path &&
      props.current.path.startsWith(page.path)
    ) {
      saved.value['/' + page.path] = true;
    }
  }
  await nextTick();
  const active = list.value?.querySelector('[aria-current]');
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
        @click="emit('close')"
      >
        ×
      </button>
      <i v-else></i>
    </div>
    <div class="nav-title">
      <strong>{{ zh ? '开发手册' : 'Manual' }}</strong>
      <span>{{ theme.version === 'dev' ? 'DEV' : 'v' + theme.version }}</span>
    </div>
    <div ref="list" class="chapter-list">
      <div v-for="chapter in chapters" :key="chapter.number" class="chapter-group">
        <button
          class="chapter-toggle"
          :aria-expanded="open === chapter.number"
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
        <div v-if="open === chapter.number" class="chapter-pages">
          <div
            v-for="entry in entries"
            :key="entry.path"
            class="nav-row"
            :style="{ '--depth': entry.depth }"
          >
            <a
              :href="withBase(entry.href)"
              :title="entry.title"
              :aria-current="entry.path === current.path ? 'page' : undefined"
              @click="emit('close')"
            >
              <ArrowIcon v-if="entry.path === current.path" />{{ entry.short }}
            </a>
            <button
              v-if="entry.directory"
              :aria-label="entry.title"
              :aria-expanded="expanded(entry.path)"
              @click="toggle(entry.path)"
            >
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
          </div>
        </div>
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
