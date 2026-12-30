import { mkdir } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { tanstackStart } from '@tanstack/react-start/plugin/vite';
import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { fumadocsMdx } from 'fumadocs-mdx/vite';
import { imageSize } from 'image-size';
import { defineConfig, runnerImport, type Plugin } from 'vite';
import { basePath, repo, siteUrl } from './site.config.mjs';

export type SizedImage = { src: string; width: number; height: number };

// A screenshot import gives its URL and size, so every <img> reserves its space.
function sizedShots(): Plugin {
  return {
    name: 'ytdlpd:sized-shots',
    enforce: 'pre',
    async load(id) {
      if (!/[\\/]assets[\\/]shots[\\/][^?]+\.webp$/.test(id)) return;
      const { width, height } = imageSize(await Bun.file(id).bytes());
      return `import src from ${JSON.stringify(`${id}?url`)};
export default { src, width: ${width}, height: ${height} };`;
    },
  };
}

// Prerender stores responses as text, which corrupts images, so the link preview cards are written into public/.
function ogImages(): Plugin {
  let done = false;

  return {
    name: 'ytdlpd:og-images',
    apply: 'build',
    async buildStart() {
      if (done) return;
      done = true;
      const load = async <T,>(file: string) =>
        (
          await runnerImport<T>(file, {
            plugins: [fumadocsMdx(), sizedShots()],
            resolve: { tsconfigPaths: true },
            define: env,
          })
        ).module;
      const { ogImage } = await load<typeof import('./src/lib/og')>('./src/lib/og.tsx');
      const { source } = await load<typeof import('./src/lib/source')>('./src/lib/source.ts');
      const write = async (url: string, image: Response) => {
        const file = join(process.cwd(), 'public', url);
        await mkdir(dirname(file), { recursive: true });
        await Bun.write(file, await image.arrayBuffer());
      };
      const address = (path: string) => `${siteUrl}${basePath}${path}`.replace(/^https?:\/\//, '');

      await write(
        'og.png',
        await ogImage({
          section: 'ytdlpd',
          title: 'Every download, kept in order.',
          description: 'A native desktop downloader for yt-dlp. Windows, macOS and Linux.',
          url: address(''),
          shot: 'downloads-dark',
        }),
      );
      // og/docs/<slug>/og.png, og/docs/og.png for the docs home
      for (const page of source.getPages()) {
        // the page's first screenshot, if it has one
        const mdx = await Bun.file(join(process.cwd(), 'content/docs', page.path)).text();
        await write(
          ['og', 'docs', ...page.slugs, 'og.png'].join('/'),
          await ogImage({
            section: 'ytdlpd docs',
            title: page.data.title,
            description: page.data.description,
            url: address(page.url),
            shot: /assets\/shots\/([\w-]+)\.webp/.exec(mdx)?.[1],
          }),
        );
      }
    },
  };
}

// staticFunctionMiddleware fetches its cached JSON from the domain root, which 404s under a base path.
function staticFnBasePath(): Plugin {
  const needle = 'return fetch(url, { method: "GET" })';

  return {
    name: 'ytdlpd:static-fn-base-path',
    enforce: 'pre',
    transform(code, id) {
      if (!id.includes('start-static-server-functions') || !code.includes('fetchItem')) return;
      if (!code.includes(needle)) {
        this.error('static function middleware changed: update staticFnBasePath in vite.config.ts');
      }
      return code.replace(needle, `return fetch(${JSON.stringify(basePath)} + url, { method: "GET" })`);
    },
  };
}

const env = {
  'import.meta.env.VITE_BASE_PATH': JSON.stringify(basePath),
  'import.meta.env.VITE_SITE_REPO': JSON.stringify(repo),
  'import.meta.env.VITE_SITE_URL': JSON.stringify(siteUrl),
};

export default defineConfig({
  base: `${basePath}/`,
  define: env,
  server: { port: 3000 },
  plugins: [
    sizedShots(),
    fumadocsMdx(),
    tailwindcss(),
    ogImages(),
    staticFnBasePath(),
    tanstackStart({
      // x.html, not x/index.html: GitHub Pages answers /x from it without a redirect.
      prerender: { enabled: true, crawlLinks: true, autoSubfolderIndex: false, failOnError: true, filter: (page) => !page.path.includes('#') },
      pages: ['/', '/docs', '/api/search', '/404'].map((path) => ({ path })),
    }),
    react(),
  ],
  resolve: {
    tsconfigPaths: true,
    alias: { tslib: 'tslib/tslib.es6.js' },
  },
});
