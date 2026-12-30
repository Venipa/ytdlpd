/** Who sent a runtime message, and which URLs the service worker may act on. URLs always come from the browser (sender), never from the message. */

export interface Sender { id?: string; url?: string; frameId?: number; tab?: { id?: number; url?: string } }

export const isHttp = (u?: string): u is string => {
  try { const p = new URL(u ?? "").protocol; return p === "http:" || p === "https:"; } catch { return false; }
};

/** Only our own extension (content scripts or pages) may talk to the worker. */
export const isOwn = (s: Sender, extId: string): boolean => s.id === extId;

/**
 * Our popup page: allowed to name a URL itself (it is the user's explicit "Download this page").
 * `popupUrl` is `chrome.runtime.getURL("popup.html")`: Firefox serves it from moz-extension://<uuid>/.
 */
export const isPopup = (s: Sender, extId: string, popupUrl: string): boolean =>
  isOwn(s, extId) && (s.url ?? "").startsWith(popupUrl);

/** A content script in a web page (has a tab and an http(s) frame URL). */
export const isContent = (s: Sender, extId: string): boolean =>
  isOwn(s, extId) && s.tab?.id !== undefined && isHttp(s.url);

/**
 * URLs to try for a content-script message, in order: the page of the `post` the video sits in, which the
 * page itself names and so must be on the frame's own site; the frame's URL; for a subframe the top URL as
 * well when the video covers at least half the viewport (`cover`) and the top URL is known.
 */
export function candidateUrls(s: Sender, cover: boolean, top: string | undefined, post?: string): string[] {
  const out: string[] = [];
  if (post && isHttp(s.url) && new URL(post).origin === new URL(s.url).origin) out.push(post);
  if (isHttp(s.url)) out.push(s.url);
  const topUrl = s.tab?.url ?? top;
  if (s.frameId !== 0 && cover && isHttp(topUrl) && topUrl !== s.url) out.push(topUrl);
  return out;
}
