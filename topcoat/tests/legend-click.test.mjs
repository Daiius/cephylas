// assets/app.js の凡例のクリックの判定を確かめる。DOM は使わない（document が無いと判定の関数だけを公開して戻る）。
//
//   node --test topcoat/tests/legend-click.test.mjs
//
// 規則は prd/03-web.md §凡例兼フィルタ。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const source = readFileSync(new URL('../assets/app.js', import.meta.url), 'utf8');
const context = vm.createContext({});
vm.runInContext(source, context);
const {
  DOUBLE_CLICK_THRESHOLD_MS: T,
  initialLegendClickState,
  reduceLegendClick,
  settleLegendToggle,
} = context.CephylasLegend;

// vm の別の realm で作られたオブジェクトは deepEqual のプロトタイプ比較で食い違うので、JSON に通して比べる
const plain = (value) => JSON.parse(JSON.stringify(value));

const click = (state, name, at, isOnlyVisible = false) =>
  reduceLegendClick(state, { name, at, isOnlyVisible });

test('single click schedules a toggle', () => {
  const { state, action } = click(initialLegendClickState, 'web', 0);
  assert.deepEqual(plain(action), { type: 'schedule-toggle', name: 'web', flush: null });
  assert.deepEqual(plain(state.pending), { name: 'web', at: 0 });
});

test('double click isolates, and on an isolated chip clears', () => {
  const first = click(initialLegendClickState, 'web', 0);
  const isolate = click(first.state, 'web', T - 1);
  assert.deepEqual(plain(isolate.action), { type: 'isolate', name: 'web' });

  const again = click(initialLegendClickState, 'web', 0, true);
  const clear = click(again.state, 'web', T - 1, true);
  assert.deepEqual(plain(clear.action), { type: 'clear' });
});

test('a second click after the threshold is a new single', () => {
  const first = click(initialLegendClickState, 'web', 0);
  const second = click(first.state, 'web', T);
  assert.equal(second.action.type, 'schedule-toggle');
  assert.equal(second.action.flush, 'web');
});

test('the third click of a triple click is discarded, measured from the double', () => {
  const s1 = click(initialLegendClickState, 'web', 0).state;
  const s2 = click(s1, 'web', 100).state; // ダブル
  const third = click(s2, 'web', 100 + T - 1);
  assert.equal(third.action.type, 'discard');
  // 捨てても期間は延ばさない
  const fourth = click(third.state, 'web', 100 + T);
  assert.equal(fourth.action.type, 'schedule-toggle');
});

test('a pending single is flushed when another chip is clicked', () => {
  const first = click(initialLegendClickState, 'web', 0);
  const other = click(first.state, 'db', 10);
  assert.deepEqual(plain(other.action), { type: 'schedule-toggle', name: 'db', flush: 'web' });
  // 別のチップへのクリックはダブルにならない
  const back = click(other.state, 'web', 20);
  assert.equal(back.action.type, 'schedule-toggle');
});

test('settling a toggle keeps the last double', () => {
  const s1 = click(initialLegendClickState, 'web', 0).state;
  const s2 = click(s1, 'web', 100).state;
  const s3 = click(s2, 'db', 400).state;
  const settled = settleLegendToggle(s3);
  assert.equal(settled.pending, null);
  assert.deepEqual(plain(settled.lastDouble), { name: 'web', at: 100 });
});

test('decodeTimes: 秒の差分をミリ秒の時刻に戻す', () => {
  const { decodeTimes } = context.CephylasLegend;
  assert.deepEqual(plain(decodeTimes([1796655610, 60, 110])), [1796655610000, 1796655670000, 1796655780000]);
  assert.deepEqual(plain(decodeTimes([])), []);
});
