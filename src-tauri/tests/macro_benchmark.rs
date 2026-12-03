//! 매크로 필터 벤치마크 — 미국 금리·유가·달러·VIX·주가 등 매크로 지표를 V8 구조(ETH 추세)와
//! V9 구조(+BTC 추세)에 국면 필터로 붙였을 때 수익·승률이 나아지는지.
//!
//! 데이터: FRED CSV (observation_date,VALUE) 디렉터리 `MACRO_DIR`. 시간봉마다 **하루 전까지 확정된**
//! 값만 사용(미국 장 마감 후 확정 → 누수 방지), 주말·휴일은 직전 값.
//! 가설 방향은 결과를 보기 전에 고정했다(아래 `MACROS`).
//! 조건: 시간봉, 1봉 지연, 편도 비용 MB_COST(0.1%), 분기마다 직전 12개월 수익 최대 파라미터 선택.
//! ```text
//! MACRO_DIR=... cargo test --release --features tauri-app --test macro_benchmark -- --ignored --nocapture
//! ```

use bitcoin_trader_lib::core::day_psy_store::load_market_data;
use chrono::{Datelike, Duration, NaiveDate, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};
use std::collections::BTreeMap;
use std::fmt::Write as _;

const H: usize = 24;

/// (FRED 코드, 표시 이름, 유리한 방향: true = 이동평균 위(상승), false = 아래(하락))
const MACROS: &[(&str, &str, bool)] = &[
    ("DGS10", "미 10년물 금리 하락", false),
    ("DGS30", "미 30년물 금리 하락", false),
    ("DGS2", "미 2년물 금리 하락", false),
    ("DFII10", "실질금리 10년 하락", false),
    ("T10Y2Y", "장단기 금리차 확대", true),
    ("DCOILWTICO", "WTI 유가 하락", false),
    ("DCOILBRENTEU", "브렌트 유가 하락", false),
    ("DTWEXBGS", "달러 인덱스 약세", false),
    ("DEXKOUS", "원/달러 하락(원화 강세)", false),
    ("VIXCLS", "VIX 하락", false),
    ("SP500", "S&P500 상승", true),
    ("NASDAQCOM", "나스닥 상승", true),
    ("WALCL", "연준 자산 증가", true),
];

fn cost() -> f64 {
    std::env::var("MB_COST").ok().and_then(|v| v.parse().ok()).unwrap_or(0.001)
}

fn sma(x: &[f64], n: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; x.len()];
    let (mut s, mut cnt) = (0.0, 0usize);
    for i in 0..x.len() {
        // NaN(데이터 시작 전)은 0으로 두고 개수에서 제외
        if x[i].is_finite() {
            s += x[i];
            cnt += 1;
        }
        if i >= n && x[i - n].is_finite() {
            s -= x[i - n];
            cnt -= 1;
        }
        if i + 1 >= n && cnt == n {
            out[i] = s / n as f64;
        }
    }
    out
}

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

/// FRED CSV → 시간봉 정렬 (하루 지연 + forward-fill). 데이터 시작 전은 NaN.
fn load_macro(path: &str, bars: &[chrono::DateTime<Utc>]) -> Vec<f64> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut daily: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    for line in text.lines().skip(1) {
        let mut it = line.split(',');
        if let (Some(d), Some(v)) = (it.next(), it.next()) {
            if let (Ok(d), Ok(v)) = (NaiveDate::parse_from_str(d, "%Y-%m-%d"), v.trim().parse::<f64>()) {
                daily.insert(d, v);
            }
        }
    }
    bars.iter()
        .map(|t| {
            let usable = t.date_naive() - Duration::days(1);
            daily.range(..=usable).next_back().map(|(_, v)| *v).unwrap_or(f64::NAN)
        })
        .collect()
}

struct Stats {
    ret: f64,
    trades: usize,
    wins: usize,
}

fn run(close: &[f64], want: &[bool], a: usize, b: usize, path: &mut Vec<f64>, eq0: f64) -> Stats {
    let c = cost();
    let (mut eq, mut pos, mut teq, mut trades, mut wins) = (1.0_f64, false, 1.0_f64, 0, 0);
    for i in a..b {
        if i > a && pos {
            let r = close[i] / close[i - 1];
            eq *= r;
            teq *= r;
        }
        let w = i > 0 && want[i - 1];
        if w != pos {
            eq *= 1.0 - c;
            teq *= 1.0 - c;
            if pos {
                trades += 1;
                wins += (teq > 1.0) as usize;
            } else {
                teq = 1.0 - c;
            }
            pos = w;
        }
        path.push(eq0 * eq);
    }
    if pos {
        trades += 1;
        wins += (teq > 1.0) as usize;
    }
    Stats { ret: eq - 1.0, trades, wins }
}

fn add_months(d: NaiveDate, m: i32) -> NaiveDate {
    let t = d.year() * 12 + d.month0() as i32 + m;
    NaiveDate::from_ymd_opt(t.div_euclid(12), t.rem_euclid(12) as u32 + 1, 1).unwrap()
}

