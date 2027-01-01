// One reading order for the index, chapter tabs, sidebar and page links.
// Directory pages keep the trailing slash used by VitePress.
function page(path, en, zh, code, short = zh) {
  return { path, en, zh, code, short };
}

const sections = [
  {
    tab: ['Start', '入门'],
    title: ['Getting started', '从零开始'],
    summary: ['Build a task list', '从一个任务清单学起'],
    label: 'GETTING STARTED',
    feature: {
      caption: 'Task list',
      path: 'learn/window',
      title: ['Open a window', '从一个空窗口写起'],
      description: [
        'Put tasks in a window, then add checkboxes, filters and automatic saving.',
        '把任务排进窗口，再加上勾选、筛选和自动保存。',
      ],
      action: ['Start the tutorial', '开始教程'],
    },
    pages: [
      page('quickstart', 'Quickstart and targets', '环境搭建与多端工程', 'cargo'),
      page('learn/', 'Build a task list', '写一个任务清单', 'ui!'),
      page('learn/window', 'Open a window', '打开窗口', 'Window'),
      page('learn/state', 'Complete a task', '勾选任务', '#[observe]'),
      page('learn/collections', 'Add, remove, and filter', '增删与筛选列表', 'walk'),
      page('learn/components', 'Reuse components and styles', '复用组件与样式', 'style!'),
      page('learn/motion', 'Give the interface motion', '加上过渡动画', 'Spring'),
      page('learn/storage', 'Save and restore the list', '保存与恢复列表', '#[persist]'),
      page('learn/web', 'Run it in the browser', '在浏览器中运行', 'Wasm'),
      page('learn/recipes', 'Common patterns', '常用界面写法', 'ui!', '常用写法'),
    ],
  },
  {
    tab: ['UI', '界面'],
    title: ['Interface', '界面与控件'],
    summary: ['Widgets, layout and type', '布局、控件和文字排版'],
    label: 'INTERFACE',
    feature: {
      caption: 'UI layers',
      path: 'widgets',
      title: ['Inside a button', '拆开一层界面'],
      description: [
        'See how layout, styles and widgets fit together in a single button.',
        '从一个按钮看起，试试布局、样式和控件如何组合。',
      ],
      action: ['Browse widgets', '查看控件'],
    },
    pages: [
      page('widgets', 'Built-in widgets', '内置控件总览', 'Button', '内置控件'),
      page(
        'composition',
        'Composition, roles, and views',
        '组合、角色与自定义视图',
        '#[compose]',
        '布局与组合',
      ),
      page('widget-events', 'Building custom widgets', '自定义控件与绘制', '#[view]', '自定义控件'),
      page('text-editing', 'Text editing', '文本编辑与输入法', 'TextEditing', '文本与代码编辑'),
      page('typography', 'Typography', '字体栈与曲线排字', 'FontToken', '字体与排版'),
      page('theming-i18n', 'Theming and i18n', '主题色板与国际化', 'ColorToken', '主题与国际化'),
      page('navigation', 'Navigation and motion', '页面导航与物理动效', '#[animate]', '导航与动效'),
      page('scrolling', 'Scrolling', '滚动容器与惯性控制', 'ScrollOffset', '滚动与惯性'),
    ],
  },
  {
    tab: ['State', '状态'],
    title: ['State & events', '状态与事件'],
    summary: ['Models, input and storage', '数据绑定、手势和存储'],
    label: 'INTERACTION',
    feature: {
      caption: 'State',
      path: 'learn/state',
      title: ['One tap, three updates', '点一下，更新三处'],
      description: [
        'Complete a task to update its checkmark, text and the task count together.',
        '勾选一项任务，让图标、文字和完成数一起变化。',
      ],
      action: ['Try data binding', '试试状态绑定'],
    },
    pages: [
      page('state-management', 'Reactive UI and styles', '响应式状态与样式', 'Model', '响应式状态'),
      page('events', 'Events and callbacks', '手势识别与事件回调', '#[event]', '事件与手势'),
      page('model-collections', 'Model collections', '有界列表与键值复用', 'ModelList', '模型集合'),
      page('persistence', 'Persistence', '状态快照与自动落盘', '#[persist]', '持久化存储'),
      page('clipboard', 'Clipboard', '跨平台剪贴板', 'Clipboard', '剪贴板'),
    ],
  },
  {
    tab: ['Draw', '绘制'],
    title: ['Drawing & media', '绘制与媒体'],
    summary: ['Paths, textures and sound', '矢量图形、纹理和声音'],
    label: 'GRAPHICS',
    feature: {
      caption: 'Vector path',
      path: 'vector-drawing',
      title: ['Draw a vector icon', '画一枚矢量图标'],
      description: [
        'Trace an outline with lines and curves, then fill and stroke the path.',
        '用直线和曲线勾出轮廓，再给路径填色、描边。',
      ],
      action: ['Read the guide', '阅读绘制指南'],
    },
    pages: [
      page('vector-drawing', 'Vector drawing and icons', '矢量绘制与图标', 'path!', '矢量与图标'),
      page(
        'effects-3d',
        'Effects, blur, and 3D',
        '视觉特效与 3D 变换',
        'Transform3D',
        '特效与三维变换',
      ),
      page('sprite-stack', '2.5D Sprite Stack', '2.5D 堆叠精灵扩展', 'SolidStack', '堆叠精灵'),
      page('resources', 'Resources', '静态与托管资源池', 'Handle<T>', '资源管理'),
      page('shared-textures', 'Shared textures', '跨线程纹理移交', 'sync', '共享纹理'),
      page('mirx-media', 'MIRX media assets', 'MIRX 媒体资产与编解码', 'mirx', '媒体编码'),
      page('audio', 'Audio and PCM mixing', '音频系统与整数 PCM', 'AudioPlugin', '音频与混音'),
    ],
  },
  {
    tab: ['Ports', '后端'],
    title: ['Backends', '后端与移植'],
    summary: ['TUI, display and input', '终端 TUI、显示与输入'],
    label: 'BACKENDS',
    feature: {
      caption: 'Terminal',
      path: 'tui-backend',
      title: ['Run a terminal UI', '把界面搬进终端'],
      description: [
        'Try a live waveform, a code editor and a command palette on a character grid.',
        '在字符网格里试试实时波形、代码编辑器和命令面板。',
      ],
      action: ['Run a terminal demo', '运行终端示例'],
    },
    pages: [
      page('tui-backend', 'Terminal (TUI) backend', '终端（TUI）后端', 'crossterm', '终端后端'),
      page(
        'porting',
        'Porting display & input',
        '屏幕、输入与硬件加速移植',
        'Surface',
        '移植显示与输入',
      ),
      page('backend-targets', 'Backend targets', '各平台后端实现', 'Renderer', '后端与目标'),
      page('surface-sizing', 'Surface sizing', '逻辑视口与缩放比', 'size_control', '视口与缩放'),
      page(
        'backend-fallback',
        'Backend fallback',
        '混合后端与软件回退',
        'compose_backend!',
        '混合后端与回退',
      ),
      page(
        'dynamic-modules',
        'Dynamic modules (mirvm & mircc)',
        '动态模块（mirvm 与 mircc）',
        'mirvm',
        '动态模块',
      ),
    ],
  },
  {
    tab: ['Perf', '调优'],
    title: ['Performance', '性能与测试'],
    summary: ['Frame time and tests', '内存、帧耗时和测试'],
    label: 'PERFORMANCE',
    feature: {
      caption: 'Frame time',
      path: 'timing-diagnostics',
      title: ['How long is a frame?', '一帧花了多久？'],
      description: [
        'Time layout, rendering and output to find the slowest part of a frame.',
        '追踪一帧里的布局、绘制和输出耗时，找出最慢的一步。',
      ],
      action: ['Trace frame time', '查看帧耗时'],
    },
    pages: [
      page('tuning/', 'Performance tuning', '性能调优', 'IRAM · Cache'),
      page('tuning/build-and-memory', 'Build, memory & bus', '编译、内存与总线优化', 'LTO'),
      page('tuning/ui-and-rendering', 'UI, layout & rendering', 'UI、布局与渲染优化', 'DirtyRect'),
      page('tuning/cortex-m', 'ARM Cortex-M family', 'ARM Cortex-M 系列', 'DMA2D', 'ARM Cortex-M'),
      page('tuning/esp32/', 'ESP32 family', 'ESP32 系列', 'ESP-IDF', 'ESP32'),
      page('tuning/esp32/esp32-s31', 'ESP32-S31', 'ESP32-S31', 'RV32IMAFC', 'ESP32-S31 调优指南'),
      page('tuning/esp32/esp32-s3', 'ESP32-S3', 'ESP32-S3', 'Xtensa', 'ESP32-S3 调优指南'),
      page('tuning/esp32/esp32-c3', 'ESP32-C3', 'ESP32-C3', 'RISC-V', 'ESP32-C3 调优指南'),
      page(
        'tuning/linux-rtos',
        'Embedded Linux & RTOS',
        '嵌入式 Linux 与 RTOS',
        'DRM',
        'Linux 与 RTOS',
      ),
      page('timing-diagnostics', 'Timing diagnostics', '帧耗时剖析与追踪', 'perf', '帧耗时诊断'),
      page(
        'logging-features',
        'Logging & feature flags',
        '日志系统与 Feature 裁剪',
        'log-max-level',
        '日志与特性',
      ),
      page(
        'testing',
        'Headless testing & simulation',
        '无头测试与输入仿真',
        'SimTimeline',
        '无头测试与仿真',
      ),
      page(
        'test-architecture',
        'Automated test architecture',
        '自动化测试架构与规范',
        'tests/unit',
        '自动化测试',
      ),
      page('ci', 'CI checks', '编译期契约与门禁', 'xtask', '持续集成'),
    ],
  },
];

