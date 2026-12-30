import { createFileRoute, notFound, rootRouteId } from '@tanstack/react-router';
import { createServerFn } from '@tanstack/react-start';
import { staticFunctionMiddleware } from '@tanstack/start-static-server-functions';
import { DocsBody, DocsDescription, DocsPage, DocsTitle } from 'fumadocs-ui/layouts/docs/page';
import { Suspense, use } from 'react';
import { useMDXComponents } from '@/components/mdx';
import { docsSeo } from '@/lib/seo';
import { source } from '@/lib/source';

const loadPage = createServerFn({ method: 'GET' })
  .validator((slugs: string[]) => slugs)
  .middleware([staticFunctionMiddleware])
  .handler(async ({ data: slugs }) => {
    const page = source.getPage(slugs);
    if (!page) throw notFound();
    const { title, description, full } = page.data;
    return { url: page.url, slugs: page.slugs, title, description, full };
  });

export const Route = createFileRoute('/docs/$')({
  component: Page,
  loader: async ({ params }) => {
    const slugs = params._splat?.split('/').filter(Boolean) ?? [];
    // an unknown address has no prerendered data file to fetch, so it is turned away before the call
    // the root's not-found screen, not one inside the docs layout: the same as 404.html
    if (!source.getPage(slugs)) throw notFound({ routeId: rootRouteId });
    const data = await loadPage({ data: slugs });
    await source.getPage(slugs)?.data.preload();
    return data;
  },
  head: ({ loaderData }) => (loaderData ? { meta: docsSeo(loaderData) } : {}),
});

function Content({ slugs, title, description, full }: ReturnType<typeof Route.useLoaderData>) {
  const page = source.getPage(slugs);
  if (!page) throw new Error(`unknown page: ${slugs.join('/')}`);

  const { toc } = use(page.data.load());
  const MDX = page.data.body;

  return (
    <DocsPage toc={toc} full={full}>
      <DocsTitle>{title}</DocsTitle>
      <DocsDescription>{description}</DocsDescription>
      <DocsBody>
        <MDX components={useMDXComponents()} />
      </DocsBody>
    </DocsPage>
  );
}

function Page() {
  return (
    <Suspense>
      <Content {...Route.useLoaderData()} />
    </Suspense>
  );
}
