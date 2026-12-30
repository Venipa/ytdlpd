import { expect, test } from "bun:test";
import manifest from "../manifest.chrome.json";
import pkg from "../package.json";
import { appVersion, versionOf } from "../version";

test("the extension has no version of its own, only the app's", () => {
  expect(manifest).not.toHaveProperty("version");
  expect(pkg).not.toHaveProperty("version");
  const cargo = 'x = "9.9.9"\n[workspace.package]\nversion = "1.2.3"\nedition = "2024"\n[workspace.dependencies]\nversion = "4.5.6"\n';
  expect(appVersion(cargo)).toBe("1.2.3");
  expect(() => appVersion("[workspace.package]\n")).toThrow();
});

test("a release and its tag give the plain number", () => {
  expect(versionOf("1.2.0")).toEqual({ version: "1.2.0" });
  expect(versionOf("v1.2.0")).toEqual({ version: "1.2.0" });
  expect(versionOf("1.2.0+build.5")).toEqual({ version: "1.2.0" });
});

test("browsers take numbers only: a pre-release keeps its name beside them", () => {
  expect(versionOf("v1.2.0-beta.1")).toEqual({ version: "1.2.0", version_name: "1.2.0-beta.1" });
});

test("what no browser would load stops the build", () => {
  for (const bad of ["", "master", "1.2", "1.2.0.4", "01.2.0", "1.70000.0", "v1.2.0-"]) expect(() => versionOf(bad)).toThrow();
});
