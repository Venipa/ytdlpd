import { createFileRoute } from '@tanstack/react-router';
import { NotFound } from '@/components/not-found';
import { homeSeo } from '@/lib/seo';

export const Route = createFileRoute('/404')({
  head: () => ({ meta: [...homeSeo(), { name: 'robots', content: 'noindex' }] }),
  component: NotFound,
});
