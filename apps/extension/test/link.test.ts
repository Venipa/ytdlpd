import { describe, expect, test } from "bun:test";
import { linkTarget } from "../src/link";

const PAGE = "https://site.example/list";
const box = (width: number, height: number) => ({ width, height });
const L = "https://site.example/watch?v=1";

describe("linkTarget", () => {
  test("rich: a big thumbnail, or a big link without one", () => {
    expect(linkTarget(L, PAGE, box(300, 60), box(320, 180))).toEqual({ kind: "rich", thumb: true });
    expect(linkTarget(L, PAGE, box(260, 140))).toEqual({ kind: "rich", thumb: false });
    expect(linkTarget(L, PAGE, box(400, 200), box(60, 60))).toEqual({ kind: "rich", thumb: false });
  });
  test("small: 48x48 up to the rich size, on the thumbnail when there is one", () => {
    expect(linkTarget(L, PAGE, box(300, 70), box(120, 68))).toEqual({ kind: "small", thumb: true });
    expect(linkTarget(L, PAGE, box(48, 48))).toEqual({ kind: "small", thumb: false });
    expect(linkTarget(L, PAGE, box(239, 134))).toEqual({ kind: "small", thumb: false });
  });
  test("none: text links and tiny thumbnails", () => {
    expect(linkTarget(L, PAGE, box(200, 20))).toBeNull();
    expect(linkTarget(L, PAGE, box(300, 40), box(47, 47))).toBeNull();
    expect(linkTarget(L, PAGE, box(47, 200))).toBeNull();
  });
  test("none: the same page, with or without a fragment", () => {
    expect(linkTarget(PAGE, PAGE, box(400, 300))).toBeNull();
    expect(linkTarget(PAGE + "#top", PAGE, box(400, 300))).toBeNull();
    expect(linkTarget(L + "#t=5", PAGE, box(400, 300))).not.toBeNull();
  });
  test("none: a site's home page, which is where its logo links", () => {
    for (const h of ["https://www.youtube.com/", "https://www.youtube.com", "https://site.example/#top"]) {
      expect(linkTarget(h, PAGE, box(400, 300), box(120, 60))).toBeNull();
    }
    // the path is in the hash on some sites
    for (const h of ["https://site.example/?v=1", "https://music.163.com/#/song?id=17241424", "https://radiko.jp/#!/ts/INT/20240802151500"]) {
      expect(linkTarget(h, PAGE, box(400, 300))).not.toBeNull();
    }
  });
  test("none: menu pages yt-dlp takes for a stream or an image", () => {
    for (const h of ["https://www.twitch.tv/directory", "https://www.twitch.tv/directory/category/art", "https://kick.com/browse", "https://imgur.com/upload"]) {
      expect(linkTarget(h, PAGE, box(400, 300))).toBeNull();
    }
    for (const h of ["https://www.twitch.tv/directoryfan", "https://kick.com/someone", "https://nottwitch.tv/directory"]) {
      expect(linkTarget(h, PAGE, box(400, 300))).not.toBeNull();
    }
  });
  test("none: a picture in a post on X, and its short links, which hide where they go", () => {
    for (const h of ["https://x.com/nasa/status/17/photo/1", "https://twitter.com/nasa/status/17/photo/2", "https://mobile.x.com/i/web/status/17/photo/1", "https://t.co/AbC123"]) {
      expect(linkTarget(h, "https://x.com/home", box(500, 300), box(500, 300))).toBeNull();
    }
    for (const h of ["https://x.com/nasa/status/17", "https://x.com/nasa/status/17/video/1", "https://notx.com/a/status/17/photo/1", "https://pic.t.co.example/a"]) {
      expect(linkTarget(h, "https://x.com/home", box(500, 300), box(500, 300))).not.toBeNull();
    }
  });
  test("none: not http(s)", () => {
    for (const h of ["javascript:void(0)", "mailto:a@b.example", "data:text/html,x", "ftp://x.example/a", "", "not a url"]) {
      expect(linkTarget(h, PAGE, box(400, 300))).toBeNull();
    }
  });
  test("none: too long", () => {
    expect(linkTarget("https://a.example/" + "x".repeat(2100), PAGE, box(400, 300))).toBeNull();
  });
});