fn mdd(path: &[f64]) -> f64 {
    let (mut peak, mut m) = (f64::MIN, 0.0_f64);
    for &v in path {
        peak = peak.max(v);
        m = m.max((peak - v) / peak);
    }
    m
}

#[test]
#[ignore]
fn macro_benchmark() {
    let dir = std::env::var("MACRO_DIR").expect("MACRO_DIR");
    let conn = Connection::open_with_flags(bitcoin_trader_lib::db::paths::local_db_path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let data = load_market_data(&conn, "ETH", Some("2019-12-29T12:00:00Z"), Some("2026-10-01T00:00:00Z")).unwrap();
    let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
    let btc: Vec<f64> = data.iter().map(|d| d.indicators.ref_close).collect();
    let ts: Vec<_> = data.iter().map(|d| d.candle.timestamp).collect();
    let at = |d: NaiveDate| {
        let t = Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap());
        ts.iter().position(|x| *x >= t).unwrap_or(ts.len())
    };

    // ETH 밴드 후보 25개 (V8 구조), BTC 필터는 SMA100 ±2% 고정(V9 구조)
    let eth_bands: Vec<Vec<bool>> = [20usize, 30, 50, 70, 100]
        .iter()
        .flat_map(|&d| {
            let m = sma(&close, d * H);
            [0.0, 0.01, 0.02, 0.03, 0.05].map(|b| band(&close, &m, b))
        })
        .collect();
    let btc_ok = band(&btc, &sma(&btc, 100 * H), 0.02);
    let and = |a: &[bool], b: &[bool]| a.iter().zip(b).map(|(x, y)| *x && *y).collect::<Vec<bool>>();

    let mut fams: Vec<(String, Vec<Vec<bool>>)> = vec![
        ("F0 V8 구조 (ETH 추세)".into(), eth_bands.clone()),
        ("F1 V9 구조 (+BTC)".into(), eth_bands.iter().map(|e| and(e, &btc_ok)).collect()),
    ];
    for &(id, name, rising) in MACROS {
        let mv = load_macro(&format!("{dir}/{id}.csv"), &ts);
        let oks: Vec<Vec<bool>> = [20usize, 50, 100, 200]
            .iter()
            .map(|&d| {
                let m = sma(&mv, d * H);
                // 데이터가 없으면(NaN) 필터 통과
                mv.iter().zip(&m).map(|(v, a)| !(v.is_finite() && a.is_finite()) || (if rising { v > a } else { v < a })).collect()
            })
            .collect();
        let mut f_eth = Vec::new();
        let mut f_btc = Vec::new();
        for e in &eth_bands {
            for ok in &oks {
                f_eth.push(and(e, ok));
                f_btc.push(and(&and(e, &btc_ok), ok));
            }
        }
        fams.push((format!("ETH + {name}"), f_eth));
        fams.push((format!("ETH + BTC + {name}"), f_btc));
    }

    let mut rep = String::new();
    let _ = writeln!(rep, "# 매크로 필터 벤치마크\n\n- 시간봉, 1봉 지연, 편도 비용 {:.1}%, 매크로는 하루 전 확정값. 분기마다 직전 12개월 수익 최대 파라미터 선택.\n", cost() * 100.0);
    for (label, start) in [("2021-01 ~ 2026-09 (23분기)", NaiveDate::from_ymd_opt(2021, 1, 1).unwrap()), ("2021-10 ~ 2026-09 (20분기)", NaiveDate::from_ymd_opt(2021, 10, 1).unwrap())] {
        let mut q = start;
        let mut quarters = Vec::new();
        while add_months(q, 3) <= NaiveDate::from_ymd_opt(2026, 10, 1).unwrap() {
            quarters.push((at(add_months(q, -12)), at(q), at(add_months(q, 3))));
            q = add_months(q, 3);
        }
        let mut rows: Vec<(String, Vec<f64>, f64, usize, usize)> = Vec::new();
        {
            let w = vec![true; close.len()];
            let mut path = Vec::new();
            let qs: Vec<f64> = quarters.iter().map(|&(_, a, b)| { let e0 = path.last().copied().unwrap_or(1.0); run(&close, &w, a, b, &mut path, e0).ret }).collect();
            rows.push(("ETH 단순 보유".into(), qs, mdd(&path), 0, 0));
        }
        for (name, cands) in &fams {
            let mut path = Vec::new();
            let (mut qs, mut tr, mut wi) = (Vec::new(), 0, 0);
            for &(t0, a, b) in &quarters {
                let mut tmp = Vec::new();
                let best = cands.iter().max_by(|x, y| run(&close, x, t0, a, &mut tmp, 1.0).ret.partial_cmp(&run(&close, y, t0, a, &mut tmp, 1.0).ret).unwrap()).unwrap();
                let e0 = path.last().copied().unwrap_or(1.0);
                let s = run(&close, best, a, b, &mut path, e0);
                qs.push(s.ret);
                tr += s.trades;
                wi += s.wins;
            }
            rows.push((name.clone(), qs, mdd(&path), tr, wi));
        }
        let base = rows[1].1.clone();
        let _ = writeln!(rep, "## {label}\n");
        let _ = writeln!(rep, "| 계열 | 누적 | 분기 Sharpe | 연결 MDD | 승률 | 거래 수 | V8 구조 대비 t (이긴 분기) |");
        let _ = writeln!(rep, "|---|---|---|---|---|---|---|");
        for (name, qs, md, tr, wi) in &rows {
            let tot = qs.iter().map(|r| 1.0 + r).product::<f64>() - 1.0;
            let mean = qs.iter().sum::<f64>() / qs.len() as f64;
            let sd = (qs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (qs.len() - 1) as f64).sqrt();
            let d: Vec<f64> = qs.iter().zip(&base).map(|(x, y)| x - y).collect();
            let dm = d.iter().sum::<f64>() / d.len() as f64;
            let dsd = (d.iter().map(|x| (x - dm).powi(2)).sum::<f64>() / (d.len() - 1) as f64).sqrt();
            let t = if dsd > 0.0 { dm / (dsd / (d.len() as f64).sqrt()) } else { 0.0 };
            let wr = if *tr > 0 { format!("{:.0}%", *wi as f64 / *tr as f64 * 100.0) } else { "—".into() };
            let _ = writeln!(rep, "| {name} | {:+.0}% | {:.2} | {:.0}% | {wr} | {tr} | {:+.2} ({}) |", tot * 100.0, mean / sd, md * 100.0, t, d.iter().filter(|x| **x > 0.0).count());
        }
        let _ = writeln!(rep);
    }
    let out = std::env::var("MB_OUT").unwrap_or_else(|_| "target/trend/macro.md".into());
    let _ = std::fs::create_dir_all("target/trend");
    std::fs::write(&out, &rep).unwrap();
    println!("{rep}");
}

