//! V15-ML 실거래 숏: Upbit 코인빌리기로 빌려서 팔고(진입), 되사서 갚는다(청산).
//!
//! 세션의 "실거래 숏 허용"이 켜져 있을 때만 `session_engine::real_reconcile_step`이 부른다.
//! 매 사이클 "지금 계정이 어떤 상태인가"(진행 중 대여 + 이 세션의 기록)만 보고 남은 단계를 이어서 하므로,
//! 어느 단계에서 끊겨도 다음 사이클에 이어진다.
//!
//!   진입  빌리기 요청 기록 → 신청 테스트 → 빌리기 → 확정 수량 매도
//!   유지  LTV·만기 확인, 덜 판 수량이 있으면 마저 매도
//!   청산  판 수량만큼 매수 → 전액 상환 → 수수료 확인
//!
//! 대여가 진행 중인 동안에는 롱 주문을 내지 않는다(이 모듈이 `Some`을 돌려주면 호출자는 롱 판단을 건너뛴다).
//! 계정에 원래 있던 코인으로 갚아 버리지 않도록, 되살 수량은 잔고가 아니라 **판 수량**으로 잡는다.

use crate::api::lending::{lending_identifier, Lending};
use crate::api::upbit::UpbitClient;
use crate::db::live_repo;
use crate::models::live::{LendingPosition, LiveSession};
use crate::notifications::manager::NotificationManager;
use crate::services::order_executor::{execute_cross, MIN_ORDER_KRW};
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use std::sync::{Arc, Mutex};

type BoxErr = Box<dyn std::error::Error + Send + Sync>;

// 진입 LTV · 자체 청산 LTV · 규모 상한은 시뮬레이션과 같은 정의를 쓴다.
use crate::strategies::trend_band_v8::{cover_ltv, COLLATERAL_SHARE, ENTRY_LTV, LIMIT_MARGIN, MAX_SHORT_SIZE};

/// 대여 기간은 30일(만기 시 강제청산). 28일째에 청산한다.
pub const LOAN_MAX_DAYS: f64 = 28.0;
/// Upbit 최소 대여 금액 / KRW 담보 최소 금액.
pub const MIN_BORROW_KRW: f64 = 10_000.0;
pub const MIN_COLLATERAL_KRW: f64 = 20_000.0;
/// 빌리기·상환 요청의 완료를 기다리는 시간. 실제로는 1 ~ 2초 안에 끝난다.
const REQUEST_WAIT_SECS: u64 = 30;
const TRADE_FEE_RATE: f64 = 0.0005;

/// `last_signal` 표시값. 신호 어휘 밖의 값이라 동작 분기에는 쓰이지 않고, 알림 중복 방지 키로만 쓴다.
pub const SHORT_FAILED_SIGNAL: &str = "short (실패)";
pub const FOREIGN_LOAN_SIGNAL: &str = "loan (외부)";

/// (빌릴 금액, 담보) — 둘 다 KRW. 최소 금액에 못 미치면 `None`.
///
/// 빌릴 금액 = 잔고 × 숏 규모. 세션 상한 · 거래소 한도(`limit_krw`)를 넘으면 그 값까지만 빌리고,
/// 잔고 × `MAX_SHORT_SIZE`(0.837, 거래소 최대 LTV 0.85 기준)도 넘지 않는다.
/// 담보는 빌릴 금액 ÷ 0.6(진입 LTV 0.60). 그 값이 잔고의 99%를 넘는 규모(0.594 초과)에서는 잔고의 99%를
/// 담보로 넣어 진입 LTV가 그만큼 오른다 — 시뮬레이션의 `entry_ltv`와 같은 규칙.
/// 잔고는 **빌리기 전** 값이어야 한다(빌리면 담보만큼 KRW 잔고가 줄어 보인다).
pub fn short_sizing(krw_balance: f64, size: f64, cap: Option<f64>, limit_krw: Option<f64>) -> Option<(f64, f64)> {
    let borrow = (krw_balance * size)
        .min(cap.unwrap_or(f64::INFINITY))
        .min(krw_balance * MAX_SHORT_SIZE)
        .min(limit_krw.unwrap_or(f64::INFINITY) * LIMIT_MARGIN)
        .floor();
    let collateral = (borrow / ENTRY_LTV).ceil().min((krw_balance * COLLATERAL_SHARE).floor());
    (borrow >= MIN_BORROW_KRW && collateral >= MIN_COLLATERAL_KRW).then_some((borrow, collateral))
}

