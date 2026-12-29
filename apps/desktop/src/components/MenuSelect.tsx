import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown, type LucideIcon } from "lucide-react";
import { moveMenuIndex } from "../menuNavigation";
import { menuPosition } from "../menuPosition";

function cssPixelValue(name: string): number {
  if (typeof window === "undefined" || typeof document === "undefined") return 0;
  const value = window.getComputedStyle(document.documentElement).getPropertyValue(name);
  const pixels = Number.parseFloat(value);
  return Number.isFinite(pixels) ? Math.max(0, pixels) : 0;
}

export interface MenuOption<T extends string> {
  value: T;
  label: string;
  icon?: LucideIcon;
  desc?: string;
  tone?: "warn";
}

/** Composer-style ghost trigger with a listbox popover, shared by toolbar pickers. */
export function MenuSelect<T extends string>(props: {
  value: T;
  options: MenuOption<T>[];
  onChange: (value: T) => void;
  menuLabel: string;
  ariaLabel?: string;
  title?: string;
  menuClassName?: string;
  disabled?: boolean;
  tone?: "warn";
}) {
  const [open, setOpen] = useState(false);
  const [activeIndex, setActiveIndex] = useState(0);
  const ref = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const optionRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const menuId = useId();
  const menuRef = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState<CSSProperties>({});
  const selectedIndex = props.options.findIndex(
    (option) => option.value === props.value,
  );

  const close = (restoreFocus = false) => {
    setOpen(false);
    if (restoreFocus) requestAnimationFrame(() => triggerRef.current?.focus());
  };

  const openMenu = (index = selectedIndex) => {
    setActiveIndex(Math.max(0, index));
    setOpen(true);
  };

  const select = (value: T) => {
    close(true);
    props.onChange(value);
  };

  useEffect(() => {
    if (!open) return;
    const onDocClick = (event: MouseEvent) => {
      if (
        !ref.current?.contains(event.target as Node) &&
        !menuRef.current?.contains(event.target as Node)
      )
        close();
    };
    document.addEventListener("mousedown", onDocClick);
    return () => document.removeEventListener("mousedown", onDocClick);
  }, [open]);

  useLayoutEffect(() => {
    if (!open) return;
    const place = () => {
      if (!triggerRef.current || !menuRef.current) return;
      const viewport = window.visualViewport;
      const menuRect = menuRef.current.getBoundingClientRect();
      const offsetLeft = Math.max(0, viewport?.offsetLeft ?? 0);
      const offsetTop = Math.max(0, viewport?.offsetTop ?? 0);
      const viewportWidth = viewport?.width ?? window.innerWidth;
      const viewportHeight = viewport?.height ?? window.innerHeight;
      setPosition(
        menuPosition(
          triggerRef.current.getBoundingClientRect(),
          {
            width: menuRect.width,
            height: menuRect.height,
          },
          {
            width: viewportWidth,
            height: viewportHeight,
            left: offsetLeft + cssPixelValue("--safe-left"),
            right: offsetLeft + viewportWidth - cssPixelValue("--safe-right"),
            top: offsetTop + cssPixelValue("--safe-top"),
            bottom: offsetTop + viewportHeight - cssPixelValue("--safe-bottom"),
          },
        ),
      );
    };
    place();
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    window.visualViewport?.addEventListener("resize", place);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
      window.visualViewport?.removeEventListener("resize", place);
    };
  }, [open]);

  useEffect(() => {
    if (open) optionRefs.current[activeIndex]?.focus();
  }, [activeIndex, open]);

  const current = props.options[Math.max(0, selectedIndex)];
  const CurrentIcon = current.icon;
  const count = props.options.length;
  return (
    <div className="mode-select" ref={ref}>
      <button
        ref={triggerRef}
        type="button"
        disabled={props.disabled}
        className={`mode-trigger${props.tone ? ` ${props.tone}` : ""}`}
        title={props.title ?? current.desc}
        aria-label={props.ariaLabel}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => (open ? close() : openMenu())}
        onKeyDown={(event) => {
          if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            openMenu(
              moveMenuIndex(
                selectedIndex,
                count,
                event.key === "ArrowDown" ? 1 : -1,
              ),
            );
          }
        }}
      >
        {CurrentIcon && <CurrentIcon className="mode-icon" />}
        {current.label}
        <ChevronDown className="mode-caret" />
      </button>
      {open &&
        createPortal(
          <div
            ref={menuRef}
            style={position}
            id={menuId}
            className={`mode-menu${props.menuClassName ? ` ${props.menuClassName}` : ""}`}
            role="listbox"
            aria-label={props.menuLabel}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.preventDefault();
                close(true);
              } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
                event.preventDefault();
                setActiveIndex((index) =>
                  moveMenuIndex(index, count, event.key === "ArrowDown" ? 1 : -1),
                );
              }
            }}
          >
            {props.options.map((option, index) => {
              const Icon = option.icon;
              const selected = option.value === props.value;
              const hasDesc = Boolean(option.desc);
              return (
                <button
                  ref={(element) => {
                    optionRefs.current[index] = element;
                  }}
                  key={option.value}
                  type="button"
                  role="option"
                  aria-selected={selected}
                  className={`mode-item${selected ? " active" : ""}${hasDesc ? " has-desc" : ""}${option.tone ? ` tone-${option.tone}` : ""}`}
                  onMouseEnter={() => setActiveIndex(index)}
                  onClick={() => select(option.value)}
                >
                  {hasDesc ? (
                    <>
                      {Icon && (
                        <span className="mode-item-badge" aria-hidden="true">
                          <Icon className="mode-icon" size={14} strokeWidth={1.7} />
                        </span>
                      )}
                      <span className="mode-item-copy">
                        <span className="mode-item-title">{option.label}</span>
                        <span className="mode-item-desc">{option.desc}</span>
                      </span>
                      {selected && <Check className="mode-check" size={14} strokeWidth={2} aria-hidden="true" />}
                    </>
                  ) : (
                    <div className="mode-item-label">
                      {Icon && <Icon className="mode-icon" size={14} strokeWidth={1.7} />}
                      <span>{option.label}</span>
                      {selected && <Check className="mode-check" size={14} strokeWidth={2} aria-hidden="true" />}
                    </div>
                  )}
                </button>
              );
            })}
          </div>,
          document.body,
        )}
    </div>
  );
}
