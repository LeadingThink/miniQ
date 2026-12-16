import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

it("allows renderer CSS and cloud history in packaged apps without relaxing scripts", () => {
  const { app } = JSON.parse(
    readFileSync(
      new URL("../src-tauri/tauri.conf.json", import.meta.url),
      "utf8",
    ),
  );
  const { csp, dangerousDisableAssetCspModification } = app.security;
  // A style nonce overrides unsafe-inline, silently blocking Monaco, Mermaid
  // and Office styles created after startup. Exclude only this directive from
  // Tauri's nonce injection; script nonces and the script policy remain intact.
  expect(dangerousDisableAssetCspModification).toEqual(["style-src"]);
  const directives = new Map<string, string[]>(
    csp.split(";").map((part: string) => {
      const [name, ...sources] = part.trim().split(/\s+/);
      return [name, sources];
    }),
  );
  expect(directives.get("style-src")).toEqual(["'self'", "'unsafe-inline'"]);
  expect(directives.get("script-src")).toEqual([
    "'self'",
    "'wasm-unsafe-eval'",
  ]);
  expect(directives.get("worker-src")).toEqual(["'self'", "blob:"]);
  expect(directives.get("img-src")).toEqual(
    expect.arrayContaining(["'self'", "data:"]),
  );
  // Wallpaper loops are fetched from the CDN and played back as blob URLs.
  expect(directives.get("connect-src")).toContain("https://oss.zaiwen.top");
  // The native history reader shares the authenticated API and displays remote images.
  expect(directives.get("connect-src")).toContain("https://back.zaiwenai.com");
  expect(directives.get("connect-src")).not.toContain("https:");
  expect(directives.get("img-src")).toContain("https:");
  expect(directives.get("media-src")).toEqual(["blob:", "https://*.qiniucs.com", "http://127.0.0.1:*"]);
});
