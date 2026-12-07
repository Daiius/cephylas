//! コンテナの cgroup（v2）から、Docker の stats API が返さない値を読みます
//!
//! - swap の使用量（memory.swap.current）
//! - メモリの PSI（memory.pressure の some / full の total。止まっていた累計 µs）
//!
//! ホストの cgroup のうち、コンテナの cgroup が並ぶディレクトリ
//! （systemd の cgroup driver なら /sys/fs/cgroup/system.slice）を、
//! 読み取り専用で CGROUP_ROOT にマウントしておく前提です
//! マウントが無い・ファイルが無い（cgroup v1、PSI が無効なカーネル）場合は、値が無いものとして扱います

use std::path::{ Path, PathBuf };

/// コンテナの cgroup が並ぶディレクトリ（コンテナ内のパス）
pub const CGROUP_ROOT: &str = "/host/cgroup";

/// cgroup から読んだ、1コンテナの値
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct CgroupStats {
    /// swap の使用量（バイト）
    pub swap: Option<u64>,
    /// メモリの PSI の some（1つでもタスクが止まっていた時間の累計 µs）
    pub memory_pressure_some: Option<u64>,
    /// メモリの PSI の full（全タスクが止まっていた時間の累計 µs）
    pub memory_pressure_full: Option<u64>,
}

/// Docker のコンテナ ID として受け付ける形（16進の64文字）なら true を返します
/// パスの組み立てに使うので、それ以外は読まない
fn is_container_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// コンテナの cgroup のディレクトリの候補を返します
/// - systemd の cgroup driver: docker-<id>.scope
/// - cgroupfs の cgroup driver: <id>（/sys/fs/cgroup/docker をマウントした場合）
fn candidate_dirs(root: &Path, id: &str) -> [PathBuf; 2] {
    [root.join(format!("docker-{}.scope", id)), root.join(id)]
}

/// memory.swap.current の中身（10進の整数1つ）を読みます
pub fn parse_swap_current(content: &str) -> Option<u64> {
    content.trim().parse().ok()
}

/// memory.pressure の中身から、some と full の total（µs）を読みます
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

/// root の下から、コンテナ ID が id のコンテナの値を読みます
/// ディレクトリが見つからなければ、すべて None です
pub fn read_container_stats(root: &Path, id: &str) -> CgroupStats {
    if !is_container_id(id) {
        return CgroupStats::default();
    }
    let Some(dir) = candidate_dirs(root, id).into_iter().find(|d| d.is_dir()) else {
        return CgroupStats::default();
    };
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();

    let swap = read("memory.swap.current").as_deref().and_then(parse_swap_current);
    let (some, full) = read("memory.pressure").as_deref()
        .map(parse_pressure)
        .unwrap_or((None, None));

    CgroupStats { swap, memory_pressure_some: some, memory_pressure_full: full }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "fdad674fb4a7a9c766b8b55445ed3520d95326432f041816e1c56dcba92bf67d";

    #[test]
    fn swap_current_is_read_as_an_integer() {
        assert_eq!(parse_swap_current("8761344\n"), Some(8761344));
        assert_eq!(parse_swap_current("0\n"), Some(0));
        assert_eq!(parse_swap_current(""), None);
        assert_eq!(parse_swap_current("max\n"), None);
    }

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
    fn only_container_ids_are_accepted() {
        assert!(is_container_id(ID));
        assert!(!is_container_id("../../etc"));
        assert!(!is_container_id(&ID[..63]));
        assert!(!is_container_id(&format!("{}/..", &ID[..61])));
    }

    #[test]
    fn missing_root_gives_no_values() {
        let root = Path::new("/nonexistent-cephylas-test-root");
        assert_eq!(read_container_stats(root, ID), CgroupStats::default());
    }

    /// 一時ディレクトリに cgroup の形を作って読む（./log/ には書かない）
    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "cephylas-cgroup-test-{}-{}", name, std::process::id(),
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn systemd_scope_dir_is_read() {
        let root = temp_root("systemd");
        let dir = root.join(format!("docker-{}.scope", ID));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("memory.swap.current"), "4096\n").unwrap();
        std::fs::write(
            dir.join("memory.pressure"),
            "some avg10=0.00 avg60=0.00 avg300=0.00 total=10\n\
             full avg10=0.00 avg60=0.00 avg300=0.00 total=5\n",
        ).unwrap();

        let stats = read_container_stats(&root, ID);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(stats, CgroupStats {
            swap: Some(4096),
            memory_pressure_some: Some(10),
            memory_pressure_full: Some(5),
        });
    }

    #[test]
    fn cgroupfs_dir_with_missing_files_is_partly_read() {
        let root = temp_root("cgroupfs");
        let dir = root.join(ID);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("memory.swap.current"), "0\n").unwrap();

        let stats = read_container_stats(&root, ID);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(stats, CgroupStats { swap: Some(0), ..CgroupStats::default() });
    }
}
