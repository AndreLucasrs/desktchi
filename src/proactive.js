// Help during the day, with no DOM or Tauri: what to say before a meeting and once in the morning.
// pet.js shows the results. Notes come from the `notes_digest` command (title, date, open tasks).
import { upcoming } from './ics.js';

export const HELP_LEVELS = ['off', 'light', 'on'];
const MIN = 60_000;
const BRIEF_FROM_HOUR = 7; // never before this
const WORK_END_HOUR = 18; // free time is looked for until here
const FREE_MIN = 60;

const same = (a, b) => a.trim().toLowerCase() === b.trim().toLowerCase();
const pad = (n) => String(n).padStart(2, '0');
export const dayOf = (d) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const clock = (d) => `${pad(d.getHours())}:${pad(d.getMinutes())}`;
const shortDate = (ymd) => {
  const [y, m, d] = ymd.split('-').map(Number);
  return new Date(y, m - 1, d).toLocaleDateString('en', { month: 'short', day: 'numeric' });
};
const allowed = (settings, state, kind, level) =>
  HELP_LEVELS.indexOf(settings.help) >= HELP_LEVELS.indexOf(level) && !(state.helpOff ?? []).includes(kind);

// One line for the meeting alert: what is still open from the last meeting with the same title.
export function meetingContext(alert, notes, settings, state) {
  if (!allowed(settings, state, 'context', 'light')) return null;
  const today = dayOf(alert.start);
  const last = notes.filter((n) => same(n.title, alert.title) && n.date < today).sort((a, b) => b.date.localeCompare(a.date))[0];
  if (!last?.open.length) return null;
  const items = last.open.slice(0, 2).map((t) => (t.owner ? `${t.owner}: ${t.text}` : t.text));
  const more = last.open.length > 2 ? ` (+${last.open.length - 2})` : '';
  return `Still open from ${shortDate(last.date)}: ${items.join('; ')}${more}`;
}

// First free stretch of at least an hour between now and the end of the working day.
export function freeTime(events, now) {
  const end = new Date(now);
  end.setHours(WORK_END_HOUR, 0, 0, 0);
  let cursor = new Date(now);
  for (const e of upcoming(events, new Date(now - 12 * 60 * MIN), end)) {
    const finish = new Date(e.start.getTime() + (e.duration ?? 30 * MIN));
    if (finish <= cursor) continue;
    if (e.start - cursor >= FREE_MIN * MIN) return [cursor, e.start];
    if (finish > cursor) cursor = finish;
  }
  return end - cursor >= FREE_MIN * MIN ? [cursor, end] : null;
}

// The morning summary: once a day, from 7 am, only at the "on" level. Changes state.
export function dailyBrief(events, notes, settings, state, now) {
  if (!allowed(settings, state, 'brief', 'on')) return null;
  const d = new Date(now);
  if (d.getHours() < BRIEF_FROM_HOUR || d.getHours() >= WORK_END_HOUR || state.briefDay === dayOf(d)) return null;
  state.briefDay = dayOf(d);
  const start = new Date(d);
  start.setHours(0, 0, 0, 0);
  const left = upcoming(events, d, new Date(start.getTime() + 24 * 60 * MIN)).length;
  const free = freeTime(events, now);
  const lines = [
    left ? `Today: ${left} more meeting${left > 1 ? 's' : ''}.` : 'No more meetings today.',
    free ? `Free from ${clock(free[0])} to ${clock(free[1])}.` : `No free hour before ${WORK_END_HOUR}:00.`,
  ];
  if (settings.myName?.trim()) {
    const mine = notes.flatMap((n) => n.open).filter((t) => same(t.owner, settings.myName)).length;
    lines.push(mine ? `${mine} open task${mine > 1 ? 's' : ''} with your name in meeting notes.` : 'No open tasks with your name.');
  }
  return lines;
}

// "Don't show this again" for one kind of help.
export function turnOffHelp(kind, state) {
  state.helpOff = [...new Set([...(state.helpOff ?? []), kind])];
}
