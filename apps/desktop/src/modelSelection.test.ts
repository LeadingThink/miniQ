import { describe, expect, it } from "vitest";
import { DEFAULT_MODEL_ID, DEFAULT_MODEL_SETTINGS, agentChoices } from "./modelSelection";
import { DEFAULT_PROVIDER_MODEL } from "./providerDefaults";

describe("default model contract", () => {
  it("uses the requested main model for session defaults and provider initialization", () => {
    expect(DEFAULT_MODEL_ID).toBe("gpt-6.3-astra");
    expect(DEFAULT_PROVIDER_MODEL).toBe(DEFAULT_MODEL_ID);
    expect(DEFAULT_MODEL_SETTINGS).toEqual({ model: null, apiProtocol: "auto", reasoningEffort: null });
  });

  it("resolves both defaults independently", () => {
    expect(agentChoices(
      { ...DEFAULT_MODEL_SETTINGS, model: DEFAULT_MODEL_ID },
      { model: DEFAULT_MODEL_ID, apiProtocol: "auto", reasoningEffort: null },
    )).toEqual({
      main: { model: "gpt-6.3-astra", effort: "high" },
      subagent: { model: "gpt-6.3-astra", effort: "medium" },
    });
  });
});
