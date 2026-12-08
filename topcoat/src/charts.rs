//! core の応答から、チャート 8 枚分の描画の指定（`ChartSpec`）を組み立てる。
//!
//! 規則は prd/03-web.md §データ取得・§チャート・§ホスト全体のチャート・§色と同じにする。
//! 1 回のリクエストで 8 枚分のデータを持つので、画面全体での決めごと（コンテナの色・横軸の範囲）は
//! ここで 1 回計算する（prd/06-web-topcoat.md §サーバとクライアントの分担）。
//! ブラウザ（assets/app.js）は、この指定を Chart.js に渡して描くだけである。

use std::collections::BTreeSet;

use serde::Serialize;

use crate::{
    core_client::FetchError,
    usages::{
        Cpu, HostCpu, HostMemory, HostPressure, Io, Memory, MemoryPressure, Net, PerContainer,
        Series,
    },
};

/// Tableau 10。コンテナ名の一覧での位置で割り当てる（prd/03-web.md §色）。
const PALETTE: [&str; 10] = [
    "#4e79a7", // blue
    "#f28e2b", // orange
    "#e15759", // red
    "#76b7b2", // teal
    "#59a14f", // green
    "#edc948", // yellow
    "#b07aa1", // purple
    "#ff9da7", // pink
    "#9c755f", // brown
    "#bab0ac", // gray
];

/// ホスト全体の資源ごとの色（prd/03-web.md §ホスト全体のチャート）。
mod host_color {
    pub const CPU: &str = "#4e79a7";
    pub const MEMORY: &str = "#59a14f";
    pub const SWAP: &str = "#b07aa1";
    pub const IO: &str = "#f28e2b";
    // メモリの内訳。下から used / shared / buff/cache / free。
    pub const USED: &str = "#59a14f";
    pub const SHARED: &str = "#76b7b2";
    pub const CACHE: &str = "#edc948";
    pub const FREE: &str = "#bab0ac";
}

/// 塗り（積み上げ面）に使う半透明の色。
fn translucent(hex: &str) -> String {
    let h = hex.trim_start_matches('#');
    let channel = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
    format!("rgba({},{},{},0.5)", channel(0), channel(2), channel(4))
}

/// 線種。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Line {
    Solid,
    Dashed,
}

/// Chart.js のデータセット 1 本分。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dataset {
    pub label: String,
    /// コンテナの系列ならそのコンテナ名（フィルタと色の対応付けに使う）。ホスト全体の系列は無い。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    /// 時刻（ミリ秒）。HTML には `dt`（秒の差分）として書き出す（`serialize_time_deltas`）。
    #[serde(rename = "dt", serialize_with = "serialize_time_deltas")]
    pub t: Vec<i64>,
    pub v: Vec<Option<f64>>,
    pub line: Line,
    pub color: String,
    pub background: String,
    /// 積み上げのまとまり。同じ値のデータセットどうしが積み上がる。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stack: Option<String>,
    /// 1 つ下の面との間を塗る（`fill: 'stack'`）。
    pub fill: bool,
    /// 線の太さ。無ければ既定の 2。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_width: Option<u8>,
}

/// 時刻を「先頭は秒の値、2 つ目からは前の点からの秒数」の並びで書き出す（prd/06 §サーバとクライアントの分担）。
///
/// 13 桁のミリ秒を点ごとに書くと、時刻だけでページの 7 割を占める。秒に丸めてから差を取るので、
/// 元に戻した値は `round(t / 1000) * 1000` に一致し、誤差は溜まらない。ブラウザ側（assets/app.js の
/// `decodeTimes`）が足し上げて戻す。
fn serialize_time_deltas<S: serde::Serializer>(t: &[i64], s: S) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;
    let mut seq = s.serialize_seq(Some(t.len()))?;
    let mut prev = 0;
    for &ms in t {
        let sec = (ms as f64 / 1000.0).round() as i64;
        seq.serialize_element(&(sec - prev))?;
        prev = sec;
    }
    seq.end()
}