/// 지금 더 빌릴 수 있는 금액(KRW): 계정의 남은 대여 한도와 그 코인의 대여 가능 수량(× `price`) 중 작은 쪽.
/// `chance`는 `/v1/lendings/chance` 응답. 읽지 못한 항목은 한도로 치지 않고, 둘 다 못 읽으면 `None`.
pub fn borrow_limit_krw(chance: &serde_json::Value, currency: &str, price: f64) -> Option<f64> {
    let num = |v: &serde_json::Value| v.as_str().and_then(|s| s.parse::<f64>().ok());
    let account = num(&chance["account_limits"]["remaining_lending_fiat"]);
    let pool = chance["lending_assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["currency"] == currency))
        .and_then(|x| num(&x["available_budget_amount"]))
        .map(|amount| amount * price);
    match (account, pool) {
        (Some(a), Some(p)) => Some(a.min(p)),
        (a, p) => a.or(p),
    }
}

/// 숏 한 건의 최대 보유 일수: 전략 설정(`v15_short_max_days`, 0 = 제한 없음)과 무관하게 28일을 넘기지 않는다.
/// 시뮬레이션에서는 0이 "제한 없음"이지만 실제 대여는 30일에 강제청산되기 때문이다.
pub fn loan_max_days(v15_short_max_days: f64) -> f64 {
    if v15_short_max_days > 0.0 { v15_short_max_days.min(LOAN_MAX_DAYS) } else { LOAN_MAX_DAYS }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverReason {
    /// 전략이 더 이상 숏이 아니다.
    Signal,
    /// LTV가 자체 청산 기준에 닿았다.
    Ltv,
    /// 대여 만기가 가깝다.
    Term,
}

impl CoverReason {
    fn label(self) -> &'static str {
        match self {
            CoverReason::Signal => "청산 신호",
            CoverReason::Ltv => "LTV가 자체 청산 기준 이상 (강제청산 전 자체 청산)",
            CoverReason::Term => "대여 만기 임박 (28일)",
        }
    }
}

/// 대여가 진행 중일 때 청산할 이유. `None`이면 유지.
///
/// 청산 신호가 난 봉만 보지 않고 "전략의 현재 포지션이 숏이 아니면" 청산한다. 그 봉의 사이클을 놓쳐도
/// (앱이 꺼져 있었음 등) 다음 사이클에 청산되게 하려는 것이다 — 숏은 손실 한도가 없다.
/// `cover_at`은 이 대여의 자체 청산 LTV(`loan_cover_ltv`).
pub fn cover_reason(sim_position: i32, ltv: Option<f64>, cover_at: f64, age_days: f64, max_days: f64) -> Option<CoverReason> {
    if ltv.is_some_and(|v| v >= cover_at) {
        Some(CoverReason::Ltv)
    } else if age_days >= max_days {
        Some(CoverReason::Term)
    } else if sim_position != -1 {
        Some(CoverReason::Signal)
    } else {
        None
    }
}

/// 대여 한 건의 자체 청산 LTV. 진입 LTV는 그 대여의 실제 값(빌린 수량 × 진입가 ÷ 담보)으로 잡는다 —
/// 세션 상한이나 거래소 한도로 금액이 줄면 규모 설정과 다른 LTV로 들어가기 때문이다.
/// 아직 팔지 않아 진입가가 없으면 기본 진입 LTV 기준.
pub fn loan_cover_ltv(p: &LendingPosition) -> f64 {
    let entry = match p.entry_price() {
        Some(px) if p.collateral_krw > 0.0 => p.borrowed_volume * px / p.collateral_krw,
        _ => ENTRY_LTV,
    };
    cover_ltv(entry)
}

/// 거래 내역(`/v1/lendings/transactions`)에서 원화로 빠진 이용수수료 합계.
/// 수수료는 대여 상세에 코인 수량으로 표시되지만 실제로는 KRW 담보에서 원화로 차감된다.
pub fn borrowing_fee_krw(transactions: &serde_json::Value) -> f64 {
    transactions["transactions"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|t| t["entries"].as_array().into_iter().flatten())
        .filter(|e| e["type"] == "borrowing_fee" && e["currency"] == "KRW")
        .filter_map(|e| e["amount"].as_str()?.parse::<f64>().ok())
        .sum()
}

/// 숏 청산 손익 (KRW, 자금 대비가 아니라 매도 대금 대비 비율). 판 수량을 `cover_price`에 되산 것으로 계산하고
/// 이용수수료를 뺀다. 매매 수수료는 롱 거래 행과 같게 손익에 넣지 않는다(거래 행의 fee 열에 따로 있다).
pub fn short_pnl(sold_volume: f64, sold_krw: f64, cover_price: f64, fee_krw: f64) -> (f64, f64) {
    if sold_volume <= 0.0 || sold_krw <= 0.0 {
        return (0.0, 0.0);
    }
    let pnl = sold_krw - cover_price * sold_volume - fee_krw;
    (pnl, pnl / sold_krw)
}

/// 이 사이클의 결과: 세션에 기록할 포지션과 신호.
#[derive(Debug, Clone, PartialEq)]
pub struct ShortOutcome {
    pub position: &'static str,
    pub price: Option<f64>,
    pub volume: Option<f64>,
    pub signal: String,
}

enum Borrow {
    Open,
    Processing,
    Failed(String),
}

pub struct ShortCycle<'a> {
    pub db: &'a Arc<Mutex<Connection>>,
    pub upbit: &'a UpbitClient,
    pub notifier: &'a NotificationManager,
    pub session: &'a LiveSession,
    /// 방금 닫힌 봉의 시각. 요청 식별자와 거래 행의 시각에 쓴다.
    pub bar_ts: DateTime<Utc>,
    /// 사이클 시작 시점의 KRW 잔고.
    pub krw_balance: f64,
    pub current_price: f64,
    /// 전략의 현재 포지션 (+1 롱, −1 숏, 0 미보유).
    pub sim_position: i32,
    /// 실제로 미보유이고 전략이 이 봉에서 숏 진입 신호를 냈다.
    pub enter: bool,
    /// 숏 규모 (`v15_short_size`).
    pub short_size: f64,
    pub max_days: f64,
}

