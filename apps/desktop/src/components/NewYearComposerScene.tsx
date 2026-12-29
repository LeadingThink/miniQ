import { useCallback, useEffect, useRef, useSyncExternalStore } from "react";
import { activeHoliday, getSeasonalTouchesEnabled, subscribeSeasonalTouches } from "../seasonalTouches";
import "./NewYearComposerScene.css";

interface Flake {
  x: number;
  y: number;
  r: number;
  vy: number;
  vx: number;
  phase: number;
  warm: boolean;
  alpha: number;
}

interface Rocket {
  x: number;
  y: number;
  vx: number;
  vy: number;
  targetY: number;
  color: string;
}

interface Spark {
  x: number;
  y: number;
  vx: number;
  vy: number;
  life: number;
  maxLife: number;
  color: string;
  size: number;
  twinkle: boolean;
}

const DARK_PALETTE = ["#ffd98e", "#ff7a70", "#7dd3fc", "#f9a8d4", "#fde68a"];
const LIGHT_PALETTE = ["#d97706", "#dc2626", "#0284c7", "#db2777", "#b45309"];

function isLightSurface(): boolean {
  if (typeof document === "undefined") return false;
  const mode = document.documentElement.dataset.themeMode;
  if (mode === "light") return true;
  if (mode === "dark") return false;
  const bg = getComputedStyle(document.documentElement).getPropertyValue("--bg").trim();
  const hex = bg.match(/^#([0-9a-f]{6})$/i);
  if (!hex) return false;
  const n = parseInt(hex[1], 16);
  const luminance = ((n >> 16) * 0.299 + ((n >> 8) & 255) * 0.587 + (n & 255) * 0.114) / 255;
  return luminance > 0.6;
}

function prefersReducedMotion(): boolean {
  return typeof window !== "undefined"
    && typeof window.matchMedia === "function"
    && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function createFlakes(width: number, height: number): Flake[] {
  const count = Math.max(12, Math.min(26, Math.round(width / 32)));
  return Array.from({ length: count }, (_, i) => ({
    x: ((i + 0.5) / count) * width + (Math.random() - 0.5) * 20,
    y: Math.random() * height,
    r: 0.7 + Math.random() * 1.15,
    vy: 5 + Math.random() * 7,
    vx: (Math.random() - 0.5) * 4,
    phase: Math.random() * Math.PI * 2,
    warm: i % 3 === 0,
    alpha: 0.28 + Math.random() * 0.42,
  }));
}

function spawnBurst(sparks: Spark[], x: number, y: number, color: string, count = 20): void {
  for (let i = 0; i < count; i++) {
    const angle = (Math.PI * 2 * i) / count + (Math.random() - 0.5) * 0.22;
    const speed = 18 + Math.random() * 34;
    sparks.push({
      x,
      y,
      vx: Math.cos(angle) * speed,
      vy: Math.sin(angle) * speed * 0.78 - 4,
      life: 0,
      maxLife: 0.78 + Math.random() * 0.45,
      color,
      size: 0.9 + Math.random() * 1.0,
      twinkle: i % 3 === 0,
    });
  }
}

/** Miniature New Year's Day diorama perched on the top rim of the composer. */
export function NewYearComposerScene() {
  const enabled = useSyncExternalStore(
    subscribeSeasonalTouches,
    getSeasonalTouchesEnabled,
    getSeasonalTouchesEnabled,
  );
  const holiday = activeHoliday();
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const launchRef = useRef<((xRatio?: number) => void) | null>(null);

  useEffect(() => {
    if (!enabled || !holiday || prefersReducedMotion()) return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext?.("2d");
    if (!ctx) return;

    let width = 0;
    let height = 0;
    let flakes: Flake[] = [];
    const rockets: Rocket[] = [];
    const sparks: Spark[] = [];
    let nextLaunch = 0.7;
    let raf = 0;
    let lastTime = 0;

    const resize = () => {
      const rect = canvas.getBoundingClientRect();
      width = Math.max(0, Math.round(rect.width));
      height = Math.max(0, Math.round(rect.height));
      if (!width || !height) return;
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.round(width * dpr);
      canvas.height = Math.round(height * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      if (flakes.length === 0) flakes = createFlakes(width, height);
    };

    const launch = (xRatio?: number) => {
      if (!width || !height) return;
      const palette = isLightSurface() ? LIGHT_PALETTE : DARK_PALETTE;
      const margin = Math.min(96, width * 0.16);
      const x = xRatio !== undefined
        ? Math.max(24, Math.min(width - 24, width * xRatio))
        : margin + Math.random() * Math.max(24, width - margin * 2);
      rockets.push({
        x,
        y: height - 2,
        vx: (Math.random() - 0.5) * 10,
        vy: -(52 + Math.random() * 22),
        targetY: 11 + Math.random() * Math.max(8, height * 0.34),
        color: palette[Math.floor(Math.random() * palette.length)],
      });
    };
    launchRef.current = launch;

    resize();
    const observer = typeof ResizeObserver !== "undefined" ? new ResizeObserver(resize) : null;
    observer?.observe(canvas);

    const tick = (now: number) => {
      raf = requestAnimationFrame(tick);
      if (document.hidden || !width || !height) {
        lastTime = now;
        return;
      }
      const dt = lastTime ? Math.min(0.05, (now - lastTime) / 1000) : 0.016;
      lastTime = now;
      const light = isLightSurface();

      ctx.clearRect(0, 0, width, height);

      // Gentle drifting winter snow and golden stardust.
      for (const flake of flakes) {
        flake.phase += dt * 1.4;
        flake.y += flake.vy * dt;
        flake.x += (flake.vx + Math.sin(flake.phase) * 5) * dt;
        if (flake.y > height - 2) {
          flake.y = -2;
          flake.x = Math.random() * width;
        }
        if (flake.x < -4) flake.x = width + 4;
        if (flake.x > width + 4) flake.x = -4;
        const edgeFade = Math.min(1, (height - flake.y) / 12);
        ctx.fillStyle = flake.warm
          ? (light ? `rgba(217,119,6,${flake.alpha * edgeFade * 0.65})` : `rgba(255,222,148,${flake.alpha * edgeFade})`)
          : (light ? `rgba(100,116,139,${flake.alpha * edgeFade * 0.55})` : `rgba(241,245,249,${flake.alpha * edgeFade * 0.8})`);
        ctx.beginPath();
        ctx.arc(flake.x, flake.y, flake.r, 0, Math.PI * 2);
        ctx.fill();
      }

      // Periodic miniature firework launches.
      nextLaunch -= dt;
      if (nextLaunch <= 0 && rockets.length < 3 && sparks.length < 90) {
        launch();
        nextLaunch = 2.6 + Math.random() * 2.1;
      }

      for (let i = rockets.length - 1; i >= 0; i--) {
        const rocket = rockets[i];
        rocket.x += rocket.vx * dt;
        rocket.y += rocket.vy * dt;
        rocket.vy *= 0.985;
        ctx.strokeStyle = rocket.color;
        ctx.globalAlpha = light ? 0.72 : 0.85;
        ctx.lineWidth = 1.2;
        ctx.beginPath();
        ctx.moveTo(rocket.x, rocket.y);
        ctx.lineTo(rocket.x - rocket.vx * 0.04, rocket.y - rocket.vy * 0.05);
        ctx.stroke();
        ctx.globalAlpha = 1;
        if (rocket.y <= rocket.targetY || rocket.vy >= -8) {
          spawnBurst(sparks, rocket.x, rocket.y, rocket.color, 20);
          rockets.splice(i, 1);
        }
      }

      for (let i = sparks.length - 1; i >= 0; i--) {
        const spark = sparks[i];
        spark.life += dt;
        if (spark.life >= spark.maxLife) {
          sparks.splice(i, 1);
          continue;
        }
        spark.vx *= 0.96;
        spark.vy = spark.vy * 0.96 + 26 * dt;
        spark.x += spark.vx * dt;
        spark.y += spark.vy * dt;
        if (spark.y > height - 1) {
          sparks.splice(i, 1);
          continue;
        }
        const ratio = 1 - spark.life / spark.maxLife;
        const flicker = spark.twinkle ? 0.65 + 0.35 * Math.sin(spark.life * 28) : 1;
        ctx.globalAlpha = ratio * ratio * flicker * (light ? 0.85 : 0.95);
        ctx.fillStyle = spark.color;
        ctx.beginPath();
        ctx.arc(spark.x, spark.y, spark.size * (0.45 + 0.55 * ratio), 0, Math.PI * 2);
        ctx.fill();
      }
      ctx.globalAlpha = 1;
    };

    raf = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(raf);
      observer?.disconnect();
      launchRef.current = null;
    };
  }, [enabled, holiday?.id]);

  const celebrate = useCallback(() => {
    launchRef.current?.(0.32 + Math.random() * 0.16);
    setTimeout(() => launchRef.current?.(0.56 + Math.random() * 0.16), 140);
  }, []);

  if (!enabled || !holiday) return null;

  return (
    <div className="new-year-scene" aria-hidden="false" data-holiday={holiday.id}>
      <canvas ref={canvasRef} className="new-year-canvas" aria-hidden="true" />
      <span className="new-year-rim-glow" aria-hidden="true" />

      {/* Left corner: winter pine & two gently swaying red-gold lanterns */}
      <svg className="new-year-lanterns" viewBox="0 0 88 46" aria-hidden="true">
        <defs>
          <radialGradient id="ny-lantern-glow" cx="50%" cy="48%" r="50%">
            <stop offset="0%" stopColor="#ffcf70" stopOpacity="0.95" />
            <stop offset="55%" stopColor="#ef4444" stopOpacity="0.88" />
            <stop offset="100%" stopColor="#b91c1c" stopOpacity="0.95" />
          </radialGradient>
        </defs>
        {/* Tiny snowy pine silhouettes perched on the rim */}
        <path d="M8 45 L14 33 L20 45 Z" fill="currentColor" opacity="0.22" />
        <path d="M16 45 L21 36 L26 45 Z" fill="currentColor" opacity="0.16" />
        {/* Delicate arch branch */}
        <path d="M10 45 C14 25, 32 14, 62 15" fill="none" stroke="currentColor" strokeOpacity="0.34" strokeWidth="1.2" strokeLinecap="round" />
        {/* Larger warm lantern */}
        <g className="ny-lantern-a">
          <line x1="34" y1="16" x2="34" y2="21" stroke="#f59e0b" strokeWidth="1" />
          <ellipse cx="34" cy="27" rx="7.5" ry="6.2" fill="#f59e0b" opacity="0.18" />
          <rect x="31.5" y="20.5" width="5" height="1.6" rx="0.6" fill="#f59e0b" />
          <ellipse cx="34" cy="27" rx="5.2" ry="5.5" fill="url(#ny-lantern-glow)" />
          <path d="M31.5 22.5 C30 25, 30 29, 31.5 31.5 M36.5 22.5 C38 25, 38 29, 36.5 31.5" fill="none" stroke="#fde68a" strokeOpacity="0.45" strokeWidth="0.7" />
          <rect x="31.8" y="32.2" width="4.4" height="1.4" rx="0.5" fill="#f59e0b" />
          <line x1="34" y1="33.6" x2="34" y2="38.5" stroke="#f59e0b" strokeWidth="1" strokeLinecap="round" />
        </g>
        {/* Smaller companion lantern */}
        <g className="ny-lantern-b">
          <line x1="53" y1="15" x2="53" y2="20" stroke="#f59e0b" strokeWidth="0.9" />
          <ellipse cx="53" cy="24.5" rx="5.8" ry="4.8" fill="#f59e0b" opacity="0.16" />
          <rect x="51" y="19.6" width="4" height="1.3" rx="0.5" fill="#f59e0b" />
          <ellipse cx="53" cy="24.5" rx="3.9" ry="4.2" fill="url(#ny-lantern-glow)" />
          <rect x="51.2" y="28.4" width="3.6" height="1.2" rx="0.5" fill="#f59e0b" />
          <line x1="53" y1="29.6" x2="53" y2="33.5" stroke="#f59e0b" strokeWidth="0.9" strokeLinecap="round" />
        </g>
      </svg>

      {/* Right corner: cozy stargazer cat with red scarf + clickable New Year badge */}
      <div className="new-year-right">
        <button
          type="button"
          className="new-year-badge"
          title="点击燃放元旦烟花"
          aria-label={`${holiday.label}，点击燃放烟花`}
          onClick={celebrate}
        >
          <span className="new-year-spark" aria-hidden="true">✦</span>
          <span>{holiday.label}</span>
        </button>
        <svg className="new-year-cat" viewBox="0 0 38 30" aria-hidden="true">
          {/* Swishing tail */}
          <path className="ny-cat-tail" d="M27 27 C34 26, 35 19, 32 15" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" />
          {/* Body */}
          <path d="M13 29 C12 22, 15 16, 20 16 C25 16, 28 21, 27 29 Z" fill="currentColor" />
          {/* Head & pointed ears looking up at fireworks */}
          <circle cx="19.5" cy="12" r="5.4" fill="currentColor" />
          <path d="M14.8 10 L14 4.6 L18.5 7.4 Z" fill="currentColor" />
          <path d="M20.5 7.4 L25 4.6 L24.2 10 Z" fill="currentColor" />
          {/* Cozy red festive scarf */}
          <path d="M15.2 16.4 C18 17.8, 22 17.8, 24.4 16.3" fill="none" stroke="#ef4444" strokeWidth="2.3" strokeLinecap="round" />
          <path d="M22.2 16.8 L24.6 21.8" stroke="#ef4444" strokeWidth="1.9" strokeLinecap="round" />
        </svg>
      </div>
    </div>
  );
}
