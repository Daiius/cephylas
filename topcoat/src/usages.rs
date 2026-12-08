//! core の `/usages/{kind}` と `/host/usages/{kind}` の応答の形（prd/02-core.md §REST API（現行））。
//!
//! 知らない項目は無視する。系列の `t` と `v` の長さが違う応答は、読み込みの段階で失敗にする。
//! コンテナ名は `BTreeMap` のキーとして持つので、並びは常にコードポイント順になる
//! （Rust の `String` の順序は UTF-8 のバイト順で、コードポイント順と同じ）。

use std::collections::BTreeMap;

use serde::Deserialize;

/// 1 本の系列。`t` はエポックからのミリ秒、`v` は値（取れなかった点と途切れの目印は `None`）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "RawSeries")]
pub struct Series {
    pub t: Vec<i64>,
    pub v: Vec<Option<f64>>,
}

#[derive(Deserialize)]
struct RawSeries {
    t: Vec<i64>,
    v: Vec<Option<f64>>,
}

impl TryFrom<RawSeries> for Series {
    type Error = &'static str;

    fn try_from(raw: RawSeries) -> Result<Self, Self::Error> {
        if raw.t.len() != raw.v.len() {
            return Err("t and v must have the same length");
        }
        Ok(Series { t: raw.t, v: raw.v })
    }
}

impl Series {
    /// `null` でない値が 1 つでもあるか。
    pub fn has_value(&self) -> bool {
        self.v.iter().any(Option::is_some)
    }
}

/// コンテナ名 → そのコンテナの系列。
pub type PerContainer<T> = BTreeMap<String, T>;

#[derive(Debug, Deserialize)]
pub struct Cpu {
    pub percentage: Series,
}

#[derive(Debug, Deserialize)]
pub struct Memory {
    pub percentage: Series,
    /// swap 込みの値。返さない古い core では無い。
    #[serde(rename = "withSwap")]
    pub with_swap: Option<Series>,
}

#[derive(Debug, Deserialize)]
pub struct MemoryPressure {
    pub some: Series,
    pub full: Series,
}

#[derive(Debug, Deserialize)]
pub struct Io {
    pub read: Series,
    pub write: Series,
}

#[derive(Debug, Deserialize)]
pub struct Net {
    pub recv: Series,
    pub send: Series,
}

#[derive(Debug, Deserialize)]
pub struct HostCpu {
    pub percentage: Series,
}

#[derive(Debug, Deserialize)]
pub struct HostMemory {
    pub memory: Series,
    pub swap: Series,
    /// 内訳。返さない古い core では無い。
    pub used: Option<Series>,
    pub shared: Option<Series>,
    pub cache: Option<Series>,
    pub free: Option<Series>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostPressure {
    pub cpu_some: Series,
    /// 読むが描かない（ホスト全体の cpu full はカーネル 5.13 以降常に 0）。
    #[allow(dead_code)]
    pub cpu_full: Series,
    pub memory_some: Series,
    pub memory_full: Series,
    pub io_some: Series,
    pub io_full: Series,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_with_different_lengths_is_rejected() {
        let ok: Result<Series, _> = serde_json::from_str(r#"{"t":[1,2],"v":[0.5,null]}"#);
        assert_eq!(
            ok.unwrap(),
            Series {
                t: vec![1, 2],
                v: vec![Some(0.5), None]
            }
        );
        let ng: Result<Series, _> = serde_json::from_str(r#"{"t":[1,2],"v":[0.5]}"#);
        assert!(ng.is_err());
    }

    #[test]
    fn container_names_are_in_code_point_order() {
        let json = r#"{
            "web":{"percentage":{"t":[],"v":[]}},
            "Zeta":{"percentage":{"t":[],"v":[]}},
            "db":{"percentage":{"t":[],"v":[]}},
            "éclair":{"percentage":{"t":[],"v":[]}}
        }"#;
        let usages: PerContainer<Cpu> = serde_json::from_str(json).unwrap();
        let names: Vec<&str> = usages.keys().map(String::as_str).collect();
        assert_eq!(names, ["Zeta", "db", "web", "éclair"]);
    }

    #[test]
    fn optional_series_may_be_missing_and_unknown_fields_are_ignored() {
        let json = r#"{"web":{"percentage":{"t":[1],"v":[2.0]},"extra":1}}"#;
        let usages: PerContainer<Memory> = serde_json::from_str(json).unwrap();
        assert!(usages["web"].with_swap.is_none());

        let host: HostMemory =
            serde_json::from_str(r#"{"memory":{"t":[1],"v":[50.0]},"swap":{"t":[1],"v":[null]}}"#)
                .unwrap();
        assert!(host.used.is_none());
        assert!(!host.swap.has_value());
    }
}
