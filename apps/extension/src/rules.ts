/** URL fix-ups for sites whose links only become real once the page has loaded them. */
export interface Rule {
  /** Hostnames the rule applies to (subdomains included). */
  hosts: string[];
  /** Matched against the URL path. */
  path: RegExp;
  /** `String.replace` replacement for the matched path part. */
  to: string;
}

export const RULES: Rule[] = [
  // beeg.com thumbnails link to /-0<id>; the page fixes it to /-<id> only after loading
  { hosts: ["beeg.com"], path: /^\/-0(\d{13,15})(?!\d)/, to: "/-$1" },
];

/** Menu pages and pictures yt-dlp's URL patterns take for a video. */
const MENUS: Pick<Rule, "hosts" | "path">[] = [
  { hosts: ["twitch.tv"], path: /^\/directory(\/|$)/ },
  { hosts: ["kick.com"], path: /^\/browse(\/|$)/ },
  { hosts: ["imgur.com"], path: /^\/upload(\/|$)/ },
  // X: a picture in a post (its video would be /video/1), and short links, which hide where they go
  { hosts: ["x.com", "twitter.com"], path: /\/status\/\d+\/photo\// },
  { hosts: ["t.co"], path: /^/ },
];

const onHost = (host: string, hosts: string[]) => hosts.some((h) => host === h || host.endsWith("." + h));

/** A site's home page (where its logo links; `/#/x` is a page of its own on some sites) or one of `MENUS`: never a video, whatever yt-dlp says. `url` must parse. */
export function isMenu(url: string): boolean {
  const u = new URL(url);
  return (u.pathname === "/" && !u.search && !/^#!?\/./.test(u.hash)) || MENUS.some((m) => onHost(u.hostname, m.hosts) && m.path.test(u.pathname));
}

/** `url` with the first matching rule applied; anything unparseable or unmatched comes back as is. */
export function fixUrl(url: string, rules: Rule[] = RULES): string {
  let u: URL;
  try { u = new URL(url); } catch { return url; }
  const host = u.hostname.toLowerCase();
  for (const r of rules) {
    if (!onHost(host, r.hosts)) continue;
    if (!r.path.test(u.pathname)) continue;
    u.pathname = u.pathname.replace(r.path, r.to);
    return u.toString();
  }
  return url;
}
