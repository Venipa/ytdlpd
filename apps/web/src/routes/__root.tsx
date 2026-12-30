import { CatchBoundary, createRootRoute, HeadContent, Outlet, Scripts } from '@tanstack/react-router';
import type { SharedProps } from 'fumadocs-ui/contexts/search';
import { RootProvider } from 'fumadocs-ui/provider/tanstack';
import { lazy, Suspense } from 'react';
import medium from '../../../desktop/assets/fonts/IBMPlexSans-Medium.ttf?url';
import regular from '../../../desktop/assets/fonts/IBMPlexSans-Regular.ttf?url';
import semibold from '../../../desktop/assets/fonts/IBMPlexSans-SemiBold.ttf?url';
import { siteDescription, siteTitle } from '@/lib/seo';
import { appName, basePath } from '@/lib/shared';
import appCss from '@/styles/app.css?url';

const SearchDialog = lazy(() => import('@/components/search'));

// The dialog's triggers need it mounted, so it is rendered closed too; its code is a separate chunk.
function BoundedSearchDialog(props: SharedProps) {
  return (
    <CatchBoundary
      getResetKey={() => String(props.open)}
      onCatch={(error) => console.error(error)}
      errorComponent={({ reset }) =>
        props.open ? (
          <div role="alert" className="fixed inset-x-4 top-4 z-50 mx-auto max-w-sm rounded-md border bg-fd-popover p-4 text-sm">
            Search failed to load.{' '}
            <button type="button" className="underline" onClick={reset}>
              Retry
            </button>{' '}
            <button type="button" className="underline" onClick={() => props.onOpenChange(false)}>
              Close
            </button>
          </div>
        ) : null
      }
    >
      <Suspense>
        <SearchDialog {...props} />
      </Suspense>
    </CatchBoundary>
  );
}

export const Route = createRootRoute({
  head: () => ({
    meta: [
      { title: siteTitle },
      { name: 'description', content: siteDescription },
      { name: 'application-name', content: appName },
      { name: 'keywords', content: 'yt-dlp,video downloader,audio downloader,desktop app,Windows,macOS,Linux' },
      { name: 'format-detection', content: 'telephone=no, address=no, email=no' },
    ],
    links: [
      ...[medium, regular, semibold].map((href) => ({ rel: 'preload', as: 'font', type: 'font/ttf', crossOrigin: 'anonymous' as const, href })),
      { rel: 'stylesheet', href: appCss },
      { rel: 'icon', href: `${basePath}/icon.svg`, sizes: 'any', type: 'image/svg+xml' },
    ],
    scripts: import.meta.env.PROD ? [{ src: 'https://rybbit.venipa.net/api/script.js?siteId=3', defer: true }] : [],
  }),
  component: RootComponent,
});

function RootComponent() {
  return (
    <html lang="en" suppressHydrationWarning>
      <head>
        <meta charSet="utf-8" />
        {/* cover lets env(safe-area-inset-bottom) reach the phone tab bar. */}
        <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover" />
        <meta name="color-scheme" content="light dark" />
        {/* written here: HeadContent keeps one meta per name */}
        <meta name="theme-color" content="#f2ede3" media="(prefers-color-scheme: light)" />
        <meta name="theme-color" content="#15130f" media="(prefers-color-scheme: dark)" />
        <HeadContent />
      </head>
      <body className="flex min-h-screen flex-col">
        <RootProvider search={{ SearchDialog: BoundedSearchDialog }} theme={{ defaultTheme: 'dark', enableSystem: false }}>
          <Outlet />
        </RootProvider>
        <Scripts />
      </body>
    </html>
  );
}
