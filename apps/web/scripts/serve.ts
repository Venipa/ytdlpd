// Serves dist/client under the site base path, like GitHub Pages: bun scripts/serve.ts [port] [dir]
import { statSync } from 'node:fs';
import { join, resolve, sep } from 'node:path';
import { basePath } from '../site.config.mjs';

const isFile = (path: string) => statSync(path, { throwIfNoEntry: false })?.isFile() ?? false;

/** What GitHub Pages answers for a path: a file, a redirect to the folder, or 404.html. */
export function resolveRequest(root: string, pathname: string, base: string): { file: string; status: 200 | 404 } | { redirect: string } {
  const missing = { file: join(root, '404.html'), status: 404 as const };
  if (base && pathname === base) return { redirect: `${base}/` };
  if (!pathname.startsWith(`${base}/`)) return missing;

  const target = resolve(root, `.${decodeURIComponent(pathname.slice(base.length))}`);
  if (target !== resolve(root) && !target.startsWith(resolve(root) + sep)) return missing;
  if (pathname.endsWith('/')) {
    const index = join(target, 'index.html');
    return isFile(index) ? { file: index, status: 200 } : missing;
  }
  if (isFile(target)) return { file: target, status: 200 };
  if (isFile(`${target}.html`)) return { file: `${target}.html`, status: 200 };
  return isFile(join(target, 'index.html')) ? { redirect: `${pathname}/` } : missing;
}

if (import.meta.main) {
  const root = resolve(process.argv[3] ?? join(import.meta.dir, '../dist/client'));
  const server = Bun.serve({
    port: Number(process.argv[2] ?? 4173),
    fetch(request) {
      const found = resolveRequest(root, new URL(request.url).pathname, basePath);
      if ('redirect' in found) return Response.redirect(found.redirect, 301);
      return new Response(Bun.file(found.file), { status: found.status });
    },
  });
  console.log(`http://localhost:${server.port}${basePath}/`);
}
