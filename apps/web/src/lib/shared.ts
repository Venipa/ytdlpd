export const appName = 'ytdlpd';
export const docsRoute = '/docs';

// Set from site.config.mjs by vite.config.ts.
export const basePath: string = import.meta.env.VITE_BASE_PATH;
export const repo: string = import.meta.env.VITE_SITE_REPO;
export const siteUrl: string = import.meta.env.VITE_SITE_URL;
export const repoUrl = `https://github.com/${repo}`;
export const changelogUrl = `${repoUrl}/releases`;