impl Dataset {
    fn host(label: impl Into<String>, series: &Series, line: Line, color: &str) -> Self {
        Dataset {
            label: label.into(),
            container: None,
            t: series.t.clone(),
            v: series.v.clone(),
            line,
            color: color.to_string(),
            background: translucent(color),
            stack: None,
            fill: false,
            border_width: None,
        }
    }

    /// コンテナの系列。色はあとで画面全体の名前の一覧から当てる（`assign_container_colors`）。
    fn container(name: &str, label: impl Into<String>, series: &Series, line: Line) -> Self {
        Dataset {
            label: label.into(),
            container: Some(name.to_string()),
            t: series.t.clone(),
            v: series.v.clone(),
            line,
            color: String::new(),
            background: String::new(),
            stack: None,
            fill: false,
            border_width: None,
        }
    }

    fn time_range(&self) -> Option<(i64, i64)> {
        Some((*self.t.iter().min()?, *self.t.iter().max()?))
    }
}

/// 表示の切り替え（Memory の RAM / RAM+swap）の 1 つ分。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Variant {
    pub key: &'static str,
    pub label: &'static str,
    pub title: &'static str,
    pub datasets: Vec<Dataset>,
}

/// チャート 1 枚分の描画の指定。HTML に JSON で埋め込み、assets/app.js が読む。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub y_label: &'static str,
    pub stacked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y_max: Option<f64>,
    /// 最初に描くデータセット。切り替えがあるときは `variants[0]` と同じ。
    pub datasets: Vec<Dataset>,
    /// 表示の切り替え。無ければ空。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<Variant>,
    /// 画面全体で揃えた横軸の範囲（`suggestedMin` / `suggestedMax`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggested_min: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggested_max: Option<i64>,
}

impl ChartSpec {
    fn new(id: &'static str, title: &'static str, datasets: Vec<Dataset>) -> Self {
        ChartSpec {
            id,
            title,
            y_label: "%",
            stacked: false,
            y_max: None,
            datasets,
            variants: Vec::new(),
            suggested_min: None,
            suggested_max: None,
        }
    }

    fn all_datasets_mut(&mut self) -> impl Iterator<Item = &mut Dataset> {
        self.datasets
            .iter_mut()
            .chain(self.variants.iter_mut().flat_map(|v| v.datasets.iter_mut()))
    }

    fn all_datasets(&self) -> impl Iterator<Item = &Dataset> {
        self.datasets
            .iter()
            .chain(self.variants.iter().flat_map(|v| v.datasets.iter()))
    }

    /// 凡例兼フィルタのチップに並べるコンテナ名（重複を除き、データセットの順）。
    pub fn container_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = Vec::new();
        for name in self.datasets.iter().filter_map(|d| d.container.as_deref()) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// 押せない凡例の項目（ホスト全体の系列）。
    pub fn fixed_legend(&self) -> impl Iterator<Item = &Dataset> {
        self.datasets.iter().filter(|d| d.container.is_none())
    }
}

/// 取得の結果。失敗ならそのチャートの代わりに文言を出す。
pub type ChartResult = Result<ChartSpec, FetchError>;

pub fn cpu_chart(usages: &PerContainer<Cpu>) -> ChartSpec {
    let datasets = usages
        .iter()
        .map(|(name, u)| Dataset::container(name, name.as_str(), &u.percentage, Line::Solid))
        .collect();
    ChartSpec::new("chart-cpu", "CPU usage (%)", datasets)
}

