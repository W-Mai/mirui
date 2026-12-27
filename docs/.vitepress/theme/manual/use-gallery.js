import { onMounted, shallowRef } from 'vue';

// A standalone copy of the manual can link to the demos without shipping
// another copy of the Gallery Wasm in each documentation snapshot.
export function useGallery() {
  const assets = shallowRef();
  onMounted(async () => {
    try {
      const response = await fetch('/docs/gallery.json', { cache: 'no-cache' });
      const pair = response.ok && (await response.json());
      if (
        /^\/gallery-web-[a-f0-9]+\.js$/.test(pair?.module) &&
        /^\/gallery-web-[a-f0-9]+_bg\.wasm$/.test(pair?.wasm)
      ) {
        assets.value = pair;
        return;
      }
    } catch {
      // Local documentation can also be served without a Gallery.
    }
    assets.value = null;
  });
  return assets;
}
