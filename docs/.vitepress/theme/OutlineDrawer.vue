<script setup>
import { nextTick, onMounted, ref, watch } from 'vue';
import { twoDigits } from '../lib/handbook.mjs';

const props = defineProps({
  zh: Boolean,
  active: Number,
  headings: Array,
  progress: Number,
  drawer: Boolean,
  pinned: Boolean,
});
const emit = defineEmits(['close', 'dismiss', 'top', 'pin']);
const list = ref();

async function follow() {
  await nextTick();
  const link = list.value?.querySelector('[aria-current]');
  if (!link) return;
  const box = list.value.getBoundingClientRect();
  const row = link.getBoundingClientRect();
  if (row.top < box.top || row.bottom > box.bottom) {
    list.value.scrollTop += row.top - box.top - box.height * 0.4;
  }
}
watch(() => [props.active, props.headings, props.drawer], follow);
onMounted(follow);
</script>

<template>
  <nav class="page-outline" aria-labelledby="doc-outline-aria-label">
    <div class="outline-title">
      <strong id="doc-outline-aria-label">{{ zh ? '本页目录' : 'On this page' }}</strong>
      <span>{{ progress }}%</span>
      <button
        class="pin"
        :aria-pressed="pinned"
        @click="emit('pin')"
        :aria-label="
          pinned ? (zh ? '收起常驻目录' : 'Unpin outline') : zh ? '固定本页目录' : 'Pin outline'
        "
        :title="pinned ? (zh ? '收起常驻目录' : 'Unpin outline') : zh ? '固定本页目录' : 'Pin outline'"
      >
        <svg
          viewBox="0 0 16 16"
          width="15"
          height="15"
          fill="none"
          stroke="currentColor"
          aria-hidden="true"
        >
          <rect x="1.5" y="2.5" width="13" height="11" rx="2" />
          <path d="M10.5 3V13" />
        </svg>
      </button>
      <button
        v-if="drawer"
        class="dismiss"
        :aria-label="zh ? '关闭本页目录' : 'Close outline'"
        @click="emit('dismiss')"
      >
        ×
      </button>
    </div>
    <div class="meter"><i :style="{ transform: 'scaleX(' + progress / 100 + ')' }"></i></div>
    <div ref="list" class="outline-list">
      <a
        v-for="(item, i) in headings"
        :key="item.id"
        :href="'#' + item.id"
        :class="{ nested: item.nested }"
        :aria-current="i === active ? 'location' : undefined"
        @click="emit('close')"
      >
        <small>{{ twoDigits(i + 1) }}</small
        >{{ item.label }}
      </a>
    </div>
    <button class="to-top" @click="emit('top')">↑ &nbsp;{{ zh ? '回到页首' : 'Back to top' }}</button>
  </nav>
</template>