pub fn memory_chart(usages: &PerContainer<Memory>) -> ChartSpec {
    let ram: Vec<Dataset> = usages
        .iter()
        .map(|(name, u)| Dataset::container(name, name.as_str(), &u.percentage, Line::Solid))
        .collect();
    let title = "Memory usage (%)";
    // swap 込みの値が 1 つも無ければ、切り替えを出さない（選んでも線が描かれないため）。
    let has_with_swap = usages
        .values()
        .any(|u| u.with_swap.as_ref().is_some_and(Series::has_value));
    let mut spec = ChartSpec::new("chart-memory", title, ram.clone());
    if has_with_swap {
        let empty = Series {
            t: Vec::new(),
            v: Vec::new(),
        };
        let with_swap = usages
            .iter()
            .map(|(name, u)| {
                Dataset::container(
                    name,
                    name.as_str(),
                    u.with_swap.as_ref().unwrap_or(&empty),
                    Line::Solid,
                )
            })
            .collect();
        spec.variants = vec![
            Variant {
                key: "ram",
                label: "RAM",
                title,
                datasets: ram,
            },
            Variant {
                key: "withSwap",
                label: "RAM+swap",
                title: "Memory usage incl. swap (%)",
                datasets: with_swap,
            },
        ];
    }
    spec
}

pub fn memory_pressure_chart(usages: &PerContainer<MemoryPressure>) -> ChartSpec {
    let datasets = usages
        .iter()
        .flat_map(|(name, u)| {
            [
                Dataset::container(name, format!("{name} some"), &u.some, Line::Solid),
                Dataset::container(name, format!("{name} full"), &u.full, Line::Dashed),
            ]
        })
        .collect();
    ChartSpec::new(
        "chart-memory-pressure",
        "Memory pressure (%) — solid: some, dashed: full",
        datasets,
    )
}

pub fn io_chart(usages: &PerContainer<Io>) -> ChartSpec {
    let datasets = usages
        .iter()
        .flat_map(|(name, u)| {
            [
                Dataset::container(name, format!("{name} read"), &u.read, Line::Solid),
                Dataset::container(name, format!("{name} write"), &u.write, Line::Dashed),
            ]
        })
        .collect();
    let mut spec = ChartSpec::new(
        "chart-io",
        "IO speeds (kBps) — solid: read, dashed: write",
        datasets,
    );
    spec.y_label = "kBps";
    spec
}

pub fn net_chart(usages: &PerContainer<Net>) -> ChartSpec {
    let datasets = usages
        .iter()
        .flat_map(|(name, u)| {
            [
                Dataset::container(name, format!("{name} recv"), &u.recv, Line::Solid),
                Dataset::container(name, format!("{name} send"), &u.send, Line::Dashed),
            ]
        })
        .collect();
    let mut spec = ChartSpec::new(
        "chart-net",
        "Net speeds (kBps) — solid: recv, dashed: send",
        datasets,
    );
    spec.y_label = "kBps";
    spec
}

pub fn host_cpu_chart(usage: &HostCpu) -> ChartSpec {
    ChartSpec::new(
        "chart-host-cpu",
        "Host CPU usage (%)",
        vec![Dataset::host(
            "cpu",
            &usage.percentage,
            Line::Solid,
            host_color::CPU,
        )],
    )
}

