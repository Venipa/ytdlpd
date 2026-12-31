/** Finding the player under the pointer: sites build theirs in shadow roots, or let only the layers around the video take the pointer. */

/** Everything at a point, topmost first. The page's own list stops at the host of a shadow root, so that is asked for its inside. */
export function stackAt(root: Document | ShadowRoot, x: number, y: number): Element[] {
  // a shadow root names the elements around it as well
  return root.elementsFromPoint(x, y).filter((n) => n.getRootNode() === root).flatMap((n) => (n.shadowRoot ? [...stackAt(n.shadowRoot, x, y), n] : [n]));
}

/** `Element.closest` that also climbs out of shadow roots. */
export function closest(n: Element, sel: string): Element | null {
  const host = (n.getRootNode() as ShadowRoot).host;
  return n.closest(sel) ?? (host ? closest(host, sel) : null);
}

/** The viewer over the page that holds `n`, or null for the page itself. */
export const layerOf = (n: Element) => closest(n, '[aria-modal="true"], dialog[open]');

/** The page of the post a video sits in: Reddit names it on the post, a feed (X, Instagram) links it on the post's time. */
export function postOf(v: Element): string | undefined {
  const post = closest(v, "shreddit-post[permalink], article");
  const to = post?.getAttribute("permalink") ?? post?.querySelector("time")?.closest("a[href]")?.getAttribute("href");
  return to ? new URL(to, v.baseURI).href : undefined;
}

/**
 * A video that takes no pointer itself, by what was `hit` over it: both are in one viewer, or in a box hardly
 * bigger than the video, which is the player's. A bigger box is the page's, with something else on top.
 */
export function behind(hit: Element, x: number, y: number): HTMLVideoElement | undefined {
  return [...(hit.getRootNode() as Document | ShadowRoot).querySelectorAll("video")].find((v) => {
    const r = v.getBoundingClientRect();
    if (x < r.left || x > r.right || y < r.top || y > r.bottom) return false;
    const layer = layerOf(v);
    if (layer !== layerOf(hit)) return false;
    let box = v.parentElement;
    while (box && !box.contains(hit)) box = box.parentElement;
    const b = box?.getBoundingClientRect();
    return !!layer || (!!b && b.width * b.height <= 2 * r.width * r.height);
  });
}
