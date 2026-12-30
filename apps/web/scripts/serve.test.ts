import { describe, expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { resolveRequest } from './serve';
import { stripApp } from './static-404';

describe('resolveRequest', () => {
  test('answers like GitHub Pages', async () => {
    const root = mkdtempSync(join(tmpdir(), 'serve-'));
    try {
      for (const f of ['index.html', '404.html', 'docs.html', 'docs/tools.html', 'sub/index.html']) await Bun.write(join(root, f), f);
      const get = (path: string, base = '') => resolveRequest(root, path, base);
      expect(get('/')).toEqual({ file: join(root, 'index.html'), status: 200 });
      expect(get('/docs')).toEqual({ file: join(root, 'docs.html'), status: 200 });
      expect(get('/docs/tools')).toEqual({ file: join(root, 'docs', 'tools.html'), status: 200 });
      expect(get('/sub')).toEqual({ redirect: '/sub/' });
      expect(get('/nope')).toEqual({ file: join(root, '404.html'), status: 404 });
      expect(get('/..%2f..%2fx')).toEqual({ file: join(root, '404.html'), status: 404 });
      expect(get('/base/docs', '/base')).toEqual({ file: join(root, 'docs.html'), status: 200 });
      expect(get('/docs', '/base')).toEqual({ file: join(root, '404.html'), status: 404 });
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});

test('404.html loses the app scripts and keeps the rest', () => {
  const html = '<link rel="modulepreload" href="a.js"/><script>theme()</script><script class="$tsr">self.$_TSR={}</script><script type="module">import("a")</script><script src="b.js" defer></script>';
  expect(stripApp(html)).toBe('<script>theme()</script><script src="b.js" defer></script>');
});
