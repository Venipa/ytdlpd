interface ImportMetaEnv {
  readonly VITE_BASE_PATH: string;
  readonly VITE_SITE_REPO: string;
  readonly VITE_SITE_URL: string;
}

declare module '*.webp' {
  const image: import('../vite.config').SizedImage;
  export default image;
}
