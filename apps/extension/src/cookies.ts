/** The browser's cookies for one clicked link, as Netscape text, sealed so that only the paired app can read them. */

/** `chrome`, or a fake in tests. */
export type CookieApi = Pick<typeof chrome, "tabs" | "cookies">;

/** More text than this would not fit the app's 64 KiB frame once sealed: the add goes without cookies. */
export const MAX_TEXT = 40 * 1024;

/** yt-dlp signs in to YouTube with the youtube.com cookies, a short link has none of its own. */
const signInUrl = (url: string) => (/^(www\.)?youtu\.be$/.test(new URL(url).hostname) ? "https://www.youtube.com/" : url);

/** The cookies `url` would get in tab `tabId`'s own store (a private window or container has its own). Throws when the store is unknown. */
export async function cookieText(api: CookieApi, url: string, tabId: number): Promise<string> {
  // Firefox names the store on the tab, Chrome lists the tabs of each store
  const storeId: string | undefined = (await api.tabs.get(tabId)).cookieStoreId
    ?? (await api.cookies.getAllCookieStores()).find((s: { tabIds: number[] }) => s.tabIds.includes(tabId))?.id;
  // without a storeId getAll would answer from the normal profile
  if (!storeId) throw Object.assign(new Error(), { name: "NoCookieStore" });
  let text = "";
  for (const c of await api.cookies.getAll({ url: signInUrl(url), storeId })) {
    if (!c.name || [c.domain, c.path, c.name, c.value].some((s: string) => /[\t\r\n]/.test(s))) continue;
    text += [c.domain, c.hostOnly ? "FALSE" : "TRUE", c.path, c.secure ? "TRUE" : "FALSE", c.session ? 0 : Math.floor(c.expirationDate), c.name, c.value].join("\t") + "\n";
  }
  return text;
}

const bytes = (b64: string) => Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));

/** base64(nonce + ciphertext + tag), AES-256-GCM, bound to `url` as it stands in the frame. */
export async function seal(text: string, url: string, key: string, iv = crypto.getRandomValues(new Uint8Array(12))): Promise<string> {
  const raw = bytes(key);
  // importKey would take 16 bytes as AES-128
  if (raw.length !== 32) throw new RangeError();
  const enc = new TextEncoder();
  const k = await crypto.subtle.importKey("raw", raw, "AES-GCM", false, ["encrypt"]);
  const sealed = new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: enc.encode(url) }, k, enc.encode(text)));
  let bin = "";
  for (const part of [iv, sealed]) for (const b of part) bin += String.fromCharCode(b);
  return btoa(bin);
}
