//! 추세 규칙 벤치마크 — 여러 추세 추종 규칙이 같은 OOS 조건에서 ETH 단순 보유를 이기는지,
//! 특히 "짧은 급등"과 "지그재그 하락"에서 어떻게 행동하는지 비교한다.
//!
//! 조건: 시간봉, 봉 i-1 종가 신호 → 봉 i 종가 체결(1봉 지연), 편도 비용 0.1%(수수료+슬리피지).
//! 워크포워드: 분기마다 직전 12개월 수익이 가장 좋은 파라미터를 골라 다음 분기에 적용(분기 시작 무포지션).
//! ```text
//! cargo test --release --features tauri-app --test trend_filter_benchmark -- --ignored --nocapture
//! ```
//! TF_OUT(보고서 경로, 기본 target/trend/report.md)

use bitcoin_trader_lib::core::day_psy_store::load_market_data;
use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};
use std::collections::VecDeque;
use std::fmt::Write as _;

const COST: f64 = 0.001;
const H: usize = 24; // 시간봉 → 일

fn sma(close: &[f64], n: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; close.len()];
    let mut sum = 0.0;
    for i in 0..close.len() {
        sum += close[i];
        if i >= n {
            sum -= close[i - n];
        }
        if i + 1 >= n {
            out[i] = sum / n as f64;
        }
    }
    out
}

/// 직전 n봉(현재 봉 제외)의 최고/최저 종가 — 단조 덱.
fn rolling_extreme(close: &[f64], n: usize, max: bool) -> Vec<f64> {
    let mut out = vec![f64::NAN; close.len()];
    let mut dq: VecDeque<usize> = VecDeque::new();
    for i in 0..close.len() {
        if i >= n {
            out[i] = close[*dq.front().unwrap()];
        }
        while let Some(&b) = dq.back() {
            if (max && close[b] <= close[i]) || (!max && close[b] >= close[i]) {
                dq.pop_back();
            } else {
                break;
            }
        }
        dq.push_back(i);
        while *dq.front().unwrap() + n <= i {
            dq.pop_front();
        }
    }
    out
}

/// 보유 여부 규칙. `want(i, pos)` = 봉 i 종가까지 보고 낸 신호(현재 보유 상태 `pos`).
enum Rule {
    Sma { n: Vec<f64> },
    Slope { m: Vec<f64>, lag: usize },
    Dual { fast: Vec<f64>, slow: Vec<f64> },
    Band { m: Vec<f64>, b: f64 },
    Breakout { hi: Vec<f64>, lo: Vec<f64> },
}

struct Named {
    family: &'static str,
    name: String,
    rule: Rule,
}

impl Rule {
    fn want(&self, c: &[f64], i: usize, pos: bool) -> bool {
        let ok = |v: f64| v.is_finite();
        match self {
            Rule::Sma { n } => ok(n[i]) && c[i] > n[i],
            Rule::Slope { m, lag } => i >= *lag && ok(m[i - lag]) && c[i] > m[i] && m[i] > m[i - lag],
            Rule::Dual { fast, slow } => ok(slow[i]) && fast[i] > slow[i],
            Rule::Band { m, b } => {
                ok(m[i]) && if pos { c[i] > m[i] * (1.0 - b) } else { c[i] > m[i] * (1.0 + b) }
            }
            Rule::Breakout { hi, lo } => {
                if !ok(hi[i]) {
                    false
                } else if pos {
                    c[i] >= lo[i]
                } else {
                    c[i] > hi[i]
                }
            }
        }
    }
}

struct Run {
    ret: f64,
    mdd: f64,
    expo: f64,
    trades: usize,
}

