//! PSI（pressure stall information）の読み取りと、割合（%）への換算
//!
//! コンテナの cgroup の memory.pressure（core/src/cgroup.rs）と、
//! ホストの /proc/pressure/{cpu,memory,io}（core/src/host.rs）は同じ形式なので、ここで共有します

/// PSI のファイルの中身から、some と full の total（µs）を読みます
///
/// 形式: `some avg10=0.00 avg60=0.00 avg300=0.00 total=1234` と、同じ形の `full` の行
/// 読めない行・項目は None です
pub fn parse_pressure(content: &str) -> (Option<u64>, Option<u64>) {
    let mut some = None;
    let mut full = None;
    for line in content.lines() {
        let mut fields = line.split_whitespace();
        let target = match fields.next() {
            Some("some") => &mut some,
            Some("full") => &mut full,
            _ => continue,
        };
        *target = fields
            .find_map(|field| field.strip_prefix("total="))
            .and_then(|v| v.parse().ok());
    }

    (some, full)
}

/// PSI の累計（µs）の差分を経過時間で割り、止まっていた時間の割合（%）にします
/// µs / (ms × 1000) × 100 = µs / ms / 10
///
/// 累計が前回より小さい（コンテナの作り直しなど）場合は 0 です
/// 読み取りの時刻のずれで 100% をわずかに超えることがあるので、100% で頭打ちにします
/// どちらかの値が無ければ None です
pub fn percentage(
    current: Option<u64>,
    previous: Option<u64>,
    elapsed_millis: u64,
) -> Option<f32> {
    current.zip(previous)
        .map(|(a, b)| a.saturating_sub(b))
        .map(|us| (us as f64 / elapsed_millis as f64 / 10_f64) as f32)
        .filter(|p| p.is_finite())
        .map(|p| p.min(100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_totals_are_read_from_some_and_full() {
        let content = "some avg10=0.18 avg60=0.03 avg300=0.00 total=149025845\n\
                       full avg10=0.10 avg60=0.02 avg300=0.00 total=131882039\n";
        assert_eq!(parse_pressure(content), (Some(149025845), Some(131882039)));
    }

    #[test]
    fn pressure_without_full_line_has_no_full() {
        let content = "some avg10=0.00 avg60=0.00 avg300=0.00 total=42\n";
        assert_eq!(parse_pressure(content), (Some(42), None));
    }

    #[test]
    fn unreadable_pressure_is_none() {
        assert_eq!(parse_pressure(""), (None, None));
        assert_eq!(parse_pressure("some avg10=0.00\nfull total=x\n"), (None, None));
    }

    #[test]
    fn pressure_is_the_share_of_stalled_time() {
        // 10 秒（10000 ms）のうち 0.5 秒（500000 µs）止まっていれば 5%
        assert_eq!(percentage(Some(1_500_000), Some(1_000_000), 10_000), Some(5.0));
        // 累計が戻った（コンテナの作り直しなど）ら 0
        assert_eq!(percentage(Some(10), Some(1_000_000), 10_000), Some(0.0));
        // 読み取りの時刻のずれで 100% を超えても、100% で頭打ち
        assert_eq!(percentage(Some(10_200_000), Some(0), 10_000), Some(100.0));
        // どちらかが無ければ null
        assert_eq!(percentage(Some(1), None, 10_000), None);
        assert_eq!(percentage(None, Some(1), 10_000), None);
        // 経過時間が 0 なら求められない
        assert_eq!(percentage(Some(1), Some(0), 0), None);
    }
}
