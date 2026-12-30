// 404.html answers for every unknown address, so it cannot hydrate one route: the app's own scripts come out.
// The theme script and the analytics tag stay.
export const stripApp = (html: string) =>
  html
    .replace(/<link rel="modulepreload"[^>]*>/g, '')
    .replace(/<script\b[^>]*>[\s\S]*?<\/script>/g, (tag) =>
      /^<script[^>]*type="module"|\$_TSR|\$tsr/.test(tag) ? '' : tag,
    );

if (import.meta.main) {
  const file = Bun.file(`${import.meta.dir}/../dist/client/404.html`);
  await Bun.write(file, stripApp(await file.text()));
}
