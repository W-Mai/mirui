<script setup>
import { withBase } from 'vitepress';
import { twoDigits } from '../../lib/handbook.mjs';
import ArrowIcon from './ArrowIcon.vue';

defineProps({ chapters: Array, expanded: Boolean, index: Boolean });
</script>

<template>
  <div id="guide-list" class="topics">
    <div v-for="chapter in chapters" :key="chapter.number" class="topic">
      <component :is="index ? 'h2' : 'h3'" class="topic-title">
        <span>{{ twoDigits(chapter.number) }}</span
        >{{ chapter.title }}
        <slot :chapter="chapter" />
      </component>
      <a v-for="page in chapter.pages.slice(0, 3)" :key="page.path" :href="withBase(page.href)">
        <span>{{ expanded ? page.title : page.short }}</span>
        <code v-if="expanded">{{ page.code }}</code
        ><ArrowIcon v-else />
      </a>
      <div class="nav-fold" :inert="!expanded || undefined">
        <div class="nav-clip">
          <a v-for="page in chapter.pages.slice(3)" :key="page.path" :href="withBase(page.href)">
            <span>{{ page.title }}</span>
            <code>{{ page.code }}</code>
          </a>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.topics {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(33%, 1fr));
  row-gap: 32px;
}
.topic {
  padding: 0 2.25vw;
  border-left: 1px solid var(--edge);
}
.topic-title {
  display: flex;
  align-items: center;
  gap: 12px;
  margin: 0 0 15px;
  font-size: 17px;
  font-weight: 620;
  letter-spacing: -0.025em;
}
.topic-title > span {
  color: var(--manual-accent);
  font: 600 14px var(--mono);
  min-width: 23px;
}
.topic a {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 8px 0;
  line-height: 1.55;
  font-size: 14px;
  color: var(--mut);
  transition: color var(--feedback);
}
.topic .nav-fold[inert] a {
  visibility: hidden;
  transition: visibility 0s var(--manual-duration);
}
.topic a:focus-visible {
  outline: 2px solid var(--manual-accent);
  outline-offset: 3px;
}
.topic a:hover {
  color: var(--manual-accent);
}
.topic svg {
  width: 15px;
  height: 15px;
  opacity: 0.46;
  flex: none;
  transition:
    opacity var(--feedback),
    transform var(--manual-motion);
}
.topic a:hover svg {
  opacity: 1;
  transform: translateX(2px);
}
.topic code {
  font: 500 11.5px/1.55 var(--mono);
  color: var(--manual-accent);
  overflow-wrap: anywhere;
  text-align: right;
}
@media (min-width: 960px) {
  .topic:nth-child(3n + 1) {
    padding-left: 0;
    border: 0;
  }
  .topic:nth-child(3n),
  .topic:last-child:nth-child(-n + 2) {
    padding-right: 0;
  }
}
@media (min-width: 701px) and (max-width: 959px) {
  .topics {
    grid-template-columns: repeat(auto-fit, minmax(50%, 1fr));
  }
  .topic:nth-child(odd) {
    padding-left: 0;
    border-left: none;
  }
  .topic:nth-child(even),
  .topic:only-child {
    padding-right: 0;
  }
}
@media (max-width: 700px) {
  .topics {
    grid-template-columns: 1fr;
    row-gap: 20px;
  }
  .topic {
    padding: 0;
    border: 0;
  }
  .topic-title {
    margin-bottom: 5px;
  }
  .topic a {
    padding-block: 10px;
  }
}
</style>
