import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { cookieText, seal } from "../src/cookies";

/** Made with WebCrypto, the app's tests open the same one. */
const VECTOR = {
  key: "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
  iv: "oKGio6Slpqeoqaqr",
  url: "https://www.youtube.com/watch?v=a1b2c3&t=1",
  text: ".youtube.com\tTRUE\t/\tTRUE\t1900000000\tSID\tsécret-1\nwww.youtube.com\tFALSE\t/\tTRUE\t0\tsess\tx=y\n",
  sealed: "oKGio6SlpqeoqaqryGETWDG+YNpMBui+Di6SizWldhnG5RcplT8ftk+bRTHiRnf2/GsXNCxfrat7H/fUdhExPxX+YxE0Kn48wV7m39m1wy589qHp2+urStqLxYrEeM7XtsjhR5d/ylXkdWIQ5znNlo6sALf85g==",
};

const cookie = (o: object) => ({ domain: ".youtube.com", hostOnly: false, path: "/", secure: true, session: false, expirationDate: 1900000000.75, name: "SID", value: "v", ...o });

/** chrome.tabs + chrome.cookies: tab 1 is normal, tab 2 private, tab 3 in no store. */
export function fakeApi(jar: Record<string, object[]>, firefox = false) {
  const asked: any[] = [];
  return {
    asked,
    tabs: { get: async (id: number) => (firefox && id !== 3 ? { id, cookieStoreId: id === 2 ? "private" : "normal" } : { id }) },
    cookies: {
      getAllCookieStores: async () => [{ id: "normal", tabIds: [1] }, { id: "private", tabIds: [2] }],
      getAll: async (q: { url: string; storeId: string }) => { asked.push(q); return jar[q.storeId] ?? []; },
    },
  };
}

test("seal matches the fixed vector", async () => {
  const iv = Uint8Array.from(atob(VECTOR.iv), (c) => c.charCodeAt(0));
  expect(await seal(VECTOR.text, VECTOR.url, VECTOR.key, iv)).toBe(VECTOR.sealed);
});

test("seal uses a fresh iv and refuses a key that is not 32 bytes", async () => {
  expect(await seal("a", "u", VECTOR.key)).not.toBe(await seal("a", "u", VECTOR.key));
  await expect(seal("a", "u", btoa("0123456789abcdef"))).rejects.toThrow();
});

test("seal takes the largest text", async () => {
  expect((await seal("x".repeat(40 * 1024), "u", VECTOR.key)).length).toBeGreaterThan(54000);
});

test("Netscape lines: domain flag, expiry floored or 0, unusable cookies skipped", async () => {
  const api = fakeApi({
    normal: [
      cookie({}),
      cookie({ domain: "www.youtube.com", hostOnly: true, secure: false, session: true, expirationDate: undefined, name: "sess", value: "x=y" }),
      cookie({ name: "" }),
      cookie({ name: "a\tb" }),
      cookie({ value: "a\nb" }),
      cookie({ path: "/\r" }),
      cookie({ domain: ".y\n.com" }),
    ],
  });
  expect(await cookieText(api, "https://www.youtube.com/watch?v=1", 1)).toBe(
    ".youtube.com\tTRUE\t/\tTRUE\t1900000000\tSID\tv\nwww.youtube.com\tFALSE\t/\tFALSE\t0\tsess\tx=y\n",
  );
  expect(api.asked).toEqual([{ url: "https://www.youtube.com/watch?v=1", storeId: "normal" }]);
});

test("a youtu.be link asks for youtube.com", async () => {
  const api = fakeApi({});
  await cookieText(api, "https://youtu.be/abc?t=1", 1);
  await cookieText(api, "https://notyoutu.be/abc", 1);
  expect(api.asked.map((q) => q.url)).toEqual(["https://www.youtube.com/", "https://notyoutu.be/abc"]);
});

for (const firefox of [false, true]) {
  test(`${firefox ? "Firefox" : "Chrome"}: the tab's own store, and no store means no getAll`, async () => {
    const api = fakeApi({ normal: [cookie({ value: "normal" })], private: [cookie({ value: "private" })] }, firefox);
    expect(await cookieText(api, "https://youtube.com/x", 2)).toContain("\tprivate\n");
    expect(api.asked.map((q) => q.storeId)).toEqual(["private"]);
    await expect(cookieText(api, "https://youtube.com/x", 3)).rejects.toThrow();
    expect(api.asked.length).toBe(1);
  });
}

test("the manifest lets the extension read cookies, and both versions agree", () => {
  const root = join(import.meta.dir, "..");
  const m = JSON.parse(readFileSync(join(root, "manifest.chrome.json"), "utf8"));
  expect(m.permissions).toContain("cookies");
  expect(m.host_permissions).toEqual(["<all_urls>"]);
  expect(m.version).toBe(JSON.parse(readFileSync(join(root, "package.json"), "utf8")).version);
});
