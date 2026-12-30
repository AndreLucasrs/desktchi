import test from 'node:test';
import assert from 'node:assert/strict';
import rrule from 'rrule';

globalThis.rrule = rrule;
const { dailyBrief, freeTime, meetingContext, turnOffHelp } = await import('../src/proactive.js');

const MIN = 60_000;
const at = (h, m = 0, day = 30) => new Date(2026, 11, day, h, m);
const notes = [
  { title: 'Planejamento', date: '2026-12-30', open: [{ text: 'hoje', owner: '' }] },
  { title: 'planejamento ', date: '2026-12-22', open: [
    { text: 'roteiro', owner: 'Carlos' }, { text: 'tabela', owner: 'Ana' }, { text: 'avisar', owner: '' },
  ] },
  { title: 'Planejamento', date: '2026-12-15', open: [{ text: 'velho', owner: 'Ana' }] },
  { title: 'Daily', date: '2026-12-29', open: [] },
];
const alert = (title) => ({ title, start: at(10) });
const light = { help: 'light' };
const on = { help: 'on', myName: 'ana' };
const meeting = (h, mins, title = 'M') => ({ uid: title + h, start: at(h), duration: mins * MIN, exdates: [] });

test('before a meeting, shows what is open from the last one with that title', () => {
  assert.equal(meetingContext(alert('Planejamento'), notes, light, {}), 'Still open from Dec 22: Carlos: roteiro; Ana: tabela (+1)');
});

test('nothing to say without a past note, without open tasks, or with help off', () => {
  assert.equal(meetingContext(alert('Retro'), notes, light, {}), null);
  assert.equal(meetingContext(alert('Daily'), notes, light, {}), null);
  assert.equal(meetingContext(alert('Planejamento'), notes, { help: 'off' }, {}), null);
});

test('"don\'t show this again" turns off only that kind of help', () => {
  const state = {};
  turnOffHelp('context', state);
  assert.equal(meetingContext(alert('Planejamento'), notes, on, state), null);
  assert.ok(dailyBrief([], notes, on, state, at(9).getTime()));
});

test('free time skips meetings and needs at least an hour', () => {
  const events = [meeting(9, 60), meeting(10, 30), meeting(11, 30), meeting(13, 120)];
  const [from, to] = freeTime(events, at(8, 30).getTime());
  assert.deepEqual([from.getHours(), from.getMinutes(), to.getHours()], [11, 30, 13]);
  assert.equal(freeTime([meeting(16, 90)], at(16).getTime()), null);
});

test('the morning summary comes once a day, from 7 am, only at the "on" level', () => {
  const events = [meeting(10, 60), meeting(14, 30)];
  const state = {};
  assert.equal(dailyBrief(events, notes, on, state, at(6, 30).getTime()), null);
  assert.deepEqual(dailyBrief(events, notes, on, state, at(9).getTime()), [
    'Today: 2 more meetings.',
    'Free from 09:00 to 10:00.',
    '2 open tasks with your name in meeting notes.',
  ]);
  assert.equal(dailyBrief(events, notes, on, state, at(11).getTime()), null);
  assert.ok(dailyBrief(events, notes, on, state, at(9, 0, 31).getTime()));
  assert.equal(dailyBrief(events, notes, light, {}, at(9).getTime()), null);
});

test('without a name, the summary leaves tasks out', () => {
  assert.equal(dailyBrief([], notes, { help: 'on' }, {}, at(9).getTime()).length, 2);
});
