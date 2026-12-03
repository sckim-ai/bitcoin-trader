//! 앱이 계산한 금액이 실제 거래소 검사(대여 한도, 최대 LTV)를 통과하는지 신청 테스트로 확인한다.
//! `/v1/lendings/test`는 대여를 만들지 않는다.
//! `cargo test --features tauri-app --test lending_limit_probe -- --ignored --nocapture`
#![cfg(feature = "tauri-app")]

use bitcoin_trader_lib::api::upbit::UpbitClient;
use bitcoin_trader_lib::commands::upbit_keys::upbit_client_for;
use bitcoin_trader_lib::services::real_short::{borrow_limit_krw, short_sizing};

async fn verdict(upbit: &UpbitClient, amount: f64, collateral: f64) -> Option<String> {
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    match upbit.lending_test("ETH", amount, collateral).await {
        Ok(t) => t.failure.map(|f| f.name),
        Err(e) => Some(e),
    }
}

#[test]
#[ignore]
fn sized_amounts_pass_exchange_checks() {
    let upbit = upbit_client_for(1).expect("키 없음");
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let chance = upbit.lending_chance().await.expect("chance");
        let (bid, ask) = upbit.get_orderbook("KRW-ETH").await.map_err(|e| e.to_string()).unwrap().top_of_book().unwrap();
        let limit = borrow_limit_krw(&chance, "ETH", bid).expect("한도를 읽지 못함");
        println!("거래소 남은 한도 {limit:.0}원, 매수호가 {bid:.0}, 매도호가 {ask:.0}");

        // 1) 대여 한도: 잔고가 커서 설정 금액(10억 × 0.5)이 한도를 넘는 경우. 담보는 실제 잔고로 낼 수 있게 LTV 0.75로 둔다.
        let (clamped, _) = short_sizing(1_000_000_000.0, 0.5, None, Some(limit)).unwrap();
        for (label, borrow, want_pass) in [("한도 적용", clamped, true), ("한도 미적용", limit * 1.01, false)] {
            let rejected = verdict(&upbit, borrow / bid, (borrow / 0.75).ceil()).await;
            println!("  대여 한도 · {label}: {borrow:.0}원 → {}", rejected.clone().unwrap_or_else(|| "통과".into()));
            assert_eq!(rejected.is_none(), want_pass, "{label}");
        }

        // 2) 최대 LTV: 잔고 1,000만 원으로 규모 1.0(→ 0.837)을 넣었을 때의 금액과 담보 그대로
        let (borrow, collateral) = short_sizing(10_000_000.0, 1.0, None, Some(limit)).unwrap();
        let rejected = verdict(&upbit, borrow / bid, collateral).await;
        println!("  최대 규모: 빌릴 금액 {borrow:.0}원 / 담보 {collateral:.0}원 (LTV {:.4}) → {}", borrow / collateral, rejected.clone().unwrap_or_else(|| "통과".into()));
        assert!(rejected.is_none(), "최대 규모의 금액은 거래소 최대 LTV 안이어야 한다");
        // 거래소의 진입 LTV 한계 찾기: 같은 담보에 LTV를 올려 가며 신청 테스트
        for ltv in [0.84, 0.85, 0.86, 0.88, 0.90, 0.92, 0.94, 0.95, 0.96, 1.00] {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            let r = upbit.lending_test("ETH", collateral * ltv / bid, collateral).await;
            let text = match &r {
                Ok(t) => format!("state {} · estimated_ltv {:?} · failure {:?}", t.state, t.estimated_ltv, t.failure.as_ref().map(|f| &f.name)),
                Err(e) => e.chars().take(160).collect(),
            };
            println!("  LTV {ltv:.2} (매수호가 환산): {text}");
        }
    });
}
