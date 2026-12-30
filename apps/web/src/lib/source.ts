import { loader } from 'fumadocs-core/source';
import { defineDocs } from 'fumadocs-mdx/macro';
import { metaSchema, pageSchema } from 'fumadocs-core/source/schema';
import { docsRoute } from './shared';

const docs = defineDocs({
  dir: 'content/docs',
  // async: each page's content is its own chunk, loaded when the page is opened
  docs: { schema: pageSchema, async: true },
  meta: { schema: metaSchema },
});

export const source = loader({
  baseUrl: docsRoute,
  source: docs.toFumadocsSource(),
});

/**
 * Loads the MDX of the docs page at a browser path such as /docs/tools. Awaited before hydration: a page that
 * suspends while hydrating is rendered again from scratch.
 */
export async function preloadDocsPage(path: string) {
  if (path !== docsRoute && !path.startsWith(`${docsRoute}/`)) return;
  const slugs = path.slice(docsRoute.length).split('/').filter(Boolean);
  // a failed chunk shows up when the page renders; hydration itself must go on
  await source.getPage(slugs)?.data.preload().catch(() => undefined);
}
