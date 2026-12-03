//! 코인빌리기 최소 금액 수동 왕복 (실제 키, **open / close 단계는 실제 대여와 주문이 나간다**).
//!
//!   LEND_RT_STEP=status  (기본) 잔고·진행 중 대여·LTV만 조회. 계정 상태를 바꾸지 않는다.
//!   LEND_RT_STEP=open    신청 테스트 → 빌리기 → 빌린 수량 매도
//!   LEND_RT_STEP=close   모자란 수량 매수 → 전액 상환 → 수수료·담보 반환 확인
//!
//! open / close는 LEND_RT_CONFIRM=REAL 이 있어야 실행된다.
//! 금액: LEND_RT_KRW(빌릴 금액, 기본 30000), LEND_RT_COLLATERAL(KRW 담보, 기본 50000), 계정: LEND_ACCOUNT(기본 1)
//! close에서 되살 수량: 기본은 빌린 수량 전부. LEND_RT_BUY로 바꿀 수 있다(0 = 매수 생략).
//!
//! `cargo test --features tauri-app --test lending_roundtrip -- --ignored --nocapture`
//!
//! 어느 단계에서 실패하면 그 자리에서 멈추고 아무것도 되돌리지 않는다. status로 상태를 본 뒤 이어서 실행한다.
#![cfg(feature = "tauri-app")]

use bitcoin_trader_lib::api::upbit::UpbitClient;
use bitcoin_trader_lib::commands::upbit_keys::upbit_client_for;
use bitcoin_trader_lib::services::order_executor::execute_cross;

const MARKET: &str = "KRW-ETH";
const CURRENCY: &str = "ETH";
const MIN_ORDER_KRW: f64 = 5_000.0;

fn env_f64(key: &str, default: f64) -> f64 {
    std::env::var(key).ok().and_then(|s| s.parse().ok()).unwrap_or(default)
}

async fn balances(c: &UpbitClient) -> (f64, f64) {
    let b = c.get_all_balances().await.map_err(|e| e.to_string()).expect("잔고 조회 실패");
    (UpbitClient::balance_of(&b, "KRW"), UpbitClient::balance_of(&b, CURRENCY))
}

async fn book(c: &UpbitClient) -> (f64, f64) {
    c.get_orderbook(MARKET).await.map_err(|e| e.to_string()).expect("호가 조회 실패").top_of_book().expect("빈 호가")
}

/// 엔진과 같은 즉시 체결 주문(`execute_cross`)으로 `volume`을 사거나 판다. (체결 수량, 평균가)를 돌려준다.
async fn cross(c: &UpbitClient, sell: bool, volume: f64) -> (f64, f64) {
    let f = execute_cross(c, MARKET, sell, volume).await;
    println!("  {} 체결 {:.8}, 대금 {:.0}, 수수료 {:.2}{}", if sell { "매도" } else { "매수" }, f.volume, f.krw, f.fee,
        f.error.as_ref().map(|e| format!(" — {e}")).unwrap_or_default());
    (f.volume, if f.volume > 0.0 { f.krw / f.volume } else { 0.0 })
}

async fn status(c: &UpbitClient) {
    let (krw, eth) = balances(c).await;
    let (bid, ask) = book(c).await;
    println!("잔고: KRW {krw:.0}, ETH {eth:.8} | 호가 {bid:.0} / {ask:.0}");
    // 신청 테스트(대여를 만들지 않음)로 같은 금액이 지금 통과하는지 본다
    if std::env::var("LEND_RT_TEST").is_ok() {
        let (borrow_krw, collateral) = (env_f64("LEND_RT_KRW", 30_000.0), env_f64("LEND_RT_COLLATERAL", 50_000.0));
        match c.lending_test(CURRENCY, borrow_krw / bid, collateral).await {
            Ok(t) => println!("신청 테스트 ({:.8} ETH / 담보 {collateral:.0}): 예상 LTV {:?}, 실패 사유 {:?}", borrow_krw / bid, t.estimated_ltv, t.failure),
            Err(e) => println!("신청 테스트 실패: {e}"),
        }
        let ch = c.lending_chance().await.expect("빌리기 가능 정보 조회 실패");
        println!("계정 한도: {}", ch["account_limits"]);
    }
    let ongoing = c.lending_ongoing().await.expect("진행 중 대여 조회 실패");
    println!("진행 중 대여 {}건", ongoing.len());
    for l in &ongoing {
        let d = c.lending_get(&l.uuid).await.expect("대여 상세 조회 실패");
        println!("  {} {} {} {} | LTV {:?} | 예상 수수료 {:?} | 담보 {:?} | 만기 {}", d.uuid, d.state, d.borrowed_currency, d.borrowed_amount,
            d.current_ltv, d.estimated_fee.map(|f| format!("{} {}", f.amount, f.currency)),
            d.collaterals.iter().map(|x| format!("{} {}", x.amount, x.currency)).collect::<Vec<_>>(), d.expire_at);
    }
}