export const twoDigits = (n) => String(n).padStart(2, '0');

// VitePress matches the normalized page path, without the version or extension.
// The primary navigation always opens a page. Section links stay in the page.
export function manualNavigation(zh, api) {
  const root = zh ? '/zh/' : '/en/';
  return [
    { text: zh ? '文档首页' : 'Docs home', link: root, activeMatch: '^/(?:en|zh)/$' },
    {
      text: zh ? '教程' : 'Tutorial',
      link: root + 'learn/',
      activeMatch: '^/(?:en|zh)/learn/(?!recipes)',
    },
    { text: zh ? '指南' : 'Guides', link: root + 'guides/', activeMatch: '^/(?:en|zh)/(?!learn/).+' },
    {
      text: zh ? '常用写法' : 'Patterns',
      link: root + 'learn/recipes',
      activeMatch: '^/(?:en|zh)/learn/recipes$',
    },
    { text: 'Playground', link: '/playground/', activeMatch: '^/playground/' },
    { text: 'API', link: api },
    { text: zh ? '主站' : 'Gallery', link: 'https://mirui.rs/' },
  ];
}

// The handbook is in reading order, with each directory immediately before its descendants.
export function sidebarEntries(pages, zh) {
  const root = { path: '', children: [] };
  const ancestors = [root];
  const overview = zh ? '概览' : 'Overview';
  for (const page of pages) {
    while (!page.path.startsWith(ancestors.at(-1).path)) ancestors.pop();
    const depth = ancestors.length - 1;
    const siblings = ancestors.at(-1).children;
    if (!page.path.endsWith('/')) {
      siblings.push({ ...page, depth });
      continue;
    }
    // The whole heading toggles the folder. Its index is still the first page in reading order.
    const { path, title, short } = page;
    const folder = {
      path,
      title,
      short,
      depth,
      // The version index also records these IDs as URL fragments.
      panelId: path.replaceAll('/', '-') + 'pages',
      children: [{ ...page, depth: depth + 1, short: overview, title: title + ' · ' + overview }],
    };
    siblings.push(folder);
    ancestors.push(folder);
  }
  return root.children;
}

