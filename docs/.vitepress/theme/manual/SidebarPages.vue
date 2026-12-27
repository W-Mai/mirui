<script setup>
import { nextTick, ref, watch } from 'vue';
import { withBase } from 'vitepress';
import ArrowIcon from './ArrowIcon.vue';

const props = defineProps({
  open: Boolean,
  entries: Array,
  current: String,
  expanded: Function,
});
const emit = defineEmits(['close', 'toggle']);
const fold = ref();
const rendered = ref(props.open);

// Keep the same grid for reversals. Release its links only after it has
// folded shut, including when the motion preference changes mid-transition.
watch(
  () => props.open,
  async (open, _, onCleanup) => {
    if (open) {
      rendered.value = true;
      return;
    }
    let cancelled = false;
    onCleanup(() => {
      cancelled = true;
    });
    await nextTick();
    const [transition] = fold.value?.getAnimations() ?? [];
    if (transition) await transition.finished.catch(() => {});
    if (!cancelled) rendered.value = false;
  },
);
</script>

<template>
  <div ref="fold" class="nav-fold" :inert="!open || undefined">
    <div class="nav-clip">
      <div v-if="rendered" class="chapter-pages">
        <template v-for="entry in entries" :key="entry.path">
          <div class="nav-row" :style="{ '--depth': entry.depth }">
            <button
              v-if="entry.children"
              type="button"
              :aria-label="entry.title"
              :aria-controls="entry.panelId"
              :aria-expanded="expanded(entry.path)"
              :aria-current="
                !expanded(entry.path) && current.startsWith(entry.path) ? 'location' : undefined
              "
              @click="emit('toggle', entry.path)"
            >
              <ArrowIcon />{{ entry.short }}
              <svg
                viewBox="0 0 16 16"
                width="14"
                height="14"
                fill="none"
                stroke="currentColor"
                aria-hidden="true"
              >
                <path d="m6 4 4 4-4 4" />
              </svg>
            </button>
            <a
              v-else
              :href="withBase(entry.href)"
              :title="entry.title"
              :aria-current="entry.path === current ? 'page' : undefined"
              @click="emit('close')"
            >
              <ArrowIcon />{{ entry.short }}
            </a>
          </div>
          <SidebarPages
            v-if="entry.children"
            :id="entry.panelId"
            :open="expanded(entry.path)"
            :entries="entry.children"
            :current="current"
            :expanded="expanded"
            @toggle="emit('toggle', $event)"
            @close="emit('close')"
          />
        </template>
      </div>
    </div>
  </div>
</template>
