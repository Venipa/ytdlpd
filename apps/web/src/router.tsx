import { createRouter } from '@tanstack/react-router';
import { NotFound } from '@/components/not-found';
import { RouteError } from '@/components/route-error';
import { basePath } from '@/lib/shared';
import { preloadDocsPage } from '@/lib/source';
import { routeTree } from './routeTree.gen';

export function getRouter() {
  return createRouter({
    routeTree,
    basepath: basePath || '/',
    defaultPreload: 'intent',
    scrollRestoration: true,
    hydrate: () => preloadDocsPage(window.location.pathname.slice(basePath.length).replace(/\/+$/, '')),
    defaultNotFoundComponent: NotFound,
    // every route gets its own boundary with this screen, the root included
    defaultErrorComponent: RouteError,
  });
}

declare module '@tanstack/react-router' {
  interface Register {
    router: ReturnType<typeof getRouter>;
  }
}
