// These two functions also run inline before VitePress mounts. Keep them self-contained.
export function preferredLanguage(win) {
  let language;
  try {
    language = win.localStorage.getItem('mirui-language');
  } catch {}
  if (language === 'zh' || language === 'en') return language;
  return /^zh\b/i.test(win.navigator.language) ? 'zh' : 'en';
}

export function paintTheme(win, choice) {
  if (choice === undefined) {
    try {
      choice = win.localStorage.getItem('mirui-theme');
    } catch {}
  }
  const dark =
    choice === 'dark' || (choice !== 'light' && win.matchMedia('(prefers-color-scheme: dark)').matches);
  const root = win.document.documentElement;
  root.classList.toggle('dark', dark);
  root.dataset.theme = dark ? 'dark' : 'light';
  return dark;
}

export function observeAppearance(win, update) {
  const media = win.matchMedia('(prefers-color-scheme: dark)');
  let choice;
  const sync = () => update(paintTheme(win, choice));
  function restore(event) {
    if (event.key && event.key !== 'mirui-theme') return;
    if (event.type === 'pageshow' && !event.persisted) return;
    // Keep an in-memory selection if the browser denies access on restore.
    try {
      choice = win.localStorage.getItem('mirui-theme');
    } catch {}
    sync();
  }

  sync();
  media.addEventListener('change', sync);
  win.addEventListener('storage', restore);
  win.addEventListener('pageshow', restore);
  return {
    select(dark) {
      // An explicit selection must survive a subsequent OS appearance change.
      choice = dark ? 'dark' : 'light';
      try {
        win.localStorage.setItem('mirui-theme', choice);
        win.localStorage.setItem('vitepress-theme-appearance', choice);
      } catch {}
      sync();
    },
    dispose() {
      media.removeEventListener('change', sync);
      win.removeEventListener('storage', restore);
      win.removeEventListener('pageshow', restore);
    },
  };
}