pub fn host_memory_chart(usage: &HostMemory) -> ChartSpec {
    let mut swap = Dataset::host("swap", &usage.swap, Line::Dashed, host_color::SWAP);
    // 内訳の面とは別に積む（積み上げに加えない）
    swap.stack = Some("swap".into());

    // 内訳を返さない古い core、または内訳を読めないホストでは、使用率の折れ線で描く
    let breakdown = match (&usage.used, &usage.shared, &usage.cache, &usage.free) {
        (Some(used), Some(shared), Some(cache), Some(free)) if used.has_value() => {
            Some((used, shared, cache, free))
        }
        _ => None,
    };
    let Some((used, shared, cache, free)) = breakdown else {
        return ChartSpec::new(
            "chart-host-memory",
            "Host memory usage (%) — solid: memory, dashed: swap",
            vec![
                Dataset::host("memory", &usage.memory, Line::Solid, host_color::MEMORY),
                swap,
            ],
        );
    };

    // 内訳を下から積み上げる（和は 100%）。core は 4 系列を同じ時刻の点で返す。
    let mut datasets: Vec<Dataset> = [
        ("used", used, host_color::USED),
        ("shared", shared, host_color::SHARED),
        ("buff/cache", cache, host_color::CACHE),
        ("free", free, host_color::FREE),
    ]
    .into_iter()
    .map(|(label, series, color)| {
        let mut d = Dataset::host(label, series, Line::Solid, color);
        d.stack = Some("memory".into());
        d.fill = true;
        d.border_width = Some(1);
        d
    })
    .collect();
    datasets.push(swap);

    // core を内訳を足した版に上げた直後は、窓に内訳の無い点が残る（最長 24 時間）。
    // その区間は積み上げが描けないので、内訳の無い点についてだけ memory の値を折れ線で描く。
    // core は memory と内訳を同じ時刻の点で返すので、添字で対応が取れる。
    let without_breakdown: Vec<Option<f64>> = usage
        .memory
        .v
        .iter()
        .enumerate()
        .map(|(i, v)| match used.v.get(i) {
            Some(None) => *v,
            _ => None,
        })
        .collect();
    if without_breakdown.iter().any(Option::is_some) {
        let mut d = Dataset::host(
            "memory (before breakdown)",
            &Series {
                t: usage.memory.t.clone(),
                v: without_breakdown,
            },
            Line::Solid,
            host_color::MEMORY,
        );
        d.stack = Some("memory-without-breakdown".into());
        datasets.push(d);
    }

    let mut spec = ChartSpec::new(
        "chart-host-memory",
        "Host memory usage (%) — stacked: used / shared / buff/cache / free, dashed: swap",
        datasets,
    );
    spec.stacked = true;
    // 内訳の和は 100%、swap も 100% を超えない
    spec.y_max = Some(100.0);
    spec
}

pub fn host_pressure_chart(p: &HostPressure) -> ChartSpec {
    // cpu の full は描かない（ホスト全体ではカーネル 5.13 以降常に 0）。
    let datasets = vec![
        Dataset::host("cpu some", &p.cpu_some, Line::Solid, host_color::CPU),
        Dataset::host(
            "memory some",
            &p.memory_some,
            Line::Solid,
            host_color::MEMORY,
        ),
        Dataset::host(
            "memory full",
            &p.memory_full,
            Line::Dashed,
            host_color::MEMORY,
        ),
        Dataset::host("io some", &p.io_some, Line::Solid, host_color::IO),
        Dataset::host("io full", &p.io_full, Line::Dashed, host_color::IO),
    ];
    ChartSpec::new(
        "chart-host-pressure",
        "Host pressure (%) — solid: some, dashed: full",
        datasets,
    )
}

/// 画面全体での決めごとを当てる。
///
/// - **色**: Containers のチャートのコンテナ名の和集合をコードポイント順に並べ、その位置で
///   Tableau 10 を割り当てる。同じコンテナは全チャートで同じ色になる。
/// - **横軸の範囲**: 全チャートの時刻の最小〜最大を、全チャートの `suggestedMin` / `suggestedMax` にする。
pub fn apply_page_wide(charts: &mut [&mut ChartResult]) {
    let names: BTreeSet<String> = charts
        .iter()
        .filter_map(|c| c.as_ref().ok())
        .flat_map(|spec| spec.all_datasets().filter_map(|d| d.container.clone()))
        .collect();
    let names: Vec<String> = names.into_iter().collect();

    let range = charts
        .iter()
        .filter_map(|c| c.as_ref().ok())
        .flat_map(|spec| spec.all_datasets().filter_map(Dataset::time_range))
        .reduce(|(a_min, a_max), (b_min, b_max)| (a_min.min(b_min), a_max.max(b_max)));

    for chart in charts.iter_mut() {
        let Ok(spec) = chart else { continue };
        for d in spec.all_datasets_mut() {
            if let Some(name) = &d.container {
                let index = names.binary_search(name).unwrap_or(0);
                let color = PALETTE[index % PALETTE.len()];
                d.color = color.to_string();
                d.background = translucent(color);
            }
        }
        spec.suggested_min = range.map(|r| r.0);
        spec.suggested_max = range.map(|r| r.1);
    }
}

