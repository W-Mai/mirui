import { defineConfig } from 'vitepress';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { dirname, isAbsolute, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { manualDev } from './lib/manual-dev.mjs';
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
    { text: zh ? '主站' : 'Gallery', link: 'https://mirui.rs/', noIcon: true },
    { text: zh ? '文档' : 'Docs', link: `${prefix}/`, activeMatch: '^/(?:en|zh)/(?:index\\.html)?$' },
    { text: zh ? '教程' : 'Tutorial', link: `${prefix}/learn/`, activeMatch: '^/(?:en|zh)/learn/(?!recipes)' },
    { text: zh ? '常用写法' : 'Patterns', link: `${prefix}/learn/recipes`, activeMatch: '^/(?:en|zh)/learn/recipes' },
    { text: zh ? '指南' : 'Guides', link: `${prefix}/#guides`, activeMatch: '^/(?:en|zh)/(?!index\\.|learn/).+' },
    { text: 'Playground', link: '/playground/', activeMatch: '^/playground/' },
    { text: 'API', link: api },
  ];
}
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
    plugins: [manualDev(resolve(root, 'gallery/web/dist'))],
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
      link: '/',
    },
    en: {
      label: 'English',
      lang: 'en',
      link: '/en/',
      themeConfig: {
        nav: navigation(false),
      },
    },
    zh: {
      label: '简体中文',
      lang: 'zh-CN',
      link: '/zh/',
      themeConfig: {
        nav: navigation(true),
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
    languageAlias: { ld: 'c' },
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
  scrollOffset: { selector: ['.reader-bar', '.VPNavBar'], padding: 14 },
  transformPageData({ relativePath, frontmatter }) {
    if (/^(en|zh)\//.test(relativePath) && !frontmatter.layout) {
      frontmatter.layout = 'ManualReader';
      frontmatter.outline = false;
    }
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
