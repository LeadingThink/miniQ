import { useEffect, useId, useMemo, useRef, useState } from "react";
import { readChart } from "../interactiveChartSpec";
import "./InteractiveChart.css";

const colors = ["#4c91f4", "#e99422", "#21a984", "#b67ce8", "#db6577", "#1699a4"];

export function InteractiveChart({ title, source }: { title: string; source: string }) {
  const chart = useMemo(() => readChart(source), [source]);
  if (!chart) return <p role="alert" className="interactive-chart">无法显示图表。图表数据不符合格式。</p>;
  return <Chart title={title} chart={chart} />;
}

function Chart({ title, chart }: { title: string; chart: NonNullable<ReturnType<typeof readChart>> }) {
  const last = chart.parameter.values.length - 1;
  const [index, setIndex] = useState(last);
  const [playing, setPlaying] = useState(false);
  const frame = useRef<number | null>(null);
  const slider = useId();
  const clip = useId();
  const stop = () => {
    if (frame.current !== null) cancelAnimationFrame(frame.current);
    frame.current = null;
    setPlaying(false);
  };
  useEffect(() => () => {
    if (frame.current !== null) cancelAnimationFrame(frame.current);
  }, []);
  function toggle() {
    if (frame.current !== null) return stop();
    const from = index || last;
    const start = performance.now();
    setPlaying(true);
    function tick(now: number) {
      const remaining = Math.max(0, 1 - (now - start) / 2300);
      setIndex(Math.round(from * remaining));
      if (remaining === 0) stop();
      else frame.current = requestAnimationFrame(tick);
    }
    frame.current = requestAnimationFrame(tick);
  }
  const toX = (v: number) => 52 + 550 * ((v - chart.x[0]) / (chart.x[1] - chart.x[0]));
  const toY = (v: number) => 260 - 232 * ((v - chart.y[0]) / (chart.y[1] - chart.y[0]));
  const ticks = Array.from({ length: 5 }, (_, i) => i / 4);
  return <div className="interactive-chart">
    <div className="interactive-chart-controls">
      <label htmlFor={slider}>{chart.parameter.label}</label>
      <input id={slider} type="range" min={0} max={last} step={1} value={index}
        aria-valuetext={String(chart.parameter.values[index])} onChange={(event) => { stop(); setIndex(Number(event.target.value)); }} />
      <output htmlFor={slider}>{chart.parameter.values[index].toFixed(2)}</output>
      <button type="button" onClick={toggle}>{playing ? "暂停" : "播放"}</button>
      <button type="button" onClick={() => { stop(); setIndex(last); }}>重置</button>
    </div>
    <svg role="img" aria-label={title} viewBox="0 0 640 295" className="interactive-chart-svg">
      <defs><clipPath id={clip}><rect x={52} y={28} width={550} height={232} /></clipPath></defs>
      {ticks.map((t) => {
        const x = chart.x[0] + (chart.x[1] - chart.x[0]) * t;
        const y = chart.y[0] + (chart.y[1] - chart.y[0]) * t;
        return <g key={t} className="interactive-chart-tick">
          <path d={`M${toX(x)} 28V260 M52 ${toY(y)}H602`} />
          <text x={toX(x)} y={283} textAnchor="middle">{Number(x.toPrecision(4))}</text>
          <text x={45} y={toY(y) + 4} textAnchor="end">{Number(y.toPrecision(4))}</text>
        </g>;
      })}
      <path d="M52 28V260H602" fill="none" stroke="currentColor" />
      <g clipPath={`url(#${clip})`}>
        {chart.series.map((series, i) => {
          const points = series.points ?? series.frames![index];
          const color = colors[i];
          return <g key={i} style={{ color }}>
            {points.length > 1 && <polyline points={points.map(([x, y]) => `${toX(x)},${toY(y)}`).join(" ")}
              fill="none" stroke="currentColor" strokeWidth={3} strokeDasharray={series.dashed ? "7 5" : undefined} />}
            {(points.length === 1 || series.markers) && points.map(([x, y], p) =>
              <circle key={p} cx={toX(x)} cy={toY(y)} r={5} fill="currentColor" />)}
          </g>;
        })}
      </g>
    </svg>
    <div className="interactive-chart-legend">
      {chart.series.map((series, i) => <span key={i}><b style={{ color: colors[i] }}>●</b> {series.label}</span>)}
    </div>
    {!!chart.readouts?.length && <dl className="interactive-chart-readouts">
      {chart.readouts.map(({ label, values }, i) => <div key={i}><dt>{label}</dt><dd>{values[index].toFixed(2)}</dd></div>)}
    </dl>}
  </div>;
}
