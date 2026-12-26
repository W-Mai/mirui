<script setup>
import { computed } from 'vue';
import { useData, withBase } from 'vitepress';
import FrameCutaway from './FrameCutaway.vue';
import MirvmPlayground from './MirvmPlayground.vue';
import ReadingNotice from './ReadingNotice.vue';

const { lang, theme } = useData();
const zh = computed(() => lang.value === 'zh-CN');
const localePrefix = computed(() => (zh.value ? '/zh' : '/en'));
const course = computed(() => withBase(`${localePrefix.value}/learn/window.html`));
const patterns = computed(() => withBase(`${localePrefix.value}/learn/recipes.html`));
const playgroundHref = computed(() => withBase('/playground/'));
const guideHref = path => withBase(path === '/llms.txt' ? path : `${localePrefix.value}${path}`);

const featured = [
  {
    step: 'I',
    en: 'State & style sheets',
    zh: '状态与样式表',
    descEn: 'Register a Model, read fields inside ${...}, and switch classes without wiring observers by hand.',
    descZh: '把数据放进 Model，在 ${...} 里直读字段；哪一行变了，只有订阅它的节点重算。',
    tag: 'Model · style!',
    href: '/state-management.html',
  },
  {
    step: 'II',
    en: 'Motion & page stacks',
    zh: '运动与页面流转',
    descEn: 'Critical-damped springs and tweens that retarget mid-flight when a user taps again.',
    descZh: '半途打断也能顺滑折返的临界阻尼弹簧与补间，选中框与数值各自走完余程。',
    tag: 'Spring · FollowBounds',
    href: '/navigation.html',
  },
  {
    step: 'III',
    en: 'Shaped text & curves',
    zh: '字形、混排与曲线',
    descEn: 'Bidirectional paragraphs, CJK fallback stacks, text along Bézier paths, and caret geometry.',
    descZh: '双向段落整形、拉丁与中文后备字体栈、沿贝塞尔曲线排字，以及精确到像素以下的光标选区。',
    tag: 'FontToken · Path',
    href: '/typography.html',
  },
  {
    step: 'IV',
    en: 'Backends & bare metal',
    zh: '从 MCU 到浏览器',
    descEn: 'Port SPI panels, touch/rotary drivers, double-buffered scanout, DMA2D/PXP blitters, and VG-Lite vector GPUs.',
    descZh: '通过 Surface 与 compose_backend! 对接 SPI 屏幕、触控/表冠驱动、双缓冲显存、DMA2D/PXP 位块搬运与 VG-Lite 矢量 GPU。',
    tag: 'no_std · Surface',
    href: '/porting.html',
  },
];

const catalog = computed(() => [
  {
    idx: '01',
    titleEn: 'Interface & interaction',
    titleZh: '界面与交互',
    items: [
      { en: 'Common patterns', zh: '常用界面写法', href: '/learn/recipes.html', code: 'ui!' },
      { en: 'Quickstart and targets', zh: '环境搭建与多端工程', href: '/quickstart.html', code: 'cargo' },
      { en: 'Built-in widgets', zh: '内置控件总览', href: '/widgets.html', code: 'Button' },
      { en: 'Reactive UI and styles', zh: '响应式状态与样式', href: '/state-management.html', code: 'Model' },
      { en: 'Composition, roles & views', zh: '组合、角色与自定义视图', href: '/composition.html', code: '#[compose]' },
      { en: 'Model collections', zh: '有界列表与键值复用', href: '/model-collections.html', code: 'ModelList' },
      { en: 'Events and callbacks', zh: '手势识别与事件回调', href: '/events.html', code: '#[event]' },
      { en: 'Navigation and motion', zh: '页面导航与物理动效', href: '/navigation.html', code: '#[animate]' },
      { en: 'Scrolling', zh: '滚动容器与惯性控制', href: '/scrolling.html', code: 'ScrollOffset' },
      { en: 'Theming and i18n', zh: '主题色板与国际化', href: '/theming-i18n.html', code: 'ColorToken' },
    ],
  },
  {
    idx: '02',
    titleEn: 'Views, type & assets',
    titleZh: '控件、排版与资产',
    items: [
      { en: 'Building custom widgets', zh: '自定义控件与绘制', href: '/widget-events.html', code: '#[view]' },
      { en: 'Effects, blur, and 3D', zh: '视觉特效与 3D 变换', href: '/effects-3d.html', code: 'Transform3D' },
      { en: 'Vector drawing and icons', zh: '矢量绘制与图标', href: '/vector-drawing.html', code: 'path!' },
      { en: 'Typography', zh: '字体栈与曲线排字', href: '/typography.html', code: 'FontToken' },
      { en: 'Text editing', zh: '文本编辑与输入法', href: '/text-editing.html', code: 'TextEditing' },
      { en: 'Clipboard', zh: '跨平台剪贴板', href: '/clipboard.html', code: 'Clipboard' },
      { en: 'Resources', zh: '静态与托管资源池', href: '/resources.html', code: 'Handle<T>' },
      { en: 'MIRX media assets', zh: 'MIRX 媒体资产与编解码', href: '/mirx-media.html', code: 'mirx' },
      { en: 'Dynamic modules (mirvm & mircc)', zh: '动态模块（mirvm 与 mircc）', href: '/dynamic-modules.html', code: 'mirvm' },
      { en: '2.5D Sprite Stack', zh: '2.5D 堆叠精灵扩展', href: '/sprite-stack.html', code: 'SolidStack' },
      { en: 'Audio and PCM mixing', zh: '音频系统与整数 PCM', href: '/audio.html', code: 'AudioPlugin' },
      { en: 'Shared textures', zh: '跨线程纹理移交', href: '/shared-textures.html', code: 'sync' },
      { en: 'Persistence', zh: '状态快照与自动落盘', href: '/persistence.html', code: '#[persist]' },
    ],
  },
  {
    idx: '03',
    titleEn: 'Backends & runtime',
    titleZh: '渲染后端与帧诊断',
    items: [
      { en: 'Porting display & input', zh: '屏幕、输入与硬件加速移植', href: '/porting.html', code: 'Surface' },
      { en: 'Surface sizing', zh: '逻辑视口与缩放比', href: '/surface-sizing.html', code: 'size_control' },
      { en: 'Backend targets', zh: '各平台后端实现', href: '/backend-targets.html', code: 'Renderer' },
      { en: 'Backend fallback', zh: '混合后端与软件回退', href: '/backend-fallback.html', code: 'compose_backend!' },
      { en: 'Terminal (TUI) backend', zh: '终端 (TUI) 后端', href: '/tui-backend.html', code: 'crossterm' },
      { en: 'Timing diagnostics', zh: '帧耗时剖析与追踪', href: '/timing-diagnostics.html', code: 'perf' },
      { en: 'Performance tuning', zh: '性能调优', href: '/tuning/', code: 'IRAM · Cache' },
      { en: 'Headless testing & simulation', zh: '无头测试与输入仿真', href: '/testing.html', code: 'SimTimeline' },
      { en: 'Automated test architecture', zh: '自动化测试架构与规范', href: '/test-architecture.html', code: 'tests/unit' },
      { en: 'Logging & feature flags', zh: '日志系统与 Feature 裁剪', href: '/logging-features.html', code: 'log-max-level' },
      { en: 'CI checks', zh: '编译期契约与门禁', href: '/ci.html', code: 'xtask' },
      { en: 'LLM & agent index', zh: 'AI 上下文索引', href: '/llms.txt', code: 'llms.txt' },
    ],
  },
]);
</script>

