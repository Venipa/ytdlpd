// The extension carries the app's version: one number for users, one place to change it.

/** The version in `apps/desktop/Cargo.toml` ([workspace.package]). */
export function appVersion(cargo: string): string {
  const v = /^\[workspace\.package\][^[]*?^version = "([^"]+)"/m.exec(cargo)?.[1];
  if (!v) throw new Error("no version in [workspace.package]");
  return v;
}

/**
 * The manifest fields for an app version or tag. A manifest takes numbers only, so a pre-release keeps
 * its full name in `version_name` (Chromium shows that one).
 * shortcut: a beta and its release share `version`; give betas numbers below it once a store updates them.
 */
export function versionOf(full: string): { version: string; version_name?: string } {
  const m = /^v?((?:(?:0|[1-9]\d*)\.){2}(?:0|[1-9]\d*))(-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/.exec(full);
  if (!m || m[1]!.split(".").some((n) => Number(n) > 65535)) throw new Error(`"${full}" is not a version browsers take`);
  return m[2] ? { version: m[1]!, version_name: m[1]! + m[2] } : { version: m[1]! };
}
