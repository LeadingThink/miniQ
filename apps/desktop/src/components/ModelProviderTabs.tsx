import { LayoutGrid, Star } from "lucide-react";
import type { ModelPickerCategory, ModelPickerGroup } from "../modelPickerCatalog";
import { ModelProviderIcon } from "./ModelProviderIcon";
import "./ModelProviderTabs.css";

export function ModelProviderTabs({
  groups,
  category,
  query,
  onCategory,
  showFavorites = false,
}: {
  groups: ModelPickerGroup[];
  category: ModelPickerCategory | "all";
  query: string;
  onCategory: (value: ModelPickerCategory | "all") => void;
  showFavorites?: boolean;
}) {
  return (
    <nav className="model-picker-providers" aria-label="模型分类">
      <button
        type="button"
        aria-label="全部模型"
        title="全部模型"
        aria-pressed={category === "all" && !query}
        onClick={() => onCategory("all")}
      >
        <LayoutGrid size={18} />
      </button>
      {showFavorites && (
        <button
          type="button"
          aria-label="收藏"
          title="收藏"
          aria-pressed={category === "favorites" && !query}
          onClick={() => onCategory("favorites")}
        >
          <Star size={18} />
        </button>
      )}
      {groups.map((group) => (
        <button
          key={group.category}
          type="button"
          aria-label={group.label}
          title={group.label}
          aria-pressed={category === group.category && !query}
          onClick={() => onCategory(group.category)}
        >
          <ModelProviderIcon provider={group.category} />
        </button>
      ))}
    </nav>
  );
}
