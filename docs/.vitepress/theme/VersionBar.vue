<script setup>
import { computed, nextTick, onMounted, ref } from 'vue';
import { useData, useRoute, useRouter } from 'vitepress';
import { chapterTarget, isRelease, versionBase } from '../lib/versions.mjs';
import { pageMotion, togglePageMotion } from './reading-motion';
import { setStudioLang, studioLang, syncStudioLangFromStorage } from './mirvm-studio';

const { theme, lang, isDark } = useData();
const route = useRoute();
const router = useRouter();
const isPlaygroundRoute = computed(() => /\/playground(?:\/|\/index\.html)?$/.test(route.path));
const mounted = ref(false);
const chinese = computed(() => (isPlaygroundRoute.value ? mounted.value && studioLang.value === 'zh' : lang.value === 'zh-CN'));
const currentVersion = computed(() => theme.value.version);
const currentLanguage = computed(() => chinese.value ? 'zh' : 'en');
const versions = ref([]);
const selectedVersion = ref('');
const pending = ref(false);
const error = ref(false);

onMounted(async () => {
  mounted.value = true;
  syncStudioLangFromStorage();
  try {
    const storedTheme = localStorage.getItem('mirui-theme');
    if (storedTheme === 'dark' || storedTheme === 'light') {
      const wantDark = storedTheme === 'dark';
      if (isDark.value !== wantDark) {
        isDark.value = wantDark;
      }
      await nextTick();
      localStorage.setItem('mirui-theme', storedTheme);
      localStorage.setItem('vitepress-theme-appearance', storedTheme);
      document.documentElement.classList.toggle('dark', wantDark);
      document.documentElement.dataset.theme = storedTheme;
    }
  } catch {}
  if (import.meta.env.DEV) return;
  try {
    const response = await fetch('/docs/versions.json');
    if (!response.ok) return;
    const manifest = await response.json();
    versions.value = manifest.releases.filter(isRelease);
  } catch {
    // An isolated build still serves its own language and source links.
  }
});

function toggleColorTheme() {
  const next = !isDark.value;
  isDark.value = next;
  const value = next ? 'dark' : 'light';
  const persistExplicit = () => {
    try {
      localStorage.setItem('mirui-theme', value);
      localStorage.setItem('vitepress-theme-appearance', value);
    } catch {}
    document.documentElement.classList.toggle('dark', next);
    document.documentElement.dataset.theme = value;
  };
  persistExplicit();
  // VueUse useDark resets storageKey to "auto" on next microtask when toggling back to OS preference;
  // re-assert the explicit user choice right after so main site & docs stay 100% locked in sync.
  nextTick(persistExplicit);
}

const choices = computed(() => [...new Set([currentVersion.value, ...versions.value, 'dev'])]);

async function navigate(version, language) {
  if (pending.value) return;
  // On the single-URL `/playground/` Studio route, toggle language in-place without reloading!
  if (isPlaygroundRoute.value && version === currentVersion.value && language !== currentLanguage.value) {
    setStudioLang(language);
    return;
  }
  const page = window.location.pathname.slice(versionBase(currentVersion.value).length);
  const hash = window.location.hash;
  pending.value = true;
  error.value = false;
  try {
    // The page index is generated at build time. Local authoring serves
    // matching language trees directly from Markdown.
    if (import.meta.env.DEV && version === currentVersion.value) {
      const localized = page.replace(/^(?:en|zh)\//, language + '/');
      try { localStorage.setItem('mirui-language', language); } catch {}
      await router.go(versionBase(version) + localized + hash);
      return;
    }
    const cacheTag = version === currentVersion.value && theme.value.source
      ? `?v=${encodeURIComponent(theme.value.source)}`
      : '';
    const url = versionBase(version) + 'page-index.json' + cacheTag;
    let response = await fetch(url, { cache: 'no-cache' });
    if (!response.ok) throw new Error('Version unavailable');
    let index = await response.json();
    if (version === currentVersion.value && theme.value.source && index.source !== theme.value.source) {
      const fresh = await fetch(url, { cache: 'reload' });
      if (fresh.ok) index = await fresh.json();
    }
    if (index.version !== version) throw new Error('Version index mismatch');
    let target = chapterTarget(index, page, language, hash);
    if (version === currentVersion.value && language === 'zh' && target.includes('?reading=language')
        && new URLSearchParams(window.location.search).get('reading') === 'language') {
      target = versionBase(version) + 'zh/';
    }
    if (language !== currentLanguage.value) {
      try { localStorage.setItem('mirui-language', language); } catch {}
    }
    if (version === currentVersion.value && !target.includes('?')) await router.go(target);
    else window.location.assign(target);
  } catch {
    error.value = true;
    selectedVersion.value = currentVersion.value;
  } finally {
    pending.value = false;
  }
}
</script>

<template>
  <div class="manual-tools">
    <label v-if="choices.length > 1" class="manual-version-picker">
      <select class="site-action"
        :aria-label="chinese ? '文档版本' : 'Documentation version'"
        :value="selectedVersion || currentVersion"
        :disabled="pending"
        @change="selectedVersion = $event.target.value; navigate(selectedVersion, currentLanguage)"
      >
        <option v-for="version in choices" :key="version" :value="version">
          {{ version === 'dev' ? (chinese ? '开发版' : 'Dev') : version }}
        </option>
      </select>
      <span aria-hidden="true">⌄</span>
    </label>
    <span v-else class="manual-current-version">{{ currentVersion === 'dev' ? (chinese ? '开发版' : 'Development') : currentVersion }}</span>
    <button class="site-action language-toggle" type="button" :disabled="pending"
      :aria-label="chinese ? 'Switch to English' : '切换到中文'" :title="chinese ? 'Switch to English' : '切换到中文'"
      @click="navigate(currentVersion, chinese ? 'en' : 'zh')">{{ chinese ? 'EN' : '中' }}</button>
    <button class="site-action" type="button" :title="chinese ? '切换明暗主题' : 'Toggle color theme'"
      :aria-label="chinese ? '切换明暗主题' : 'Toggle color theme'" @click="toggleColorTheme">
      <span class="vpi-sun dark-only" aria-hidden="true"></span><span class="vpi-moon light-only" aria-hidden="true"></span>
    </button>
    <button class="site-action motion-toggle" type="button" :aria-pressed="mounted ? pageMotion : undefined"
      :title="chinese ? '页面动效' : 'Page motion'" :aria-label="chinese ? '页面动效' : 'Page motion'" @click="togglePageMotion">
      <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M1.5 8 Q4 2 7 8 T14.5 7" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>
    </button>
    <span v-if="error" class="manual-nav-error" role="status">{{ chinese ? '此版本暂不可用' : 'This version is unavailable' }}</span>
  </div>
</template>
