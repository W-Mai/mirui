<script setup>
import { computed, ref } from 'vue';
import { useData, withBase } from 'vitepress';
import { handbook, twoDigits } from '../lib/handbook.mjs';
import { useGallery } from './manual/use-gallery';
import ManualBook from './manual/ManualBook.vue';
import ManualMarks from './manual/ManualMarks.vue';
import ArrowIcon from './manual/ArrowIcon.vue';
import FrameCutaway from './FrameCutaway.vue';
import ReadingNotice from './ReadingNotice.vue';
import './manual/paper.css';

const { lang, theme, isDark } = useData();
const zh = computed(() => lang.value === 'zh-CN');
const chapters = computed(() => handbook(zh.value));
const lessons = computed(() =>
  chapters.value[0].pages.filter(
    (page) => page.path.startsWith('learn/') && page.path !== 'learn/' && page.path !== 'learn/recipes',
  ),
);
const guide = (path) => withBase((zh.value ? '/zh/' : '/en/') + path);
const expanded = ref(false);
const split = ref(48);
const sliding = ref(false);

function compareTo(value) {
  sliding.value = true;
  split.value = value;
}

const gallery = useGallery();
const previews = computed(() => '/demo-previews/' + (isDark.value ? 'dark' : 'light') + '/');
const missingImage = ref(false);
const compare = computed(() => gallery.value && !missingImage.value);
const featured = [
  ['state-management', 'Model · style!', 'State & style sheets', '状态与样式表'],
  ['navigation', 'Spring · FollowBounds', 'Motion & page stacks', '动效与页面流转'],
  ['typography', 'FontToken · Path', 'Shaping & curved text', '字形、混排与曲线'],
  ['porting', 'no_std · Surface', 'Porting to hardware', '屏幕与输入设备移植'],
];
</script>