/// BTC 고정 필터 민감도 — 고정값 하나에만 좋은지(우연), 넓은 범위에서 좋은지(구조적) 확인.
#[test]
#[ignore]
fn btc_fixed_filter_sensitivity() {
    let conn = Connection::open_with_flags(bitcoin_trader_lib::db::paths::local_db_path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let data = load_market_data(&conn, "ETH", Some("2019-12-29T12:00:00Z"), Some("2026-10-01T00:00:00Z")).unwrap();
    let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
    let btc: Vec<f64> = data.iter().map(|d| d.indicators.ref_close).collect();
    let ts: Vec<_> = data.iter().map(|d| d.candle.timestamp).collect();
    let at = |d: NaiveDate| { let t = Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap()); ts.iter().position(|x| *x >= t).unwrap_or(ts.len()) };
    let eth_bands: Vec<Vec<bool>> = [20usize, 30, 50, 70, 100].iter().flat_map(|&d| { let m = sma(&close, d * H); [0.0, 0.01, 0.02, 0.03, 0.05].map(|b| band(&close, &m, b)) }).collect();
    let mut rep = String::from("| BTC 필터 (고정) | 2021-01~ 누적 | 승률 | 2021-10~ 누적 | 승률 |\n|---|---|---|---|---|\n");
    let mut combos: Vec<(String, Option<Vec<bool>>)> = vec![("없음 (V8 구조)".into(), None)];
    for &k in &[50usize, 100, 150, 200] {
        let m = sma(&btc, k * H);
        for &b in &[0.0, 0.02, 0.03, 0.05] {
            combos.push((format!("SMA{k} ±{:.0}%", b * 100.0), Some(band(&btc, &m, b))));
        }
    }
    for (name, f) in &combos {
        let cands: Vec<Vec<bool>> = eth_bands.iter().map(|e| match f { Some(f) => e.iter().zip(f).map(|(x, y)| *x && *y).collect(), None => e.clone() }).collect();
        let mut cells = Vec::new();
        for start in [NaiveDate::from_ymd_opt(2021, 1, 1).unwrap(), NaiveDate::from_ymd_opt(2021, 10, 1).unwrap()] {
            let mut q = start; let mut quarters = Vec::new();
            while add_months(q, 3) <= NaiveDate::from_ymd_opt(2026, 10, 1).unwrap() { quarters.push((at(add_months(q, -12)), at(q), at(add_months(q, 3)))); q = add_months(q, 3); }
            let (mut path, mut tot, mut tr, mut wi) = (Vec::new(), 1.0, 0, 0);
            for &(t0, a, b) in &quarters {
                let mut tmp = Vec::new();
                let best = cands.iter().max_by(|x, y| run(&close, x, t0, a, &mut tmp, 1.0).ret.partial_cmp(&run(&close, y, t0, a, &mut tmp, 1.0).ret).unwrap()).unwrap();
                let e0 = path.last().copied().unwrap_or(1.0);
                let s = run(&close, best, a, b, &mut path, e0);
                tot *= 1.0 + s.ret; tr += s.trades; wi += s.wins;
            }
            cells.push(format!("{:+.0}% | {:.0}%", (tot - 1.0) * 100.0, wi as f64 / tr.max(1) as f64 * 100.0));
        }
        rep.push_str(&format!("| {name} | {} | {} |\n", cells[0], cells[1]));
    }
    println!("{rep}");
    std::fs::write("target/trend/btc_fixed_sensitivity.md", &rep).unwrap();
}
