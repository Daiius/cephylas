//! ホスト全体の統計を /proc から読み、使用率（%）にします
//!
//! - CPU: /proc/stat の先頭の `cpu` 行（全 CPU の合計。単位は USER_HZ の積算値）
//! - メモリと swap: /proc/meminfo（kB の瞬間値）
//! - PSI: /proc/pressure/{cpu,memory,io}（some / full の total。止まっていた累計 µs）
//!
//! コンテナの中でも、これらのファイルはホストの値を返します（マウントは要らない）
//! 読めないファイル・項目は、値が無いものとして扱います

use std::path::Path;

use super::log::option_to_string;
use super::pressure;

/// /proc の場所
pub const PROC_ROOT: &str = "/proc";

/// /proc/stat の `cpu` 行から求めた積算値（USER_HZ）
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct CpuTimes {
    /// 何かを実行していた時間（全体 − idle − iowait）
    pub busy: u64,
    /// 全体（user nice system idle iowait irq softirq steal の合計）
    pub total: u64,
}

/// /proc/meminfo から読んだ値（kB）
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct MemInfo {
    pub mem_total: Option<u64>,
    pub mem_available: Option<u64>,
    pub swap_total: Option<u64>,
    pub swap_free: Option<u64>,
    /// 内訳（used / shared / buff/cache / free）用
    pub mem_free: Option<u64>,
    pub buffers: Option<u64>,
    pub cached: Option<u64>,
    pub s_reclaimable: Option<u64>,
    pub shmem: Option<u64>,
}

/// PSI の some / full の累計（µs）
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Pressure {
    pub some: Option<u64>,
    pub full: Option<u64>,
}

/// 1回の読み取りで得た、ホスト全体の値
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct HostStats {
    pub cpu: Option<CpuTimes>,
    pub memory: MemInfo,
    pub cpu_pressure: Pressure,
    pub memory_pressure: Pressure,
    pub io_pressure: Pressure,
}

/// 読み取った値と、読み取った時点の単調時計（ミリ秒）
/// PSI の経過時間は、この時刻の差で測ります
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HostReading {
    pub stats: HostStats,
    pub monotonic_millis: u64,
}

/// /proc/stat の中身から、全 CPU の合計の行（`cpu `）を読みます
///
/// 形式: `cpu  user nice system idle iowait irq softirq steal guest guest_nice`
/// guest と guest_nice は user と nice に含まれているので数えません
/// iowait までの 5 項目が無い・数として読めない場合は None です
pub fn parse_proc_stat(content: &str) -> Option<CpuTimes> {
    let line = content.lines()
        .find(|line| line.split_whitespace().next() == Some("cpu"))?;
    let values: Vec<u64> = line.split_whitespace()
        .skip(1)
        .take(8)
        .map(|v| v.parse().ok())
        .collect::<Option<Vec<u64>>>()?;
    if values.len() < 5 {
        return None;
    }
    let total = values.iter().fold(0_u64, |acc, v| acc.saturating_add(*v));
    let idle = values[3].saturating_add(values[4]);

    Some(CpuTimes { busy: total.saturating_sub(idle), total })
}

/// /proc/meminfo の中身から、メモリと swap の値（kB）を読みます
///
/// 形式: `MemTotal:       16314348 kB` の行の並び
pub fn parse_meminfo(content: &str) -> MemInfo {
    let mut info = MemInfo::default();
    for line in content.lines() {
        let Some((key, rest)) = line.split_once(':') else { continue; };
        let target = match key {
            "MemTotal" => &mut info.mem_total,
            "MemAvailable" => &mut info.mem_available,
            "SwapTotal" => &mut info.swap_total,
            "SwapFree" => &mut info.swap_free,
            "MemFree" => &mut info.mem_free,
            "Buffers" => &mut info.buffers,
            "Cached" => &mut info.cached,
            "SReclaimable" => &mut info.s_reclaimable,
            "Shmem" => &mut info.shmem,
            _ => continue,
        };
        *target = rest.split_whitespace().next().and_then(|v| v.parse().ok());
    }

    info
}

/// PSI のファイルの中身を読みます（形式は pressure::parse_pressure）
fn parse_host_pressure(content: &str) -> Pressure {
    let (some, full) = pressure::parse_pressure(content);
    Pressure { some, full }
}

