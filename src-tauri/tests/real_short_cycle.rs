//! 세션 엔진의 실거래 숏 단계(`services::real_short::ShortCycle`)를 실계정 소액으로 한 바퀴 돌려 본다.
//! **enter / cover 단계는 실제 대여와 주문이 나간다.**
//!
//! 앱의 DB는 건드리지 않는다. 임시 폴더의 전용 DB(`%TEMP%/bt_real_short_cycle/test.db`)에 세션 하나를 만들어
//! 단계 사이의 기록(대여 행)을 이어 간다. 알림 설정이 없는 DB라 알림은 나가지 않는다.
//!
//!   RS_STEP=status (기본) 잔고·진행 중 대여·이 도구의 대여 기록만 조회
//!   RS_STEP=enter   숏 진입 신호가 난 사이클을 흉내 낸다 → 빌리기 + 매도
//!   RS_STEP=hold    숏 유지 사이클 → LTV·만기 확인만 (주문 없음)
//!   RS_STEP=cover   전략이 숏을 청산한 사이클 → 매수 + 전액 상환
//!
//! enter / hold / cover는 RS_CONFIRM=REAL 이 있어야 실행된다.
//! 금액: RS_CAP(숏 금액 상한, 기본 30000). 계정: LEND_ACCOUNT(기본 1).
//!
//! `cargo test --features tauri-app --test real_short_cycle -- --ignored --nocapture`
#![cfg(feature = "tauri-app")]

use bitcoin_trader_lib::api::upbit::UpbitClient;
use bitcoin_trader_lib::commands::upbit_keys::upbit_client_for;
use bitcoin_trader_lib::db::{live_repo, schema};
use bitcoin_trader_lib::notifications::manager::NotificationManager;
use bitcoin_trader_lib::services::live_scheduler::last_closed_hour;
use bitcoin_trader_lib::services::real_short::ShortCycle;
use std::sync::{Arc, Mutex};

const MARKET: &str = "KRW-ETH";

#[test]
#[ignore]
fn real_short_cycle() {
    let account: i64 = std::env::var("LEND_ACCOUNT").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let step = std::env::var("RS_STEP").unwrap_or_else(|_| "status".into());
    let cap: f64 = std::env::var("RS_CAP").ok().and_then(|s| s.parse().ok()).unwrap_or(30_000.0);
    let upbit = upbit_client_for(account).expect("키 없음");

    let dir = std::env::temp_dir().join("bt_real_short_cycle");
    std::fs::create_dir_all(&dir).unwrap();
    let conn = schema::initialize(&dir.join("test.db")).expect("DB 초기화 실패");
    // 세션은 한 번만 만든다 (다음 단계가 같은 세션의 대여 기록을 이어 간다)
    let sid = match live_repo::list_sessions(&conn, 1).unwrap().first() {
        Some(s) => s.id,
        None => {
            let preset = live_repo::insert_preset(&conn, 1, "rs-check", "V15-ML", "{}", "manual", None, None, None, None, None, None, None).unwrap();
            live_repo::insert_session(&conn, 1, "rs-check", preset, MARKET, "real", 1_000_000.0, "2026-01-01T00:00:00+00:00", None).unwrap()
        }
    };
    live_repo::set_session_real_short(&conn, sid, true, Some(cap)).unwrap();
    let session = live_repo::get_session(&conn, sid).unwrap().unwrap();
    let notifier = NotificationManager::from_db(&conn, 1);
    let db = Arc::new(Mutex::new(conn));

    tokio::runtime::Runtime::new().unwrap().block_on(async {
        println!("=== 계정 {account}, 단계 {step}, 세션 {sid}, 숏 상한 {cap:.0} ===");
        status(&upbit, &db, sid).await;
        if step == "status" {
            return;
        }
        assert_eq!(std::env::var("RS_CONFIRM").as_deref(), Ok("REAL"), "실제 대여·주문 단계는 RS_CONFIRM=REAL 이 필요하다");
        // (전략 포지션, 숏 진입 신호)
        let (sim_position, enter) = match step.as_str() {
            "enter" => (-1, true),
            "hold" => (-1, false),
            "cover" => (0, false),
            other => panic!("알 수 없는 단계: {other}"),
        };
        let balances = upbit.get_all_balances().await.map_err(|e| e.to_string()).expect("잔고 조회 실패");
        let cycle = ShortCycle {
            db: &db,
            upbit: &upbit,
            notifier: &notifier,
            session: &session,
            bar_ts: last_closed_hour(chrono::Utc::now()),
            krw_balance: UpbitClient::balance_of(&balances, "KRW"),
            current_price: upbit.get_current_price(MARKET).await.map_err(|e| e.to_string()).expect("현재가 조회 실패"),
            sim_position,
            enter,
            short_size: 0.5,
            max_days: 28.0,
        };
        let outcome = cycle.run().await.map_err(|e| e.to_string()).expect("숏 단계 실패");
        println!("--- 결과: {outcome:?}");
        status(&upbit, &db, sid).await;
    });
}

async fn status(upbit: &UpbitClient, db: &Arc<Mutex<rusqlite::Connection>>, sid: i64) {
    let b = upbit.get_all_balances().await.map_err(|e| e.to_string()).expect("잔고 조회 실패");
    println!("잔고: KRW {:.0}, ETH {:.8}", UpbitClient::balance_of(&b, "KRW"), UpbitClient::balance_of(&b, "ETH"));
    let ongoing = upbit.lending_ongoing().await.expect("진행 중 대여 조회 실패");
    println!("진행 중 대여 {}건", ongoing.len());
    for l in &ongoing {
        println!("  {} {} {} {} | LTV {:?} | 만기 {}", l.uuid, l.state, l.borrowed_currency, l.borrowed_amount, l.current_ltv, l.expire_at);
    }
    let conn = db.lock().unwrap();
    println!("이 도구의 열린 대여 기록: {:?}", live_repo::open_lending_position(&conn, sid).unwrap());
    for t in live_repo::list_trades(&conn, sid).unwrap() {
        println!("  거래 행: {} {} {:.8} @ {:.0} 수수료 {:.2} {} 손익 {:?} ({:?})", t.ts, t.side, t.volume, t.price, t.fee, t.signal, t.pnl, t.pnl_pct);
    }
}
