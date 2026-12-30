import type { ErrorComponentProps } from '@tanstack/react-router';

export function RouteError({ error }: ErrorComponentProps) {
  console.error(error);

  return (
    <div role="alert" className="flex flex-1 flex-col items-center justify-center gap-4 px-4 py-24 text-center">
      <h1 className="text-xl font-semibold">Something went wrong</h1>
      <p className="text-fd-muted-foreground">This page failed to load.</p>
      <button
        type="button"
        className="min-h-11 rounded-md bg-fd-primary px-4 text-sm font-medium text-fd-primary-foreground"
        // a reload, not reset(): the browser keeps a failed chunk import failed for the life of the page
        onClick={() => window.location.reload()}
      >
        Retry
      </button>
    </div>
  );
}
