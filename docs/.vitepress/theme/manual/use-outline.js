import { computed, nextTick, onMounted, onBeforeUnmount, ref, shallowRef } from 'vue';
import { onContentUpdated } from 'vitepress';

export function useOutline(article, toolbar) {
  const headings = shallowRef([]);
  const progress = ref(0);
  const active = ref(0);
  const current = computed(() => headings.value[active.value]);
  let frame, observer, anchorFrame;

  // VitePress measures the server-rendered article before local reading
  // preferences are restored. Resolve deep links in the final column width.
  function alignFragment() {
    cancelAnimationFrame(anchorFrame);
    if (!location.hash || history.state?.scrollPosition) return;
    let id;
    try {
      id = decodeURIComponent(location.hash.slice(1));
    } catch {
      return;
    }
    // Older tutorial links used the same ID as the VitePress mount point.
    if (id === 'app') id = 'task-list';
    const el = article.value?.querySelector('#' + CSS.escape(id));
    if (!el) return;
    anchorFrame = requestAnimationFrame(() => {
      if (!el.isConnected || !toolbar.value) return;
      const header = toolbar.value;
      const offset = parseFloat(getComputedStyle(header).top) + header.offsetHeight;
      window.scrollBy({ top: el.getBoundingClientRect().top - offset - 14, behavior: 'instant' });
    });
  }

  function measure() {
    frame = 0;
    if (!toolbar.value) return;
    const max = document.documentElement.scrollHeight - innerHeight;
    const offset = toolbar.value.getBoundingClientRect().bottom + 32;
    progress.value = max > 0 ? Math.round(Math.max(0, Math.min(1, scrollY / max)) * 100) : 100;
    let low = 0;
    let high = headings.value.length;
    while (low < high) {
      const mid = (low + high) >> 1;
      if (headings.value[mid].el.getBoundingClientRect().top <= offset) low = mid + 1;
      else high = mid;
    }
    const atEnd = max > 0 && scrollY >= max - 2;
    active.value = Math.max(0, (atEnd ? headings.value.length : low) - 1);
  }

  function update() {
    if (!frame) frame = requestAnimationFrame(measure);
  }

  function collect() {
    if (!article.value) return;
    const nodes = article.value.querySelectorAll('.vp-doc :is(h2,h3)[id]');
    headings.value = Array.from(nodes, (el) => {
      const label = el.cloneNode(true);
      label.querySelector('.header-anchor')?.remove();
      return { id: el.id, label: label.textContent.trim(), nested: el.tagName === 'H3', el };
    });
    update();
  }

  // Keep the heading at the same height when a reader changes text size
  // or the available column width halfway through a long page.
  async function reflow(change) {
    const el = current.value?.el;
    const top = el?.getBoundingClientRect().top;
    change();
    await nextTick();
    if (el?.isConnected && top <= toolbar.value?.getBoundingClientRect().bottom + 32) {
      // Round the absolute destination once. Repeated fractional scrollBy calls
      // otherwise move the heading a little on every toggle in WebKit.
      const destination = scrollY + el.getBoundingClientRect().top - top;
      window.scrollTo({ top: Math.round(destination), behavior: 'instant' });
    }
    update();
  }

  onContentUpdated(() => {
    collect();
    nextTick(alignFragment);
  });
  onMounted(() => {
    collect();
    nextTick(alignFragment);
    window.addEventListener('scroll', update, { passive: true });
    observer = new ResizeObserver(update);
    observer.observe(article.value);
    observer.observe(toolbar.value);
  });
  onBeforeUnmount(() => {
    observer?.disconnect();
    cancelAnimationFrame(frame);
    cancelAnimationFrame(anchorFrame);
    window.removeEventListener('scroll', update);
  });

  return { headings, progress, active, reflow };
}
