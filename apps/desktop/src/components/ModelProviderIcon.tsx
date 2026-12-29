import SiClaude from "@icons-pack/react-simple-icons/icons/SiClaude";
import SiDeepseek from "@icons-pack/react-simple-icons/icons/SiDeepseek";
import SiGooglegemini from "@icons-pack/react-simple-icons/icons/SiGooglegemini";
import SiMeta from "@icons-pack/react-simple-icons/icons/SiMeta";
import SiMinimax from "@icons-pack/react-simple-icons/icons/SiMinimax";
import SiMistralai from "@icons-pack/react-simple-icons/icons/SiMistralai";
import SiMoonshotai from "@icons-pack/react-simple-icons/icons/SiMoonshotai";
import SiQwen from "@icons-pack/react-simple-icons/icons/SiQwen";
import SiSuno from "@icons-pack/react-simple-icons/icons/SiSuno";
import SiX from "@icons-pack/react-simple-icons/icons/SiX";
import { Boxes, BrainCircuit, Sailboat, Sparkles, TreePine } from "lucide-react";
import type { ModelProvider } from "../modelPickerCatalog";

export function ModelProviderIcon({ provider }: { provider: ModelProvider }) {
  const brandProps = { size: 14, color: "default" as const, "aria-hidden": true };
  const monoProps = { size: 14, color: "currentColor" as const, "aria-hidden": true };
  switch (provider) {
    case "anthropic":
      return <SiClaude {...brandProps} />;
    case "google":
      return <SiGooglegemini {...brandProps} />;
    case "deepseek":
      return <SiDeepseek {...brandProps} />;
    case "xai":
      return <SiX {...monoProps} />;
    case "alibaba":
      return <SiQwen {...brandProps} />;
    case "meta":
      return <SiMeta {...brandProps} />;
    case "mistral":
      return <SiMistralai {...brandProps} />;
    case "moonshot":
      return <SiMoonshotai {...brandProps} />;
    case "minimax":
      return <SiMinimax {...brandProps} />;
    case "suno":
      return <SiSuno {...monoProps} />;
    case "blackforestlabs":
      return <TreePine size={14} aria-hidden="true" />;
    case "midjourney":
      return <Sailboat size={14} aria-hidden="true" />;
    case "zhipu":
      return <BrainCircuit size={14} aria-hidden="true" />;
    case "other":
      return <Boxes size={14} aria-hidden="true" />;
    case "openai":
      return <Sparkles size={14} aria-hidden="true" />;
  }
}