<template>
  <main class="manual-home manual-paper">
    <ManualMarks />
    <ReadingNotice />
    <ManualBook :key="lang" :chapters="chapters" :zh="zh" />

    <section id="frame" class="frame-section">
      <div class="rail frame-columns">
        <div class="intro">
          <div class="eyebrow">FRAME PIPELINE</div>
          <h2>{{ zh ? '一帧之内做了什么' : 'What happens in a frame' }}</h2>
          <p>
            {{
              zh
                ? '勾选一项任务，跟着信号走过输入、状态、布局和绘制四层。计数会从 1 变成 2，屏幕只重绘发生变化的区域。'
                : 'Check a task and follow the tap through input, state, layout and rendering. The count rises from one to two, and only the changed regions are redrawn.'
            }}
          </p>
          <div class="actions">
            <a class="solid" :href="guide('learn/state.html')"
              >{{ zh ? '写一个勾选框' : 'Build a checkbox' }}<ArrowIcon
            /></a>
            <a class="plain" href="#playground">
              <svg
                width="18"
                height="18"
                viewBox="0 0 20 20"
                fill="none"
                stroke="currentColor"
                stroke-width="1.4"
                aria-hidden="true"
              >
                <path d="m6 5-5 5 5 5m8-10 5 5-5 5M12 2 8 18" />
              </svg>
              {{ zh ? '在线试写' : 'Try it live' }}
            </a>
          </div>
        </div>
        <FrameCutaway />
      </div>
    </section>

    <section class="rail manual-playground" aria-labelledby="playground-title">
      <header class="section-head" id="playground">
        <div>
          <div class="eyebrow">PLAYGROUND</div>
          <h2 id="playground-title">{{ zh ? '在线试写' : 'Try it live' }}</h2>
        </div>
        <a :href="withBase('/playground/')"
          >{{ zh ? '完整版 Playground' : 'Full Playground' }} <ArrowIcon
        /></a>
      </header>
      <MirvmPlayground mode="compact" initial-preset="counter" />
    </section>

    <section class="rail reference" aria-labelledby="guides">
      <header class="section-head">
        <h2 id="guides">{{ zh ? '快速查阅' : 'Quick reference' }}</h2>
        <button :aria-expanded="expanded" aria-controls="guide-list" @click="expanded = !expanded">
          {{ expanded ? (zh ? '收起目录' : 'Show less') : zh ? '全部指南' : 'All guides' }}
          <svg
            width="15"
            height="15"
            viewBox="0 0 16 16"
            stroke="currentColor"
            fill="none"
            aria-hidden="true"
          >
            <path d="m3 6 5 5 5-5" />
          </svg>
        </button>
      </header>
      <div id="guide-list" class="topics">
        <div v-for="chapter in chapters" :key="chapter.number" class="topic">
          <h3>
            <span>{{ twoDigits(chapter.number) }}</span
            >{{ chapter.title }}
          </h3>
          <a v-for="page in chapter.pages.slice(0, 3)" :key="page.path" :href="withBase(page.href)">
            <span>{{ expanded ? page.title : page.short }}</span>
            <code v-if="expanded">{{ page.code }}</code
            ><ArrowIcon v-else />
          </a>
          <div class="nav-fold" :inert="!expanded || undefined">
            <div class="nav-clip">
              <a v-for="page in chapter.pages.slice(3)" :key="page.path" :href="withBase(page.href)">
                <span>{{ page.title }}</span>
                <code>{{ page.code }}</code>
              </a>
            </div>
          </div>
        </div>
      </div>
      <div class="features">
        <a v-for="[path, tag, en, cn] in featured" :key="path" :href="guide(path + '.html')">
          <code>{{ tag }}</code
          ><span>{{ zh ? cn : en }} <ArrowIcon /></span>
        </a>
      </div>
      <a class="context-index" :href="withBase('/llms.txt')" target="_blank" rel="noopener">
        {{ zh ? 'AI 上下文索引' : 'LLM and agent index' }} <code>llms.txt ↗</code>
      </a>
    </section>

    <section id="ops" class="ops-section">
      <div class="rail ops-columns">
        <div class="intro">
          <div class="eyebrow">WORKBENCH</div>
          <h2>{{ zh ? '把工作台搬进终端' : 'A terminal workbench' }}</h2>
          <p v-if="zh">
            服务树、表格和命令面板共用同一棵 <code>ui!</code> 组件树。<template v-if="compare"
              >拖动分隔线，对比桌面像素和终端字符格里的布局。</template
            >
          </p>
          <p v-else>
            The service tree, table and command palette share one <code>ui!</code> tree.<template
              v-if="compare"
            >
              Drag the divider to compare desktop pixels with terminal cells.</template
            >
          </p>
          <div class="actions">
            <a class="solid" :href="guide('tui-backend.html')"
              >{{ zh ? '终端后端指南' : 'Terminal guide' }}<ArrowIcon
            /></a>
            <a class="external" href="https://mirui.rs/?demo=tui_ops"
              >{{ zh ? '运行示例' : 'Run demo' }} <ArrowIcon
            /></a>
          </div>
        </div>
        <div v-if="compare" class="comparison">
          <div class="controls">
            <button @click="compareTo(100)">GUI</button>
            <span>Ops Workbench</span>
            <button @click="compareTo(0)">TUI</button>
          </div>
          <div class="compare" :class="{ sliding }" :style="{ '--split': split + '%' }">
            <img
              :src="previews + 'tui_ops.webp'"
              loading="lazy"
              alt="TUI"
              @error="missingImage = true"
            />
            <img
              :src="previews + 'workbench.webp'"
              loading="lazy"
              alt="GUI"
              @error="missingImage = true"
            />
            <div class="handle" aria-hidden="true"><span>↔</span></div>
            <input
              v-model.number="split"
              @input="sliding = false"
              :aria-label="zh ? '显示图形界面的比例' : 'GUI percentage'"
              type="range"
              min="0"
              max="100"
            />
          </div>
        </div>
        <div v-else class="workbench-plate">
          <img src="./manual/art/plate-5.svg" alt="" />
        </div>
      </div>
    </section>

    <section class="rail lessons" aria-labelledby="tutorial">
      <header class="section-head">
        <h2 id="tutorial">{{ zh ? '写一个任务清单' : 'Build a task list' }}</h2>
        <a :href="guide('learn/')">{{ zh ? '教程总览' : 'Tutorial overview' }} <ArrowIcon /></a>
      </header>
      <div id="lessons">
        <a v-for="(page, index) in lessons" :key="page.path" :href="withBase(page.href)">
          <span>{{ twoDigits(index + 1) }}</span
          >{{ page.title }} <ArrowIcon />
        </a>
      </div>
    </section>
    <footer class="manual-footer">
      <div class="rail">
        <a href="#handbook" :aria-label="zh ? '手册封面' : 'Manual cover'">
          <svg width="67" viewBox="298 144 879 296" fill="currentColor" aria-hidden="true">
            <use href="#manual-signature" />
          </svg>
        </a>
        <span>Rust UI · no_std + alloc</span>
        <a :href="guide('quickstart.html')">{{ zh ? '环境与开发板' : 'Setup & boards' }}</a>
        <a :href="guide('learn/recipes.html')">{{ zh ? '常用写法' : 'Patterns' }}</a>
        <a :href="theme.api">Rust API ↗</a>
      </div>
    </footer>
  </main>
</template>

<style scoped src="./manual/home.css"></style>