/// コンテナ名の色（凡例のチップに使う。線の色と同じ値）。
pub fn container_color(spec: &ChartSpec, name: &str) -> String {
    spec.datasets
        .iter()
        .find(|d| d.container.as_deref() == Some(name))
        .map(|d| d.color.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(t: &[i64], v: &[Option<f64>]) -> Series {
        Series {
            t: t.to_vec(),
            v: v.to_vec(),
        }
    }

    fn cpu(names: &[&str], t: &[i64]) -> PerContainer<Cpu> {
        names
            .iter()
            .map(|n| {
                (
                    n.to_string(),
                    Cpu {
                        percentage: series(t, &vec![Some(1.0); t.len()]),
                    },
                )
            })
            .collect()
    }

    #[test]
    fn colors_come_from_the_union_of_container_names() {
        // CPU は web と db、IO は cache と web を持つ。和集合は cache / db / web。
        let mut a: ChartResult = Ok(cpu_chart(&cpu(&["web", "db"], &[1])));
        let io: PerContainer<Io> = ["cache", "web"]
            .iter()
            .map(|n| {
                (
                    n.to_string(),
                    Io {
                        read: series(&[1], &[None]),
                        write: series(&[1], &[None]),
                    },
                )
            })
            .collect();
        let mut b: ChartResult = Ok(io_chart(&io));
        let mut failed: ChartResult = Err(FetchError::Timeout);
        apply_page_wide(&mut [&mut a, &mut b, &mut failed]);

        let a = a.unwrap();
        let b = b.unwrap();
        assert_eq!(container_color(&a, "db"), PALETTE[1]);
        assert_eq!(container_color(&a, "web"), PALETTE[2]);
        assert_eq!(container_color(&b, "cache"), PALETTE[0]);
        assert_eq!(container_color(&b, "web"), PALETTE[2]);
        assert_eq!(b.datasets[1].background, "rgba(78,121,167,0.5)");
    }

    #[test]
    fn time_range_is_shared_by_all_charts() {
        let mut a: ChartResult = Ok(cpu_chart(&cpu(&["web"], &[100, 200])));
        let mut b: ChartResult = Ok(host_cpu_chart(&HostCpu {
            percentage: series(&[50, 150], &[None, None]),
        }));
        apply_page_wide(&mut [&mut a, &mut b]);
        for spec in [a.unwrap(), b.unwrap()] {
            assert_eq!(
                (spec.suggested_min, spec.suggested_max),
                (Some(50), Some(200))
            );
        }
    }

    #[test]
    fn charts_without_points_leave_the_range_open() {
        let mut a: ChartResult = Ok(cpu_chart(&cpu(&[], &[])));
        apply_page_wide(&mut [&mut a]);
        let a = a.unwrap();
        assert_eq!((a.suggested_min, a.suggested_max), (None, None));
    }

    #[test]
    fn io_has_solid_read_and_dashed_write_per_container() {
        let io: PerContainer<Io> = [(
            "web".to_string(),
            Io {
                read: series(&[1], &[Some(1.0)]),
                write: series(&[1], &[Some(2.0)]),
            },
        )]
        .into_iter()
        .collect();
        let spec = io_chart(&io);
        let lines: Vec<(&str, Line)> = spec
            .datasets
            .iter()
            .map(|d| (d.label.as_str(), d.line))
            .collect();
        assert_eq!(
            lines,
            [("web read", Line::Solid), ("web write", Line::Dashed)]
        );
        assert_eq!(spec.container_names(), ["web"]);
        assert_eq!(spec.y_label, "kBps");
    }

    #[test]
    fn memory_toggle_appears_only_with_swap_values() {
        let without: PerContainer<Memory> = [(
            "web".to_string(),
            Memory {
                percentage: series(&[1], &[Some(1.0)]),
                with_swap: Some(series(&[1], &[None])),
            },
        )]
        .into_iter()
        .collect();
        assert!(memory_chart(&without).variants.is_empty());

        let with: PerContainer<Memory> = [
            (
                "db".to_string(),
                Memory {
                    percentage: series(&[1], &[Some(1.0)]),
                    with_swap: None,
                },
            ),
            (
                "web".to_string(),
                Memory {
                    percentage: series(&[1], &[Some(1.0)]),
                    with_swap: Some(series(&[1], &[Some(3.0)])),
                },
            ),
        ]
        .into_iter()
        .collect();
        let spec = memory_chart(&with);
        let keys: Vec<&str> = spec.variants.iter().map(|v| v.key).collect();
        assert_eq!(keys, ["ram", "withSwap"]);
        assert_eq!(spec.datasets, spec.variants[0].datasets);
        // withSwap を持たないコンテナは空の系列にする（凡例のチップは両方で同じ）
        assert!(spec.variants[1].datasets[0].t.is_empty());
        assert_eq!(spec.variants[1].title, "Memory usage incl. swap (%)");
    }

    fn host_memory(used: Option<Vec<Option<f64>>>) -> HostMemory {
        let t = [1, 2, 3];
        let part = |v: &[Option<f64>]| Some(series(&t, v));
        HostMemory {
            memory: series(&t, &[Some(60.0), Some(61.0), Some(62.0)]),
            swap: series(&t, &[Some(5.0), Some(5.0), Some(5.0)]),
            used: used.map(|v| series(&t, &v)),
            shared: part(&[None, Some(1.0), Some(1.0)]),
            cache: part(&[None, Some(20.0), Some(20.0)]),
            free: part(&[None, Some(19.0), Some(18.0)]),
        }
    }

    #[test]
    fn host_memory_falls_back_to_lines_without_breakdown() {
        let spec = host_memory_chart(&host_memory(None));
        assert!(!spec.stacked);
        let labels: Vec<&str> = spec.datasets.iter().map(|d| d.label.as_str()).collect();
        assert_eq!(labels, ["memory", "swap"]);

        // 内訳の項目はあるが値が 1 つも無い（読めないホスト）も同じ
        let spec = host_memory_chart(&host_memory(Some(vec![None, None, None])));
        assert!(!spec.stacked);
    }

    #[test]
    fn host_memory_is_stacked_with_a_line_for_points_before_the_breakdown() {
        let spec = host_memory_chart(&host_memory(Some(vec![None, Some(40.0), Some(41.0)])));
        assert!(spec.stacked);
        assert_eq!(spec.y_max, Some(100.0));
        let labels: Vec<&str> = spec.datasets.iter().map(|d| d.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "used",
                "shared",
                "buff/cache",
                "free",
                "swap",
                "memory (before breakdown)"
            ]
        );
        assert!(
            spec.datasets[..4]
                .iter()
                .all(|d| d.fill && d.stack.as_deref() == Some("memory"))
        );
        assert_eq!(spec.datasets[4].stack.as_deref(), Some("swap"));
        let before = &spec.datasets[5];
        assert_eq!(before.v, [Some(60.0), None, None]);
        assert!(!before.fill);

        // 全点に内訳があれば、その線は足さない
        let spec = host_memory_chart(&host_memory(Some(vec![Some(1.0), Some(40.0), Some(41.0)])));
        assert_eq!(spec.datasets.len(), 5);
    }

    #[test]
    fn host_pressure_draws_five_series_without_cpu_full() {
        let s = || series(&[1], &[Some(0.0)]);
        let spec = host_pressure_chart(&HostPressure {
            cpu_some: s(),
            cpu_full: s(),
            memory_some: s(),
            memory_full: s(),
            io_some: s(),
            io_full: s(),
        });
        let labels: Vec<&str> = spec.datasets.iter().map(|d| d.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "cpu some",
                "memory some",
                "memory full",
                "io some",
                "io full"
            ]
        );
        assert_eq!(spec.fixed_legend().count(), 5);
    }

    #[test]
    fn times_are_written_as_second_deltas() {
        let d = Dataset::host(
            "cpu",
            &series(
                &[1_796_655_610_007, 1_796_655_670_005, 1_796_655_780_499],
                &[None; 3],
            ),
            Line::Solid,
            "#000000",
        );
        let json = serde_json::to_value(&d).unwrap();
        assert_eq!(json["dt"], serde_json::json!([1_796_655_610, 60, 110]));
        assert!(json.get("t").is_none());
    }
}
