<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useData, withBase } from 'vitepress';
import { handbook, twoDigits } from '../../lib/handbook.mjs';
import { pageMotion } from '../reading-motion';
import { useOutline } from './use-outline';
import ReadingNotice from '../ReadingNotice.vue';
import OutlineDrawer from '../OutlineDrawer.vue';
import ManualSidebar from './ManualSidebar.vue';
import ManualMarks from './ManualMarks.vue';
import ArrowIcon from './ArrowIcon.vue';
import './paper.css';
import './reader.css';
import './prose.css';

const { page, theme, lang, frontmatter } = useData();
const zh = computed(() => lang.value === 'zh-CN');
const chapters = computed(() => handbook(zh.value));
const pages = computed(() => chapters.value.flatMap((chapter) => chapter.pages));
const path = computed(() =>
  page.value.relativePath
    .replace(/^(en|zh)\//, '')
    .replace(/(\/)index\.md$/, '$1')
    .replace(/\.md$/, ''),
);
const position = computed(() => pages.value.findIndex((item) => item.path === path.value));
const current = computed(() => pages.value[position.value]);
const chapter = computed(() => chapters.value[current.value.chapter - 1]);
const edit = computed(() => theme.value.editLink.pattern.replace(':path', page.value.relativePath));
const home = computed(() => withBase(zh.value ? '/zh/' : '/en/'));
const figures = import.meta.glob('./art/figure-*.svg', {
  eager: true,
  import: 'default',
  query: '?raw',
});
const figure = computed(
  () =>
    figures[`./art/figure-${current.value.path === 'tui-backend' ? 'tui' : chapter.value.number}.svg`],
);

const article = ref();
const toolbar = ref();
const { headings, progress, active, reflow } = useOutline(article, toolbar);
const focused = ref(false);
const pinned = ref(true);
const wide = computed(() => frontmatter.value.aside === false);
const size = ref(16);
const fontOpen = ref(false);
const fontButton = ref();
const toast = ref('');
const copied = ref(false);
const drawer = ref('');
const panel = ref();
const closing = ref(false);
let timer;

function save(key, value) {
  try {
    localStorage.setItem(key, String(value));
  } catch {}
}

function setSize(value) {
  reflow(() => {
    size.value = Math.min(21, Math.max(14, value));
  });
  save('mirui-reading-size', size.value);
}

function focus() {
  reflow(() => {
    focused.value = !focused.value;
  });
  save('mirui-reading-focus', Number(focused.value));
}

function togglePin() {
  close();
  reflow(() => {
    pinned.value = !pinned.value;
  });
  save('mirui-outline-pinned', Number(pinned.value));
}

async function show(kind) {
  fontOpen.value = false;
  drawer.value = kind;
  await nextTick();
  panel.value?.showModal();
}

// Dismissing the drawer returns it to its own edge. Links and search close
// immediately so the router never measures the next page with scrolling locked.
async function dismiss() {
  if (closing.value || !panel.value?.open) return;
  closing.value = true;
  await nextTick();
  const slide = panel.value?.getAnimations().find((item) => item.transitionProperty === 'translate');
  if (slide) await slide.finished.catch(() => {});
  if (closing.value) close();
}

function close() {
  closing.value = false;
  panel.value?.close();
  drawer.value = '';
}

async function copyLink() {
  const url = location.href;
  try {
    await navigator.clipboard.writeText(url);
    copied.value = true;
  } catch {
    const input = document.createElement('textarea');
    input.value = url;
    input.style.position = 'fixed';
    document.body.append(input);
    const origin = document.activeElement;
    input.select();
    try {
      copied.value = document.execCommand('copy');
    } catch {
      copied.value = false;
    }
    input.remove();
    origin?.focus({ preventScroll: true });
  }
  toast.value = copied.value
    ? zh.value
      ? '链接已复制'
      : 'Link copied'
    : zh.value
      ? '复制失败'
      : 'Copy failed';
  clearTimeout(timer);
  timer = setTimeout(() => {
    toast.value = '';
    copied.value = false;
  }, 1600);
}

function top() {
  close();
  history.replaceState(history.state, '', location.pathname + location.search);
  window.scrollTo({ top: 0, behavior: pageMotion.value ? 'smooth' : 'instant' });
}

function dismissFont(event) {
  if (!event.target.closest?.('.reader-size')) fontOpen.value = false;
}

function keydown(event) {
  if (fontOpen.value && event.key === 'Escape') {
    fontOpen.value = false;
    fontButton.value?.focus({ preventScroll: true });
  }
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') close();
}

onMounted(() => {
  try {
    focused.value = localStorage.getItem('mirui-reading-focus') === '1';
    pinned.value = localStorage.getItem('mirui-outline-pinned') !== '0';
    const saved = Number(localStorage.getItem('mirui-reading-size'));
    if (Number.isInteger(saved) && saved >= 14 && saved <= 21) size.value = saved;
  } catch {}
  document.addEventListener('pointerdown', dismissFont);
  document.addEventListener('keydown', keydown);
});

watch(path, () => {
  close();
  fontOpen.value = false;
  toast.value = '';
  copied.value = false;
});
onBeforeUnmount(() => {
  clearTimeout(timer);
  document.removeEventListener('pointerdown', dismissFont);
  document.removeEventListener('keydown', keydown);
});
</script>

<template>
  <div
    class="manual-reader manual-paper"
    :class="{ focused, wide, unpinned: !pinned }"
    :style="{ '--size': size + 'px' }"
  >
    <ManualMarks />
    <div class="reader-desk">
      <dialog
        ref="panel"
        class="manual-drawer"
        :class="[drawer, { closing }]"
        :aria-label="
          drawer === 'index' ? (zh ? '文档目录' : 'Manual index') : zh ? '本页目录' : 'On this page'
        "
        @cancel.prevent="dismiss"
        @click.self="dismiss"
      ></dialog>

      <Teleport :to="panel || 'body'" :disabled="drawer !== 'index'">
        <ManualSidebar
          :current="current"
          :chapters="chapters"
          :position="position + 1"
          :total="pages.length"
          :zh="zh"
          :drawer="drawer === 'index'"
          @close="close"
          @dismiss="dismiss"
        />
      </Teleport>

      <div class="reader-sheet">
        <div class="reader-frame" aria-hidden="true"></div>
        <header ref="toolbar" class="reader-bar">
          <button
            class="show-index"
            :aria-label="zh ? '文档目录' : 'Manual index'"
            @click="show('index')"
          >
            <svg
              viewBox="0 0 20 20"
              width="18"
              height="18"
              fill="none"
              stroke="currentColor"
              stroke-width="1.5"
              aria-hidden="true"
            >
              <path d="M3 4h14M3 10h14M3 16h14" />
            </svg>
            <span>{{ zh ? '目录' : 'Index' }}</span>
          </button>
          <a class="reader-path" :href="home + '#chapter-' + chapter.number">
            <span>{{ twoDigits(chapter.number) }}</span
            >{{ chapter.title }}
            <template v-if="zh"
              ><i></i><em>{{ chapter.label }}</em></template
            >
          </a>
          <div class="reader-tools">
            <button
              v-if="!wide && headings.length"
              class="show-outline"
              :aria-label="zh ? '本页目录' : 'On this page'"
              @click="show('outline')"
            >
              <svg
                viewBox="0 0 20 20"
                width="18"
                height="18"
                stroke="currentColor"
                stroke-width="1.5"
                aria-hidden="true"
              >
                <path d="M2 4h2m3 0h11M2 10h2m3 0h11M2 16h2m3 0h11" />
              </svg>
              <span>{{ active + 1 }}/{{ headings.length }}</span>
            </button>
            <div class="reader-size">
              <button
                ref="fontButton"
                :aria-label="zh ? '正文字号' : 'Text size'"
                :aria-expanded="fontOpen"
                @click="fontOpen = !fontOpen"
              >
                Aa
              </button>
              <Transition name="reader-float" :css="pageMotion">
                <div v-show="fontOpen" :inert="!fontOpen" class="size-popup">
                  <button
                    :aria-label="zh ? '缩小' : 'Decrease'"
                    :disabled="size === 14"
                    @click="setSize(size - 1)"
                  >
                    −
                  </button>
                  <button :aria-label="zh ? '重置字号' : 'Reset size'" @click="setSize(16)">
                    {{ size }} px
                  </button>
                  <button
                    :aria-label="zh ? '放大' : 'Increase'"
                    :disabled="size === 21"
                    @click="setSize(size + 1)"
                  >
                    +
                  </button>
                </div>
              </Transition>
            </div>
            <button
              :title="zh ? '复制链接' : 'Copy link'"
              :aria-label="zh ? '复制链接' : 'Copy link'"
              @click="copyLink"
            >
              <svg
                viewBox="0 0 24 24"
                width="18"
                height="18"
                stroke="currentColor"
                stroke-width="1.7"
                fill="none"
                aria-hidden="true"
              >
                <path v-if="copied" class="copy-tick" pathLength="1" d="m4 12 5 5L20 6" />
                <path
                  v-else
                  d="M10 13a5 5 0 0 0 7 .5l4-4a5 5 0 0 0-7-7L11.7 5M14 11a5 5 0 0 0-7-.5l-4 4a5 5 0 0 0 7 7l2.3-2.5"
                />
              </svg>
            </button>
            <button
              :aria-label="zh ? '专注阅读' : 'Focus mode'"
              :title="zh ? '专注阅读' : 'Focus mode'"
              :aria-pressed="focused"
              @click="focus"
            >
              <svg
                viewBox="0 0 20 20"
                width="17"
                height="17"
                fill="none"
                stroke="currentColor"
                stroke-width="1.7"
                aria-hidden="true"
              >
                <path v-if="focused" d="M2 6h4V2m8 0v4h4M2 14h4v4m8 0v-4h4" />
                <path v-else d="M7 3H3v4m10-4h4v4M3 13v4h4m6 0h4v-4" />
              </svg>
            </button>
            <Transition name="reader-float" :css="pageMotion">
              <span v-if="toast && !fontOpen" class="reader-toast" role="status">{{ toast }}</span>
            </Transition>
          </div>
        </header>

        <div class="reading-grid">
          <main ref="article" class="reading-column">
            <ReadingNotice />
            <Content class="vp-doc" :class="{ 'external-link-icon-enabled': theme.externalLinkIcon }" />
            <footer>
              <div class="reader-source">
                <a :href="edit" target="_blank" rel="noopener">{{ theme.editLink.text }} ↗</a>
                <ReadingNotice revision />
              </div>
              <nav class="page-pair" aria-labelledby="doc-footer-aria-label">
                <span id="doc-footer-aria-label" class="visually-hidden">{{
                  zh ? '文章导航' : 'Page navigation'
                }}</span>
                <a v-if="position > 0" :href="withBase(pages[position - 1].href)" rel="prev">
                  <ArrowIcon /><span
                    >{{ zh ? '上一节' : 'Previous' }}<b>{{ pages[position - 1].title }}</b></span
                  >
                </a>
                <a
                  v-if="position < pages.length - 1"
                  :href="withBase(pages[position + 1].href)"
                  rel="next"
                >
                  <span
                    >{{ zh ? '下一节' : 'Next' }}<b>{{ pages[position + 1].title }}</b></span
                  ><ArrowIcon />
                </a>
              </nav>
              <div class="reader-end">
                <a :href="home">{{ zh ? '手册封面' : 'Manual cover' }}</a>
                <button @click="top">↑ {{ zh ? '回到页首' : 'Back to top' }}</button>
              </div>
            </footer>
          </main>
          <aside v-if="!wide" class="reader-aside">
            <div class="chapter-figure" aria-hidden="true" v-html="figure"></div>
            <Teleport :to="panel || 'body'" :disabled="drawer !== 'outline'">
              <OutlineDrawer
                :headings="headings"
                :progress="progress"
                :active="active"
                :zh="zh"
                :pinned="pinned"
                :drawer="drawer === 'outline'"
                @close="close"
                @dismiss="dismiss"
                @pin="togglePin"
                @top="top"
              />
            </Teleport>
          </aside>
        </div>
      </div>
    </div>
  </div>
</template>
