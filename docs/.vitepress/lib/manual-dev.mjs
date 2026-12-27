import { createReadStream, existsSync } from 'node:fs';
import { join } from 'node:path';
import { terminalAssets } from './gallery-assets.mjs';

// During development VitePress serves just one locale pair. Expose the
// same small set of Gallery assets that a combined deployment provides.
export function manualDev(directory) {
  return {
    name: 'mirui-manual-assets',
    apply: 'serve',
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        if (!['GET', 'HEAD'].includes(req.method)) return next();
        const path = req.url.split('?')[0];
        // The dev shell requests its icon before VitePress has set the page head.
        if (path === '/favicon.ico') {
          res.writeHead(302, { Location: `${server.config.base}play/favicon.svg` });
          return res.end();
        }
        if (path === '/docs/gallery.json') {
          res.setHeader('Content-Type', 'application/json');
          return res.end(JSON.stringify(terminalAssets(directory)));
        }
        if (
          !/^\/(?:demo-previews\/(?:dark|light)\/(?:workbench|tui_(?:ops|workbench|editor|agent))\.webp|tui-terminal\/tui-terminal\.(?:css|js)|gallery-web-[a-f0-9]+(?:\.js|_bg\.wasm))$/.test(
            path,
          )
        )
          return next();
        const file = join(directory, path);
        if (!existsSync(file)) return next();
        const types = {
          webp: 'image/webp',
          js: 'text/javascript',
          css: 'text/css',
          wasm: 'application/wasm',
        };
        res.setHeader('Content-Type', types[path.split('.').pop()]);
        createReadStream(file).on('error', next).pipe(res);
      });
    },
  };
}
