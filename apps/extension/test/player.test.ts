import { expect, test } from "bun:test";
import { behind, closest, layerOf, postOf, stackAt } from "../src/player";

// bun test has no DOM: just enough of one for a player in a shadow root
const rect = (x: number, y: number, width: number, height: number) => ({ left: x, top: y, right: x + width, bottom: y + height, width, height });
function node(name: string, parent?: any, box = rect(0, 0, 1000, 1000), attrs: Record<string, string> = {}): any {
  const n: any = {
    name, parentElement: parent?.host ? null : (parent ?? null), root: parent?.host ? parent : parent?.root, baseURI: "https://www.reddit.com/",
    getRootNode: () => n.root, getBoundingClientRect: () => box, getAttribute: (k: string) => attrs[k] ?? null, querySelector: () => null,
    contains: (o: any) => { for (; o; o = o.parentElement) if (o === n) return true; return false; },
    closest: (sel: string) => { for (let o = n; o; o = o.parentElement) if (sel.split(", ").some((s) => s.split("[")[0] === o.name || (s.startsWith("[aria-modal") && o.name === "modal"))) return o; return null; },
  };
  return n;
}
const page = (videos: any[] = []): any => ({ querySelectorAll: () => videos });
const top = (doc: any, name = "body") => Object.assign(node(name), { root: doc });

function reddit() {
  const doc = page(), body = top(doc), post = node("shreddit-post", body, undefined, { permalink: "/r/aww/comments/a1/cat/" }), host = node("shreddit-player-2", post);
  const root: any = { host };
  host.shadowRoot = root;
  const video = node("video", root);
  doc.elementsFromPoint = () => [host, post, body];
  root.elementsFromPoint = () => [video, host, post, body]; // a shadow root names the elements around it as well
  return { doc, body, post, host, video };
}

test("a player inside a shadow root is found, and nothing twice", () => {
  const { doc, body, post, host, video } = reddit();
  expect(stackAt(doc, 1, 1).map((n: any) => n.name)).toEqual([video, host, post, body].map((n) => n.name));
});

test("a video in Reddit's player belongs to the post around it", () => {
  const { video, post } = reddit();
  expect(closest(video, "shreddit-post")).toBe(post);
  expect(postOf(video)).toBe("https://www.reddit.com/r/aww/comments/a1/cat/");
});

test("a video that takes no pointer is found by the player's box, not by the page's", () => {
  const videos: any[] = [], doc = page(videos), body = top(doc), box = rect(100, 100, 500, 300);
  const player = node("div", body, box), video = node("video", player, box), menu = node("nav", body);
  videos.push(video);
  expect(behind(player, 200, 200)).toBe(video);
  expect(behind(player, 700, 200)).toBeUndefined(); // beside it
  expect(behind(menu, 200, 200)).toBeUndefined(); // something else of the page lies over it
});

test("in a viewer over the page the whole layer counts as the player", () => {
  const videos: any[] = [], doc = page(videos), modal = node("modal", top(doc)), video = node("video", modal, rect(300, 300, 300, 200));
  videos.push(video);
  expect(layerOf(video)).toBe(modal);
  expect(behind(modal, 400, 400)).toBe(video);
});
