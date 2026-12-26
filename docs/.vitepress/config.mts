import { defineConfig } from 'vitepress';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { dirname, isAbsolute, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { indexPages } from './lib/page-index.mjs';
import { versionBase } from './lib/versions.mjs';

const docs = fileURLToPath(new URL('..', import.meta.url));
const root = resolve(docs, '..');
const repository = 'https://github.com/W-Mai/mirui';
const version = process.env.MIRUI_DOCS_VERSION || 'dev';
const base = versionBase(version);
const source = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: root, encoding: 'utf8' }).trim();
const crateVersion = readFileSync(resolve(root, 'Cargo.toml'), 'utf8').match(/^version = "([^"]+)"/m)?.[1];
if (!crateVersion || (version !== 'dev' && version !== crateVersion)) {
  throw new Error(`Documentation version ${version} does not match the crate version (${crateVersion}).`);
}
const api = version === 'dev' ? 'https://docs.rs/mirui' : `https://docs.rs/mirui/${version}/mirui/`;
function navigation(zh: boolean) {
  const prefix = zh ? '/zh' : '/en';
  return [
    { text: zh ? '教程' : 'Tutorial', link: `${prefix}/learn/`, activeMatch: '^/(?:en|zh)/learn/(?!recipes)' },
    { text: zh ? '常用写法' : 'Patterns', link: `${prefix}/learn/recipes`, activeMatch: '^/(?:en|zh)/learn/recipes' },
    { text: zh ? '指南' : 'Guides', link: `${prefix}/#guides`, activeMatch: '^/(?:en|zh)/(?!.*learn/)(?:quickstart|state-management|composition|model-collections|events|widgets|widget-events|effects-3d|vector-drawing|navigation|scrolling|theming-i18n|typography|text-editing|clipboard|resources|mirx-media|dynamic-modules|sprite-stack|audio|shared-textures|persistence|porting|surface-sizing|backend-targets|backend-fallback|tui-backend|timing-diagnostics|tuning|testing|test-architecture|logging-features|ci)(?:/|\\b)' },
    { text: 'Playground', link: '/playground/', activeMatch: '^/playground/' },
    { text: 'Gallery', link: 'https://mirui.rs/' },
    { text: 'API', link: api },
  ];
}
const sidebar = [
  {
    text: 'Start',
    items: [
      { text: 'Build a task list', link: '/en/learn/' },
      { text: 'Open a window', link: '/en/learn/window' },
      { text: 'Complete a task', link: '/en/learn/state' },
      { text: 'Add, remove, and filter', link: '/en/learn/collections' },
      { text: 'Reuse components and styles', link: '/en/learn/components' },
      { text: 'Give the interface motion', link: '/en/learn/motion' },
      { text: 'Save and restore the list', link: '/en/learn/storage' },
      { text: 'Run it in the browser', link: '/en/learn/web' },
      { text: 'Common patterns', link: '/en/learn/recipes' },
      { text: 'Quickstart and targets', link: '/en/quickstart' },
    ],
  },
  {
    text: 'Build interfaces',
    items: [
      { text: 'Built-in widgets', link: '/en/widgets' },
      { text: 'Reactive UI and styles', link: '/en/state-management' },
      { text: 'Composition, roles, and views', link: '/en/composition' },
      { text: 'Model collections', link: '/en/model-collections' },
      { text: 'Events and callbacks', link: '/en/events' },
      { text: 'Building custom widgets', link: '/en/widget-events' },
      { text: 'Effects, blur, and 3D', link: '/en/effects-3d' },
      { text: 'Vector drawing and icons', link: '/en/vector-drawing' },
      { text: 'Navigation and motion', link: '/en/navigation' },
      { text: 'Scrolling', link: '/en/scrolling' },
      { text: 'Theming and i18n', link: '/en/theming-i18n' },
    ],
  },
  {
    text: 'Text and assets',
    items: [
      { text: 'Typography', link: '/en/typography' },
      { text: 'Text editing', link: '/en/text-editing' },
      { text: 'Clipboard', link: '/en/clipboard' },
      { text: 'Resources', link: '/en/resources' },
      { text: 'MIRX media assets', link: '/en/mirx-media' },
      { text: 'Dynamic modules (mirvm & mircc)', link: '/en/dynamic-modules' },
      { text: '2.5D Sprite Stack', link: '/en/sprite-stack' },
      { text: 'Audio and PCM mixing', link: '/en/audio' },
      { text: 'Shared textures', link: '/en/shared-textures' },
      { text: 'Persistence', link: '/en/persistence' },
    ],
  },
  {
    text: 'Backend and development',
    items: [
      { text: 'Porting display & input', link: '/en/porting' },
      { text: 'Surface sizing', link: '/en/surface-sizing' },
      { text: 'Backend targets', link: '/en/backend-targets' },
      { text: 'Backend fallback', link: '/en/backend-fallback' },
      { text: 'Terminal (TUI) backend', link: '/en/tui-backend' },
      { text: 'Timing diagnostics', link: '/en/timing-diagnostics' },
      {
        text: 'Performance tuning',
        link: '/en/tuning/',
        collapsed: true,
        items: [
          { text: 'UI, layout & rendering', link: '/en/tuning/ui-and-rendering' },
          { text: 'Build, memory & bus', link: '/en/tuning/build-and-memory' },
          {
            text: 'ESP32 family',
            link: '/en/tuning/esp32/',
            collapsed: true,
            items: [
              { text: 'ESP32-S3', link: '/en/tuning/esp32/esp32-s3' },
              { text: 'ESP32-C3', link: '/en/tuning/esp32/esp32-c3' },
            ],
          },
          { text: 'ARM Cortex-M family', link: '/en/tuning/cortex-m' },
          { text: 'Embedded Linux & RTOS', link: '/en/tuning/linux-rtos' },
        ],
      },
      { text: 'Headless testing & simulation', link: '/en/testing' },
      { text: 'Automated test architecture', link: '/en/test-architecture' },
      { text: 'Logging & feature flags', link: '/en/logging-features' },
      { text: 'CI checks', link: '/en/ci' },
    ],
  },
];

