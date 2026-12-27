<script setup>
import { computed, onMounted, ref } from 'vue';
import { useData, useRouter } from 'vitepress';
import { chapterTarget, isRelease, versionBase } from '../lib/versions.mjs';
import { pageMotion, togglePageMotion } from './reading-motion';
import { setStudioLang } from './mirvm-studio';

const { theme, page, lang, isDark } = useData();
const router = useRouter();
const isPlaygroundRoute = computed(() => page.value.relativePath === 'playground/index.md');
const mounted = ref(false);
const chinese = computed(() => lang.value === 'zh-CN');
const currentVersion = computed(() => theme.value.version);
const currentLanguage = computed(() => chinese.value ? 'zh' : 'en');
const versions = ref([]);
const selectedVersion = ref('');
const pending = ref(false);
const error = ref(false);

onMounted(async () => {
  mounted.value = true;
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

const choices = computed(() => [...new Set([currentVersion.value, ...versions.value, 'dev'])]);

async function navigate(version, language) {
  if (pending.value) return;
  if (isPlaygroundRoute.value && version === currentVersion.value && language !== currentLanguage.value) {
    setStudioLang(language);
    return;
  }
  const { href, pathname, hash, search } = window.location;
  const path = pathname.slice(versionBase(currentVersion.value).length);
  pending.value = true;
  error.value = false;
  try {
    // The page index is generated at build time. Local authoring serves
    // matching language trees directly from Markdown.
    if (import.meta.env.DEV && version === currentVersion.value) {
      const localized = path.replace(/^(?:en|zh)\//, language + '/');
      await router.go(versionBase(version) + localized + search + hash);
      return;
    }
    const cacheTag = version === currentVersion.value && theme.value.source
      ? `?v=${encodeURIComponent(theme.value.source)}`
      : '';
    const url = versionBase(version) + 'page-index.json' + cacheTag;
    const response = await fetch(url, { cache: 'no-cache' });
    if (!response.ok) throw new Error('Version unavailable');
    let index = await response.json();
    if (version === currentVersion.value && theme.value.source && index.source !== theme.value.source) {
      const fresh = await fetch(url, { cache: 'reload' });
      if (fresh.ok) index = await fresh.json();
    }
    if (index.version !== version) throw new Error('Version index mismatch');
    if (window.location.href !== href) {
      selectedVersion.value = '';
      return;
    }
    let target = chapterTarget(index, path, language, hash, search);
    if (
      version === currentVersion.value &&
      language === 'zh' &&
      new URL(target, href).searchParams.get('reading') === 'language' &&
      new URLSearchParams(search).get('reading') === 'language'
    ) {
      target = versionBase(version) + 'zh/';
    }
    if (version === currentVersion.value) await router.go(target);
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
    <button class="site-action theme-toggle" type="button" :title="chinese ? '切换明暗主题' : 'Toggle color theme'"
      :aria-label="chinese ? '切换明暗主题' : 'Toggle color theme'" @click="isDark = !isDark">
      <span class="vpi-sun dark-only" aria-hidden="true"></span><span class="vpi-moon light-only" aria-hidden="true"></span>
    </button>
    <button class="site-action motion-toggle" type="button" :aria-pressed="mounted ? pageMotion : undefined"
      :title="chinese ? '页面动效' : 'Page motion'" :aria-label="chinese ? '页面动效' : 'Page motion'" @click="togglePageMotion">
      <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <path class="wave" d="M0 8 Q4 -1 8 8 T16 8 T24 8 T32 8" stroke="currentColor" stroke-width="1.7"
          stroke-linecap="round" vector-effect="non-scaling-stroke" />
        <path v-if="mounted && !pageMotion" d="M2 2L14 14" stroke="var(--logo-see)" stroke-width="1.6" stroke-linecap="round" />
      </svg>
    </button>
    <span v-if="error" class="manual-nav-error" role="status">{{ chinese ? '此版本暂不可用' : 'This version is unavailable' }}</span>
  </div>
</template>