/// proc_root の下から、ホスト全体の値を読みます
/// 読めないファイルの値は None です
pub fn read_host_stats(proc_root: &Path) -> HostStats {
    let read = |name: &str| std::fs::read_to_string(proc_root.join(name)).ok();
    let pressure_of = |name: &str| read(name).as_deref()
        .map(parse_host_pressure)
        .unwrap_or_default();

    HostStats {
        cpu: read("stat").as_deref().and_then(parse_proc_stat),
        memory: read("meminfo").as_deref().map(parse_meminfo).unwrap_or_default(),
        cpu_pressure: pressure_of("pressure/cpu"),
        memory_pressure: pressure_of("pressure/memory"),
        io_pressure: pressure_of("pressure/io"),
    }
}

/// ホスト全体の 1 tick 分の使用率（%）
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct HostUsage {
    pub cpu: Option<f32>,
    pub memory: Option<f32>,
    pub swap: Option<f32>,
    pub cpu_some: Option<f32>,
    pub cpu_full: Option<f32>,
    pub memory_some: Option<f32>,
    pub memory_full: Option<f32>,
    pub io_some: Option<f32>,
    pub io_full: Option<f32>,
    /// メモリの内訳（MemTotal に対する %。4 つの和が 100 になる）
    pub mem_used: Option<f32>,
    pub mem_shared: Option<f32>,
    pub mem_cache: Option<f32>,
    pub mem_free: Option<f32>,
}

impl HostUsage {
    /// 値が1つも無ければ true です（記録しない）
    pub fn is_empty(&self) -> bool {
        *self == HostUsage::default()
    }
}

/// ログの1行の `host` の値。並びは変えない
impl std::fmt::Display for HostUsage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{{\"cpu\":{},\"memory\":{},\"swap\":{},\
              \"cpuSome\":{},\"cpuFull\":{},\
              \"memorySome\":{},\"memoryFull\":{},\
              \"ioSome\":{},\"ioFull\":{},\
              \"memUsed\":{},\"memShared\":{},\"memCache\":{},\"memFree\":{}}}",
            option_to_string(self.cpu),
            option_to_string(self.memory),
            option_to_string(self.swap),
            option_to_string(self.cpu_some),
            option_to_string(self.cpu_full),
            option_to_string(self.memory_some),
            option_to_string(self.memory_full),
            option_to_string(self.io_some),
            option_to_string(self.io_full),
            option_to_string(self.mem_used),
            option_to_string(self.mem_shared),
            option_to_string(self.mem_cache),
            option_to_string(self.mem_free),
        )
    }
}

/// 使用量 / 全体 を % にします。全体が無い・0 なら None です
fn ratio_percentage(used: u64, total: u64) -> Option<f32> {
    Some((used as f64 / total as f64 * 100_f64) as f32)
        .filter(|p| p.is_finite())
}

/// CPU の使用率: Δbusy / Δtotal × 100（0〜100。コア数は掛けない）
///
/// 積算値が戻った場合（差が負）は、その項目の差を 0 として扱います
/// iowait は戻ることがあり、busy の差が全体の差を上回りうるので、100% で頭打ちにします
fn cpu_percentage(current: CpuTimes, previous: CpuTimes) -> Option<f32> {
    let busy = current.busy.saturating_sub(previous.busy);
    let total = current.total.saturating_sub(previous.total);
    if total == 0 {
        return None;
    }
    ratio_percentage(busy, total).map(|p| p.min(100.0))
}

/// メモリの内訳（MemTotal に対する %）: (used, shared, buff/cache, free)
///
/// `free` コマンドと同じ分け方で、4 つの和が MemTotal になります
/// - free: MemFree
/// - buff/cache: Buffers + Cached + SReclaimable のうち、Shmem を除いた分（解放できる）
/// - shared: Shmem（tmpfs・共有メモリ。Cached に数えられるが、解放できない）
/// - used: 残り（MemTotal − MemFree − Buffers − Cached − SReclaimable）
/// 必要な項目が 1 つでも無い・MemTotal が 0 なら、すべて None です
fn memory_breakdown(memory: &MemInfo) -> Option<(f32, f32, f32, f32)> {
    let total = memory.mem_total.filter(|total| *total > 0)?;
    let free = memory.mem_free?.min(total);
    let cache_all = memory.buffers?
        .saturating_add(memory.cached?)
        .saturating_add(memory.s_reclaimable?)
        .min(total - free);
    let shared = memory.shmem?.min(cache_all);
    let used = total - free - cache_all;
    let pct = |v: u64| ratio_percentage(v, total);

    Some((pct(used)?, pct(shared)?, pct(cache_all - shared)?, pct(free)?))
}

