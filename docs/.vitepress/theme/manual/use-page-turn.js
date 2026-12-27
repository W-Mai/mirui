import { onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { pageMotion } from '../reading-motion';
import { createTurn } from './turn-geometry';

export function usePageTurn(tabs) {
  const pair = ref();
  const overlay = ref();
  const bookmarks = ref();
  const left = ref(0);
  const right = ref(0);
  const selected = ref(0);
  const last = tabs.length - 1;
  let viewport, reduced, path, active, drag;
  let suppressClickUntil = 0;

  const animate = () => pageMotion.value && !reduced.matches && !document.hidden;
  const clamp = (n) => Math.max(0, Math.min(last, n));

  function hashPage() {
    if (location.hash === '#backends') return tabs.findIndex((tab) => tab.label === 'BACKENDS');
    const chapter = location.hash.match(/^#chapter-(\d+)$/);
    return chapter ? clamp(Number(chapter[1])) : 0;
  }

  function record(n) {
    const hash = n ? '#chapter-' + n : '';
    if (location.pathname === path && location.hash !== hash) {
      history.pushState({ ...history.state }, '', path + location.search + hash);
    }
  }

  function stop() {
    if (!active) return;
    cancelAnimationFrame(active.frame);
    clearTimeout(active.timeout);
    overlay.value.replaceChildren();
    pair.value.style.height = '';
    active = drag = null;
  }

  function settle(n, save, keyboard) {
    stop();
    left.value = right.value = selected.value = n;
    if (save) record(n);
    if (keyboard) bookmarks.value.children[n]?.focus({ preventScroll: true });
  }

  function start(to, byHand = false) {
    const from = selected.value;
    const mobile = viewport.matches;
    const geometry = createTurn({
      overlay: overlay.value,
      pair: pair.value,
      tabs,
      from,
      to,
      mobile,
      byHand,
    });
    active = { ...geometry, from, to, mobile, byHand, ratio: 0 };
    left.value = Math.min(from, to);
    right.value = Math.max(from, to);
    selected.value = to;
    active.draw(0);
  }

  function play(accept, save, keyboard = false) {
    const turn = active;
    const initial = turn.ratio;
    const end = accept ? 1 : 0;
    const ms = turn.byHand ? Math.max(175, Math.abs(initial - end) * 550) : turn.duration;
    let startTime;

    function finish() {
      if (turn === active) settle(accept ? turn.to : turn.from, save && accept, keyboard);
    }
    function tick(now) {
      if (turn !== active) return;
      startTime ??= now;
      const elapsed = (now - startTime) / ms;
      if (elapsed >= 1) return finish();
      const fraction = turn.byHand ? 1 - (1 - elapsed) ** 2.35 : elapsed;
      turn.ratio = initial + (end - initial) * fraction;
      turn.draw(turn.ratio);
      turn.frame = requestAnimationFrame(tick);
    }

    turn.finish = finish;
    turn.frame = requestAnimationFrame(tick);
    turn.timeout = setTimeout(finish, ms + 300);
  }

  function turn(index, event, save = true) {
    const n = clamp(index);
    if (n === selected.value && !drag) return;
    const keyboard = event?.detail === 0;
    drag = null;
    if (active) settle(active.ratio < 0.42 ? active.from : active.to);
    if (n === selected.value || !animate()) return settle(n, save, keyboard);
    start(n);
    play(true, save, keyboard);
  }

  function keydown(event) {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const actions = {
      ArrowLeft: selected.value - 1,
      ArrowRight: selected.value + 1,
      Home: 0,
      End: last,
    };
    if (!Object.hasOwn(actions, event.key)) return;
    event.preventDefault();
    turn(actions[event.key], event);
  }

  function pointerDown(event) {
    suppressClickUntil = 0;
    if (!event.isPrimary || event.button !== 0 || active || event.target.closest('.etching')) return;
    const { left, right, width } = pair.value.getBoundingClientRect();
    const mouse = event.pointerType === 'mouse' && !viewport.matches;
    const side = event.clientX > left + width / 2 ? 1 : -1;
    if (
      mouse &&
      event.target.closest('a, button') &&
      Math.min(right - event.clientX, event.clientX - left) > width * 0.055
    )
      return;
    drag = {
      id: event.pointerId,
      x: event.clientX,
      y: event.clientY,
      time: performance.now(),
      width,
      side,
      mouse,
    };
  }

  function pointerMove(event) {
    if (drag?.id !== event.pointerId) return;
    const dx = drag.x - event.clientX;
    const dy = Math.abs(event.clientY - drag.y);
    if (!drag.direction) {
      if (dy > 12 && dy > Math.abs(dx)) {
        drag = null;
        return;
      }
      if (Math.abs(dx) < 10) return;
      const direction = Math.sign(dx);
      const n = selected.value + direction;
      if ((drag.mouse && direction !== drag.side) || n !== clamp(n)) {
        drag = null;
        return;
      }
      pair.value.setPointerCapture(event.pointerId);
      drag.direction = direction;
      // A swipe still changes the chapter when motion is disabled.
      if (animate()) start(n, true);
    }
    if (event.cancelable) event.preventDefault();
    const distance = drag.width * (viewport.matches ? 0.67 : 0.84);
    drag.ratio = Math.max(0, Math.min(1, (drag.direction * dx) / distance));
    if (active) {
      active.ratio = drag.ratio;
      active.draw(drag.ratio);
    }
  }

  function release(event) {
    if (drag?.id !== event.pointerId) return;
    if (drag.direction) {
      const fast = performance.now() - drag.time < 320;
      suppressClickUntil = performance.now() + 240;
      const accept = event.type === 'pointerup' && drag.ratio > (fast ? 0.068 : 0.32);
      if (active) play(accept, accept);
      else if (accept) settle(selected.value + drag.direction, true);
    }
    drag = null;
  }

  function guardClick(event) {
    if (event.detail && performance.now() < suppressClickUntil && pair.value.contains(event.target)) {
      event.preventDefault();
      event.stopPropagation();
    }
  }

  function restore() {
    if (location.pathname === path) turn(hashPage(), null, false);
  }

  function resize() {
    if (!active) {
      drag = null;
      return;
    }
    if (
      !animate() ||
      active.mobile !== viewport.matches ||
      Math.abs(pair.value.getBoundingClientRect().width - active.width * 2) > 2
    ) {
      if (active.finish) active.finish();
      else settle(active.from);
    }
  }

  const listeners = [
    ['pointermove', pointerMove],
    ['pointerup', release],
    ['pointercancel', release],
    ['popstate', restore],
    ['hashchange', restore],
    ['resize', resize],
  ];
  onMounted(() => {
    path = location.pathname;
    viewport = matchMedia('(max-width: 750px)');
    reduced = matchMedia('(prefers-reduced-motion: reduce)');
    settle(hashPage());
    for (const [name, fn] of listeners) window.addEventListener(name, fn);
    reduced.addEventListener('change', resize);
    document.addEventListener('visibilitychange', resize);
  });
  watch(pageMotion, resize);
  onBeforeUnmount(() => {
    stop();
    for (const [name, fn] of listeners) window.removeEventListener(name, fn);
    reduced?.removeEventListener('change', resize);
    document.removeEventListener('visibilitychange', resize);
  });

  return { pair, overlay, bookmarks, left, right, selected, turn, keydown, pointerDown, guardClick };
}