/// [a, b) 구간, 시작 무포지션. `rule = None`이면 단순 보유.
fn run(c: &[f64], rule: Option<&Rule>, a: usize, b: usize) -> Run {
    let (mut eq, mut peak, mut mdd) = (1.0_f64, 1.0_f64, 0.0_f64);
    let (mut pos, mut held, mut trades) = (false, 0usize, 0usize);
    for i in a..b {
        if i > a && pos {
            eq *= c[i] / c[i - 1];
        }
        let want = match rule {
            None => true,
            Some(r) => i > 0 && r.want(c, i - 1, pos),
        };
        if want != pos {
            eq *= 1.0 - COST;
            trades += 1;
            pos = want;
        }
        held += pos as usize;
        peak = peak.max(eq);
        mdd = mdd.max((peak - eq) / peak);
    }
    Run { ret: eq - 1.0, mdd, expo: held as f64 / (b - a).max(1) as f64, trades }
}

fn add_months(d: NaiveDate, m: i32) -> NaiveDate {
    let t = d.year() * 12 + d.month0() as i32 + m;
    NaiveDate::from_ymd_opt(t.div_euclid(12), t.rem_euclid(12) as u32 + 1, 1).unwrap()
}

fn stats(q: &[f64]) -> (f64, f64) {
    let m = q.iter().sum::<f64>() / q.len() as f64;
    let sd = (q.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (q.len() - 1) as f64).sqrt();
    (m, m / sd)
}

