// Generated artifacts contain only bounded chart data. No attributes, URLs or
// script supplied by the artifact become executable browser content.
type Point = [number, number];
type Range = [number, number];
interface Series { label: string; points?: Point[]; frames?: Point[][]; dashed?: boolean; markers?: boolean }
interface Readout { label: string; values: number[] }
export interface ChartSpec { parameter: Readout; x: Range; y: Range; series: Series[]; readouts?: Readout[] }

const number = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v) && Math.abs(v) <= 1e12;
const label = (v: unknown): v is string => typeof v === "string" && v.trim().length > 0 && v.length <= 120;
const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);
const pair = (v: unknown): v is Point => Array.isArray(v) && v.length === 2 && v.every(number);
const range = (v: unknown): v is Range => pair(v) && v[1] - v[0] >= Math.max(1e-12, Math.max(Math.abs(v[0]), Math.abs(v[1])) * 1e-12);
const points = (v: unknown): v is Point[] => Array.isArray(v) && v.length >= 1 && v.length <= 384 && v.every(pair);
const scalarSeries = (v: unknown, length?: number): v is Readout => isObject(v) && label(v.label) &&
  Array.isArray(v.values) && v.values.length >= 2 && v.values.length <= 241 &&
  (length === undefined || v.values.length === length) && v.values.every(number);

export function readChart(source: string): ChartSpec | null {
  if (source.length > 512 * 1024) return null;
  let value: unknown;
  try { value = JSON.parse(source); } catch { return null; }
  if (!isObject(value) || !range(value.x) || !range(value.y) || !scalarSeries(value.parameter)) return null;
  const length = value.parameter.values.length;
  if (value.parameter.values.some((v, i, all) => i > 0 && v <= all[i - 1])) return null;
  if (!Array.isArray(value.series) || value.series.length < 1 || value.series.length > 6) return null;
  if (!value.series.every((v): v is Series => {
    if (!isObject(v) || !label(v.label) ||
      (v.dashed !== undefined && typeof v.dashed !== "boolean") ||
      (v.markers !== undefined && typeof v.markers !== "boolean")) return false;
    return v.frames === undefined ? points(v.points) :
      v.points === undefined && Array.isArray(v.frames) && v.frames.length === length && v.frames.every(points);
  })) return null;
  if (value.readouts !== undefined && (!Array.isArray(value.readouts) || value.readouts.length > 6 || !value.readouts.every((v) => scalarSeries(v, length)))) return null;
  return { parameter: value.parameter, x: value.x, y: value.y, series: value.series, readouts: value.readouts };
}
