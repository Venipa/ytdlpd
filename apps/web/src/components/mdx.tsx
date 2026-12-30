import defaultMdxComponents from 'fumadocs-ui/mdx';
import type { MDXComponents } from 'mdx/types';
import type { ComponentProps, ReactNode } from 'react';
import type { SizedImage } from '../../vite.config';
import { repoUrl } from '@/lib/shared';

// Links into the GitHub repository, so the repo name lives only in site.config.mjs.
function Repo({ path = '', children }: { path?: string; children: ReactNode }) {
  return <a href={repoUrl + path}>{children}</a>;
}

// Screenshots arrive as imports carrying their size (see vite.config.ts), so the page does not shift when they load.
function Img({ src, ...props }: ComponentProps<'img'>) {
  const image = src as unknown as SizedImage;
  return <defaultMdxComponents.img {...props} {...image} loading="lazy" decoding="async" />;
}

export function getMDXComponents(components?: MDXComponents) {
  return {
    ...defaultMdxComponents,
    img: Img,
    Repo,
    ...components,
  } satisfies MDXComponents;
}

export const useMDXComponents = getMDXComponents;

declare global {
  type MDXProvidedComponents = ReturnType<typeof getMDXComponents>;
}
