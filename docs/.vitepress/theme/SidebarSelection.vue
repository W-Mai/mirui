<script setup>
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useRoute } from 'vitepress';

const STORAGE_KEY = 'mirui-sidebar-sections';
const route = useRoute();
const cursor = ref();
let observer;
let restoring = false;

function readSavedSections() {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    return raw ? JSON.parse(raw) : {};
  } catch {
    return {};
  }
}

function writeSavedSection(key, open) {
  try {
    const state = readSavedSections();
    state[key] = open;
    localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
  } catch {}
}

function sectionKey(section) {
  const link = section.querySelector(':scope > .item > .link');
  const href = link?.getAttribute('href') || '';
  if (href) {
    return href.replace(/^.*\/(?:en|zh)(\/|$)/, '/').replace(/\.html$/, '');
  }
  return section.querySelector(':scope > .item .text')?.textContent?.trim() || '';
}

function restoreSections() {
  const nav = cursor.value?.parentElement;
  if (!nav) return;
  const saved = readSavedSections();
  restoring = true;
  try {
    for (const section of nav.querySelectorAll('.VPSidebarItem.collapsible')) {
      const key = sectionKey(section);
      const childActive =
        section.classList.contains('has-active') && !section.classList.contains('is-active');
      if (!childActive && (!key || !(key in saved))) continue;
      const wantOpen = childActive ? true : !!saved[key];
      const isOpen = !section.classList.contains('collapsed');
      if (wantOpen !== isOpen) {
        section.querySelector(':scope > .item > .caret')?.click();
      }
    }
  } finally {
    restoring = false;
  }
}

function onSidebarClick(event) {
  if (restoring) return;
  const caret = event.target?.closest?.('.VPSidebarItem.collapsible > .item > .caret');
  if (!caret) return;
  const section = caret.closest('.VPSidebarItem.collapsible');
  const key = section ? sectionKey(section) : '';
  if (!key) return;
  nextTick(() => {
    writeSavedSection(key, !section.classList.contains('collapsed'));
    align();
  });
}

function align() {
  const el = cursor.value;
  if (!el) return;
  const nav = el.parentElement;
  const active = nav.querySelector('.VPSidebarItem.is-active > .item > .link');
  const appearing = el.hidden;
  el.hidden = !active || !active.getClientRects().length;
  if (el.hidden) return;
  const row = active.getBoundingClientRect();
  const box = nav.getBoundingClientRect();
  const nested = !!active.closest('.VPSidebarItem.level-2, .VPSidebarItem.level-3');
  const irisLeft = nested ? Math.max(16, Math.round(row.left - box.left) + 8) : 16;
  if (appearing) el.style.transition = 'none';
  el.style.transform = 'translateY(' + (row.top - box.top + 1) + 'px)';
  el.style.height = Math.max(0, row.height - 2) + 'px';
  el.style.setProperty('--iris-left', irisLeft + 'px');
  if (appearing) {
    el.getBoundingClientRect();
    el.style.removeProperty('transition');
  }
}

onMounted(() => {
  const nav = cursor.value.parentElement;
  nav.addEventListener('click', onSidebarClick);
  nextTick(() => {
    restoreSections();
    nextTick(align);
  });
  observer = new ResizeObserver(align);
  observer.observe(nav);
});

watch(
  () => route.path,
  () => {
    nextTick(() => {
      restoreSections();
      nextTick(align);
    });
  },
  { flush: 'post' },
);

onBeforeUnmount(() => {
  cursor.value?.parentElement?.removeEventListener('click', onSidebarClick);
  observer?.disconnect();
});
</script>

<template>
  <span ref="cursor" class="reading-selection" hidden aria-hidden="true">
    <i class="reading-iris"></i>
  </span>
</template>