async fn open(c: &UpbitClient) {
    let borrow_krw = env_f64("LEND_RT_KRW", 30_000.0);
    let collateral = env_f64("LEND_RT_COLLATERAL", 50_000.0);
    assert!(c.lending_ongoing().await.expect("조회 실패").is_empty(), "이미 진행 중인 대여가 있다 — status로 확인");
    let (krw0, eth0) = balances(c).await;
    assert!(krw0 >= collateral, "KRW 잔고 {krw0:.0} < 담보 {collateral:.0}");
    let (bid, _) = book(c).await;
    let amount = borrow_krw / bid;
    println!("시작 잔고: KRW {krw0:.0}, ETH {eth0:.8} | 빌릴 수량 {amount:.8} ETH (약 {borrow_krw:.0}원), 담보 KRW {collateral:.0}");

    let t = c.lending_test(CURRENCY, amount, collateral).await.expect("신청 테스트 실패");
    println!("신청 테스트: 예상 LTV {:?}, 실패 사유 {:?}", t.estimated_ltv, t.failure);
    assert!(t.failure.is_none());

    let id = format!("rt-{}-borrow", chrono::Utc::now().format("%Y%m%dT%H%M%S"));
    println!("빌리기 신청 (identifier {id})");
    if let Err(e) = c.lending_borrow(CURRENCY, amount, collateral, &id).await {
        println!("신청 응답 오류: {e} → 식별자로 접수 여부 확인");
        assert!(c.lending_request_by_identifier(&id).await.expect("요청 조회 실패").is_some(), "접수되지 않음 — 대여 없음");
    }
    let r = c.lending_wait(&id, 60).await.expect("요청 상태 확인 실패");
    println!("요청 결과: {} {:?} 대여 {:?} ({:?})", r.state, r.failure, r.lending_uuid, r.lending_state);
    assert_eq!(r.state, "done", "빌리기가 완료되지 않음 — status로 확인");

    let l = c.lending_get(r.lending_uuid.as_deref().expect("lending_uuid 없음")).await.expect("대여 상세 조회 실패");
    let (krw1, eth1) = balances(c).await;
    println!("대여 확정: {} ETH, LTV {:?}, 만기 {} | 잔고: KRW {krw1:.0} (담보로 {:.0} 감소), ETH {eth1:.8}", l.borrowed_amount, l.current_ltv, l.expire_at, krw0 - krw1);

    let (sold, price) = cross(c, true, l.borrowed()).await;
    let (krw2, eth2) = balances(c).await;
    println!("매도 완료: {sold:.8} ETH @ 평균 {price:.0} | 잔고: KRW {krw2:.0} (+{:.0}), ETH {eth2:.8}", krw2 - krw1);
    println!("→ 숏 진입 상태. close 단계로 청산한다. 진입 평균가 {price:.0}");
}

