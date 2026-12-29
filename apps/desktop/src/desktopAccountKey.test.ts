import { beforeEach, expect, it, vi } from "vitest";
const mocks = vi.hoisted(() => ({ create: vi.fn() }));
vi.mock("./mobileIapAccount", () => ({ createOneApiKey: mocks.create }));
import { acquireDesktopAccountKey } from "./desktopAccountKey";
const key = { key_id: "new-1", sk: "sk-fixture", remark: "miniQ 桌面端", is_active: true, expire_time: 2000000000 };
beforeEach(() => vi.resetAllMocks());

it("creates a fresh key directly in the authenticated cookie session without listing existing keys", async () => {
  mocks.create.mockResolvedValue(key);
  await expect(acquireDesktopAccountKey("session-a")).resolves.toBe("sk-fixture");
  expect(mocks.create).toHaveBeenCalledExactlyOnceWith("miniQ 桌面端", "session-a");
});

it("does not create a key when already aborted before the request", async () => {
  const cancellation = new AbortController();
  cancellation.abort();
  await expect(acquireDesktopAccountKey("session-a", cancellation.signal)).rejects.toThrow();
  expect(mocks.create).not.toHaveBeenCalled();
});

it("rejects the result when cancellation arrives while creating the key", async () => {
  const cancellation = new AbortController();
  mocks.create.mockImplementation(async () => { cancellation.abort(); return key; });
  await expect(acquireDesktopAccountKey("session-a", cancellation.signal)).rejects.toThrow();
});