/// 前回の読み取りとの差分から、ホスト全体の使用率を求めます
/// elapsed_millis は、前回の読み取りから今回までの、core の単調時計での経過時間です
///
/// メモリと swap は差分を取らない瞬間値で、今回の値だけから求めます
pub fn calc_host_usage(
    current: &HostStats,
    previous: &HostStats,
    elapsed_millis: u64,
) -> HostUsage {
    let memory = &current.memory;
    let pressure_of = |current: Pressure, previous: Pressure| (
        pressure::percentage(current.some, previous.some, elapsed_millis),
        pressure::percentage(current.full, previous.full, elapsed_millis),
    );
    let (cpu_some, cpu_full) = pressure_of(current.cpu_pressure, previous.cpu_pressure);
    let (memory_some, memory_full) =
        pressure_of(current.memory_pressure, previous.memory_pressure);
    let (io_some, io_full) = pressure_of(current.io_pressure, previous.io_pressure);
    let breakdown = memory_breakdown(memory);

    HostUsage {
        cpu: current.cpu.zip(previous.cpu)
            .and_then(|(current, previous)| cpu_percentage(current, previous)),
        memory: memory.mem_total.zip(memory.mem_available)
            .and_then(|(total, available)|
                ratio_percentage(total.saturating_sub(available), total)
            ),
        // swap が無い（SwapTotal が 0）ホストでは null
        swap: memory.swap_total.zip(memory.swap_free)
            .and_then(|(total, free)| ratio_percentage(total.saturating_sub(free), total)),
        cpu_some,
        cpu_full,
        memory_some,
        memory_full,
        io_some,
        io_full,
        mem_used: breakdown.map(|b| b.0),
        mem_shared: breakdown.map(|b| b.1),
        mem_cache: breakdown.map(|b| b.2),
        mem_free: breakdown.map(|b| b.3),
    }
}

