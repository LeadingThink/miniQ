import { describe, expect, it } from "vitest";
import { DEFAULT_MODEL_ID, DEFAULT_MODEL_SETTINGS, modelControlLabel } from "./modelSelection";
import { DEFAULT_PROVIDER_MODEL } from "./providerDefaults";

describe("default model contract", () => {
  it("uses gpt-6.2-sol for session defaults and provider initialization", () => {
    expect(DEFAULT_MODEL_ID).toBe("gpt-6.2-sol");
    expect(DEFAULT_PROVIDER_MODEL).toBe(DEFAULT_MODEL_ID);
    expect(DEFAULT_MODEL_SETTINGS).toEqual({ model: null, apiProtocol: "auto", reasoningEffort: null });
  });

  it("marks the configured default model with the default label", () => {
    expect(modelControlLabel(
      { ...DEFAULT_MODEL_SETTINGS, model: DEFAULT_MODEL_ID },
      { model: DEFAULT_MODEL_ID, apiProtocol: "auto", reasoningEffort: null },
    )).toEqual({ model: DEFAULT_MODEL_ID, effort: "默认" });
  });
});
