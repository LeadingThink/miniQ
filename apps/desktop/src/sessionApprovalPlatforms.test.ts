import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

const source = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

it("shares daemon session permissions across desktop and remote workbenches without global settings writes", () => {
  expect(source("./App.tsx")).toContain("<ConnectedApp");
  expect(source("./RemoteWorkbench.tsx")).toContain("<ConnectedApp");
  expect(source("./components/HeroPage.tsx")).toContain("app.connection.changeApprovalMode");
  expect(source("./hooks/useDaemonConnection.ts")).not.toContain('"settings.update"');
  for (const entry of ["./components/UnifiedSidebar.tsx", "./components/companion/companionTask.ts", "./hooks/useSessionLifecycleActions.ts"]) {
    expect(source(entry)).toContain('"session.create"');
  }
});

it("keeps mobile direct chat separate from daemon permissions and local desktop automation", () => {
  expect(source("./components/MobileEntry.tsx")).toContain("<MobileChat");
  const mobile = source("./hooks/useMobileChat.ts");
  expect(mobile).not.toContain('"session.create"');
  expect(mobile).not.toContain("approvalMode");
  expect(source("../capacitor.config.ts")).toContain('webDir: "dist"');
  expect(source("../src-tauri/tauri.conf.json")).toContain('"frontendDist": "../dist"');
});