impl ShortCycle<'_> {
    /// `None` = 이 세션의 대여가 없고 숏 진입 신호도 아니다 → 호출자가 롱 판단을 이어간다.
    pub async fn run(&self) -> Result<Option<ShortOutcome>, BoxErr> {
        let s = self.session;
        let ongoing = self.upbit.lending_ongoing().await?;
        let pos = self.with_db(|c| live_repo::open_lending_position(c, s.id))?;

        let Some(mut p) = pos else {
            if !ongoing.is_empty() {
                // 계정에 이 세션이 만들지 않은 대여가 있다(업비트 앱에서 직접 빌림). 잔고의 코인이 빌린 것일 수
                // 있으므로 롱 주문도 내지 않는다. 동시 대여 한도가 1건이라 숏 진입도 할 수 없다.
                if s.last_signal.as_deref() != Some(FOREIGN_LOAN_SIGNAL) {
                    self.alert(&format!(
                        "이 세션이 만들지 않은 대여가 계정에 있어 주문을 건너뜁니다\n세션 {} ({})\n대여 {}건. 업비트 앱에서 상환하면 다음 사이클부터 다시 동작합니다.",
                        s.label, s.market, ongoing.len(),
                    )).await;
                }
                return Ok(Some(ShortOutcome {
                    position: match s.current_position.as_str() {
                        "holding" => "holding",
                        "short" => "short",
                        _ => "idle",
                    },
                    price: s.current_buy_price,
                    volume: s.current_buy_volume,
                    signal: FOREIGN_LOAN_SIGNAL.into(),
                }));
            }
            return if self.enter { self.enter().await.map(Some) } else { Ok(None) };
        };

        // 접수 확인이 안 끝난 빌리기 요청 (직전 사이클에 시간 초과됐거나 앱이 중간에 재시작됨)
        if p.state == "requested" {
            match self.confirm_borrow(&mut p).await? {
                Borrow::Open => {}
                Borrow::Processing => return Ok(Some(idle("short"))),
                Borrow::Failed(why) => {
                    self.alert(&format!("숏 진입 실패 — 빌리기 요청이 완료되지 않았습니다\n세션 {} ({})\n{why}", s.label, s.market)).await;
                    return Ok(Some(idle(SHORT_FAILED_SIGNAL)));
                }
            }
        }

        let uuid = p.lending_uuid.clone().unwrap_or_default();
        let loan = self.upbit.lending_get(&uuid).await?;
        // 진행 중 목록에도 없고 상세 상태도 진행 중이 아닐 때만 "끝났다"고 본다 — 목록 조회 한 번이 비어 왔다고
        // 열린 대여의 기록을 닫아 버리면 그 대여를 청산할 주체가 없어진다.
        let still_open = ongoing.iter().any(|l| l.uuid == uuid)
            || matches!(loan.state.as_str(), "active" | "suspended" | "liquidating");
        if !still_open {
            // 앱 밖에서 끝났거나(직접 상환·강제청산) 직전 사이클의 상환이 뒤늦게 완료됐다.
            return self.finalize(&mut p, &loan, None).await.map(Some);
        }

        p.last_ltv = loan.ltv();
        self.save(&p)?;
        let opened = DateTime::parse_from_rfc3339(&loan.created_at)
            .or_else(|_| DateTime::parse_from_rfc3339(&p.opened_at))
            .map(|t| t.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        let age_days = (Utc::now() - opened).num_seconds() as f64 / 86_400.0;
        let cover_at = loan_cover_ltv(&p);
        crate::live_log!(
            "[real short] session={} loan={} ltv={:?} (자체 청산 {:.3}) age={:.1}d sim_pos={} sold={:.8}/{:.8}",
            s.id, uuid, p.last_ltv, cover_at, age_days, self.sim_position, p.sold_volume, p.borrowed_volume,
        );
        match cover_reason(self.sim_position, p.last_ltv, cover_at, age_days, self.max_days) {
            Some(reason) => self.cover(&mut p, reason).await.map(Some),
            None => {
                self.sell_borrowed(&mut p).await?;
                Ok(Some(short(&p, "short hold")))
            }
        }
    }

    /// 진입: 빌리기 요청 기록 → 신청 테스트 → 빌리기 → 확정 수량 매도.
    async fn enter(&self) -> Result<ShortOutcome, BoxErr> {
        let s = self.session;
        let currency = s.market.split('-').nth(1).unwrap_or("ETH");
        let id = lending_identifier(s.id, &self.bar_ts, "borrow");
        // 이 봉의 진입은 이미 시도했다(같은 봉 안에서 앱이 재시작됨). 식별자는 다시 쓸 수 없다.
        if self.with_db(|c| live_repo::lending_identifier_used(c, &id))? {
            return Ok(idle(SHORT_FAILED_SIGNAL));
        }
        let fail = |why: String| format!("숏 진입 신호 — 미실행\n세션 {} ({})\n{why}", s.label, s.market);

        let (bid, _) = self.upbit.get_orderbook(&s.market).await
            .map_err(|e| -> BoxErr { e.to_string().into() })?
            .top_of_book()
            .ok_or_else(|| -> BoxErr { "빈 호가".into() })?;
        // 거래소 한도(계정 남은 한도, 코인 대여 가능 수량). 설정 금액이 이를 넘으면 한도까지만 빌린다.
        // 조회가 실패하면 한도 없이 계산하고, 초과 여부는 아래 신청 테스트가 거른다.
        let limit = match self.upbit.lending_chance().await {
            Ok(chance) => borrow_limit_krw(&chance, currency, bid),
            Err(e) => {
                crate::live_log!("[real short] session={} 한도 조회 실패 (한도 없이 계산): {e}", s.id);
                None
            }
        };
        let Some((borrow_krw, collateral)) = short_sizing(self.krw_balance, self.short_size, s.max_short_krw, limit) else {
            self.alert(&fail(format!(
                "금액 부족: KRW 잔고 {:.0}원, 거래소 남은 한도 {} (최소 대여 {:.0}원, 담보 {:.0}원 필요)",
                self.krw_balance, limit.map_or("조회 실패".into(), |l| format!("{l:.0}원")), MIN_BORROW_KRW, MIN_COLLATERAL_KRW,
            ))).await;
            return Ok(idle(SHORT_FAILED_SIGNAL));
        };
        if let Some((unlimited, _)) = short_sizing(self.krw_balance, self.short_size, s.max_short_krw, None).filter(|u| u.0 > borrow_krw) {
            crate::live_log!(
                "[real short] session={} 거래소 한도 적용: 설정 {:.0}원 → {:.0}원 (남은 한도 {:.0}원)",
                s.id, unlimited, borrow_krw, limit.unwrap_or(0.0),
            );
        }
        let amount = borrow_krw / bid;

        if self.upbit.lending_request_by_identifier(&id).await?.is_some() {
            self.alert(&fail(format!("기록에 없는 빌리기 요청({id})이 거래소에 있습니다. 업비트 앱에서 대여 상태를 확인하세요."))).await;
            return Ok(idle(SHORT_FAILED_SIGNAL));
        }
        // 신청 테스트(대여를 만들지 않음)로 한도·잔고·교육 이수 조건을 먼저 확인한다.
        let tested = self.upbit.lending_test(currency, amount, collateral).await;
        let rejected = match &tested {
            Ok(t) => t.failure.as_ref().map(|f| format!("{} — {}", f.name, f.message)),
            Err(e) => Some(e.clone()),
        };
        if let Some(why) = rejected {
            self.alert(&fail(format!("빌리기 신청 테스트 실패: {why}"))).await;
            return Ok(idle(SHORT_FAILED_SIGNAL));
        }

        // 보내기 전에 기록한다. 이 뒤로 어디서 끊겨도 다음 사이클이 식별자로 결과를 확인한다.
        let mut p = self.with_db(|c| live_repo::insert_lending_position(c, s.id, &id, currency, collateral))?;
        crate::live_log!(
            "[real short] session={} borrow {:.8} {} (약 {:.0}원), 담보 {:.0}원, identifier {}",
            s.id, amount, currency, borrow_krw, collateral, id,
        );
        if let Err(e) = self.upbit.lending_borrow(currency, amount, collateral, &id).await {
            // 응답이 오류여도 접수됐을 수 있다. 다시 보내지 않고 아래에서 식별자로 확인한다.
            crate::live_log!("[real short] session={} borrow response error: {e}", s.id);
        }
        let _ = self.upbit.lending_wait(&id, REQUEST_WAIT_SECS).await;
        match self.confirm_borrow(&mut p).await? {
            Borrow::Open => {
                self.sell_borrowed(&mut p).await?;
                Ok(short(&p, "short"))
            }
            Borrow::Processing => {
                crate::live_log!("[real short] session={} borrow still processing — 다음 사이클에 확인", s.id);
                Ok(idle("short"))
            }
            Borrow::Failed(why) => {
                self.alert(&fail(format!("빌리기 실패: {why}"))).await;
                Ok(idle(SHORT_FAILED_SIGNAL))
            }
        }
    }

    /// 빌리기 요청의 결과를 식별자로 확인하고, 완료됐으면 확정 수량·만기를 기록한다.
    async fn confirm_borrow(&self, p: &mut LendingPosition) -> Result<Borrow, BoxErr> {
        let failed = |p: &mut LendingPosition, why: String| -> Result<Borrow, BoxErr> {
            p.state = "failed".into();
            p.closed_at = Some(Utc::now().to_rfc3339());
            self.save(p)?;
            Ok(Borrow::Failed(why))
        };
        let Some(r) = self.upbit.lending_request_by_identifier(&p.borrow_identifier).await? else {
            return failed(p, "거래소에 접수되지 않았습니다 (대여 없음)".into());
        };
        match (r.state.as_str(), r.lending_uuid) {
            ("done", Some(uuid)) => {
                let loan = self.upbit.lending_get(&uuid).await?;
                p.lending_uuid = Some(uuid);
                p.borrowed_volume = loan.borrowed();
                p.expire_at = Some(loan.expire_at.clone());
                p.last_ltv = loan.ltv();
                p.state = "open".into();
                self.save(p)?;
                Ok(Borrow::Open)
            }
            ("failed", _) => failed(p, r.failure.map(|f| format!("{} — {}", f.name, f.message)).unwrap_or_else(|| "사유 없음".into())),
            _ => Ok(Borrow::Processing),
        }
    }

    /// 빌린 수량 중 아직 안 판 만큼을 판다. 체결분은 거래 행 "short"(실거래)로 남긴다.
    async fn sell_borrowed(&self, p: &mut LendingPosition) -> Result<(), BoxErr> {
        let s = self.session;
        let unsold = p.borrowed_volume - p.sold_volume;
        if unsold * self.current_price < MIN_ORDER_KRW {
            return Ok(());
        }
        let fill = execute_cross(self.upbit, &s.market, true, unsold).await;
        if fill.volume > 0.0 {
            p.sold_volume += fill.volume;
            p.sold_krw += fill.krw;
            let price = fill.krw / fill.volume;
            self.with_db(|c| {
                live_repo::save_lending_position(c, p)?;
                live_repo::insert_trade(
                    c, s.id, &self.bar_ts.to_rfc3339(), "short", price, fill.volume, fill.fee,
                    "real_short", None, None, true,
                )
            })?;
            self.notifier.notify_alert(&format!(
                "🔻 숏 진입 (빌려서 매도)\n세션 {} ({})\n{:.8} @ {:.0} = {:.0}원\n담보 {:.0}원, LTV {}, 만기 {}",
                s.label, s.market, fill.volume, price, fill.krw, p.collateral_krw,
                p.last_ltv.map(|v| format!("{:.0}%", v * 100.0)).unwrap_or_else(|| "?".into()),
                p.expire_at.as_deref().unwrap_or("?"),
            )).await;
        }
        if p.sold_volume + 1e-8 < p.borrowed_volume {
            self.alert(&format!(
                "숏 진입 매도가 덜 됐습니다 — 다음 사이클에 이어서 팝니다\n세션 {} ({})\n빌린 수량 {:.8}, 판 수량 {:.8}{}",
                s.label, s.market, p.borrowed_volume, p.sold_volume,
                fill.error.map(|e| format!("\n{e}")).unwrap_or_default(),
            )).await;
        }
        Ok(())
    }

    /// 청산: 판 수량 중 아직 되사지 않은 만큼 매수 → 전액 상환.
    async fn cover(&self, p: &mut LendingPosition, reason: CoverReason) -> Result<ShortOutcome, BoxErr> {
        let s = self.session;
        let to_buy = (p.sold_volume - p.bought_volume).max(0.0);
        if to_buy > 1e-8 {
            let (_, ask) = self.upbit.get_orderbook(&s.market).await
                .map_err(|e| -> BoxErr { e.to_string().into() })?
                .top_of_book()
                .ok_or_else(|| -> BoxErr { "빈 호가".into() })?;
            // 최소 주문 금액(5,000원) 미만이면 최소 금액만큼 산다. 남는 코인은 잔고에 남는다.
            let volume = to_buy.max(MIN_ORDER_KRW * 1.01 / ask);
            if self.krw_balance < volume * ask * (1.0 + TRADE_FEE_RATE * 2.0) {
                // 되살 KRW가 모자란다 → 담보로 상환(수수료 1%). 포지션을 열어 둔 채 멈추지 않기 위한 비상 경로.
                self.alert(&format!(
                    "숏 청산: 되살 KRW가 모자라 담보로 상환합니다 (수수료 1%)\n세션 {} ({})\n필요 {:.0}원, 잔고 {:.0}원",
                    s.label, s.market, volume * ask, self.krw_balance,
                )).await;
                return self.repay(p, reason, true).await;
            }
            let fill = execute_cross(self.upbit, &s.market, false, volume).await;
            if fill.volume > 0.0 {
                p.bought_volume += fill.volume;
                p.bought_krw += fill.krw;
                self.save(p)?;
            }
            if p.bought_volume + 1e-8 < p.sold_volume {
                self.alert(&format!(
                    "숏 청산 매수가 덜 됐습니다 — 다음 사이클에 이어서 삽니다\n세션 {} ({})\n판 수량 {:.8}, 되산 수량 {:.8}{}",
                    s.label, s.market, p.sold_volume, p.bought_volume,
                    fill.error.map(|e| format!("\n{e}")).unwrap_or_default(),
                )).await;
                return Ok(short(p, "cover"));
            }
        }
        self.repay(p, reason, false).await
    }

    /// 상환 요청을 보내고 완료를 확인한다. 같은 봉에서 이미 보낸 요청이 있으면 다시 보내지 않는다.
    async fn repay(&self, p: &mut LendingPosition, reason: CoverReason, with_collateral: bool) -> Result<ShortOutcome, BoxErr> {
        let s = self.session;
        let uuid = p.lending_uuid.clone().unwrap_or_default();
        let id = lending_identifier(s.id, &self.bar_ts, if with_collateral { "repayc" } else { "repay" });
        if self.upbit.lending_request_by_identifier(&id).await?.is_none() {
            crate::live_log!("[real short] session={} repay loan={} identifier {} ({})", s.id, uuid, id, reason.label());
            let sent = if with_collateral {
                self.upbit.lending_repay_with_collateral(&uuid, &id).await
            } else {
                self.upbit.lending_repay_full(&uuid, &id).await
            };
            if let Err(e) = sent {
                crate::live_log!("[real short] session={} repay response error: {e}", s.id);
            }
        }
        let why = match self.upbit.lending_wait(&id, REQUEST_WAIT_SECS).await {
            Ok(r) if r.state == "done" => {
                let loan = self.upbit.lending_get(&uuid).await?;
                return self.finalize(p, &loan, Some(reason)).await;
            }
            Ok(r) => format!("상태 {} {}", r.state, r.failure.map(|f| format!("({} — {})", f.name, f.message)).unwrap_or_default()),
            Err(e) => e,
        };
        self.alert(&format!(
            "숏 상환이 완료되지 않았습니다 — 다음 사이클에 다시 시도합니다\n세션 {} ({})\n{why}",
            s.label, s.market,
        )).await;
        Ok(short(p, "cover"))
    }

    /// 대여가 끝났다: 수수료를 확인하고 거래 행 "cover"(실거래)와 알림을 남긴다.
    /// `reason`이 `None`이면 앱 밖에서 끝난 것(직접 상환·강제청산)이다.
    async fn finalize(&self, p: &mut LendingPosition, loan: &Lending, reason: Option<CoverReason>) -> Result<ShortOutcome, BoxErr> {
        let s = self.session;
        let fee_krw = match self.upbit.lending_transactions(&loan.uuid).await {
            Ok(t) => borrowing_fee_krw(&t),
            Err(e) => {
                crate::live_log!("[real short] session={} transactions lookup failed: {e}", s.id);
                0.0
            }
        };
        p.state = "closed".into();
        p.closed_at = Some(Utc::now().to_rfc3339());
        p.fee_krw = Some(fee_krw);
        // 되산 기록이 없으면(앱 밖에서 끝남·담보로 상환) 현재가로 추정한다.
        let bought = p.bought_volume > 0.0;
        let cover_price = if bought { p.bought_krw / p.bought_volume } else { self.current_price };
        let (pnl, pnl_pct) = short_pnl(p.sold_volume, p.sold_krw, cover_price, fee_krw);
        self.with_db(|c| {
            live_repo::save_lending_position(c, p)?;
            if p.sold_volume > 0.0 {
                live_repo::insert_trade(
                    c, s.id, &self.bar_ts.to_rfc3339(), "cover", cover_price, p.sold_volume,
                    cover_price * p.sold_volume * TRADE_FEE_RATE,
                    if reason.is_some() && bought { "real_cover" } else { "real_cover_external" },
                    Some(pnl), Some(pnl_pct), true,
                )?;
            }
            Ok(0)
        })?;
        let closure = loan.closure_type.as_deref().unwrap_or("?");
        let msg = match reason {
            Some(r) => format!(
                "🔺 숏 청산 (되사서 상환) — {}\n세션 {} ({})\n진입 {:.0} → 청산 {:.0}{}\n손익 {:+.0}원 ({:+.2}%), 이용수수료 {:.0}원",
                r.label(), s.label, s.market, p.entry_price().unwrap_or(0.0), cover_price,
                if bought { "" } else { " (추정: 되산 기록 없음)" }, pnl, pnl_pct * 100.0, fee_krw,
            ),
            None => format!(
                "🔺 대여가 앱 밖에서 종료됐습니다 (종료 유형 {closure})\n세션 {} ({})\n진입 {:.0}, 현재가 {:.0}. 업비트 앱에서 내역을 확인하세요.",
                s.label, s.market, p.entry_price().unwrap_or(0.0), self.current_price,
            ),
        };
        self.notifier.notify_alert(&msg).await;
        crate::live_log!("[real short] session={} loan={} closed ({closure}) pnl={:+.0} fee={:.0}", s.id, loan.uuid, pnl, fee_krw);
        Ok(idle("cover"))
    }

    fn with_db<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, BoxErr> {
        let conn = self.db.lock().map_err(|e| -> BoxErr { e.to_string().into() })?;
        f(&conn).map_err(|e| -> BoxErr { e.to_string().into() })
    }

    fn save(&self, p: &LendingPosition) -> Result<(), BoxErr> {
        self.with_db(|c| live_repo::save_lending_position(c, p)).map(|_| ())
    }

    async fn alert(&self, msg: &str) {
        crate::live_log!("[real short] session={} alert: {}", self.session.id, msg.replace('\n', " / "));
        self.notifier.notify_alert(msg).await;
    }
}

