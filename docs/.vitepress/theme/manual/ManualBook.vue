<script setup>
import { computed, ref } from 'vue';
import { useData, withBase } from 'vitepress';
import { twoDigits } from '../../lib/handbook.mjs';
import ArrowIcon from './ArrowIcon.vue';
import Handheld from './Handheld.vue';
import { usePageTurn } from './use-page-turn';
import './book.css';

const props = defineProps({ chapters: Array, zh: Boolean });
const { theme } = useData();
const closed = ref(false);
const plates = import.meta.glob('./art/plate-*.svg', { eager: true, query: '?url', import: 'default' });
const tabs = computed(() => [
  {
    number: 0,
    title: props.zh ? '目录' : 'Contents',
    tab: props.zh ? '目录' : 'Index',
    label: 'CONTENTS',
  },
  ...props.chapters,
]);
const { pair, overlay, bookmarks, left, right, selected, turn, keydown, pointerDown, guardClick } =
  usePageTurn(tabs.value);
const manual = computed(() => (props.zh ? '开发手册' : 'Developer’s manual'));
const bindLabel = computed(() =>
  props.zh ? (closed.value ? '拆开图层' : '合上图层') : closed.value ? 'Explode layers' : 'Join layers',
);
</script>

<template>
  <section id="handbook" class="manual-book desk" :aria-label="manual" :class="{ english: !zh }">
    <span id="backends" class="anchor"></span>
    <span v-for="tab in tabs" :id="'chapter-' + tab.number" :key="tab.number" class="anchor"></span>
    <div class="volume" @keydown="keydown" @click.capture="guardClick">
      <div class="paperblock" :data-page="selected" :class="{ turningNow: left !== right }">
        <div class="leaves"></div>
        <div ref="pair" class="pair" @pointerdown="pointerDown" @dragstart.prevent>
          <section class="cover" :hidden="left !== 0">
            <header class="running"><span>mirui &nbsp;/&nbsp; RUST UI</span><b></b></header>
            <div class="coverstamp">
              <h1 :aria-label="'mirui ' + manual">
                <svg viewBox="298 144 879 296" aria-hidden="true"><use href="#manual-signature" /></svg>
                <span>{{ zh ? '开发手册' : 'Manual' }}</span>
              </h1>
              <div class="captionline">
                <span>DEVELOPER’S MANUAL</span><span>{{ zh ? '简体中文' : 'ENGLISH' }}</span>
              </div>
            </div>
            <Handheld
              :active="left === 0 && right === 0"
              :aria-label="bindLabel"
              :aria-pressed="closed"
              @click="closed = !closed"
            />
            <div class="imprint">
              <button class="bind" @click="closed = !closed">
                <span class="miniIcon" aria-hidden="true">{{ closed ? '+' : '−' }}</span
                >{{ bindLabel }}
              </button>
              <a href="https://mirui.rs/">{{ zh ? '去主站试玩' : 'Explore Gallery' }} <ArrowIcon /></a>
            </div>
          </section>

          <section
            v-for="chapter in chapters"
            :key="chapter.number"
            class="verso"
            :data-ink="chapter.number"
            :hidden="left !== chapter.number"
          >
            <header class="running">
              <span class="series">mirui &nbsp;/&nbsp; {{ manual }}</span
              ><b></b>
            </header>
            <div class="plateText">
              <h2>{{ chapter.feature.title }}</h2>
              <p>{{ chapter.feature.description }}</p>
            </div>
            <a
              class="printPlate"
              :href="withBase(chapter.feature.href)"
              :aria-label="chapter.feature.action"
            >
              <i v-for="n in 4" :key="n"></i>
              <img :src="plates[`./art/plate-${chapter.number}.svg`]" alt="" />
              <span class="figureMark"
                >FIG. {{ twoDigits(chapter.number) }} &nbsp;
                {{ chapter.feature.caption.toUpperCase() }}</span
              >
            </a>
            <footer class="backFoot">
              <button @click="turn(chapter.number - 1, $event)">
                <ArrowIcon />{{
                  chapter.number === 1 ? (zh ? '回到封面' : 'Cover') : zh ? '上一章' : 'Previous'
                }}
              </button>
              <a :href="withBase(chapter.feature.href)">{{ chapter.feature.action }} <ArrowIcon /></a>
            </footer>
          </section>

          <section
            v-for="tab in tabs"
            :key="tab.number"
            class="folio"
            :hidden="right !== tab.number"
            :aria-label="tab.title"
          >
            <header class="running">
              <button v-if="tab.number" class="headlink" @click="turn(0, $event)">
                ← {{ tabs[0].title }}
              </button>
              <span v-else class="headlink">{{ zh ? '中文文档' : 'ENGLISH' }}</span>
              <span>/ {{ tab.label }}</span>
              <span class="smallBrand">{{
                theme.version === 'dev' ? 'DEV' : 'v' + theme.version
              }}</span>
            </header>
            <div class="leafContent">
              <div class="leafHeading">
                <h2>{{ tab.title }}</h2>
                <strong v-if="tab.number">{{ twoDigits(tab.number) }}</strong>
                <span v-else class="mascot" title="Ferris">
                  <img src="./art/ferris.svg" alt="Ferris" /><img src="./art/ferris-happy.svg" alt="" />
                </span>
              </div>
              <div
                v-if="tab.number"
                class="entries subentries"
                :style="{ '--amount': Math.max(7, tab.pages.length) }"
              >
                <a
                  v-for="(page, index) in tab.pages"
                  :key="page.path"
                  class="entry"
                  :href="withBase(page.href)"
                >
                  <small>{{ twoDigits(index + 1) }}</small
                  ><span>{{ page.title }}</span
                  ><ArrowIcon />
                </a>
              </div>
              <div v-else class="entries">
                <button
                  v-for="chapter in chapters"
                  :key="chapter.number"
                  class="entry"
                  @click="turn(chapter.number, $event)"
                >
                  <small>{{ twoDigits(chapter.number) }}</small
                  ><span>{{ chapter.title }}</span> <em>{{ chapter.summary }}</em
                  ><ArrowIcon />
                </button>
              </div>
            </div>
            <div class="colophon">
              <span>
                <button v-if="tab.number" @click="turn(0, $event)">
                  {{ zh ? '返回目录' : 'Contents' }}
                </button>
                <a v-else :href="withBase(zh ? '/zh/learn/' : '/en/learn/')"
                  >{{ zh ? '开始教程' : 'Start tutorial' }} <ArrowIcon
                /></a>
              </span>
              <button
                class="folioPrev"
                :aria-label="zh ? '上一章' : 'Previous chapter'"
                :disabled="!tab.number"
                @click="turn(tab.number - 1, $event)"
              >
                <ArrowIcon />
              </button>
              <button
                :aria-label="zh ? '下一章' : 'Next chapter'"
                :disabled="tab.number === chapters.length"
                @click="turn(tab.number + 1, $event)"
              >
                <ArrowIcon />
              </button>
            </div>
          </section>
        </div>
        <div ref="overlay" class="foldview" aria-hidden="true" inert></div>
        <div class="binding" aria-hidden="true"></div>
        <span aria-live="polite" class="sheetStatus">{{ tabs[selected].title }}</span>
        <nav ref="bookmarks" class="tabs" :aria-label="zh ? '手册书签' : 'Chapter tabs'">
          <button
            v-for="tab in tabs"
            :key="tab.number"
            :style="{ '--i': tab.number }"
            :class="{ leftTab: tab.number < left, inFlight: tab.number >= left && tab.number < right }"
            :aria-pressed="tab.number === selected"
            :title="tab.title"
            @click="turn(tab.number, $event)"
          >
            {{ tab.tab }}
          </button>
        </nav>
      </div>
    </div>
  </section>
</template>
