// cephylas の画面のブラウザ側（prd/06-web-topcoat.md §サーバとクライアントの分担）。
//
// サーバ（src/charts.rs）が組み立てたチャートごとの指定（`data-chart` の JSON）を Chart.js に渡して描き、
// 操作（凡例兼フィルタ、Memory の RAM / RAM+swap の切り替え）だけを受け持つ。
// 色・横軸の範囲・データセットの組み立てはサーバで済んでいる。ビルドの工程は持たない。
//
// 先頭の凡例のクリックの判定は、DOM に触らない純粋な関数で、node から読み込んで確かめる
// （tests/legend-click.test.mjs）。規則は prd/03-web.md §凡例兼フィルタ。
(function () {
  'use strict';

  // ---------------------------------------------------------------------------
  // 凡例のクリックの判定（純粋な関数。時刻は引数で受け取る）
  // ---------------------------------------------------------------------------

  /** ダブルの判定に使う間隔。シングルの反映もこの時間だけ遅れる。 */
  var DOUBLE_CLICK_THRESHOLD_MS = 250;

  /** { pending: 予約中のシングル {name, at} | null, lastDouble: 直近のダブル {name, at} | null } */
  var initialLegendClickState = { pending: null, lastDouble: null };

  function within(mark, click) {
    return (
      mark !== null &&
      mark.name === click.name &&
      click.at - mark.at < DOUBLE_CLICK_THRESHOLD_MS
    );
  }

  /**
   * クリック 1 回を処理し、次の状態と、呼び出し側が行うことを返す。
   * click は { name, at, isOnlyVisible }。action は次のどれか。
   * - { type: 'schedule-toggle', name, flush }: name の toggle を予約する。flush が null でなければ、
   *   別のチップの予約を取り消し、flush の toggle を先にその場で行う
   * - { type: 'isolate', name }: 予約を取り消し、name だけを表示する
   * - { type: 'clear' }: 予約を取り消し、全表示に戻す
   * - { type: 'discard' }: 何もしない（ダブルの直後の、同じチップへの余分なクリック）
   */
  function reduceLegendClick(state, click) {
    var mark = { name: click.name, at: click.at };

    // 同じチップのダブルを処理してから閾値内なら捨てる（期間はダブルの時刻から数え、延ばさない）
    if (within(state.lastDouble, mark)) {
      return { state: state, action: { type: 'discard' } };
    }

    // 同じチップのシングルが予約中で閾値内ならダブル
    if (within(state.pending, mark)) {
      return {
        state: { pending: null, lastDouble: mark },
        action: click.isOnlyVisible
          ? { type: 'clear' }
          : { type: 'isolate', name: click.name },
      };
    }

    // それ以外はシングル。残っている予約は、先に反映させてから新しい予約を入れる
    return {
      state: { pending: mark, lastDouble: state.lastDouble },
      action: {
        type: 'schedule-toggle',
        name: click.name,
        flush: state.pending ? state.pending.name : null,
      },
    };
  }

  /** 予約していた toggle を反映した（タイマーが走った）あとの状態。 */
  function settleLegendToggle(state) {
    return { pending: null, lastDouble: state.lastDouble };
  }

  /**
   * サーバが書いた `dt`（先頭は秒の値、2 つ目からは前の点からの秒数）を、ミリ秒の時刻の並びに戻す。
   * 書き出し側は topcoat/src/charts.rs の `serialize_time_deltas`。
   */
  function decodeTimes(dt) {
    var sec = 0;
    return dt.map(function (d) {
      sec += d;
      return sec * 1000;
    });
  }

  globalThis.CephylasLegend = {
    decodeTimes: decodeTimes,
    DOUBLE_CLICK_THRESHOLD_MS: DOUBLE_CLICK_THRESHOLD_MS,
    initialLegendClickState: initialLegendClickState,
    reduceLegendClick: reduceLegendClick,
    settleLegendToggle: settleLegendToggle,
  };

  if (typeof document === 'undefined') return;

  // ---------------------------------------------------------------------------
  // チャート
  // ---------------------------------------------------------------------------

  /** 非表示のコンテナ名の集合。Containers のチャートで共有し、保存しない。 */
  var hidden = new Set();
  /** 描いたチャート。{ chart, root } */
  var charts = [];

  function toChartDatasets(datasets) {
    return datasets.map(function (d) {
      var data = decodeTimes(d.dt).map(function (x, i) {
        return { x: x, y: d.v[i] };
      });
      return {
        label: d.label,
        containerName: d.container,
        data: data,
        borderColor: d.color,
        backgroundColor: d.background,
        borderDash: d.line === 'dashed' ? [5, 5] : [],
        borderWidth: d.borderWidth || 2,
        stack: d.stack,
        // 積み上げの面は 1 つ下の面との間を塗る
        fill: d.fill ? 'stack' : false,
        hidden: d.container ? hidden.has(d.container) : false,
      };
    });
  }

  function createChart(root, spec) {
    var canvas = root.querySelector('canvas');
    return new Chart(canvas, {
      type: 'line',
      data: { datasets: toChartDatasets(spec.datasets) },
      options: {
        animation: false,
        maintainAspectRatio: false,
        // ホバー位置に最も近い 1 点だけを tooltip に出す
        interaction: { mode: 'nearest', intersect: false },
        plugins: {
          // タイトルと凡例は HTML 側で出す
          title: { display: false },
          legend: { display: false },
        },
        elements: {
          point: { radius: 0, hoverRadius: 4, hitRadius: 10 },
          line: { borderWidth: 2 },
        },
        scales: {
          x: {
            type: 'time',
            // 目盛の境界に合わせて範囲を広げる。全チャートが同じ範囲から広げるので目盛も揃う
            bounds: 'ticks',
            suggestedMin: spec.suggestedMin,
            suggestedMax: spec.suggestedMax,
            time: {
              minUnit: 'minute',
              displayFormats: { minute: 'HH:mm', hour: 'HH:mm' },
              tooltipFormat: 'yyyy-MM-dd HH:mm:ss',
            },
            ticks: { maxRotation: 0, autoSkip: true, autoSkipPadding: 20 },
          },
          y: {
            min: 0,
            max: spec.yMax,
            stacked: spec.stacked,
            title: { display: true, text: spec.yLabel },
          },
        },
      },
    });
  }

  // ---------------------------------------------------------------------------
  // フィルタ
  // ---------------------------------------------------------------------------

  function applyFilter() {
    charts.forEach(function (entry) {
      entry.chart.data.datasets.forEach(function (d) {
        d.hidden = d.containerName ? hidden.has(d.containerName) : false;
      });
      entry.chart.update('none');
    });
    document.querySelectorAll('[data-container]').forEach(function (chip) {
      var isHidden = hidden.has(chip.dataset.container);
      chip.setAttribute('aria-pressed', isHidden ? 'false' : 'true');
    });
  }

  function toggle(name) {
    if (hidden.has(name)) hidden.delete(name);
    else hidden.add(name);
    applyFilter();
  }

  function isolate(name, allNames) {
    hidden = new Set(allNames.filter(function (n) { return n !== name; }));
    applyFilter();
  }

  function clear() {
    hidden = new Set();
    applyFilter();
  }

  /** 1 つの凡例のチップに、クリックの判定とタイマーを付ける。 */
  function wireLegend(root) {
    var chips = Array.prototype.slice.call(root.querySelectorAll('[data-container]'));
    if (chips.length === 0) return;
    var allNames = chips.map(function (c) { return c.dataset.container; });
    var clickState = initialLegendClickState;
    var timer = null;

    function cancelTimer() {
      if (timer !== null) clearTimeout(timer);
      timer = null;
    }

    function handleClick(name) {
      var visible = allNames.filter(function (n) { return !hidden.has(n); });
      var result = reduceLegendClick(clickState, {
        name: name,
        at: performance.now(),
        isOnlyVisible: visible.length === 1 && visible[0] === name,
      });
      clickState = result.state;
      var action = result.action;
      switch (action.type) {
        case 'discard':
          return;
        case 'isolate':
          cancelTimer();
          isolate(action.name, allNames);
          return;
        case 'clear':
          cancelTimer();
          clear();
          return;
        case 'schedule-toggle':
          cancelTimer();
          if (action.flush !== null) toggle(action.flush);
          timer = setTimeout(function () {
            timer = null;
            clickState = settleLegendToggle(clickState);
            toggle(action.name);
          }, DOUBLE_CLICK_THRESHOLD_MS);
          return;
      }
    }

    chips.forEach(function (chip) {
      chip.addEventListener('click', function () {
        handleClick(chip.dataset.container);
      });
      // Enter の押しっぱなし（キーリピート）をクリックの連打として扱わない
      chip.addEventListener('keydown', function (e) {
        if (e.repeat && e.key === 'Enter') e.preventDefault();
      });
    });
  }

  /** Memory の RAM / RAM+swap の切り替え。core に取り直さない。 */
  function wireVariants(root, spec, chart) {
    var buttons = root.querySelectorAll('[data-variant]');
    var title = root.querySelector('h3');
    buttons.forEach(function (button) {
      button.addEventListener('click', function () {
        var variant = spec.variants.find(function (v) {
          return v.key === button.dataset.variant;
        });
        if (!variant) return;
        buttons.forEach(function (b) {
          b.setAttribute('aria-checked', b === button ? 'true' : 'false');
        });
        title.textContent = variant.title;
        chart.data.datasets = toChartDatasets(variant.datasets);
        chart.update('none');
      });
    });
  }

  function init() {
    document.querySelectorAll('[data-chart]').forEach(function (root) {
      var spec = JSON.parse(root.dataset.chart);
      var chart = createChart(root, spec);
      charts.push({ chart: chart, root: root });
      wireLegend(root);
      if (spec.variants) wireVariants(root, spec, chart);
    });
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