#[test]
#[ignore]
fn trend_filter_benchmark() {
    let conn = Connection::open_with_flags(
        bitcoin_trader_lib::db::paths::local_db_path(),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let data = load_market_data(&conn, "ETH", Some("2019-01-01T00:00:00Z"), Some("2026-10-01T00:00:00Z")).unwrap();
    let c: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
    let at = |s: &str| -> usize {
        let t: DateTime<Utc> = Utc.from_utc_datetime(
            &NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap().and_hms_opt(0, 0, 0).unwrap(),
        );
        data.iter().position(|x| x.candle.timestamp >= t).unwrap_or(data.len())
    };

    // ── 규칙 후보 ──
    let mut rules: Vec<Named> = Vec::new();
    for d in [5usize, 10, 20, 50, 100, 200] {
        rules.push(Named { family: "SMA", name: format!("SMA {d}일"), rule: Rule::Sma { n: sma(&c, d * H) } });
    }
    for (n, m) in [(10usize, 5usize), (20, 10), (55, 20)] {
        rules.push(Named {
            family: "돌파",
            name: format!("돌파 {n}일고가/{m}일저가"),
            rule: Rule::Breakout { hi: rolling_extreme(&c, n * H, true), lo: rolling_extreme(&c, m * H, false) },
        });
    }
    for (f, s) in [(5usize, 20usize), (10, 50), (20, 100), (50, 200)] {
        rules.push(Named {
            family: "이중이평",
            name: format!("이평 {f}>{s}일"),
            rule: Rule::Dual { fast: sma(&c, f * H), slow: sma(&c, s * H) },
        });
    }
    for (d, k) in [(10usize, 3usize), (20, 5), (50, 10), (100, 20)] {
        rules.push(Named {
            family: "기울기",
            name: format!("SMA {d}일 + {k}일 상승"),
            rule: Rule::Slope { m: sma(&c, d * H), lag: k * H },
        });
    }
    for (d, b) in [(10usize, 0.02), (20, 0.02), (20, 0.05), (50, 0.03), (50, 0.05)] {
        rules.push(Named {
            family: "밴드",
            name: format!("SMA {d}일 ±{:.0}%", b * 100.0),
            rule: Rule::Band { m: sma(&c, d * H), b },
        });
    }
    let families = ["SMA", "돌파", "이중이평", "기울기", "밴드"];

    let mut rep = String::new();
    let _ = writeln!(rep, "# 추세 규칙 벤치마크\n");
    let _ = writeln!(rep, "- 시간봉 ETH, 1봉 지연 체결, 편도 비용 {:.1}%. 규칙 {}개.\n", COST * 100.0, rules.len());

    // ── 1. 고정 파라미터, 연속 운용 (3개 구간) ──
    let periods = [("2021-01-01", "2026-10-01"), ("2020-01-01", "2026-10-01"), ("2024-03-13", "2026-09-21")];
    let _ = writeln!(rep, "## 1. 고정 파라미터 연속 운용 — 누적 수익 (최대낙폭)\n");
    let _ = writeln!(rep, "> 고정값은 사후에 보고 고른 셈이라 참고용. 판단은 2번(워크포워드)으로 한다.\n");
    let _ = writeln!(rep, "| 규칙 | 2021-01~2026-09 | 2020-01~2026-09 | 2024-03~2026-09 (하락-급등 반복) | 보유 비율 | 연 매매 수 |");
    let _ = writeln!(rep, "|---|---|---|---|---|---|");
    let fmt = |r: &Run| format!("{:+.0}% ({:.0}%)", r.ret * 100.0, r.mdd * 100.0);
    {
        let cells: Vec<String> = periods.iter().map(|(a, b)| fmt(&run(&c, None, at(a), at(b)))).collect();
        let _ = writeln!(rep, "| **ETH 단순 보유** | {} | {} | {} | 100% | 0 |", cells[0], cells[1], cells[2]);
    }
    for r in &rules {
        let runs: Vec<Run> = periods.iter().map(|(a, b)| run(&c, Some(&r.rule), at(a), at(b))).collect();
        let years = (at(periods[0].1) - at(periods[0].0)) as f64 / (H as f64 * 365.0);
        let _ = writeln!(rep, "| {} | {} | {} | {} | {:.0}% | {:.0} |",
            r.name, fmt(&runs[0]), fmt(&runs[1]), fmt(&runs[2]), runs[0].expo * 100.0, runs[0].trades as f64 / years);
    }

    // ── 2. 워크포워드 (계열별 + 메타) ──
    let mut quarters = Vec::new();
    let mut q = NaiveDate::from_ymd_opt(2021, 1, 1).unwrap();
    while add_months(q, 3) <= NaiveDate::from_ymd_opt(2026, 10, 1).unwrap() {
        let s = |d: NaiveDate| at(&d.to_string());
        quarters.push((s(add_months(q, -12)), s(q), s(add_months(q, 3))));
        q = add_months(q, 3);
    }
    let bh_q: Vec<f64> = quarters.iter().map(|&(_, a, b)| run(&c, None, a, b).ret).collect();
    let wf = |cands: &[&Named]| -> (Vec<f64>, Vec<String>) {
        let mut out = Vec::new();
        let mut picks = Vec::new();
        for &(tr, a, b) in &quarters {
            let best = cands
                .iter()
                .max_by(|x, y| run(&c, Some(&x.rule), tr, a).ret.partial_cmp(&run(&c, Some(&y.rule), tr, a).ret).unwrap())
                .unwrap();
            picks.push(best.name.clone());
            out.push(run(&c, Some(&best.rule), a, b).ret);
        }
        (out, picks)
    };
    let _ = writeln!(rep, "\n## 2. 워크포워드 (2021-01 ~ 2026-09, 23분기) — 분기마다 직전 12개월 최고 규칙 선택\n");
    let _ = writeln!(rep, "| 선택 대상 | 누적 | 분기 평균 | 분기 Sharpe | 단순보유 대비 이긴 분기 | 하락 분기 평균 | 상승 분기 평균 |");
    let _ = writeln!(rep, "|---|---|---|---|---|---|---|");
    let row = |rep: &mut String, name: &str, qs: &[f64]| {
        let tot = qs.iter().map(|r| 1.0 + r).product::<f64>() - 1.0;
        let (m, sh) = stats(qs);
        let beat = qs.iter().zip(&bh_q).filter(|(x, y)| x > y).count();
        let dn: Vec<f64> = qs.iter().zip(&bh_q).filter(|(_, y)| **y <= 0.0).map(|(x, _)| *x).collect();
        let up: Vec<f64> = qs.iter().zip(&bh_q).filter(|(_, y)| **y > 0.0).map(|(x, _)| *x).collect();
        let avg = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64 * 100.0;
        let _ = writeln!(rep, "| {name} | {:+.0}% | {:+.1}% | {:.2} | {beat}/{} | {:+.1}% | {:+.1}% |",
            tot * 100.0, m * 100.0, sh, qs.len(), avg(&dn), avg(&up));
    };
    row(&mut rep, "**ETH 단순 보유**", &bh_q);
    let mut pick_log = String::new();
    for fam in families {
        let cands: Vec<&Named> = rules.iter().filter(|r| r.family == fam).collect();
        let (qs, picks) = wf(&cands);
        row(&mut rep, &format!("{fam} 계열"), &qs);
        let _ = writeln!(pick_log, "- {fam}: {}", picks.join(", "));
    }
    let all: Vec<&Named> = rules.iter().collect();
    let (qs, picks) = wf(&all);
    row(&mut rep, "**메타: 전체 규칙 중 선택**", &qs);
    let _ = writeln!(pick_log, "- 메타: {}", picks.join(", "));
    let _ = writeln!(rep, "\n(참고) V5 워크포워드 같은 구간: 누적 +180%, 분기 평균 +8.4%, 분기 Sharpe 0.25\n");
    let _ = writeln!(rep, "선택된 규칙 (분기 순):\n{pick_log}");

    // ── 3. 구간 유형별 (연속 운용, 2020-01 시작 상태 유지) ──
    let legs = [
        ("짧은 급등", "2021-05-23", "2021-05-26"),
        ("짧은 급등", "2022-01-24", "2022-04-04"),
        ("짧은 급등", "2026-02-05", "2026-04-17"),
        ("중간 상승", "2024-09-06", "2024-12-16"),
        ("긴 상승", "2025-04-08", "2025-10-06"),
        ("급락", "2022-04-04", "2022-06-18"),
        ("급락", "2024-12-16", "2025-04-08"),
        ("지그재그 하락", "2022-08-13", "2022-12-28"),
        ("지그재그 하락", "2024-03-13", "2024-09-06"),
    ];
    let start = at("2020-01-01");
    let end = at("2026-10-01");
    let equity = |rule: Option<&Rule>| -> Vec<f64> {
        let mut eq = vec![1.0; c.len()];
        let mut e = 1.0;
        let mut pos = false;
        for i in start..end {
            if i > start && pos {
                e *= c[i] / c[i - 1];
            }
            let want = match rule {
                None => true,
                Some(r) => r.want(&c, i - 1, pos),
            };
            if want != pos {
                e *= 1.0 - COST;
                pos = want;
            }
            eq[i] = e;
        }
        eq
    };
    let _ = writeln!(rep, "\n## 3. 구간 유형별 성과 (2020-01부터 연속 운용 중 해당 구간의 수익)\n");
    let _ = write!(rep, "| 구간 | 유형 | 단순 보유 |");
    for r in &rules {
        let _ = write!(rep, " {} |", r.name);
    }
    let _ = writeln!(rep);
    let _ = writeln!(rep, "|---|---|---|{}", "---|".repeat(rules.len()));
    let bh_eq = equity(None);
    let rule_eq: Vec<Vec<f64>> = rules.iter().map(|r| equity(Some(&r.rule))).collect();
    for (kind, a, b) in legs {
        let (ia, ib) = (at(a), at(b));
        let _ = write!(rep, "| {a}~{b} | {kind} | {:+.0}% |", (bh_eq[ib] / bh_eq[ia] - 1.0) * 100.0);
        for eq in &rule_eq {
            let _ = write!(rep, " {:+.0}% |", (eq[ib] / eq[ia] - 1.0) * 100.0);
        }
        let _ = writeln!(rep);
    }

    let out = std::env::var("TF_OUT").unwrap_or_else(|_| "target/trend/report.md".into());
    if let Some(d) = std::path::Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(&out, &rep).unwrap();
    println!("{rep}\nreport → {out}");
}
