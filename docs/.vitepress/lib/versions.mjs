const releasePattern = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;

export function isRelease(version) {
  return typeof version === 'string' && releasePattern.test(version);
}

export function compareReleases(left, right) {
  for (const [index, part] of left.split('.').entries()) {
    const a = BigInt(part);
    const b = BigInt(right.split('.')[index]);
    if (a !== b) return a > b ? 1 : -1;
  }
  return 0;
}

export function versionBase(version) {
  if (version !== 'dev' && !isRelease(version)) throw new Error(`Invalid documentation version: ${version}`);
  return `/docs/${version}/`;
}

export function pageKey(path) {
  return path.replace(/^\/+/, '').replace(/(?:^|\/)index\.html$/, '').replace(/\/+$/, '');
}

export function hasEnLocale(pages) {
  return Boolean(pages && Object.hasOwn(pages, 'en'));
}

export function chapterTarget(index, current, language, hash = '', search = '') {
  const pages = index.pages;
  const key = pageKey(current).replace(/^(?:en|zh)(?:\/|$)/, '');
  const enPrefix = hasEnLocale(pages) ? 'en/' : '';
  const prefix = language === 'zh' ? 'zh/' : enPrefix;
  const localized = suffix => pageKey(prefix + suffix);
  const findPage = path => {
    if (Object.hasOwn(pages, path)) return path;
    if (Object.hasOwn(pages, path + '.html')) return path + '.html';
  };
  let reason = '';
  // A Studio fragment is an encoded project, not an anchor in the static page index.
  if (key === 'playground' && Object.hasOwn(pages, 'playground')) {
    return versionBase(index.version) + 'playground/' + search + hash;
  }
  let destination = findPage(localized(key));
  if (destination === undefined) {
    reason = 'page';
    const english = language === 'zh' ? findPage(pageKey(enPrefix + key)) : undefined;
    if (english !== undefined) {
      reason = 'language';
      destination = english;
    } else {
      const sections = key.split('/').slice(0, -1);
      while (sections.length && !Object.hasOwn(pages, localized(sections.join('/')))) sections.pop();
      destination = localized(sections.join('/'));
      if (!Object.hasOwn(pages, destination)) {
        destination = hasEnLocale(pages) ? 'en' : '';
      }
    }
  }
  let fragment = '';
  if (hash && reason !== 'page') {
    const raw = hash.replace(/^#/, '');
    let id = raw;
    try {
      id = decodeURIComponent(raw);
    } catch {
      // Malformed fragments fall back to their literal value.
    }
    // The task list heading used #app in earlier tutorial snapshots.
    const lesson = /^learn\/(window|state|collections|components|motion|storage|web)(?:\.html)?$/.test(key);
    if (lesson && pages[destination]?.includes('app')) {
      if (id === 'app' || id === 'task-list') {
        id = pages[destination].includes('task-list') ? 'task-list' : 'app';
      }
    }
    if (pages[destination]?.includes(id)) fragment = '#' + encodeURIComponent(id);
    else if (!reason) reason = 'anchor';
  }
  const file = destination && (destination.endsWith('.html') ? destination : destination + '/');
  const params = new URLSearchParams(search);
  params.delete('reading');
  params.delete('lang');
  if (reason) params.set('reading', reason);
  const query = params.size ? '?' + params : '';
  return versionBase(index.version) + file + query + fragment;
}
