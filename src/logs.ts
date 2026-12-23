export interface LogLine { date: string; rest: string }

const MES: Record<string, number> = { Jan: 0, Feb: 1, Mar: 2, Apr: 3, May: 4, Jun: 5, Jul: 6, Aug: 7, Sep: 8, Oct: 9, Nov: 10, Dec: 11 };
const p2 = (n: number) => String(n).padStart(2, "0");
const fmt = (d: Date) => `${p2(d.getDate())}-${p2(d.getMonth() + 1)}-${d.getFullYear()} ${p2(d.getHours())}:${p2(d.getMinutes())}:${p2(d.getSeconds())}`;

/** Splits a log line into a "DD-MM-YYYY HH:MM:SS" local date and the remaining text. */
export function parseLogLine(line: string): LogLine {
  // Apache error: [Wed Dec 23 18:13:18.905614 2026] (already local time)
  let m = /^\[\w{3} (\w{3}) (\d{1,2}) (\d{2}):(\d{2}):(\d{2})(?:\.\d+)? (\d{4})\]\s?/.exec(line);
  if (m && m[1] in MES) {
    return { date: fmt(new Date(+m[6], MES[m[1]], +m[2], +m[3], +m[4], +m[5])), rest: line.slice(m[0].length) };
  }
  // Apache access: [23/Dec/2026:18:13:18 -0300]; may follow client/user fields
  m = /\[(\d{1,2})\/(\w{3})\/(\d{4}):(\d{2}):(\d{2}):(\d{2}) ([+-])(\d{2})(\d{2})\]\s?/.exec(line);
  if (m && m[2] in MES) {
    const off = (m[7] === "-" ? -1 : 1) * (+m[8] * 60 + +m[9]);
    const utc = Date.UTC(+m[3], MES[m[2]], +m[1], +m[4], +m[5], +m[6]) - off * 60000;
    return { date: fmt(new Date(utc)), rest: (line.slice(0, m.index) + line.slice(m.index + m[0].length)).trim() };
  }
  // MySQL: 2026-12-23T18:13:18.123456Z
  m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.\d+)?(Z|[+-]\d{2}:?\d{2})?\s?/.exec(line);
  if (m) {
    const iso = `${m[1]}-${m[2]}-${m[3]}T${m[4]}:${m[5]}:${m[6]}${m[7] ?? "Z"}`;
    const d = new Date(iso);
    if (!isNaN(d.getTime())) return { date: fmt(d), rest: line.slice(m[0].length) };
  }
  return { date: "", rest: line };
}
