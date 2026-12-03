import sys
root = sys.argv[1]


def edit(rel, pairs):
    p = root + '/' + rel
    s = open(p, encoding='utf-8', newline='').read()
    nl = '\r\n' if '\r\n' in s else '\n'
    for a, b in pairs:
        a = a.replace('\n', nl)
        b = b.replace('\n', nl)
        assert s.count(a) == 1, (rel, a[:90], s.count(a))
        s = s.replace(a, b)
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('src/models/market.rs', [("""    #[serde(default)]
    pub ref_close: f64,
}""", """    #[serde(default)]
    pub ref_close: f64,
    /// 미 장단기 금리차(10Y−2Y, %p) — 하루 전 확정값, 휴일은 직전 값. 없으면 None. V10만 읽는다.
    #[serde(default)]
    pub macro_spread: Option<f64>,
}""")])

edit('src/core/indicators.rs', [("""            ref_close: 0.0,
        });""", """            ref_close: 0.0,
            macro_spread: None,
        });""")])

edit('src/models/trading.rs', [
    ("""    #[serde(default = "d_v8_band")]         pub v9_btc_band: f64,
}""", """    #[serde(default = "d_v8_band")]         pub v9_btc_band: f64,

    // ─── V10 TrendBand + BTC 필터 + 금리차 국면 밴드 ───
    /// 금리차 축소 국면(위험회피)의 ETH 밴드. 확대 국면은 `v8_band`.
    #[serde(default = "d_v10_band_off")]    pub v10_band_off: f64,
    /// 금리차 국면 판정 이동평균 기간(일).
    #[serde(default = "d_v10_macro_days")]  pub v10_macro_days: f64,
}"""),
    ("""            v9_btc_band: d_v8_band(),
        }""", """            v9_btc_band: d_v8_band(),
            v10_band_off: d_v10_band_off(),
            v10_macro_days: d_v10_macro_days(),
        }"""),
    ("""fn d_v9_btc_sma_days() -> f64 { 100.0 }""", """fn d_v9_btc_sma_days() -> f64 { 100.0 }
fn d_v10_band_off() -> f64 { 0.05 }
fn d_v10_macro_days() -> f64 { 50.0 }"""),
])

edit('src/core/optimizer.rs', [
    ("""        "v9_btc_band" => params.v9_btc_band,
        _ => 0.0,""", """        "v9_btc_band" => params.v9_btc_band,
        "v10_band_off" => params.v10_band_off,
        "v10_macro_days" => params.v10_macro_days,
        _ => 0.0,"""),
    ("""        "v9_btc_band" => params.v9_btc_band = value,
        _ => {}""", """        "v9_btc_band" => params.v9_btc_band = value,
        "v10_band_off" => params.v10_band_off = value,
        "v10_macro_days" => params.v10_macro_days = value,
        _ => {}"""),
])

edit('src/strategies/mod.rs', [("""pub mod trend_btc_v9;""", """pub mod trend_btc_v9;
pub mod trend_macro_v10;""")])

edit('src/strategies/trend_btc_v9.rs', [("""fn btc_filter(data""", """pub(crate) fn btc_filter(data""")])

# ── 하니스: WF_SET=v10, WF_MACRO_FILE ──
edit('tests/walkforward_benchmark.rs', [
    ("""//! WF_SET=v9 — V8, V9(V8 + BTC 추세 필터).""", """//! WF_SET=v9 — V8, V9(V8 + BTC 추세 필터).
//! WF_SET=v10 — V9, V10(V9 + 금리차 국면 밴드). WF_MACRO_FILE=FRED CSV(T10Y2Y 등)를 각 봉의
//!   `macro_spread`로 붙인다(하루 전 값). 위약 검증은 같은 형식의 가짜 CSV를 넣는다."""),
    ("""    load_market_data(conn, "ETH", Some(&ts(since)), Some(&ts(until))).expect("load market data")
}""", """    let mut data = load_market_data(conn, "ETH", Some(&ts(since)), Some(&ts(until))).expect("load market data");
    if let Ok(path) = std::env::var("WF_MACRO_FILE") {
        attach_macro(&mut data, &path);
    }
    data
}

/// FRED CSV(`date,value`)를 각 봉의 `macro_spread`로 붙인다 — 봉 날짜 하루 전까지 확정된 마지막 값.
fn attach_macro(data: &mut [MarketData], path: &str) {
    let text = std::fs::read_to_string(path).expect("WF_MACRO_FILE");
    let mut daily = std::collections::BTreeMap::new();
    for line in text.lines().skip(1) {
        let mut it = line.split(',');
        if let (Some(d), Some(v)) = (it.next(), it.next()) {
            if let (Ok(d), Ok(v)) = (NaiveDate::parse_from_str(d, "%Y-%m-%d"), v.trim().parse::<f64>()) {
                daily.insert(d, v);
            }
        }
    }
    for d in data.iter_mut() {
        let usable = d.candle.timestamp.date_naive() - Duration::days(1);
        d.indicators.macro_spread = daily.range(..=usable).next_back().map(|(_, v)| *v);
    }
}"""),
    ("""    if set == "v8x" {""", """    let v10 = TrendMacroV10Strategy;
    if set == "v10" {
        candidates.push(("V9", registry.get("V9").expect("registered")));
        candidates.push(("V10", &v10));
    }
    if set == "v8x" {"""),
])
p = root + '/tests/walkforward_benchmark.rs'
s = open(p, encoding='utf-8', newline='').read()
print("harness imports:", [l for l in s.splitlines() if 'trend_btc_v9' in l and 'use' in l])
print("ok")
