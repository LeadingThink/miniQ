import { createOneApiKey } from "./mobileIapAccount";
import { throwIfAborted } from "./abortSignal";

/** Create a fresh API key using the authenticated cookie session instead of reading existing keys. */
export async function acquireDesktopAccountKey(mainSiteSession?: string, signal?: AbortSignal): Promise<string> {
  throwIfAborted(signal);
  const created = await createOneApiKey("miniQ 桌面端", mainSiteSession);
  throwIfAborted(signal);
  return created.sk;
}
