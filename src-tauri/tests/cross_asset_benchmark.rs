//! 교차 자산 벤치마크 — BTC 데이터를 함께 쓰는 규칙이 ETH 단독 추세 추종(V8 구조)을 이기는지.
//!
//! 조건(trend_filter_benchmark와 동일): 시간봉, 봉 i-1 종가 신호 → 봉 i 종가 체결, 편도 비용 0.1%,
//! 분기마다 직전 12개월 수익이 가장 좋은 파라미터를 골라 다음 분기에 적용(분기 시작 현금).
//! ```text
//! cargo test --release --features tauri-app --test cross_asset_benchmark -- --ignored --nocapture
//! ```

use bitcoin_trader_lib::core::day_psy_store::load_market_data;
use chrono::{Datelike, NaiveDate, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::fmt::Write as _;

fn cost() -> f64 {
    std::env::var("XA_COST").ok().and_then(|v| v.parse().ok()).unwrap_or(0.001)
}
fn delay() -> usize {
    std::env::var("XA_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(1)
}
const H: usize = 24;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Asset {
    Cash,
    Eth,
    Btc,
}

fn sma(x: &[f64], n: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; x.len()];
    let mut s = 0.0;
    for i in 0..x.len() {
        s += x[i];
        if i >= n {
            s -= x[i - n];
        }
        if i + 1 >= n {
            out[i] = s / n as f64;
        }
    }
    out
}

/// 히스테리시스 밴드 상태 (V8과 같은 규칙): 진입 x > m(1+b), 청산 x < m(1-b).
fn band(x: &[f64], m: &[f64], b: f64) -> Vec<bool> {
    let mut held = false;
    x.iter()
        .zip(m)
        .map(|(&v, &a)| {
            if a.is_finite() {
                held = if held { v >= a * (1.0 - b) } else { v > a * (1.0 + b) };
            }
            held
        })
        .collect()
}

/// [a, b) 구간 운용 (시작 현금). `want[i]` = 봉 i 종가에서 정한 보유 자산 → 봉 i+1 종가에 체결.
fn run(eth: &[f64], btc: &[f64], want: &[Asset], a: usize, b: usize, eq_path: &mut Vec<f64>, eq0: f64) -> (f64, [usize; 3]) {
    let (mut eq, mut pos) = (1.0_f64, Asset::Cash);
    let mut time = [0usize; 3];
    for i in a..b {
        if i > a {
            eq *= match pos {
                Asset::Eth => eth[i] / eth[i - 1],
                Asset::Btc => btc[i] / btc[i - 1],
                Asset::Cash => 1.0,
            };
        }
        let w = if i >= delay() { want[i - delay()] } else { Asset::Cash };
        if w != pos {
            // 자산 간 교체는 매도 + 매수 2회 비용
            let legs = (pos != Asset::Cash) as i32 + (w != Asset::Cash) as i32;
            eq *= (1.0 - cost()).powi(legs);
            pos = w;
        }
        time[pos as usize] += 1;
        eq_path.push(eq0 * eq);
    }
    (eq - 1.0, time)
}

fn add_months(d: NaiveDate, m: i32) -> NaiveDate {
    let t = d.year() * 12 + d.month0() as i32 + m;
    NaiveDate::from_ymd_opt(t.div_euclid(12), t.rem_euclid(12) as u32 + 1, 1).unwrap()
}

struct Cand {
    family: &'static str,
    name: String,
    want: Vec<Asset>,
}

#[test]
#[ignore]
fn cross_asset_benchmark() {
    let conn = Connection::open_with_flags(bitcoin_trader_lib::db::paths::local_db_path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let load = |m: &str| load_market_data(&conn, m, Some("2019-12-29T12:00:00Z"), Some("2026-10-01T00:00:00Z")).unwrap();
    let (e, b) = (load("ETH"), load("BTC"));
    // 시각 기준 내부 조인 (두 시장 모두 있는 봉만)
    let bmap: HashMap<i64, f64> = b.iter().map(|d| (d.candle.timestamp.timestamp(), d.candle.close)).collect();
    let mut ts = Vec::new();
    let (mut eth, mut btc) = (Vec::new(), Vec::new());
    for d in &e {
        if let Some(&bc) = bmap.get(&d.candle.timestamp.timestamp()) {
            ts.push(d.candle.timestamp);
            eth.push(d.candle.close);
            btc.push(bc);
        }
    }
    let ratio: Vec<f64> = eth.iter().zip(&btc).map(|(a, b)| a / b).collect();
    let at = |d: NaiveDate| {
        let t = Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap());
        ts.iter().position(|x| *x >= t).unwrap_or(ts.len())
    };

    let days = [20usize, 30, 50, 70, 100, 150];
    let bands = [0.0, 0.01, 0.02, 0.03, 0.05];
    let mut sma_cache: HashMap<(u8, usize), Vec<f64>> = HashMap::new();
    let mut get = |which: u8, d: usize| -> Vec<f64> {
        sma_cache
            .entry((which, d))
            .or_insert_with(|| sma(match which { 0 => &eth, 1 => &btc, _ => &ratio }, d * H))
            .clone()
    };
    let mut cands: Vec<Cand> = Vec::new();
    let to = |v: &[bool], a: Asset| v.iter().map(|&x| if x { a } else { Asset::Cash }).collect::<Vec<_>>();
    for &d in &days {
        for &bd in &bands {
            let eb = band(&eth, &get(0, d), bd);
            cands.push(Cand { family: "ETH 밴드 (V8 구조)", name: format!("ETH SMA{d} ±{:.0}%", bd * 100.0), want: to(&eb, Asset::Eth) });
            let bb = band(&btc, &get(1, d), bd);
            cands.push(Cand { family: "BTC 밴드 (참고)", name: format!("BTC SMA{d} ±{:.0}%", bd * 100.0), want: to(&bb, Asset::Btc) });
            for &k in &[50usize, 100, 200] {
                let bf = band(&btc, &get(1, k), bd);
                let w: Vec<bool> = eb.iter().zip(&bf).map(|(a, b)| *a && *b).collect();
                cands.push(Cand { family: "ETH 밴드 + BTC 추세 필터", name: format!("ETH SMA{d} ±{:.0}% & BTC SMA{k}", bd * 100.0), want: to(&w, Asset::Eth) });
            }
            for &k in &[20usize, 50, 100] {
                let rm = get(2, k);
                let w: Vec<bool> = eb.iter().zip(ratio.iter().zip(&rm)).map(|(a, (r, m))| *a && m.is_finite() && r > m).collect();
                cands.push(Cand { family: "ETH 밴드 + ETH/BTC 비율 필터", name: format!("ETH SMA{d} ±{:.0}% & 비율>SMA{k}", bd * 100.0), want: to(&w, Asset::Eth) });
                // 로테이션: 둘 다 상승 → 비율 추세로 강한 쪽, 하나만 → 그쪽, 없으면 현금
                let w: Vec<Asset> = (0..eth.len())
                    .map(|i| match (eb[i], bb[i]) {
                        (true, true) => if rm[i].is_finite() && ratio[i] > rm[i] { Asset::Eth } else { Asset::Btc },
                        (true, false) => Asset::Eth,
                        (false, true) => Asset::Btc,
                        _ => Asset::Cash,
                    })
                    .collect();
                cands.push(Cand { family: "ETH↔BTC↔현금 로테이션", name: format!("SMA{d} ±{:.0}%, 비율 SMA{k}", bd * 100.0), want: w });
            }
        }
        // 다수결: SMA 20/50/100 밴드 중 2개 이상
    }
    for &bd in &bands {
        let v: Vec<Vec<bool>> = [20usize, 50, 100].iter().map(|&d| band(&eth, &get(0, d), bd)).collect();
        let w: Vec<bool> = (0..eth.len()).map(|i| v.iter().filter(|x| x[i]).count() >= 2).collect();
        cands.push(Cand { family: "ETH 다수결 (SMA20/50/100)", name: format!("다수결 ±{:.0}%", bd * 100.0), want: to(&w, Asset::Eth) });
    }
    let families: Vec<&str> = {
        let mut f: Vec<&str> = cands.iter().map(|c| c.family).collect();
        f.dedup();
        let mut seen = Vec::new();
        for x in f {
            if !seen.contains(&x) {
                seen.push(x);
            }
        }
        seen
    };

    let mut rep = String::new();
    let _ = writeln!(rep, "# 교차 자산 벤치마크 (ETH + BTC)\n\n- 시간봉, {}봉 지연, 편도 비용 {:.1}%, 후보 {}개. 분기마다 직전 12개월 수익 최대 파라미터 선택.\n", delay(), cost() * 100.0, cands.len());
    for (label, start) in [("2021-01 ~ 2026-09 (23분기)", NaiveDate::from_ymd_opt(2021, 1, 1).unwrap()), ("2021-10 ~ 2026-09 (20분기, V8 하니스와 같은 구간)", NaiveDate::from_ymd_opt(2021, 10, 1).unwrap())] {
        let mut q = start;
        let mut quarters = Vec::new();
        while add_months(q, 3) <= NaiveDate::from_ymd_opt(2026, 10, 1).unwrap() {
            quarters.push((at(add_months(q, -12)), at(q), at(add_months(q, 3))));
            q = add_months(q, 3);
        }
        let _ = writeln!(rep, "## {label}\n");
        let _ = writeln!(rep, "| 계열 | 누적 | 분기 평균 | 분기 Sharpe | 연결 MDD | 이긴 분기 (ETH 보유 대비) | V8 구조 대비 t (이긴 분기) | 보유: ETH / BTC / 현금 |");
        let _ = writeln!(rep, "|---|---|---|---|---|---|---|---|");
        let mut rows: Vec<(String, Vec<f64>, f64, [usize; 3])> = Vec::new();
        // 기준: ETH 보유, BTC 보유
        for (name, asset) in [("ETH 단순 보유", Asset::Eth), ("BTC 단순 보유", Asset::Btc)] {
            let w = vec![asset; eth.len()];
            let mut path = Vec::new();
            let (mut qs, mut tm) = (Vec::new(), [0usize; 3]);
            for &(_, a, b2) in &quarters {
                let eq0 = path.last().copied().unwrap_or(1.0);
                let (r, t) = run(&eth, &btc, &w, a, b2, &mut path, eq0);
                qs.push(r);
                for k in 0..3 { tm[k] += t[k]; }
            }
            rows.push((name.into(), qs, mdd(&path), tm));
        }
        for fam in &families {
            let fc: Vec<&Cand> = cands.iter().filter(|c| c.family == *fam).collect();
            let mut path = Vec::new();
            let (mut qs, mut tm) = (Vec::new(), [0usize; 3]);
            for &(tr, a, b2) in &quarters {
                let mut tmp = Vec::new();
                let best = fc
                    .iter()
                    .max_by(|x, y| {
                        run(&eth, &btc, &x.want, tr, a, &mut tmp, 1.0).0.partial_cmp(&run(&eth, &btc, &y.want, tr, a, &mut tmp, 1.0).0).unwrap()
                    })
                    .unwrap();
                let eq0 = path.last().copied().unwrap_or(1.0);
                let (r, t) = run(&eth, &btc, &best.want, a, b2, &mut path, eq0);
                qs.push(r);
                for k in 0..3 { tm[k] += t[k]; }
            }
            rows.push((fam.to_string(), qs, mdd(&path), tm));
        }
        let eth_q = rows[0].1.clone();
        let band_q = rows.iter().find(|r| r.0.starts_with("ETH 밴드 (V8")).map(|r| r.1.clone()).unwrap();
        for (name, qs, m, tm) in &rows {
            let tot = qs.iter().map(|r| 1.0 + r).product::<f64>() - 1.0;
            let mean = qs.iter().sum::<f64>() / qs.len() as f64;
            let sd = (qs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (qs.len() - 1) as f64).sqrt();
            let beat = qs.iter().zip(&eth_q).filter(|(x, y)| x > y).count();
            let d: Vec<f64> = qs.iter().zip(&band_q).map(|(x, y)| x - y).collect();
            let dm = d.iter().sum::<f64>() / d.len() as f64;
            let dsd = (d.iter().map(|x| (x - dm).powi(2)).sum::<f64>() / (d.len() - 1) as f64).sqrt();
            let t = if dsd > 0.0 { dm / (dsd / (d.len() as f64).sqrt()) } else { 0.0 };
            let dwins = d.iter().filter(|x| **x > 0.0).count();
            let all: usize = tm.iter().sum();
            let _ = writeln!(rep, "| {name} | {:+.0}% | {:+.1}% | {:.2} | {:.0}% | {beat}/{} | {:+.2} ({dwins}) | {:.0}% / {:.0}% / {:.0}% |",
                tot * 100.0, mean * 100.0, mean / sd, m * 100.0, qs.len(), t,
                tm[1] as f64 / all as f64 * 100.0, tm[2] as f64 / all as f64 * 100.0, tm[0] as f64 / all as f64 * 100.0);
        }
        let _ = writeln!(rep);
    }
    let out = std::env::var("XA_OUT").unwrap_or_else(|_| "target/trend/cross_asset.md".into());
    let _ = std::fs::create_dir_all("target/trend");
    std::fs::write(&out, &rep).unwrap();
    println!("{rep}");
}

fn mdd(path: &[f64]) -> f64 {
    let (mut peak, mut m) = (f64::MIN, 0.0_f64);
    for &v in path {
        peak = peak.max(v);
        m = m.max((peak - v) / peak);
    }
    m
}
