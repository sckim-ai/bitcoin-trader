//! 워크포워드 검증 실행·취소·조회 커맨드. 계산은 `core::walkforward`, 저장은 `db::walkforward_repo`.

use crate::core::walkforward::{build_folds, load_fold_data, run_repeat, Fold, FoldData, WalkforwardConfig};
use crate::db::walkforward_repo::{get_run, insert_repeat, insert_run, list_runs, set_run_status};
use crate::models::analysis::{WalkforwardRunDetail, WalkforwardRunSummary};
use crate::state::{AppState, WalkforwardHandle};
use crate::strategies::StrategyRegistry;
use chrono::NaiveDate;
use rusqlite::Connection;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

/// `wf:progress` — fold 하나가 끝날 때마다. `repeat`·`fold`는 0부터.
#[derive(Debug, Clone, Serialize)]
pub struct WalkforwardProgress {
    pub run_id: i64,
    pub strategy_key: String,
    pub repeat: usize,
    pub fold: usize,
    pub total_folds: usize,
    pub done_units: usize,
    pub total_units: usize,
}

/// `wf:done` — `status`: `completed` | `cancelled` | `failed` (`failed`면 `error`에 사유).
#[derive(Debug, Clone, Serialize)]
pub struct WalkforwardDone {
    pub run_id: i64,
    pub status: String,
    pub error: Option<String>,
}

/// 시작 전 검사 — 빈 인구는 선택 단계에서 패닉하므로 여기서 막는다.
fn validate(cfg: &WalkforwardConfig, registry: &StrategyRegistry) -> Result<(), String> {
    if cfg.strategies.is_empty() {
        return Err("검증할 전략을 하나 이상 고르세요".into());
    }
    if let Some(k) = cfg.strategies.iter().find(|k| registry.get(k).is_none()) {
        return Err(format!("알 수 없는 전략: {k}"));
    }
    if cfg.repeats < 1 {
        return Err("반복 횟수는 1 이상이어야 합니다".into());
    }
    if cfg.optimizer.population_size < 2 {
        return Err("인구 크기는 2 이상이어야 합니다".into());
    }
    if cfg.optimizer.generations < 1 {
        return Err("세대 수는 1 이상이어야 합니다".into());
    }
    if cfg.test_months < 1 {
        return Err("운용 기간은 1개월 이상이어야 합니다".into());
    }
    Ok(())
}

