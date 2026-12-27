import { computed, onBeforeUnmount, onMounted, provide, watch } from 'vue';
import { dataSymbol, useData } from 'vitepress';
import { observeAppearance, preferredLanguage } from '../lib/preferences.mjs';
import { setStudioLang, studioLang } from './mirvm-studio';

export function setupPreferences() {
  const data = useData();
  const studio = computed(() => data.page.value.relativePath === 'playground/index.md');

  // Studio shares a single URL across languages. Localize the whole layout, including
  // the search index, logo link and mobile menu, without remounting the editor.
  const localeIndex = computed(() => (studio.value ? studioLang.value : data.localeIndex.value));
  const site = computed(() => {
    const current = data.site.value;
    if (!studio.value) return current;
    const locale = current.locales[localeIndex.value];
    return {
      ...current,
      localeIndex: localeIndex.value,
      lang: locale.lang,
      themeConfig: { ...current.themeConfig, ...locale.themeConfig },
    };
  });
  const lang = computed(() => site.value.lang);
  const theme = computed(() => site.value.themeConfig);
  let appearance;
  const isDark = computed({
    get: () => data.isDark.value,
    set: (value) => appearance.select(value),
  });
  provide(dataSymbol, { ...data, site, theme, localeIndex, lang, isDark });

  if (import.meta.env.SSR) return;
  appearance = observeAppearance(window, (dark) => {
    data.isDark.value = dark;
  });
  onBeforeUnmount(() => {
    appearance.dispose();
    window.removeEventListener('pageshow', restoreLanguage);
  });

  function rememberLanguage() {
    const locale = localeIndex.value;
    if (locale !== 'en' && locale !== 'zh') return;
    // A missing translation can display English while the requested locale is Chinese.
    const fallback =
      !studio.value && new URLSearchParams(location.search).get('reading') === 'language';
    setStudioLang(fallback ? 'zh' : locale);
  }

  function restoreLanguage(event) {
    if (event && !event.persisted) return;
    if (studio.value) studioLang.value = preferredLanguage(window);
    else rememberLanguage();
  }

  onMounted(() => {
    // A cached document resumes without a route change. On in-app navigation,
    // keep the originating page's language even if another tab has changed it.
    restoreLanguage();
    window.addEventListener('pageshow', restoreLanguage);
    watch(data.page, rememberLanguage);

    // VitePress writes the URL locale to the root element during navigation.
    watch(
      [data.lang, lang],
      () => {
        document.documentElement.lang = lang.value;
      },
      { immediate: true, flush: 'post' },
    );
  });
}