export function handbook(zh, query = '') {
  const local = (pair) => pair[zh ? 1 : 0];
  const prefix = zh ? '/zh/' : '/en/';
  const href = (path) => prefix + (path.endsWith('/') ? path : path + '.html');
  const words = query.toLowerCase().match(/\S+/g);
  // Search both titles so changing the language keeps the same results.
  function matchingPages(title, pages) {
    if (!words) return pages;
    return pages.filter(({ path, en, zh, short, code }) => {
      const text = [...title, path, en, zh, short, code].join(' ').toLowerCase();
      return words.every((word) => text.includes(word));
    });
  }
  const chapters = sections.map(({ tab, title, label, summary, pages, feature }, index) => ({
    number: index + 1,
    tab: local(tab),
    title: local(title),
    label,
    summary: local(summary),
    feature: {
      caption: feature.caption,
      href: href(feature.path),
      title: local(feature.title),
      description: local(feature.description),
      action: local(feature.action),
    },
    pages: matchingPages(title, pages).map((item) => ({
      chapter: index + 1,
      path: item.path,
      href: href(item.path),
      title: zh ? item.zh : item.en,
      short: zh ? item.short : item.en,
      code: item.code,
    })),
  }));
  return words ? chapters.filter((chapter) => chapter.pages.length) : chapters;
}