/// 데이터 시작일(시장의 첫 시간봉) 기준으로 fold를 만들고 fold 데이터를 모두 읽는다.
fn prepare(conn: &Connection, cfg: &WalkforwardConfig) -> Result<(Vec<Fold>, Vec<FoldData>), String> {
    let first: Option<String> = conn
        .query_row(
            "SELECT MIN(timestamp) FROM market_data WHERE market = ?1 AND timeframe = 'hour'",
            [&cfg.market],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let first = first.ok_or_else(|| format!("{} 시간봉 데이터가 없습니다", cfg.market))?;
    let data_start = first
        .get(..10)
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        .ok_or_else(|| format!("데이터 시작 시각을 읽을 수 없습니다: {first}"))?;
    let folds = build_folds(cfg, data_start)?;
    let data = load_fold_data(conn, &cfg.market, &folds, cfg.warmup_days)?;
    Ok((folds, data))
}

/// 전략 순서대로 반복 0..repeats를 돌려 끝난 반복마다 저장. `Ok(true)` 전부 완료, `Ok(false)` 취소.
#[allow(clippy::too_many_arguments)]
fn run_units(
    conn: &Connection,
    run_id: i64,
    cfg: &WalkforwardConfig,
    folds: &[Fold],
    data: &[FoldData],
    registry: &StrategyRegistry,
    cancel: &Arc<AtomicBool>,
    on_progress: &mut dyn FnMut(&WalkforwardProgress),
) -> Result<bool, String> {
    let total_units = cfg.strategies.len() * cfg.repeats * folds.len();
    let mut done_units = 0;
    for key in &cfg.strategies {
        let strategy = registry.get(key).ok_or_else(|| format!("알 수 없는 전략: {key}"))?;
        for repeat in 0..cfg.repeats {
            let outcomes = run_repeat(strategy, folds, data, cfg, cancel, &mut |fold| {
                done_units += 1;
                on_progress(&WalkforwardProgress {
                    run_id,
                    strategy_key: key.clone(),
                    repeat,
                    fold,
                    total_folds: folds.len(),
                    done_units,
                    total_units,
                });
            });
            let Some(outcomes) = outcomes else { return Ok(false) };
            insert_repeat(conn, run_id, key, repeat, folds, &outcomes).map_err(|e| format!("결과 저장 실패: {e}"))?;
        }
    }
    Ok(true)
}

/// 워커 본문 — Tauri 없이 테스트할 수 있게 진행 알림은 콜백으로 받는다. 끝나면 실행 상태를 기록한다.
#[allow(clippy::too_many_arguments)]
pub fn run_worker(
    conn: &Connection,
    run_id: i64,
    cfg: &WalkforwardConfig,
    folds: &[Fold],
    data: &[FoldData],
    registry: &StrategyRegistry,
    cancel: &Arc<AtomicBool>,
    on_progress: &mut dyn FnMut(&WalkforwardProgress),
) -> WalkforwardDone {
    let (mut status, mut error) = match run_units(conn, run_id, cfg, folds, data, registry, cancel, on_progress) {
        Ok(true) => ("completed", None),
        Ok(false) => ("cancelled", None),
        Err(e) => ("failed", Some(e)),
    };
    // 상태를 못 남겼으면 failed로 알려 호출자가 다른 커넥션으로 다시 기록하게 한다
    if let Err(e) = set_run_status(conn, run_id, status) {
        status = "failed";
        error.get_or_insert(format!("상태 기록 실패: {e}"));
    }
    WalkforwardDone { run_id, status: status.into(), error }
}

/// 실행 슬롯 예약 — 검사와 등록을 한 잠금 안에서 해 동시 시작이 둘 다 통과하지 못하게 한다.
/// 실행 기록을 만들기 전이라 `run_id`는 0(자리표시)이고, 만든 뒤 채운다.
fn reserve(slot: &Mutex<Option<WalkforwardHandle>>) -> Result<Arc<AtomicBool>, String> {
    let mut guard = slot.lock().map_err(|e| e.to_string())?;
    if guard.is_some() {
        return Err("이미 실행 중인 검증이 있습니다".into());
    }
    let cancel = Arc::new(AtomicBool::new(false));
    *guard = Some(WalkforwardHandle { cancel_token: cancel.clone(), run_id: 0 });
    Ok(cancel)
}

/// 슬롯이 이 실행(`run_id`)의 것일 때만 비운다 — 다른 실행의 핸들을 지우지 않게.
fn release(slot: &Mutex<Option<WalkforwardHandle>>, run_id: i64) {
    if let Ok(mut guard) = slot.lock() {
        if guard.as_ref().is_some_and(|h| h.run_id == run_id) {
            *guard = None;
        }
    }
}

/// 검증을 백그라운드에서 시작하고 `run_id`를 바로 돌려준다. 진행은 `wf:progress`, 끝은 `wf:done`.
#[tauri::command]
pub async fn start_walkforward(
    config: WalkforwardConfig,
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> Result<i64, String> {
    validate(&config, &state.registry)?;
    let config_json = serde_json::to_string(&config).map_err(|e| e.to_string())?;
    let cancel = reserve(&state.walkforward)?;
    // fold 데이터를 모두 읽고 실행 기록을 만든 뒤 잠금을 푼다 (워커는 자기 커넥션을 쓴다)
    let prepared = (|| {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        let (folds, data) = prepare(&conn, &config)?;
        let run_id = insert_run(&conn, &config_json).map_err(|e| e.to_string())?;
        Ok::<_, String>((folds, data, run_id))
    })();
    let (folds, data, run_id) = match prepared {
        Ok(v) => v,
        Err(e) => {
            release(&state.walkforward, 0);
            return Err(e);
        }
    };
    if let Some(h) = state.walkforward.lock().ok().as_mut().and_then(|g| g.as_mut()) {
        h.run_id = run_id;
    }

    // 수 분~수 시간 걸리는 CPU 작업이라 async 워커 스레드를 붙잡지 않도록 blocking 풀에서 돌린다
    tauri::async_runtime::spawn_blocking(move || {
        let registry = StrategyRegistry::new();
        let run = || -> Result<WalkforwardDone, String> {
            let conn = Connection::open(crate::db::paths::local_db_path()).map_err(|e| e.to_string())?;
            // 실행 기록 삭제 시 fold가 함께 지워지도록(CASCADE) FK를 켠다
            conn.execute_batch("PRAGMA foreign_keys=ON;").map_err(|e| e.to_string())?;
            conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e| e.to_string())?;
            let mut emit = |p: &WalkforwardProgress| {
                let _ = app_handle.emit("wf:progress", p);
            };
            Ok(run_worker(&conn, run_id, &config, &folds, &data, &registry, &cancel, &mut emit))
        };
        // 패닉이 나도 상태 기록·완료 이벤트·핸들 제거는 해야 다음 실행이 막히지 않는다
        let done = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
            Ok(Ok(done)) => done,
            Ok(Err(e)) => WalkforwardDone { run_id, status: "failed".into(), error: Some(e) },
            Err(_) => WalkforwardDone { run_id, status: "failed".into(), error: Some("검증 실행 중 내부 오류(패닉)".into()) },
        };
        if done.status == "failed" {
            // 워커 커넥션을 못 열었거나 패닉한 경우에도 상태를 남긴다 (이미 기록했으면 같은 값)
            if let Ok(conn) = Connection::open(crate::db::paths::local_db_path()) {
                let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
                let _ = set_run_status(&conn, run_id, "failed");
            }
        }
        // 슬롯을 먼저 비운다: done을 받은 프론트가 곧바로 재시작해도 "이미 실행 중"에 걸리지 않게
        release(&app_handle.state::<AppState>().walkforward, run_id);
        let _ = app_handle.emit("wf:done", &done);
    });

    Ok(run_id)
}