<template>
  <main class="manual-home">
    <ReadingNotice />
    <section class="manual-hero">
      <div class="manual-intro">
        <p class="manual-tagline">
          <span class="manual-version">{{ theme.version === 'dev' ? 'dev' : `v${theme.version}` }}</span>
          <i aria-hidden="true">/</i>
          <span>{{ zh ? '面向 MCU、桌面与 WebAssembly 的声明式 Rust UI 库 · no_std + alloc' : 'Declarative Rust UI for MCUs, desktop, and WebAssembly · no_std + alloc' }}</span>
        </p>
        <h1>
          {{ zh ? '一帧之内做了什么' : 'What happens in a frame' }}<span class="dot-see">.</span>
        </h1>
        <p class="manual-lead">
          {{ zh
            ? '点击触发事件，Model 更新字段，布局重算受影响节点的矩形，渲染器只把变化的物理脏区刷给屏幕。你可以跟着 7 章教程从空窗口写完一个带持久化的任务清单，或者直接按模块查阅接口与契约。'
            : 'An event fires, a Model updates its fields, layout recalculates the affected rectangles, and the renderer flushes only the damaged physical regions. Follow the 7-part tutorial from an empty window, or jump to a specific subsystem.' }}
        </p>
        <div class="manual-actions">
          <a class="site-cta primary" :href="course">
            <span>{{ zh ? '开始教程' : 'Start tutorial' }}</span>
            <span aria-hidden="true">→</span>
          </a>
          <a class="site-cta" :href="playgroundHref">{{ zh ? '在线 Playground' : 'Open Playground' }}</a>
          <a class="site-cta subtle" :href="patterns">{{ zh ? '常用写法' : 'Common patterns' }}</a>
          <a class="site-cta subtle" :href="guideHref('/quickstart.html')">{{ zh ? '环境与开发板' : 'Setup & boards' }}</a>
        </div>
      </div>
      <FrameCutaway />
    </section>

    <section class="manual-playground" :aria-label="zh ? '在线试写' : 'Playground'">
      <header class="manual-section-head">
        <div>
          <span class="manual-eyebrow">PLAYGROUND</span>
          <h2 id="playground">{{ zh ? '在线试写' : 'Try it live' }}</h2>
        </div>
        <p class="manual-section-note">
          <a :href="playgroundHref"><code>Playground ↗</code></a>
        </p>
      </header>
      <MirvmPlayground mode="compact" initial-preset="counter" />
    </section>

    <section class="manual-guides" :aria-label="zh ? '专题指南' : 'Reference guides'">
      <header class="manual-section-head">
        <div>
          <span class="manual-eyebrow">MANUAL</span>
          <h2 id="guides">{{ zh ? '专题指南' : 'Reference guides' }}</h2>
        </div>
        <p class="manual-section-note">
          <a :href="withBase('/llms.txt')" target="_blank" rel="noopener"><code>llms.txt ↗</code></a>
        </p>
      </header>

      <div class="manual-featured-grid">
        <a v-for="guide in featured" :key="guide.href" class="manual-featured-card" :href="guideHref(guide.href)">
          <div class="manual-card-top">
            <span class="manual-card-step">{{ guide.step }}</span>
            <code>{{ guide.tag }}</code>
          </div>
          <strong>{{ zh ? guide.zh : guide.en }}</strong>
          <p>{{ zh ? guide.descZh : guide.descEn }}</p>
        </a>
      </div>

      <div class="manual-catalog">
        <div v-for="group in catalog" :key="group.idx" class="manual-catalog-col">
          <h3><span>{{ group.idx }}</span> {{ zh ? group.titleZh : group.titleEn }}</h3>
          <ul>
            <li v-for="item in group.items" :key="item.href">
              <a :href="guideHref(item.href)">
                <span>{{ zh ? item.zh : item.en }}</span>
                <code>{{ item.code }}</code>
              </a>
            </li>
          </ul>
        </div>
      </div>
    </section>
  </main>
</template>
