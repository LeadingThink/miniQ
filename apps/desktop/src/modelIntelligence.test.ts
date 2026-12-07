// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { Capacitor, CapacitorHttp } from "@capacitor/core";
import { loadModelIntelligence, sortModelsByIntelligence } from "./modelIntelligence";
import type { RpcClient } from "./rpc";
import { mobileModelProxy } from "../devModelProxy";

vi.mock("@capacitor/core", () => ({ Capacitor: { isNativePlatform: vi.fn(() => false) }, CapacitorHttp: { get: vi.fn() } }));

afterEach(() => { vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const response = (models: unknown[], total = models.length) => ({ ok: true, json: async () => ({ code: "0", data: { models, total } }) });

it("sorts descending with stable ties, zero before missing scores, and no catalog mutation", () => {
  const models = ["missing", "zero", "low", "best", "tie", "missing-2", "invalid"];
  const metric = (score: number) => ({ score, version: null, description: null });
  expect(sortModelsByIntelligence(models, {
    zero: metric(0), low: metric(24), best: metric(49), tie: metric(49), invalid: metric(NaN),
  })).toEqual(["best", "tie", "low", "zero", "missing", "missing-2", "invalid"]);
  expect(models).toEqual(["missing", "zero", "low", "best", "tie", "missing-2", "invalid"]);
});

it("preserves catalog order while scores are unavailable", () => {
  expect(sortModelsByIntelligence(["b", "a"])).toEqual(["b", "a"]);
});

it("reads all pages, keeps namespace IDs and zero scores, and omits unscored rows", async () => {
  const first = Array.from({ length: 48 }, (_, index) => ({ model_id: `model-${index}` }));
  const fetcher = vi.fn().mockResolvedValueOnce(response(first, 49)).mockResolvedValueOnce(response([
    { model_id: "hy/test", aa_intelligence_index: 0, aa_index_version: "v5.0.2", aa_intelligence_desc: "测试", aa_index_id: "claude-fable-5-1", aa_updated_at: 1796124324 },
  ], 49));
  vi.stubGlobal("fetch", fetcher);
  expect(await loadModelIntelligence()).toEqual({ models: { "hy/test": { score: 0, version: "v5.0.2", description: "测试", indexId: "claude-fable-5-1", updatedAt: 1796124324 } } });
  expect(fetcher).toHaveBeenCalledTimes(2);
  expect(fetcher.mock.calls[1][0]).toContain("page=2&page_size=48");
  expect(fetcher.mock.calls[0][1]).toMatchObject({ credentials: "omit", redirect: "error" });
  expect(fetcher.mock.calls[0][1].headers).toBeUndefined();
});

it.each([
  { code: "1", data: { total: 0, models: [] } },
  { code: "0", data: { total: 1, models: [] } },
  { code: "0", data: { total: 2, models: [{ model_id: "a" }, { model_id: "a" }] } },
])("rejects unsuccessful or incomplete catalogs: %j", async (body) => {
  vi.stubGlobal("fetch", vi.fn().mockResolvedValue({ ok: true, json: async () => body }));
  await expect(loadModelIntelligence()).rejects.toThrow();
});

it("does not return partial scores when a later page fails", async () => {
  vi.stubGlobal("fetch", vi.fn().mockResolvedValueOnce(response([{ model_id: "a", aa_intelligence_index: 49 }], 2)).mockRejectedValueOnce(new Error("offline")));
  await expect(loadModelIntelligence()).rejects.toThrow("offline");
});

it("uses daemon RPC for local and remote workbenches", async () => {
  const result = { models: {} };
  const call = vi.fn().mockResolvedValue(result);
  const controller = new AbortController();
  expect(await loadModelIntelligence({ call } as unknown as RpcClient, { signal: controller.signal })).toBe(result);
  expect(call).toHaveBeenCalledWith("model.intelligence", undefined, { signal: controller.signal });
});

it("uses native HTTP on Capacitor without account credentials", async () => {
  vi.spyOn(Capacitor, "isNativePlatform").mockReturnValue(true);
  const get = vi.mocked(CapacitorHttp.get).mockResolvedValue({ status: 200, headers: {}, url: "", data: { code: "0", data: { total: 0, models: [] } } });
  await loadModelIntelligence();
  expect(get).toHaveBeenCalledWith(expect.objectContaining({ url: expect.stringContaining("https://oneapi.zaiwenai.com/v1/models/details?"), disableRedirects: true }));
  expect(get.mock.calls[0][0].headers).toBeUndefined();
});

it("provides a fixed public-data dev proxy that strips credentials", () => {
  const config = mobileModelProxy({})["/__miniq_intelligence_api"];
  expect(config.target).toBe("https://oneapi.zaiwenai.com/v1");
  expect(config.rewrite?.("/__miniq_intelligence_api/models/details?page=2")).toBe("/models/details?page=2");
  const request = { headers: { origin: "local", authorization: "secret", cookie: "secret" } };
  (config.bypass as Function)(request);
  expect(request.headers).toEqual({});
});
