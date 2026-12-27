import DefaultTheme from 'vitepress/theme-without-fonts';
import { defineAsyncComponent, h, reactive } from 'vue';
import { workspaceSettings } from './tutorial-runtime';
import VersionBar from './VersionBar.vue';
import ManualReader from './manual/ManualReader.vue';
import LocaleRedirect from './LocaleRedirect.vue';
import { installReadingMotion } from './reading-motion';
import { setupPreferences } from './site-preferences';
import lightMark from '../../assets/logo-light.svg?url';
import darkMark from '../../assets/logo-dark.svg?url';
import '../../../gallery/web/site-chrome.css';
import './style.css';
import './tuning-benchmark.css';
import '../../../gallery/web/device-frame.css';
import './workspace.css';
import './navigation.css';

export default {
  extends: DefaultTheme,
  setup: setupPreferences,
  enhanceApp({ app, router }) {
    app.provide(workspaceSettings, reactive({ mode: 'split', split: 50, width: '', height: '' }));
    if (!import.meta.env.SSR) installReadingMotion(router);
    app.component('ManualReader', ManualReader);
    app.component('LocaleRedirect', LocaleRedirect);
    const TutorialWorkspace = defineAsyncComponent(() => import('./TutorialWorkspace.vue'));
    app.component('TutorialWorkspace', TutorialWorkspace);
    app.component('MiruiSnippet', TutorialWorkspace);
    app.component('ArchFlow', defineAsyncComponent(() => import('./ArchFlow.vue')));
    app.component('FeatureConfigurator', defineAsyncComponent(() => import('./FeatureConfigurator.vue')));
    app.component('ThemeTokenStudio', defineAsyncComponent(() => import('./ThemeTokenStudio.vue')));
    app.component('MirvmPlayground', defineAsyncComponent(() => import('./MirvmPlayground.vue')));
    app.component('TuningBenchmark', defineAsyncComponent(() => import('./TuningBenchmark.vue')));
  },
  Layout() {
    return h(DefaultTheme.Layout, null, {
      'nav-bar-title-before': () => [
        h('img', { class: 'manual-brand light-only', src: lightMark, alt: 'Mirui Docs', width: 77, height: 26 }),
        h('img', { class: 'manual-brand dark-only', src: darkMark, alt: 'Mirui Docs', width: 77, height: 26 }),
      ],
      'nav-bar-content-after': () => h(VersionBar),
    });
  },
};