export default defineConfig({
  base,
  title: 'Mirui',
  appearance: { storageKey: 'mirui-theme' },
  description: 'Build responsive Rust interfaces for small screens, desktop, and the web.',
  srcExclude: ['**/node_modules/**', 'examples/**', 'public/**'],
  outDir: process.env.MIRUI_DOCS_OUT_DIR || '.vitepress/dist',
  // VitePress prefetch reads HTML anchor properties on SVG links.
  router: { prefetchLinks: false },
  vite: {
    server: { fs: { allow: [docs, resolve(root, 'gallery/web')] } },
  },
  head: [
    ['link', { rel: 'icon', href: `${base}play/favicon.svg`, type: 'image/svg+xml' }],
    ['script', {}, '(()=>{try{const s=localStorage.getItem("mirui-theme");const p=window.matchMedia("(prefers-color-scheme: dark)").matches;const d=s==="dark"?true:s==="light"?false:p;document.documentElement.classList.toggle("dark",d);if(s==="dark"||s==="light"){localStorage.setItem("vitepress-theme-appearance",s)}}catch{}const syncMiruiTheme=()=>{document.documentElement.dataset.theme=document.documentElement.classList.contains("dark")?"dark":"light"};syncMiruiTheme();new MutationObserver(syncMiruiTheme).observe(document.documentElement,{attributes:true,attributeFilter:["class"]})})();'],
  ],
  locales: {
    root: {
      label: 'English',
      lang: 'en',
      link: '/en/',
    },
    en: {
      label: 'English',
      lang: 'en',
      link: '/en/',
      themeConfig: {
        nav: navigation(false),
        sidebar,
      },
    },
    zh: {
      label: '简体中文',
      lang: 'zh-CN',
      link: '/zh/',
      themeConfig: {
        nav: navigation(true),
        sidebar: [
          {
            text: '开始上手',
            items: [
              { text: '写一个任务清单', link: '/zh/learn/' },
              { text: '打开窗口', link: '/zh/learn/window' },
              { text: '勾选任务', link: '/zh/learn/state' },
              { text: '增删与筛选列表', link: '/zh/learn/collections' },
              { text: '复用组件与样式', link: '/zh/learn/components' },
              { text: '加上过渡动画', link: '/zh/learn/motion' },
              { text: '保存与恢复列表', link: '/zh/learn/storage' },
              { text: '在浏览器中运行', link: '/zh/learn/web' },
              { text: '常用界面写法', link: '/zh/learn/recipes' },
              { text: '环境搭建与多端工程', link: '/zh/quickstart' },
            ],
          },
          {
            text: '构建界面',
            items: [
              { text: '内置控件总览', link: '/zh/widgets' },
              { text: '响应式状态与样式', link: '/zh/state-management' },
              { text: '组合、角色与自定义视图', link: '/zh/composition' },
              { text: '有界列表与键值复用', link: '/zh/model-collections' },
              { text: '手势识别与事件回调', link: '/zh/events' },
              { text: '自定义控件与绘制', link: '/zh/widget-events' },
              { text: '视觉特效与 3D 变换', link: '/zh/effects-3d' },
              { text: '矢量绘制与图标', link: '/zh/vector-drawing' },
              { text: '页面导航与物理动效', link: '/zh/navigation' },
              { text: '滚动容器与惯性控制', link: '/zh/scrolling' },
              { text: '主题色板与国际化', link: '/zh/theming-i18n' },
            ],
          },
          {
            text: '排版、资产与存储',
            items: [
              { text: '字体栈与曲线排字', link: '/zh/typography' },
              { text: '文本编辑与输入法', link: '/zh/text-editing' },
              { text: '跨平台剪贴板', link: '/zh/clipboard' },
              { text: '静态与托管资源池', link: '/zh/resources' },
              { text: 'MIRX 媒体资产与编解码', link: '/zh/mirx-media' },
              { text: '动态模块（mirvm 与 mircc）', link: '/zh/dynamic-modules' },
              { text: '2.5D 堆叠精灵扩展', link: '/zh/sprite-stack' },
              { text: '音频系统与整数 PCM', link: '/zh/audio' },
              { text: '跨线程纹理移交', link: '/zh/shared-textures' },
              { text: '状态快照与自动落盘', link: '/zh/persistence' },
            ],
          },
          {
            text: '渲染后端与帧诊断',
            items: [
              { text: '屏幕、输入与硬件加速移植', link: '/zh/porting' },
              { text: '逻辑视口与缩放比', link: '/zh/surface-sizing' },
              { text: '各平台后端实现', link: '/zh/backend-targets' },
              { text: '混合后端与软件回退', link: '/zh/backend-fallback' },
              { text: '终端（TUI）后端', link: '/zh/tui-backend' },
              { text: '帧耗时剖析与追踪', link: '/zh/timing-diagnostics' },
              {
                text: '性能调优',
                link: '/zh/tuning/',
                collapsed: true,
                items: [
                  { text: 'UI、布局与渲染优化', link: '/zh/tuning/ui-and-rendering' },
                  { text: '编译、内存与总线优化', link: '/zh/tuning/build-and-memory' },
                  {
                    text: 'ESP32 系列',
                    link: '/zh/tuning/esp32/',
                    collapsed: true,
                    items: [
                      { text: 'ESP32-S3', link: '/zh/tuning/esp32/esp32-s3' },
                      { text: 'ESP32-C3', link: '/zh/tuning/esp32/esp32-c3' },
                    ],
                  },
                  { text: 'ARM Cortex-M 系列', link: '/zh/tuning/cortex-m' },
                  { text: '嵌入式 Linux 与 RTOS', link: '/zh/tuning/linux-rtos' },
                ],
              },
              { text: '无头测试与输入仿真', link: '/zh/testing' },
              { text: '自动化测试架构与规范', link: '/zh/test-architecture' },
              { text: '日志系统与 Feature 裁剪', link: '/zh/logging-features' },
              { text: '编译期契约与门禁', link: '/zh/ci' },
            ],
          },
        ],
        outline: { level: [2, 3], label: '本节内容' },
        docFooter: { prev: '上一节', next: '下一节' },
        editLink: { pattern: `${repository}/blob/${source}/docs/:path`, text: '查看本页源码' },
        skipToContentLabel: '跳到正文',
        returnToTopLabel: '返回顶部',
        sidebarMenuLabel: '文档目录',
      },
    },
  },
  themeConfig: {
    siteTitle: false,
    i18nRouting: false,
    outline: { level: [2, 3], label: 'On this page' },
    nav: navigation(false),
    socialLinks: [{ icon: 'github', link: repository }],
    sidebar,
    search: {
      provider: 'local',
      options: {
        miniSearch: {
          options: {
            tokenize(text: string) {
              const tokens: string[] = [];
              const cjk = /[\u3400-\u9fff\uf900-\ufaff]/;
              if (typeof Intl !== 'undefined' && Intl.Segmenter) {
                for (const { segment, isWordLike } of new Intl.Segmenter('zh', { granularity: 'word' }).segment(text)) {
                  if (!isWordLike) continue;
                  tokens.push(segment);
                  if (cjk.test(segment) && segment.length > 1) {
                    for (const ch of segment) if (cjk.test(ch)) tokens.push(ch);
                  }
                }
                return tokens;
              }
              return text.toLowerCase().match(/[a-z0-9_]+|[\u3400-\u9fff\uf900-\ufaff]/g) ?? [];
            },
          },
          searchOptions: {
            combineWith: 'AND',
            fuzzy: 0.2,
            prefix: true,
          },
        },
        locales: {
          zh: {
            translations: {
              button: { buttonText: '搜索文档', buttonAriaLabel: '搜索文档' },
              modal: {
                noResultsText: '没有找到相关章节',
                displayDetails: '显示匹配段落', resetButtonTitle: '清空搜索', backButtonTitle: '返回',
                footer: { selectText: '打开', navigateText: '选择', closeText: '关闭', selectKeyAriaLabel: '回车', navigateUpKeyAriaLabel: '上方向键', navigateDownKeyAriaLabel: '下方向键', closeKeyAriaLabel: '退出键' },
              },
            },
          },
        },
      },
    },
    editLink: {
      pattern: `${repository}/blob/${source}/docs/:path`,
      text: 'View source',
    },
    version,
    source,
    api,
  },
  markdown: {
    config(md) {
      md.core.ruler.after('block', 'rustdoc_fences', state => {
        for (const token of state.tokens) {
          if (token.type === 'fence') token.info = token.info.replace(/^rust(?:,[\w-]+)+/, 'rust');
        }
      });
      const renderLink = md.renderer.rules.link_open ||
        ((tokens, index, options, _env, self) => self.renderToken(tokens, index, options));
      md.renderer.rules.link_open = (tokens, index, options, env, self) => {
        const token = tokens[index];
        const href = token.attrGet('href');
        if (href?.startsWith('../') && env.path) {
          const [path, hash] = href.split('#', 2);
          const decoded = decodeURI(path);
          let target = resolve(dirname(env.path), decoded);
          if (!existsSync(target)) {
            target = resolve(docs, decoded);
          }
          const entry = relative(root, target);
          const withinRepo = entry && !entry.startsWith('..') && !isAbsolute(entry);
          const outsideDocs = !entry.startsWith('docs/');
          if (withinRepo && outsideDocs && existsSync(target)) {
            const type = statSync(target).isDirectory() ? 'tree' : 'blob';
            token.attrSet('href', `${repository}/${type}/${source}/${entry}${hash ? '#' + hash : ''}`);
          }
        }
        return renderLink(tokens, index, options, env, self);
      };
    },
  },
  sitemap: {
    hostname: 'https://mirui.rs',
    transformItems(items) {
      const prefix = base.replace(/^\/+/, '');
      return items
        .filter(item => item.url !== '' && item.url !== 'index.html')
        .map(item => ({
          ...item,
          url: prefix + item.url.replace(/^\/+/, ''),
          links: item.links
            ?.filter(link => link.url !== '' && link.url !== 'index.html')
            .map(link => ({ ...link, url: prefix + link.url.replace(/^\/+/, '') })),
        }));
    },
  },
  transformHead({ pageData }) {
    const path = pageData.relativePath.replace(/(^|\/)index\.md$/, '$1').replace(/\.md$/, '.html');
    if (pageData.relativePath === 'index.md') {
      return [
        ['meta', { name: 'robots', content: 'noindex' }],
        ['meta', { 'http-equiv': 'refresh', content: `0; url=${base}en/` }],
        ['link', { rel: 'canonical', href: `https://mirui.rs${base}en/` }],
        ['script', {}, `(()=>{const b=${JSON.stringify(base)};let l='';try{l=localStorage.getItem('mirui-language')||''}catch{}const z=l==='zh'||(l!=='en'&&typeof navigator!=='undefined'&&/^zh\\b/i.test(navigator.language||''));location.replace((z?b+'zh/':b+'en/')+location.search+location.hash)})();`],
      ];
    }
    if (version === 'dev') return [['meta', { name: 'robots', content: 'noindex' }]];
    return [['link', { rel: 'canonical', href: `https://mirui.rs${base}${path}` }]];
  },
  async buildEnd(config) {
    await indexPages(config.outDir, { version, crateVersion, source });
  },
});
