import { onBeforeUnmount, onMounted, shallowRef, watch } from 'vue';
import { pageMotion } from '../reading-motion';
import { handheldPose } from './handheld-geometry.js';

const home = handheldPose();
const responseMs = 82;
const clamp = (value) => Math.max(-1, Math.min(1, value));

export function useHandheldMotion(active) {
  const pose = shallowRef(home);
  let reduced;
  let frame = 0;
  let previous;
  let x = 0;
  let y = 0;
  let targetX = 0;
  let targetY = 0;

  function reset() {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    x = targetX = 0;
    y = targetY = 0;
    pose.value = home;
  }

  function move(now) {
    const blend = 1 - Math.exp(-Math.max(now - previous, 0) / responseMs);
    previous = now;
    x += (targetX - x) * blend;
    y += (targetY - y) * blend;
    if (Math.max(Math.abs(targetX - x), Math.abs(targetY - y)) < 0.001) {
      x = targetX;
      y = targetY;
      frame = 0;
    } else {
      frame = requestAnimationFrame(move);
    }
    pose.value = x || y ? handheldPose(x, y) : home;
  }

  // The pointer can move before the browser delivers a motion preference change.
  // Preserve that target when motion resumes, and stop immediately when it ends.
  function sync() {
    if (!active() || !pageMotion.value || reduced.matches || document.hidden) {
      reset();
      return;
    }
    if (frame || (x === targetX && y === targetY)) return;
    previous = performance.now();
    frame = requestAnimationFrame(move);
  }

  function follow(event) {
    if (event.pointerType !== 'mouse' || !active() || document.hidden) return;
    // Measure the stationary button even while the SVG is folding.
    const { left, top, width, height } = event.currentTarget.getBoundingClientRect();
    if (!width || !height) return;
    targetX = clamp((2 * (event.clientX - left)) / width - 1);
    targetY = clamp((2 * (event.clientY - top)) / height - 1);
    if (pageMotion.value && !reduced.matches) sync();
  }

  function center() {
    targetX = targetY = 0;
    sync();
  }

  watch([active, pageMotion], sync);
  onMounted(() => {
    reduced = matchMedia('(prefers-reduced-motion: reduce)');
    reduced.addEventListener('change', sync);
    document.addEventListener('visibilitychange', sync);
    window.addEventListener('blur', reset);
  });
  onBeforeUnmount(() => {
    reset();
    reduced?.removeEventListener('change', sync);
    document.removeEventListener('visibilitychange', sync);
    window.removeEventListener('blur', reset);
  });

  return { pose, follow, center };
}
