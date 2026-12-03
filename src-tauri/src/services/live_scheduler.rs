use crate::api::upbit::UpbitClient;
use crate::db::live_repo;
use crate::services::session_engine;
use crate::strategies::StrategyRegistry;
use chrono::{DateTime, Timelike, Utc};
use rusqlite::Connection;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub fn seconds_until_next_hour() -> u64 {
    let now = Utc::now();
    let secs_into_hour = now.minute() * 60 + now.second();
    let remaining = 3600u64.saturating_sub(secs_into_hour as u64);
    if remaining < 10 { remaining + 3600 } else { remaining }
}

/// 외부 학습 모델 신호(`ml_signals`)를 따르는 전략. 신호는 봉이 닫힌 뒤 매시 :02에 만들어지므로,
/// 이 전략의 세션은 방금 닫힌 봉의 신호가 기록된 뒤에 돌린다. 정각에 바로 돌리면 마지막 봉에
/// 직전 신호가 채워져서, 전환이 한 사이클 뒤에야 "직전 봉"에 나타난다(주문·알림 시점과 기록이 어긋남).
#[cfg(feature = "tauri-app")]
const ML_SIGNAL_STRATEGY: &str = "V15-ML";
/// 신호를 기다리는 최대 시간(초). 넘으면 기존처럼 직전 신호로 진행한다.
#[cfg(feature = "tauri-app")]
const ML_SIGNAL_WAIT_SECS: u64 = 300;

/// `now` 직전에 닫힌 시간봉의 시작 시각.
pub fn last_closed_hour(now: DateTime<Utc>) -> DateTime<Utc> {
    let this_hour = now.with_minute(0).and_then(|t| t.with_second(0)).and_then(|t| t.with_nanosecond(0)).unwrap_or(now);
    this_hour - chrono::Duration::hours(1)
}

/// 방금 닫힌 봉의 학습 모델 신호가 기록될 때까지 기다린다. 도착하면 true, 제한 시간을 넘기거나 중단되면 false.
#[cfg(feature = "tauri-app")]
async fn wait_for_ml_signal(db: &Arc<Mutex<Connection>>, market: &str, cancel: &AtomicBool) -> bool {
    let candle = last_closed_hour(Utc::now());
    for waited in 0..=ML_SIGNAL_WAIT_SECS {
        // 잠금은 이 블록 안에서만 잡는다 (await 전에 해제)
        let ready = db.lock().map(|conn| crate::core::day_psy_store::has_ml_signal(&conn, market, candle)).unwrap_or(false);
        if ready {
            crate::live_log!("[ml wait] {market} {} 봉 신호 도착 ({waited}초 대기)", candle.format("%H:%M"));
            return true;
        }
        if cancel.load(Ordering::Relaxed) { return false; }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    crate::live_log!(
        "[ml wait] {market} {} 봉 신호가 {ML_SIGNAL_WAIT_SECS}초 안에 오지 않음 → 직전 신호로 진행 (신호 스크립트 확인 필요)",
        candle.format("%H:%M")
    );
    false
}

pub fn create_public_client() -> UpbitClient {
    // Public endpoints (ticker price, candles) work without credentials.
    // Authenticated callers use upbit_client_for(account_id) instead.
    UpbitClient::new(String::new(), String::new())
}

/// Run the live scheduler forever. Wakes at every hour boundary, iterates all
/// `running` sessions, and executes one cycle per session.
#[cfg(feature = "tauri-app")]
pub async fn run_loop(
    app_handle: tauri::AppHandle,
    db: Arc<Mutex<Connection>>,
    cancel: Arc<AtomicBool>,
) {
    let registry = StrategyRegistry::new();
    // run_session_cycle now reads candles directly from DB; no Upbit client
    // needed here. (`create_public_client` is still pub for other callers.)

    loop {
        if cancel.load(Ordering::Relaxed) { break; }
        let wait = seconds_until_next_hour();
        for _ in 0..wait {
            if cancel.load(Ordering::Relaxed) { return; }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }

        // 1. Snapshot running sessions.
        let sessions = {
            let conn = match db.lock() {
                Ok(c) => c,
                Err(e) => { eprintln!("live-scheduler db lock: {e}"); continue; }
            };
            match live_repo::list_running_sessions(&conn) {
                Ok(v) => v,
                Err(e) => { eprintln!("list_running_sessions: {e}"); continue; }
            }
        };

        // 2. 학습 모델 신호를 쓰는 세션은 뒤로 미루고, 나머지는 지금 돌린다.
        let mut deferred = Vec::new();
        for session in sessions {
            let preset = {
                let conn = db.lock().unwrap();
                match live_repo::get_preset(&conn, session.preset_id) {
                    Ok(Some(p)) => p,
                    _ => {
                        eprintln!("preset {} not found for session {}", session.preset_id, session.id);
                        continue;
                    }
                }
            };
            if preset.strategy_key == ML_SIGNAL_STRATEGY {
                deferred.push((session, preset));
                continue;
            }
            run_and_emit(&app_handle, &db, &session, &preset, &registry).await;
        }

        // 3. 미룬 세션: 방금 닫힌 봉의 신호가 기록되면(또는 제한 시간이 지나면) 돌린다.
        //    같은 시장의 두 번째 세션부터는 신호가 이미 있어 바로 통과한다.
        for (session, preset) in &deferred {
            let market = session.market.split('-').nth(1).unwrap_or(&session.market);
            wait_for_ml_signal(&db, market, &cancel).await;
            if cancel.load(Ordering::Relaxed) { return; }
            run_and_emit(&app_handle, &db, session, preset, &registry).await;
        }
    }
}

/// 세션 한 개의 사이클을 돌리고 결과(또는 오류)를 프런트로 보낸다.
#[cfg(feature = "tauri-app")]
async fn run_and_emit(
    app_handle: &tauri::AppHandle,
    db: &Arc<Mutex<Connection>>,
    session: &crate::models::live::LiveSession,
    preset: &crate::models::live::Preset,
    registry: &StrategyRegistry,
) {
    use tauri::Emitter;

    match session_engine::run_session_cycle(db, session, preset, registry).await {
        Ok(out) => {
            let _ = app_handle.emit("session:update", &out);
        }
        Err(e) => {
            eprintln!("session {} cycle error: {e}", session.id);
            let _ = app_handle.emit("session:log", serde_json::json!({
                "session_id": session.id,
                "level": "ERROR",
                "message": format!("cycle error: {e}"),
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_closed_hour_is_the_previous_full_hour() {
        let at = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
        // 21:00:40에 깨어난 사이클이 기다릴 봉은 20시 봉(20:00 ~ 21:00)
        assert_eq!(last_closed_hour(at("2026-11-28T12:00:40Z")), at("2026-11-28T11:00:00Z"));
        assert_eq!(last_closed_hour(at("2026-11-28T12:59:59Z")), at("2026-11-28T11:00:00Z"));
        assert_eq!(last_closed_hour(at("2026-11-29T00:00:00Z")), at("2026-11-28T23:00:00Z"));
    }

    #[test]
    fn test_seconds_until_next_hour_range() {
        let s = seconds_until_next_hour();
        assert!(s >= 10);
        assert!(s <= 7200);
    }
}
