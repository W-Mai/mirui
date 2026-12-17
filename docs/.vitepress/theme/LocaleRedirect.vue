<script setup>
import { computed, onMounted } from 'vue';
import { useData, withBase } from 'vitepress';

const { theme } = useData();
const enHref = computed(() => withBase('/en/'));
const zhHref = computed(() => withBase('/zh/'));

onMounted(() => {
  let lang = '';
  try {
    lang = localStorage.getItem('mirui-language') || '';
  } catch {}
  const zh = lang === 'zh'
    || (lang !== 'en' && typeof navigator !== 'undefined' && /^zh\b/i.test(navigator.language || ''));
  const target = (zh ? zhHref.value : enHref.value) + window.location.search + window.location.hash;
  window.location.replace(target);
});
</script>

<template>
  <main class="manual-locale-redirect">
    <div class="manual-locale-card">
      <h1>mirui {{ theme.version === 'dev' ? 'development documentation' : `v${theme.version} documentation` }}</h1>
      <p>
        <a :href="enHref">English manual</a>
        <span aria-hidden="true"> · </span>
        <a :href="zhHref">简体中文手册</a>
      </p>
      <p>
        <a :href="withBase('/playground/')">Playground Studio</a>
        <span aria-hidden="true"> · </span>
        <a href="https://mirui.rs/">Live Gallery</a>
      </p>
    </div>
  </main>
</template>

<style scoped>
.manual-locale-redirect {
  min-height: calc(100vh - 64px);
  display: grid;
  place-items: center;
  padding: 24px;
}
.manual-locale-card {
  padding: 28px 32px;
  border: 1px solid var(--vp-c-divider);
  border-radius: 14px;
  background: var(--vp-c-bg-soft);
  text-align: center;
}
.manual-locale-card h1 {
  margin: 0 0 12px;
  font-size: 17px;
  font-weight: 600;
}
.manual-locale-card p {
  margin: 8px 0;
  font-size: 14px;
}
.manual-locale-card a {
  color: var(--vp-c-brand-1);
  text-decoration: none;
}
.manual-locale-card a:hover {
  text-decoration: underline;
}
</style>
