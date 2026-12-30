import { appName, basePath, siteUrl } from './shared';

export const siteTitle = 'ytdlpd: a native desktop downloader for yt-dlp';
export const siteDescription =
  'Paste a link, pick a preset, get a correctly named file. A native desktop app for anything yt-dlp supports, on Windows, macOS and Linux.';

/** Absolute URL of a site path ("/docs"), base path included. */
export const absUrl = (path: string) => `${siteUrl}${basePath}${path}`;

const image = (url: string, alt: string) => [
  { property: 'og:image', content: url },
  { property: 'og:image:width', content: '1200' },
  { property: 'og:image:height', content: '630' },
  { property: 'og:image:alt', content: alt },
  { name: 'twitter:image', content: url },
  { name: 'twitter:image:alt', content: alt },
  { name: 'twitter:image:width', content: '1200' },
  { name: 'twitter:image:height', content: '630' },
];

const card = (title: string, description: string) => [
  { property: 'og:title', content: title },
  { property: 'og:description', content: description },
  { property: 'og:site_name', content: appName },
  { name: 'twitter:card', content: 'summary_large_image' },
  { name: 'twitter:title', content: title },
  { name: 'twitter:description', content: description },
];

/** The landing page's tags, also on 404.html. */
export const homeSeo = () => [
  ...card(siteTitle, siteDescription),
  { property: 'og:locale', content: 'en_US' },
  { property: 'og:type', content: 'website' },
  ...image(absUrl('/og.png'), siteTitle),
];

export const docsSeo = (page: { title: string; description?: string; url: string; slugs: string[] }) => {
  const description = page.description ?? siteDescription;
  return [
    { title: `${page.title} | ${appName}` },
    { name: 'description', content: description },
    ...card(page.title, description),
    { property: 'og:url', content: absUrl(page.url) },
    { property: 'og:type', content: 'article' },
    ...image(absUrl(`/${['og', 'docs', ...page.slugs, 'og.png'].join('/')}`), page.title),
  ];
};
