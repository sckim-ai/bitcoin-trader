//! 하이브리드 벤치마크 — "V8 추세 안에서 V5식 눌림/투매 매수" 규칙이 V8보다 나은지, 승률은 얼마인지.
//!
//! 조건(cross_asset_benchmark와 동일): 시간봉, 봉 i-1 종가 신호 → 봉 i 종가 체결, 편도 비용 HB_COST(0.1%),
//! 분기마다 직전 12개월 수익이 가장 좋은 파라미터를 골라 다음 분기에 적용(분기 시작 현금).
//! ```text
//! cargo test --release --features tauri-app --test hybrid_benchmark -- --ignored --nocapture
//! ```

use bitcoin_trader_lib::core::day_psy_store::load_market_data;
use chrono::{Datelike, NaiveDate, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};
use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;

const H: usize = 24;

fn cost() -> f64 {
    std::env::var("HB_COST").ok().and_then(|v| v.parse().ok()).unwrap_or(0.001)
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

/// 직전 n봉(현재 봉 제외) 최고 종가
fn rolling_high(x: &[f64], n: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; x.len()];
    let mut dq: VecDeque<usize> = VecDeque::new();
    for i in 0..x.len() {
        if i >= n {
            out[i] = x[*dq.front().unwrap()];
        }
        while dq.back().is_some_and(|&b| x[b] <= x[i]) {
            dq.pop_back();
        }
        dq.push_back(i);
        while *dq.front().unwrap() + n <= i {
            dq.pop_front();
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

struct DipCfg {
    depth: f64,
    tp: f64,
    sl: f64,
    max_bars: usize,
    vol_ratio: f64,
    hold_to_regime: bool,
}

/// 추세(regime) 안에서 7일 고점 대비 depth 이상 눌리면 매수. 매도: 익절 tp / 손절 sl / max_bars 경과 / 추세 이탈.
/// `hold_to_regime`이면 익절·손절·시간 없이 추세 이탈까지 보유. vol_ratio > 0이면 거래량 급증 조건 추가.
fn dip(close: &[f64], hi: &[f64], vr: &[f64], regime: &[bool], c: &DipCfg) -> Vec<bool> {
    let (mut held, mut entry, mut bars) = (false, 0.0, 0usize);
    (0..close.len())
        .map(|i| {
            let x = close[i];
            if !held {
                if regime[i] && hi[i].is_finite() && x <= hi[i] * (1.0 - c.depth) && (c.vol_ratio <= 0.0 || vr[i] >= c.vol_ratio) {
                    held = true;
                    entry = x;
                    bars = 0;
                }
            } else {
                bars += 1;
                let exit = !regime[i]
                    || (!c.hold_to_regime && (x >= entry * (1.0 + c.tp) || x <= entry * (1.0 - c.sl) || bars >= c.max_bars));
                if exit {
                    held = false;
                }
            }
            held
        })
        .collect()
}

struct Stats {
    ret: f64,
    trades: usize,
    wins: usize,
    held: usize,
}

/// [a, b) 운용 (시작 현금, 1봉 지연). 연속 보유 구간 = 거래 1건(비용 포함 순수익으로 승패).
fn run(close: &[f64], want: &[bool], a: usize, b: usize, path: &mut Vec<f64>, eq0: f64) -> Stats {
    let c = cost();
    let (mut eq, mut pos) = (1.0_f64, false);
    let (mut trade_eq, mut trades, mut wins, mut held) = (1.0_f64, 0, 0, 0);
    for i in a..b {
        if i > a && pos {
            let r = close[i] / close[i - 1];
            eq *= r;
            trade_eq *= r;
        }
        let w = i > 0 && want[i - 1];
        if w != pos {
            eq *= 1.0 - c;
            trade_eq *= 1.0 - c;
            if pos {
                trades += 1;
                wins += (trade_eq > 1.0) as usize;
            } else {
                trade_eq = 1.0 - c;
            }
            pos = w;
        }
        held += pos as usize;
        path.push(eq0 * eq);
    }
    if pos {
        trades += 1;
        wins += (trade_eq > 1.0) as usize;
    }
    Stats { ret: eq - 1.0, trades, wins, held }
}

fn add_months(d: NaiveDate, m: i32) -> NaiveDate {
    let t = d.year() * 12 + d.month0() as i32 + m;
    NaiveDate::from_ymd_opt(t.div_euclid(12), t.rem_euclid(12) as u32 + 1, 1).unwrap()
}

#[test]
#[ignore]
fn hybrid_benchmark() {
    let conn = Connection::open_with_flags(bitcoin_trader_lib::db::paths::local_db_path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let data = load_market_data(&conn, "ETH", Some("2019-12-29T12:00:00Z"), Some("2026-10-01T00:00:00Z")).unwrap();
    let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
    let btc: Vec<f64> = data.iter().map(|d| d.indicators.ref_close).collect();
    let vol: Vec<f64> = data.iter().map(|d| d.candle.volume).collect();
    let vsma = sma(&vol, 7 * H);
    let vr: Vec<f64> = vol.iter().zip(&vsma).map(|(v, m)| if m.is_finite() && *m > 0.0 { v / m } else { 0.0 }).collect();
    let hi7 = rolling_high(&close, 7 * H);
    let ts: Vec<_> = data.iter().map(|d| d.candle.timestamp).collect();
    let at = |d: NaiveDate| {
        let t = Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap());
        ts.iter().position(|x| *x >= t).unwrap_or(ts.len())
    };
    let mut cache: HashMap<(bool, usize), Vec<f64>> = HashMap::new();
    let mut m = |is_btc: bool, d: usize| cache.entry((is_btc, d)).or_insert_with(|| sma(if is_btc { &btc } else { &close }, d * H)).clone();

    let mut cands: Vec<(&'static str, Vec<bool>)> = Vec::new();
    let btc100 = band(&btc, &m(true, 100), 0.02);
    for &d in &[20usize, 30, 50, 70, 100] {
        for &b in &[0.0, 0.01, 0.02, 0.03, 0.05] {
            let e = band(&close, &m(false, d), b);
            cands.push(("F0 V8 구조 (ETH 추세)", e.clone()));
            for &k in &[50usize, 100, 200] {
                let f = band(&btc, &m(true, k), b);
                cands.push(("F1 V9 구조 (+BTC 추세)", e.iter().zip(&f).map(|(x, y)| *x && *y).collect()));
            }
        }
    }
    for &d in &[30usize, 50, 100] {
        let regime = band(&close, &m(false, d), 0.02);
        let regime_btc: Vec<bool> = regime.iter().zip(&btc100).map(|(x, y)| *x && *y).collect();
        for &depth in &[0.03, 0.05, 0.08, 0.12] {
            for &tp in &[0.03, 0.05, 0.08] {
                for &sl in &[0.05, 0.10] {
                    let c = DipCfg { depth, tp, sl, max_bars: 7 * H, vol_ratio: 0.0, hold_to_regime: false };
                    let f2 = dip(&close, &hi7, &vr, &regime, &c);
                    cands.push(("F2 추세 속 눌림 + 익절", f2.clone()));
                    cands.push(("F3 F2 + BTC 추세", dip(&close, &hi7, &vr, &regime_btc, &c)));
                    for &vrat in &[2.0, 3.0] {
                        cands.push(("F4 투매 눌림 (거래량 급증)", dip(&close, &hi7, &vr, &regime, &DipCfg { vol_ratio: vrat, ..c })));
                    }
                    let v8 = band(&close, &m(false, d), 0.02);
                    cands.push(("F6 하이브리드 (V8 또는 F2)", v8.iter().zip(&f2).map(|(x, y)| *x || *y).collect()));
                }
            }
            cands.push(("F5 눌림 진입 + 추세 보유", dip(&close, &hi7, &vr, &regime, &DipCfg { depth, tp: 0.0, sl: 0.0, max_bars: 0, vol_ratio: 0.0, hold_to_regime: true })));
        }
    }
    let mut families: Vec<&str> = Vec::new();
    for (f, _) in &cands {
        if !families.contains(f) {
            families.push(f);
        }
    }

    let mut rep = String::new();
    let _ = writeln!(rep, "# 하이브리드 벤치마크 (V8 추세 + V5식 눌림/투매)\n\n- 시간봉, 1봉 지연, 편도 비용 {:.1}%, 후보 {}개, 분기마다 직전 12개월 수익 최대 파라미터 선택.\n", cost() * 100.0, cands.len());
    for (label, start) in [("2021-01 ~ 2026-09 (23분기)", NaiveDate::from_ymd_opt(2021, 1, 1).unwrap()), ("2021-10 ~ 2026-09 (20분기)", NaiveDate::from_ymd_opt(2021, 10, 1).unwrap())] {
        let mut q = start;
        let mut quarters = Vec::new();
        while add_months(q, 3) <= NaiveDate::from_ymd_opt(2026, 10, 1).unwrap() {
            quarters.push((at(add_months(q, -12)), at(q), at(add_months(q, 3))));
            q = add_months(q, 3);
        }
        let _ = writeln!(rep, "## {label}\n");
        let _ = writeln!(rep, "| 계열 | 누적 | 분기 Sharpe | 연결 MDD | **승률** | 거래 수 | 보유 비율 | V8 구조 대비 t (이긴 분기) |");
        let _ = writeln!(rep, "|---|---|---|---|---|---|---|---|");
        let mut rows: Vec<(String, Vec<f64>, f64, usize, usize, f64)> = Vec::new();
        {
            let w = vec![true; close.len()];
            let mut path = Vec::new();
            let mut qs = Vec::new();
            for &(_, a, b) in &quarters {
                let eq0 = path.last().copied().unwrap_or(1.0);
                qs.push(run(&close, &w, a, b, &mut path, eq0).ret);
            }
            rows.push(("ETH 단순 보유".into(), qs, mdd(&path), 0, 0, 1.0));
        }
        for fam in &families {
            let fc: Vec<&Vec<bool>> = cands.iter().filter(|(f, _)| f == fam).map(|(_, w)| w).collect();
            let mut path = Vec::new();
            let (mut qs, mut tr, mut wi, mut held, mut bars) = (Vec::new(), 0, 0, 0, 0);
            for &(t0, a, b) in &quarters {
                let mut tmp = Vec::new();
                let best = fc.iter().max_by(|x, y| run(&close, x, t0, a, &mut tmp, 1.0).ret.partial_cmp(&run(&close, y, t0, a, &mut tmp, 1.0).ret).unwrap()).unwrap();
                let eq0 = path.last().copied().unwrap_or(1.0);
                let s = run(&close, best, a, b, &mut path, eq0);
                qs.push(s.ret);
                tr += s.trades;
                wi += s.wins;
                held += s.held;
                bars += b - a;
            }
            rows.push((fam.to_string(), qs, mdd(&path), tr, wi, held as f64 / bars as f64));
        }
        let base = rows.iter().find(|r| r.0.starts_with("F0")).unwrap().1.clone();
        for (name, qs, md, tr, wi, held) in &rows {
            let tot = qs.iter().map(|r| 1.0 + r).product::<f64>() - 1.0;
            let mean = qs.iter().sum::<f64>() / qs.len() as f64;
            let sd = (qs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (qs.len() - 1) as f64).sqrt();
            let d: Vec<f64> = qs.iter().zip(&base).map(|(x, y)| x - y).collect();
            let dm = d.iter().sum::<f64>() / d.len() as f64;
            let dsd = (d.iter().map(|x| (x - dm).powi(2)).sum::<f64>() / (d.len() - 1) as f64).sqrt();
            let t = if dsd > 0.0 { dm / (dsd / (d.len() as f64).sqrt()) } else { 0.0 };
            let wr = if *tr > 0 { format!("{:.0}%", *wi as f64 / *tr as f64 * 100.0) } else { "—".into() };
            let _ = writeln!(rep, "| {name} | {:+.0}% | {:.2} | {:.0}% | {wr} | {tr} | {:.0}% | {:+.2} ({}) |",
                tot * 100.0, mean / sd, md * 100.0, held * 100.0, t, d.iter().filter(|x| **x > 0.0).count());
        }
        let _ = writeln!(rep);
    }
    let out = std::env::var("HB_OUT").unwrap_or_else(|_| "target/trend/hybrid.md".into());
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