/// 실행 중인 검증에 취소를 알린다. 진행 중인 반복은 버리고 끝난 반복까지 남는다.
#[tauri::command]
pub fn cancel_walkforward(state: State<'_, AppState>) -> Result<bool, String> {
    let guard = state.walkforward.lock().map_err(|e| e.to_string())?;
    let Some(h) = guard.as_ref() else { return Ok(false) };
    h.cancel_token.store(true, Ordering::Relaxed);
    Ok(true)
}

#[tauri::command]
pub fn list_walkforward_runs(state: State<'_, AppState>) -> Result<Vec<WalkforwardRunSummary>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    list_runs(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_walkforward_run(id: i64, state: State<'_, AppState>) -> Result<WalkforwardRunDetail, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    get_run(&conn, id).map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => "검증 기록을 찾을 수 없습니다".into(),
        e => e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::walkforward::SelectRule;
    use crate::models::config::OptimizerConfig;
    use chrono::{TimeZone, Utc};

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    /// 2023-01 ~ 2023-04 BTC 시간봉, 학습 2개월 · 운용 1개월 → fold 2개, 반복 2회.
    fn cfg() -> WalkforwardConfig {
        WalkforwardConfig {
            strategies: vec!["V8".into()],
            market: "BTC".into(),
            deploy_start: ymd(2023, 3, 1),
            end: ymd(2023, 5, 1),
            train_months: 2,
            anchor: None,
            oos_months: 0,
            test_months: 1,
            repeats: 2,
            optimizer: OptimizerConfig {
                population_size: 4,
                generations: 1,
                objectives: vec!["total_return".into()],
                ..Default::default()
            },
            min_trades_per_year: 0,
            select: SelectRule::P25,
            slippage: 0.0005,
            warmup_days: 0,
        }
    }

    fn setup_db(name: &str) -> (Connection, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("wf_cmd_{}_{}.db", name, std::process::id()));
        let _ = std::fs::remove_file(&path);
        let conn = crate::db::schema::initialize(&path).unwrap();
        let t0 = Utc.with_ymd_and_hms(2023, 1, 1, 0, 0, 0).unwrap();
        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..120 * 24 {
            let t = t0 + chrono::Duration::hours(i);
            let p = 100.0 + 30.0 * (i as f64 / 300.0).sin() + i as f64 * 0.01;
            tx.execute(
                "INSERT INTO market_data (market, timeframe, timestamp, open, high, low, close, volume)
                 VALUES ('BTC', 'hour', ?1, ?2, ?2, ?2, ?2, 1.0)",
                rusqlite::params![t.format("%Y-%m-%dT%H:%M:%SZ").to_string(), p],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        (conn, path)
    }

    #[test]
    fn cancel_keeps_saved_folds() {
        let (conn, path) = setup_db("cancel");
        let reg = StrategyRegistry::new();
        let c = cfg();
        let (folds, data) = prepare(&conn, &c).unwrap();
        assert_eq!(folds.len(), 2);
        let run_id = insert_run(&conn, &serde_json::to_string(&c).unwrap()).unwrap();

        // 첫 반복의 마지막 fold가 끝나면 취소 → 반복 0은 저장, 반복 1은 시작하자마자 중단
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let mut events = Vec::new();
        let done = run_worker(&conn, run_id, &c, &folds, &data, &reg, &cancel, &mut |p| {
            if p.repeat == 0 && p.fold + 1 == p.total_folds {
                flag.store(true, Ordering::Relaxed);
            }
            events.push(p.clone());
        });
        assert_eq!(done.status, "cancelled");
        assert!(done.error.is_none());
        assert_eq!(events.len(), 2);
        assert_eq!(events.iter().map(|e| e.done_units).collect::<Vec<_>>(), vec![1, 2]);
        assert!(events.iter().all(|e| e.total_units == 4 && e.total_folds == 2 && e.strategy_key == "V8"));

        let detail = get_run(&conn, run_id).unwrap();
        assert_eq!(detail.summary.status, "cancelled");
        assert_eq!(detail.folds.len(), 2);
        assert!(detail.folds.iter().all(|f| f.repeat == 0 && f.strategy_key == "V8"));
        assert_eq!(detail.folds[0].test_start, "2023-03-01");

        // 취소 없으면 반복 2회 모두 저장, completed
        let run2 = insert_run(&conn, "{}").unwrap();
        let done = run_worker(&conn, run2, &c, &folds, &data, &reg, &Arc::new(AtomicBool::new(false)), &mut |_| {});
        assert_eq!(done.status, "completed");
        let detail = get_run(&conn, run2).unwrap();
        assert_eq!((detail.summary.status.as_str(), detail.folds.len()), ("completed", 4));
        drop(conn);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn reserve_blocks_second_start_and_release_matches_run() {
        let slot = Mutex::new(None);
        let cancel = reserve(&slot).unwrap();
        assert!(reserve(&slot).is_err(), "예약 중에는 두 번째 시작이 막혀야 한다");
        // 준비 실패 → 자리표시(0) 해제 후 다시 예약 가능
        release(&slot, 0);
        assert!(slot.lock().unwrap().is_none());
        let _ = reserve(&slot).unwrap();
        slot.lock().unwrap().as_mut().unwrap().run_id = 7;
        // 다른 실행의 종료는 이 핸들을 지우지 않는다
        release(&slot, 3);
        assert_eq!(slot.lock().unwrap().as_ref().map(|h| h.run_id), Some(7));
        release(&slot, 7);
        assert!(slot.lock().unwrap().is_none());
        assert!(!cancel.load(Ordering::Relaxed));
    }

    #[test]
    fn validate_rejects_bad_config() {
        let reg = StrategyRegistry::new();
        assert!(validate(&cfg(), &reg).is_ok());
        assert!(validate(&WalkforwardConfig { strategies: vec![], ..cfg() }, &reg).is_err());
        assert!(validate(&WalkforwardConfig { strategies: vec!["V8".into(), "NOPE".into()], ..cfg() }, &reg).is_err());
        assert!(validate(&WalkforwardConfig { repeats: 0, ..cfg() }, &reg).is_err());
        assert!(validate(&WalkforwardConfig { test_months: 0, ..cfg() }, &reg).is_err());
        let opt = |population_size, generations| OptimizerConfig { population_size, generations, ..cfg().optimizer };
        assert!(validate(&WalkforwardConfig { optimizer: opt(0, 1), ..cfg() }, &reg).is_err());
        assert!(validate(&WalkforwardConfig { optimizer: opt(1, 1), ..cfg() }, &reg).is_err());
        assert!(validate(&WalkforwardConfig { optimizer: opt(4, 0), ..cfg() }, &reg).is_err());
    }
}