async fn close(c: &UpbitClient) {
    let ongoing = c.lending_ongoing().await.expect("조회 실패");
    assert_eq!(ongoing.len(), 1, "진행 중 대여가 정확히 1건이어야 한다");
    let l = c.lending_get(&ongoing[0].uuid).await.expect("대여 상세 조회 실패");
    assert_eq!(l.borrowed_currency, CURRENCY);
    let owed = l.borrowed();
    let (krw0, eth0) = balances(c).await;
    println!("상환할 수량 {owed:.8} ETH, LTV {:?}, 예상 수수료 {:?} | 잔고: KRW {krw0:.0}, ETH {eth0:.8}", l.current_ltv, l.estimated_fee.as_ref().map(|f| &f.amount));

    // 되살 수량은 "open에서 판 수량 = 빌린 수량"이다. 계정에 원래 있던 ETH로 갚아 버리지 않도록
    // 잔고에서 빼지 않는다. 매수가 일부만 된 뒤 다시 실행할 때는 LEND_RT_BUY로 남은 수량을 지정한다(0이면 매수 생략).
    let to_buy = env_f64("LEND_RT_BUY", owed);
    if to_buy > 1e-8 {
        // 최소 주문 금액(5,000원) 미만이면 최소 금액만큼 산다 (남는 ETH는 잔고에 남는다)
        let (_, ask) = book(c).await;
        let volume = to_buy.max(MIN_ORDER_KRW * 1.01 / ask);
        let (bought, price) = cross(c, false, volume).await;
        println!("매수 완료: {bought:.8} ETH @ 평균 {price:.0} (목표 {volume:.8})");
        assert!(bought + 1e-8 >= to_buy, "매수가 덜 됨 — 남은 수량 {:.8}을 LEND_RT_BUY로 지정해 다시 close 실행", to_buy - bought);
    }
    let (krw1, eth1) = balances(c).await;
    assert!(eth1 + 1e-9 >= owed, "ETH 잔고 {eth1:.8} < 상환할 수량 {owed:.8}");

    let id = format!("rt-{}-repay", chrono::Utc::now().format("%Y%m%dT%H%M%S"));
    println!("전액 상환 신청 (identifier {id})");
    if let Err(e) = c.lending_repay_full(&l.uuid, &id).await {
        println!("신청 응답 오류: {e} → 식별자로 접수 여부 확인");
        assert!(c.lending_request_by_identifier(&id).await.expect("요청 조회 실패").is_some(), "접수되지 않음 — 대여가 그대로 있다");
    }
    let r = c.lending_wait(&id, 60).await.expect("요청 상태 확인 실패");
    println!("요청 결과: {} {:?} ({:?})", r.state, r.failure, r.lending_state);
    assert_eq!(r.state, "done", "상환이 완료되지 않음 — status로 확인");

    let done = c.lending_get(&l.uuid).await.expect("대여 상세 조회 실패");
    let (krw2, eth2) = balances(c).await;
    println!("종료: 상태 {}, 종료 유형 {:?}, 최종 수수료 {:?}", done.state, done.closure_type, done.final_fee.map(|f| format!("{} {}", f.amount, f.currency)));
    println!("잔고: KRW {krw2:.0} (상환 전 대비 {:+.0}), ETH {eth2:.8} (상환 전 대비 {:+.8})", krw2 - krw1, eth2 - eth1);
    println!("진행 중 대여 {}건", c.lending_ongoing().await.expect("조회 실패").len());
    match c.lending_transactions(&l.uuid).await {
        Ok(t) => println!("거래 내역:\n{}", serde_json::to_string_pretty(&t).unwrap_or_default()),
        Err(e) => println!("거래 내역 조회 실패: {e}"),
    }
}

#[test]
#[ignore]
fn lending_roundtrip() {
    let account: i64 = std::env::var("LEND_ACCOUNT").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let step = std::env::var("LEND_RT_STEP").unwrap_or_else(|_| "status".into());
    let client = upbit_client_for(account).expect("키 없음");
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        println!("=== 계정 {account}, 단계 {step} ===");
        match step.as_str() {
            "status" => status(&client).await,
            "open" | "close" => {
                assert_eq!(std::env::var("LEND_RT_CONFIRM").as_deref(), Ok("REAL"), "실제 대여·주문 단계는 LEND_RT_CONFIRM=REAL 이 필요하다");
                if step == "open" { open(&client).await } else { close(&client).await }
                println!("--- 실행 후 상태 ---");
                status(&client).await;
            }
            other => panic!("알 수 없는 단계: {other}"),
        }
    });
}
