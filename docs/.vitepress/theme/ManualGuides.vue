<script setup>
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useData, useRouter } from 'vitepress';
import { handbook } from '../lib/handbook.mjs';
import GuideTopics from './manual/GuideTopics.vue';
import ReadingNotice from './ReadingNotice.vue';
import './manual/paper.css';

const { lang, theme } = useData();
const router = useRouter();
const zh = computed(() => lang.value === 'zh-CN');
const figures = import.meta.glob('./manual/art/figure-*.svg', {
  eager: true,
  import: 'default',
  query: '?raw',
});
// Each drawing defines its own hatch patterns on this sheet.
function figure(number) {
  return figures[`./manual/art/figure-${number}.svg`].replaceAll('manual-', `index-${number}-`);
}

const filter = ref('');
// Keep one history entry per visit, so Back restores both the query and the list.
function restoreFilter() {
  filter.value = new URLSearchParams(location.search).get('q') || '';
}
onMounted(() => {
  restoreFilter();
  // Selecting Guides again can change just the query without remounting the page.
  router.onAfterRouteChange = restoreFilter;
});
onBeforeUnmount(() => {
  if (router.onAfterRouteChange === restoreFilter) router.onAfterRouteChange = undefined;
});
watch(filter, (value) => {
  const url = new URL(location.href);
  if ((url.searchParams.get('q') || '') === value) return;
  if (value) url.searchParams.set('q', value);
  else url.searchParams.delete('q');
  history.replaceState(history.state, '', url);
});

const matches = computed(() => handbook(zh.value, filter.value));
const count = computed(() => matches.value.reduce((total, chapter) => total + chapter.pages.length, 0));
const input = ref();
function clear() {
  filter.value = '';
  input.value.focus();
}
</script>

<template>
  <main class="manual-paper guide-index">
    <ReadingNotice />
    <div class="sheet">
      <header>
        <div>
          <div class="edition">
            MIRUI / INDEX
            <span>{{ theme.version === 'dev' ? 'DEV' : 'v' + theme.version }}</span>
          </div>
          <h1>{{ zh ? '开发指南' : 'Developer guides' }}</h1>
        </div>
        <div class="tools">
          <span class="count" role="status">{{
            zh ? count + ' 篇' : count + (count === 1 ? ' article' : ' articles')
          }}</span>
          <div class="filter">
            <svg
              width="19"
              height="19"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              aria-hidden="true"
            >
              <circle cx="10" cy="10" r="7" />
              <path d="m15 15 6 6" />
            </svg>
            <input
              ref="input"
              v-model="filter"
              type="search"
              aria-controls="guide-list"
              :aria-label="zh ? '筛选指南' : 'Filter guides'"
              :placeholder="zh ? '筛选标题、章节或 API' : 'Filter by title, chapter or API'"
              @keydown.esc="clear"
            />
            <button
              v-if="filter"
              type="button"
              :aria-label="zh ? '清除筛选' : 'Clear filter'"
              @click="clear"
            >
              ×
            </button>
          </div>
        </div>
      </header>
      <GuideTopics :chapters="matches" expanded index v-slot="{ chapter }">
        <span class="drawing" aria-hidden="true" v-html="figure(chapter.number)" />
      </GuideTopics>
      <div v-if="!count" class="empty">
        {{ zh ? '没有匹配的指南。' : 'No guides match your filter.' }}
        <button @click="clear">{{ zh ? '显示全部' : 'Show all' }}</button>
      </div>
    </div>
  </main>
</template>

<style scoped>
.guide-index {
  min-height: calc(100svh - var(--vp-nav-height));
  padding: clamp(18px, 3vw, 42px) 0 56px;
  background: var(--table);
}
.sheet {
  width: min(93%, 1320px);
  margin: 0 auto;
  padding: clamp(22px, 3.3vw, 50px);
  position: relative;
  background: var(--paper);
  border-top: 5px solid var(--manual-blue);
  border-radius: 6px;
  box-shadow:
    0 2px var(--edge),
    0 4px var(--paper),
    0 5px var(--shade),
    0 14px 34px -24px #10235266;
}
header,
.tools,
.filter,
.edition {
  display: flex;
  align-items: center;
}
header {
  align-items: end;
  justify-content: space-between;
  gap: 20px;
  border-bottom: 2px solid var(--ink);
  padding-bottom: 24px;
  margin-bottom: 26px;
}
.edition {
  font: 600 12px var(--mono);
  letter-spacing: 0.08em;
  gap: 15px;
}
.edition span {
  color: var(--manual-red);
  border: 1px solid;
  padding: 1px 4px;
  border-radius: 2px;
}
h1 {
  margin: 14px 0 0;
  font-size: clamp(32px, 3.45vw, 48px);
  line-height: 1.12;
  font-weight: 700;
  letter-spacing: -0.045em;
}
.tools {
  gap: 20px;
}
.count {
  font: 550 13px var(--mono);
  color: var(--mut);
  white-space: nowrap;
}
.filter {
  width: clamp(260px, 25vw, 335px);
  gap: 10px;
  padding-inline: 13px 5px;
  border: 1px solid var(--edge);
  border-radius: 6px;
  background: var(--bg);
  color: var(--mut);
}
.filter:focus-within {
  outline: 2px solid var(--manual-accent);
  outline-offset: 1px;
}
input {
  width: 100%;
  min-width: 0;
  height: 42px;
  color: var(--ink);
  font: 460 14px var(--font);
  outline: none;
}
input::placeholder {
  color: var(--mut);
}
input::-webkit-search-cancel-button {
  display: none;
}
.filter :is(button, svg) {
  flex: none;
}
.filter button {
  height: 34px;
  width: 34px;
  font-size: 22px;
}
.filter button:hover,
.empty button {
  color: var(--manual-accent);
}
.drawing {
  display: block;
  flex: none;
  width: 76px;
  margin-left: auto;
  --stock: var(--manual-red);
  color: var(--ink);
}
.drawing :deep(svg) {
  display: block;
  width: 100%;
}
.sheet :deep(.topic-title) {
  margin: 0 0 4px;
  font-size: 19px;
}
.sheet :deep(.topic a) {
  min-height: 40px;
  border-top: 1px solid var(--edge);
  color: var(--text);
}
.sheet :deep(.topic a:is(:hover, :focus-visible)) {
  color: var(--manual-accent);
}
.sheet :deep(.topic a span) {
  overflow-wrap: anywhere;
}
.sheet :deep(.topic code) {
  max-width: 42%;
}
.empty {
  padding: 64px 0;
  text-align: center;
}
.empty button {
  font-weight: 600;
  margin-left: 10px;
}
@media (max-width: 760px) {
  header {
    position: relative;
    align-items: stretch;
    flex-direction: column;
    padding-bottom: 18px;
    margin-bottom: 14px;
  }
  .count {
    position: absolute;
    top: 0;
    right: 0;
    line-height: 20px;
  }
  .filter {
    width: 100%;
  }
  input {
    font-size: 16px;
  }
  .sheet {
    width: 94%;
    padding: 22px 16px;
  }
  .drawing {
    width: 66px;
  }
}
</style>