fn idle(signal: &str) -> ShortOutcome {
    ShortOutcome { position: "idle", price: None, volume: None, signal: signal.into() }
}

fn short(p: &LendingPosition, signal: &str) -> ShortOutcome {
    ShortOutcome { position: "short", price: p.entry_price(), volume: Some(p.sold_volume), signal: signal.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizing_follows_balance_size_and_cap() {
        // 상한 3만 원: 수동 왕복과 같은 금액(대여 3만 / 담보 5만)
        assert_eq!(short_sizing(45_000_000.0, 0.5, Some(30_000.0), None), Some((30_000.0, 50_000.0)));
        // 상한 없음: 잔고의 절반을 빌리고 담보는 그 1/0.6
        assert_eq!(short_sizing(1_200_000.0, 0.5, None, None), Some((600_000.0, 1_000_000.0)));
        // 규모 0.594 이하는 담보 = 빌릴 금액 ÷ 0.6 (진입 LTV 0.60)
        assert_eq!(short_sizing(1_000_000.0, 0.594, None, None), Some((594_000.0, 990_000.0)));
        // 그보다 크면 담보는 잔고의 99%로 고정되고 진입 LTV가 오른다: 규모 0.7 → LTV 0.707
        assert_eq!(short_sizing(1_000_000.0, 0.7, None, None), Some((700_000.0, 990_000.0)));
        // 규모가 1.0이어도 잔고 × 0.8372925까지만 빌린다 (거래소 최대 LTV 0.85 × 담보 0.99 × 가격 여유 0.995)
        let (borrow, collateral) = short_sizing(1_000_000.0, 1.0, None, None).unwrap();
        assert_eq!((borrow, collateral), (837_292.0, 990_000.0));
        assert!(borrow / collateral < 0.85);
        // 최소 금액 미만이면 진입하지 않는다
        assert_eq!(short_sizing(15_000.0, 0.5, None, None), None);
        assert_eq!(short_sizing(45_000_000.0, 0.5, Some(9_000.0), None), None);
        assert_eq!(short_sizing(0.0, 0.5, None, None), None);
    }

    #[test]
    fn sizing_is_clamped_to_exchange_limit() {
        // 설정 금액(잔고 1억 × 0.5 = 5,000만)이 거래소 한도 3,000만을 넘으면 한도 × 0.995까지 빌린다
        assert_eq!(short_sizing(100_000_000.0, 0.5, None, Some(30_000_000.0)), Some((29_850_000.0, 49_750_000.0)));
        // 한도가 설정 금액보다 크면 영향 없음
        assert_eq!(short_sizing(1_200_000.0, 0.5, None, Some(30_000_000.0)), Some((600_000.0, 1_000_000.0)));
        // 세션 상한과 한도 중 작은 쪽
        assert_eq!(short_sizing(100_000_000.0, 0.5, Some(30_000.0), Some(30_000_000.0)), Some((30_000.0, 50_000.0)));
        // 남은 한도가 최소 대여 금액에 못 미치면 진입하지 않는다
        assert_eq!(short_sizing(100_000_000.0, 0.5, None, Some(10_000.0)), None);
        assert_eq!(short_sizing(100_000_000.0, 0.5, None, Some(0.0)), None);
    }

    #[test]
    fn borrow_limit_is_read_from_chance_response() {
        // 2026-12-03 기본 계정의 실제 응답에서 해당 필드만 남긴 것
        let chance = serde_json::json!({
            "lending_assets": [
                {"currency": "BTC", "available_budget_amount": "1.5"},
                {"currency": "ETH", "available_budget_amount": "169.93981545", "borrow_enabled": true},
            ],
            "account_limits": {
                "max_lending_fiat": "30000000.00000000000000000000",
                "remaining_lending_fiat": "30000000.00000000000000000000",
                "ongoing_lending_count": 0,
            },
        });
        // 계정 한도 3,000만 < ETH 대여 가능 169.9개 × 208만
        assert_eq!(borrow_limit_krw(&chance, "ETH", 2_083_000.0), Some(30_000_000.0));
        // 코인 대여 가능 수량이 더 작으면 그쪽: BTC 1.5개 × 1,000만 = 1,500만
        assert_eq!(borrow_limit_krw(&chance, "BTC", 10_000_000.0), Some(15_000_000.0));
        // 목록에 없는 코인은 계정 한도만, 응답이 비면 None
        assert_eq!(borrow_limit_krw(&chance, "XRP", 1_000.0), Some(30_000_000.0));
        assert_eq!(borrow_limit_krw(&serde_json::json!({}), "ETH", 2_083_000.0), None);
    }

    #[test]
    fn cover_reason_table() {
        use CoverReason::*;
        // (전략 포지션, LTV, 보유 일수) → 사유
        let cases = [
            ((-1, Some(0.60), 1.0), None),
            ((-1, None, 27.9), None),
            ((0, Some(0.60), 1.0), Some(Signal)),   // 전략이 청산함
            ((1, Some(0.60), 1.0), Some(Signal)),   // 전략이 이미 롱 (청산 봉을 놓침)
            ((-1, Some(0.80), 1.0), Some(Ltv)),
            ((-1, Some(0.79), 1.0), None),
            ((-1, Some(0.60), 28.0), Some(Term)),
            ((0, Some(0.85), 29.0), Some(Ltv)),     // 여러 사유가 겹치면 LTV가 먼저
        ];
        for ((pos, ltv, age), want) in cases {
            assert_eq!(cover_reason(pos, ltv, 0.80, age, 28.0), want, "{pos} {ltv:?} {age}");
        }
        // 최대 규모로 들어간 대여(진입 LTV 0.846)는 기준이 0.896: 0.86에서는 유지, 0.90에서 청산
        assert_eq!(cover_reason(-1, Some(0.86), 0.89575, 1.0, 28.0), None);
        assert_eq!(cover_reason(-1, Some(0.90), 0.89575, 1.0, 28.0), Some(Ltv));
    }

    #[test]
    fn cover_ltv_follows_the_loan_entry_ltv() {
        let loan = |borrowed: f64, sold_krw: f64, collateral: f64| LendingPosition {
            id: 1, session_id: 1, borrow_identifier: "x".into(), lending_uuid: None, currency: "ETH".into(),
            borrowed_volume: borrowed, collateral_krw: collateral, sold_volume: if sold_krw > 0.0 { borrowed } else { 0.0 }, sold_krw,
            bought_volume: 0.0, bought_krw: 0.0, state: "open".into(), fee_krw: None, opened_at: String::new(),
            expire_at: None, closed_at: None, last_ltv: None,
        };
        // 2026-11-29 실제 대여: 0.01341081 ETH를 29,999.98원에 팔고 담보 5만 원 → 진입 LTV 0.60 → 기준 0.80
        assert!((loan_cover_ltv(&loan(0.01341081, 29_999.98197, 50_000.0)) - 0.80).abs() < 1e-9);
        // 잔고 100만 · 규모 1.0: 837,292원어치를 빌려 팔고 담보 99만 → 진입 LTV 0.8457 → 기준 0.8957
        assert!((loan_cover_ltv(&loan(0.4, 837_292.0, 990_000.0)) - (837_292.0 / 990_000.0 + 0.05)).abs() < 1e-9);
        // 아직 팔지 않은 대여는 기본 기준
        assert_eq!(loan_cover_ltv(&loan(0.4, 0.0, 990_000.0)), 0.80);
    }

    #[test]
    fn loan_term_never_exceeds_28_days() {
        assert_eq!(loan_max_days(28.0), 28.0);
        assert_eq!(loan_max_days(10.0), 10.0);
        assert_eq!(loan_max_days(29.0), 28.0);
        assert_eq!(loan_max_days(0.0), 28.0); // 시뮬레이션의 "제한 없음"도 실거래에서는 28일
    }

    #[test]
    fn borrowing_fee_is_summed_from_krw_entries() {
        // 2026-11-29 실제 왕복의 응답에서 필요한 필드만 남긴 것
        let tx = serde_json::json!({
            "next_cursor": null,
            "transactions": [
                { "type": "repay", "entries": [
                    { "type": "asset_return", "currency": "KRW", "amount": "49984.98653615000000000000" },
                    { "type": "repay", "currency": "ETH", "amount": "0.01346499000000000000" },
                    { "type": "borrowing_fee", "currency": "KRW", "amount": "15.01346385000000000000" },
                    { "type": "funding_for_repay", "currency": "ETH", "amount": "0.01346499000000000000" },
                ]},
                { "type": "borrow", "entries": [
                    { "type": "collateral_deposit", "currency": "KRW", "amount": "50000.00000000000000000000" },
                ]},
            ],
        });
        assert!((borrowing_fee_krw(&tx) - 15.01346385).abs() < 1e-9);
        assert_eq!(borrowing_fee_krw(&serde_json::json!({})), 0.0);
    }

    #[test]
    fn short_pnl_is_sale_minus_buyback_minus_fee() {
        // 실제 왕복: 2,228,000에 팔고 2,230,000에 되삼, 수수료 15.01원
        let (vol, sold) = (0.01346499, 0.01346499 * 2_228_000.0);
        let (pnl, pct) = short_pnl(vol, sold, 2_230_000.0, 15.01);
        assert!((pnl - (-26.93 - 15.01)).abs() < 0.01, "{pnl}");
        assert!((pct - pnl / sold).abs() < 1e-12);
        // 가격이 10% 내리면 매도 대금의 약 10%가 이익
        let (_, pct) = short_pnl(1.0, 1_000_000.0, 900_000.0, 0.0);
        assert!((pct - 0.10).abs() < 1e-12);
        assert_eq!(short_pnl(0.0, 0.0, 900_000.0, 0.0), (0.0, 0.0));
    }
}