/// ログの1行の `host` の値を読みます。オブジェクトでなければ None です
/// (項目を足す前の行には `host` が無い)
pub fn json_to_host_usage(json: &json::JsonValue) -> Option<HostUsage> {
    if !json.is_object() {
        return None;
    }
    Some(HostUsage {
        cpu: json["cpu"].as_f32(),
        memory: json["memory"].as_f32(),
        swap: json["swap"].as_f32(),
        cpu_some: json["cpuSome"].as_f32(),
        cpu_full: json["cpuFull"].as_f32(),
        memory_some: json["memorySome"].as_f32(),
        memory_full: json["memoryFull"].as_f32(),
        io_some: json["ioSome"].as_f32(),
        io_full: json["ioFull"].as_f32(),
        // 内訳を足す前の行には無い（null として復元する）
        mem_used: json["memUsed"].as_f32(),
        mem_shared: json["memShared"].as_f32(),
        mem_cache: json["memCache"].as_f32(),
        mem_free: json["memFree"].as_f32(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROC_STAT: &str = "\
cpu  4705 356 584 3699176 23060 0 277 0 0 0
cpu0 1393 280 260 924640 5739 0 106 0 0 0
intr 114930548 113199788 3 0 5 263 0 4 [... 50 more ...]
ctxt 1990473
";

    #[test]
    fn proc_stat_cpu_line_gives_busy_and_total() {
        let times = parse_proc_stat(PROC_STAT).unwrap();
        // 全体は先頭の8項目の合計。busy は idle と iowait を除いたもの
        assert_eq!(times.total, 4705 + 356 + 584 + 3699176 + 23060 + 0 + 277 + 0);
        assert_eq!(times.busy, 4705 + 356 + 584 + 277);
    }

    #[test]
    fn proc_stat_guest_is_not_counted_twice() {
        // guest（9項目目）と guest_nice は user / nice に含まれている
        let times = parse_proc_stat("cpu 10 0 0 80 10 0 0 0 999 999\n").unwrap();
        assert_eq!(times, CpuTimes { busy: 10, total: 100 });
    }

    #[test]
    fn unreadable_proc_stat_is_none() {
        assert_eq!(parse_proc_stat(""), None);
        // cpu0 だけでは読まない（合計の行が要る）
        assert_eq!(parse_proc_stat("cpu0 1 2 3 4 5\n"), None);
        // iowait までの5項目が無い
        assert_eq!(parse_proc_stat("cpu 1 2 3 4\n"), None);
        assert_eq!(parse_proc_stat("cpu 1 2 x 4 5\n"), None);
    }

    const MEMINFO: &str = "\
MemTotal:        2000000 kB
MemFree:          100000 kB
MemAvailable:     500000 kB
Buffers:           10000 kB
SwapCached:         1000 kB
SwapTotal:       2097148 kB
SwapFree:        1572861 kB
";

    #[test]
    fn meminfo_gives_memory_and_swap() {
        assert_eq!(parse_meminfo(MEMINFO), MemInfo {
            mem_total: Some(2_000_000),
            mem_available: Some(500_000),
            swap_total: Some(2_097_148),
            swap_free: Some(1_572_861),
            mem_free: Some(100_000),
            buffers: Some(10_000),
            ..MemInfo::default()
        });
        assert_eq!(parse_meminfo(""), MemInfo::default());
    }

    #[test]
    fn memory_breakdown_follows_free_and_sums_to_100() {
        let meminfo = "\
MemTotal:        1000000 kB
MemFree:          200000 kB
MemAvailable:     550000 kB
Buffers:           20000 kB
Cached:           300000 kB
SwapCached:            0 kB
Shmem:             50000 kB
SReclaimable:      30000 kB
";
        let info = parse_meminfo(meminfo);
        assert_eq!(info.cached, Some(300_000));
        assert_eq!(info.s_reclaimable, Some(30_000));
        assert_eq!(info.shmem, Some(50_000));
        // used = 1000000 − 200000 − (20000 + 300000 + 30000) = 450000
        // buff/cache = 350000 − Shmem 50000 = 300000
        assert_eq!(memory_breakdown(&info), Some((45.0, 5.0, 30.0, 20.0)));

        // 項目が 1 つでも無ければ、内訳は出さない（MEMINFO には Cached が無い）
        assert_eq!(memory_breakdown(&parse_meminfo(MEMINFO)), None);
        // 値が食い違っていても、各段は 0 以上で、和は MemTotal を超えない
        let odd = "MemTotal: 100 kB\nMemFree: 80 kB\nBuffers: 0 kB\nCached: 50 kB\n\
                   SReclaimable: 0 kB\nShmem: 60 kB\n";
        assert_eq!(memory_breakdown(&parse_meminfo(odd)), Some((0.0, 20.0, 0.0, 80.0)));
        // MemTotal が 0
        let zero = "MemTotal: 0 kB\nMemFree: 0 kB\nBuffers: 0 kB\nCached: 0 kB\n\
                    SReclaimable: 0 kB\nShmem: 0 kB\n";
        assert_eq!(memory_breakdown(&parse_meminfo(zero)), None);
    }

    fn stats(cpu: (u64, u64), meminfo: &str, pressure: u64) -> HostStats {
        let p = Pressure { some: Some(pressure), full: Some(pressure / 2) };
        HostStats {
            cpu: Some(CpuTimes { busy: cpu.0, total: cpu.1 }),
            memory: parse_meminfo(meminfo),
            cpu_pressure: p,
            memory_pressure: p,
            io_pressure: p,
        }
    }

    #[test]
    fn host_usage_is_calculated_from_the_difference() {
        let previous = stats((1_000, 10_000), MEMINFO, 1_000_000);
        let current = stats((1_250, 11_000), MEMINFO, 2_000_000);
        let usage = calc_host_usage(&current, &previous, 10_000);
        assert_eq!(usage, HostUsage {
            // 250 / 1000
            cpu: Some(25.0),
            // (2000000 − 500000) / 2000000
            memory: Some(75.0),
            // (2097148 − 1572861) / 2097148 = 25.00...
            swap: Some(((2_097_148 - 1_572_861) as f64 / 2_097_148_f64 * 100.0) as f32),
            // 1 秒 / 10 秒、0.5 秒 / 10 秒
            cpu_some: Some(10.0),
            cpu_full: Some(5.0),
            memory_some: Some(10.0),
            memory_full: Some(5.0),
            io_some: Some(10.0),
            io_full: Some(5.0),
            // MEMINFO は Cached などを持たないので、内訳は求めない
            ..HostUsage::default()
        });
    }

    #[test]
    fn host_cpu_is_capped_and_needs_progress() {
        let previous = stats((1_000, 10_000), MEMINFO, 0);
        // 全体が進んでいない: 求められない
        let usage = calc_host_usage(&stats((1_000, 10_000), MEMINFO, 0), &previous, 10_000);
        assert_eq!(usage.cpu, None);
        // iowait が戻って busy の差が全体の差を上回っても、100% で頭打ち
        let usage = calc_host_usage(&stats((1_200, 10_100), MEMINFO, 0), &previous, 10_000);
        assert_eq!(usage.cpu, Some(100.0));
        // 積算値が戻った（再起動）: busy の差は 0
        let usage = calc_host_usage(&stats((10, 20_000), MEMINFO, 0), &previous, 10_000);
        assert_eq!(usage.cpu, Some(0.0));
    }

    #[test]
    fn no_swap_and_missing_values_are_null() {
        let no_swap = "MemTotal: 1000 kB\nMemAvailable: 250 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n";
        let previous = HostStats { memory: parse_meminfo(no_swap), ..HostStats::default() };
        let usage = calc_host_usage(&previous, &previous, 10_000);
        assert_eq!(usage, HostUsage { memory: Some(75.0), ..HostUsage::default() });
        // 何も読めなければ、値が1つも無い
        let usage = calc_host_usage(&HostStats::default(), &HostStats::default(), 10_000);
        assert!(usage.is_empty());
    }

    #[test]
    fn host_usage_round_trips_through_the_log_line() {
        let usage = HostUsage {
            cpu: Some(12.5),
            memory: Some(40.25),
            swap: None,
            cpu_some: Some(1.0),
            cpu_full: Some(0.0),
            memory_some: Some(0.5),
            memory_full: Some(0.25),
            io_some: Some(3.0),
            io_full: Some(2.0),
            mem_used: Some(30.0),
            mem_shared: Some(1.5),
            mem_cache: Some(40.0),
            mem_free: Some(28.5),
        };
        let line = usage.to_string();
        assert_eq!(line, concat!(
            r#"{"cpu":12.50,"memory":40.25,"swap":null,"#,
            r#""cpuSome":1.00,"cpuFull":0.00,"memorySome":0.50,"memoryFull":0.25,"#,
            r#""ioSome":3.00,"ioFull":2.00,"#,
            r#""memUsed":30.00,"memShared":1.50,"memCache":40.00,"memFree":28.50}"#,
        ));
        assert_eq!(json_to_host_usage(&json::parse(&line).unwrap()), Some(usage));
        assert_eq!(json_to_host_usage(&json::JsonValue::Null), None);

        // 内訳を足す前の行も読める（内訳は null）
        let old = concat!(
            r#"{"cpu":12.50,"memory":40.25,"swap":null,"#,
            r#""cpuSome":1.00,"cpuFull":0.00,"memorySome":0.50,"memoryFull":0.25,"#,
            r#""ioSome":3.00,"ioFull":2.00}"#,
        );
        assert_eq!(
            json_to_host_usage(&json::parse(old).unwrap()),
            Some(HostUsage {
                mem_used: None, mem_shared: None, mem_cache: None, mem_free: None,
                ..usage
            }),
        );
    }

    /// 一時ディレクトリに /proc の形を作って読む（./log/ には書かない）
    fn temp_root(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "cephylas-host-test-{}-{}", name, std::process::id(),
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("pressure")).unwrap();
        root
    }

    #[test]
    fn host_stats_are_read_from_proc_files() {
        let root = temp_root("full");
        std::fs::write(root.join("stat"), PROC_STAT).unwrap();
        std::fs::write(root.join("meminfo"), MEMINFO).unwrap();
        std::fs::write(
            root.join("pressure/cpu"),
            "some avg10=0.00 avg60=0.00 avg300=0.00 total=30\n\
             full avg10=0.00 avg60=0.00 avg300=0.00 total=0\n",
        ).unwrap();
        std::fs::write(
            root.join("pressure/io"),
            "some avg10=0.00 avg60=0.00 avg300=0.00 total=7\n\
             full avg10=0.00 avg60=0.00 avg300=0.00 total=3\n",
        ).unwrap();
        // pressure/memory は無い（PSI の一部が読めない）

        let stats = read_host_stats(&root);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(stats.cpu, parse_proc_stat(PROC_STAT));
        assert_eq!(stats.memory, parse_meminfo(MEMINFO));
        assert_eq!(stats.cpu_pressure, Pressure { some: Some(30), full: Some(0) });
        assert_eq!(stats.memory_pressure, Pressure::default());
        assert_eq!(stats.io_pressure, Pressure { some: Some(7), full: Some(3) });
    }

    #[test]
    fn missing_proc_gives_no_values() {
        let root = Path::new("/nonexistent-cephylas-test-proc");
        assert_eq!(read_host_stats(root), HostStats::default());
    }
}
