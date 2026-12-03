use crate::core::indicators;
use crate::core::optimizer::{
    get_parameter, optimizable_ranges_for, perturb, set_parameter, simulate_window, with_slippage, GenerationResult,
    Individual, Nsga2Optimizer, Window,
};
use crate::migration::csv_import;
use crate::models::config::OptimizerConfig;
use crate::models::market::MarketData;
use crate::models::trading::TradingParameters;
use crate::state::{AppState, OptimizationHandle};
use crate::strategies::Strategy;
use rand::rngs::StdRng;
use rand::SeedableRng;
use rayon::prelude::*;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager, State};

/// Seed population preserved across runs for the "Continue" button. Stored
/// in a process-global so worker threads can read/write it without needing
/// an AppHandle-rooted state reference.
static LAST_SEED: OnceLock<Mutex<Option<Vec<Individual>>>> = OnceLock::new();
fn last_seed() -> &'static Mutex<Option<Vec<Individual>>> {
    LAST_SEED.get_or_init(|| Mutex::new(None))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParetoSolution {
    pub objectives: Vec<f64>,
    pub parameters: HashMap<String, f64>,
    /// Full metrics for every candidate — includes metrics that weren't
    /// NSGA-II objectives, so the UI can still render them as columns.
    #[serde(default)]
    pub metrics: HashMap<String, f64>,
    pub rank: usize,
    pub crowding_distance: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OptimizationConfig {
    pub population_size: Option<usize>,
    pub generations: Option<usize>,
    pub crossover_rate: Option<f64>,
    pub mutation_rate: Option<f64>,
    pub objectives: Option<Vec<String>>,
    pub min_win_rate: Option<f64>,
    pub min_trades: Option<usize>,
    pub min_return: Option<f64>,
    /// 체결 슬리피지(편도, 비율). 없으면 `DEFAULT_SLIPPAGE`.
    pub slippage: Option<f64>,
    /// 숏(코인빌리기 공매도)을 탐색에 포함할지. 숏을 지원하는 전략(V15-ML)에만 영향.
    pub allow_short: Option<bool>,
    /// 숏을 포함할 때의 숏 규모(자금 대비). 없으면 0.5. 탐색하지 않고 이 값으로 평가한다.
    pub short_size: Option<f64>,
    pub since: Option<String>,
    pub until: Option<String>,
    /// Out-of-sample window. Only loaded when an `oos_` objective was
    /// selected — otherwise every individual stays a single simulation.
    /// Note this makes the window part of the optimisation, so it is no
    /// longer a clean holdout for overfitting checks.
    pub oos_since: Option<String>,
    pub oos_until: Option<String>,
    /// When true, reuse the population from the previous run stored in
    /// `AppState.optimization` instead of re-randomising.
    pub continue_previous: Option<bool>,
    /// 조기 종료 세대 수 (0/None = 끔). front 목적함수별 최고값이 이만큼 정체되면 중단.
    pub patience: Option<usize>,
}

/// Load one market-data window. `hour` reads the persisted day_psy column;
/// other timeframes recompute indicators from raw candles. Shared by the
/// optimizer's in-sample + OOS loads and by `evaluate_holdout`.
fn load_market_window(
    conn: &rusqlite::Connection,
    market: &str,
    timeframe: &str,
    since: Option<&str>,
    until: Option<&str>,
) -> Result<Vec<MarketData>, String> {
    if timeframe == "hour" {
        return crate::core::day_psy_store::load_market_data(conn, market, since, until)
            .map_err(|e| e.to_string());
    }
    let candles = csv_import::load_candles_range(conn, market, timeframe, None, since, until)
        .map_err(|e| e.to_string())?;
    let indicator_sets = indicators::calculate_all(&candles);
    Ok(candles
        .into_iter()
        .zip(indicator_sets)
        .map(|(candle, ind)| MarketData {
            candle,
            indicators: ind,
        })
        .collect())
}

/// Payload emitted to the frontend at the end of every generation.
#[derive(Debug, Clone, Serialize)]
struct GenerationEvent {
    run_id: i64,
    generation: usize,
    total_generations: usize,
    best_return: f64,
    best_win_rate: f64,
    front_size: usize,
    front: Vec<ParetoSolution>,
}

/// Emitted once when the run finishes (completed, cancelled, or errored).
#[derive(Debug, Clone, Serialize)]
struct CompletionEvent {
    run_id: i64,
    status: String, // "completed" | "cancelled" | "error"
    generations_run: usize,
    final_front_size: usize,
    elapsed_ms: u128,
    error: Option<String>,
}

/// 체결 슬리피지 기본값(편도 0.05%) — 요청에 값이 없을 때. 업비트 수수료(0.05%)와 별도.
const DEFAULT_SLIPPAGE: f64 = 0.0005;

/// 최적화·Holdout 구간 앞에 붙이는 지표 워밍업 (V8 SMA 최대 200일 + 여유).
const WARMUP_DAYS: i64 = 240;

/// `since` 앞으로 워밍업을 붙여 로드하고, 평가 시작 index(= `since` 이후 첫 봉)를 돌려준다.
fn load_window_with_warmup(
    conn: &rusqlite::Connection,
    market: &str,
    timeframe: &str,
    since: Option<&str>,
    until: Option<&str>,
) -> Result<(Vec<MarketData>, usize), String> {
    let Some(start) = since.and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()) else {
        return Ok((load_market_window(conn, market, timeframe, since, until)?, 0));
    };
    let start = start.with_timezone(&chrono::Utc);
    let warm = (start - chrono::Duration::days(WARMUP_DAYS)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let data = load_market_window(conn, market, timeframe, Some(&warm), until)?;
    let from = data.iter().position(|d| d.candle.timestamp >= start).unwrap_or(data.len());
    Ok((data, from))
}

/// 한 run에 저장하는 세대 스냅샷 수(대략). 세대 슬라이더는 저장된 세대로 스냅된다.
const STORED_GENERATIONS: usize = 50;

/// 한 세대의 front를 트랜잭션 1회로 저장하고 run의 `best_return` 캐시를 갱신.
fn write_front(
    conn: &rusqlite::Connection,
    run_id: i64,
    generation: usize,
    front: &[Individual],
    best_return: f64,
    param_names: &[String],
) {
    let Ok(tx) = conn.unchecked_transaction() else { return };
    if best_return.is_finite() {
        let _ = tx.execute(
            "UPDATE optimization_runs
             SET best_return = COALESCE(MAX(best_return, ?1), ?1)
             WHERE id = ?2",
            params![best_return, run_id],
        );
    }
    for ind in front {
        let params_map: HashMap<String, f64> = param_names
            .iter()
            .map(|n| (n.clone(), get_parameter(&ind.parameters, n)))
            .collect();
        let params_json = serde_json::to_string(&params_map).unwrap_or_default();
        let metrics_json = serde_json::to_string(&ind.metrics).unwrap_or_default();
        let metric = |k: &str| ind.metrics.get(k).copied().unwrap_or(0.0);
        let _ = tx.execute(
            "INSERT INTO optimization_results
             (run_id, generation, rank, parameters, total_return, win_rate,
              max_drawdown, total_trades, crowding_distance, metrics_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                run_id,
                generation as i64,
                ind.rank as i64,
                params_json,
                metric("total_return"),
                metric("win_rate"),
                metric("max_drawdown"),
                metric("total_trades") as i64,
                if ind.crowding_distance.is_finite() { ind.crowding_distance } else { 0.0 },
                metrics_json,
            ],
        );
    }
    let _ = tx.commit();
}

fn finite_or_zero(value: f64) -> f64 {
    if value.is_finite() { value } else { 0.0 }
}

/// OOS 목적함수 없는 run: 세대 front를 holdout 구간으로 평가해 `holdout_return` /
/// `holdout_win_rate` / `holdout_trades`를 붙인다. 표시·저장용 사본에만 붙이므로 선택에는
/// 영향이 없다. front 해는 세대를 넘어 대부분 살아남아 직전 세대 결과를 파라미터 기준으로 재사용한다.
fn attach_holdout(
    front: &mut [Individual],
    strategy: &dyn Strategy,
    w: Window,
    slippage: f64,
    param_names: &[String],
    cache: &Mutex<HashMap<Vec<u64>, [f64; 3]>>,
) {
    let prev = cache.lock().map(|mut c| std::mem::take(&mut *c)).unwrap_or_default();
    let values: Vec<(Vec<u64>, [f64; 3])> = front
        .par_iter()
        .map(|ind| {
            let key: Vec<u64> = param_names.iter().map(|n| get_parameter(&ind.parameters, n).to_bits()).collect();
            let v = prev.get(&key).copied().unwrap_or_else(|| {
                let (r, _) = simulate_window(strategy, w, &with_slippage(&ind.parameters, slippage));
                [finite_or_zero(r.total_return), finite_or_zero(r.win_rate), r.total_trades as f64]
            });
            (key, v)
        })
        .collect();
    for (ind, (_, v)) in front.iter_mut().zip(&values) {
        ind.metrics.insert("holdout_return".into(), v[0]);
        ind.metrics.insert("holdout_win_rate".into(), v[1]);
        ind.metrics.insert("holdout_trades".into(), v[2]);
    }
    if let Ok(mut c) = cache.lock() {
        *c = values.into_iter().collect();
    }
}

fn individual_to_solution(ind: &Individual, param_names: &[String]) -> ParetoSolution {
    let mut parameters = HashMap::new();
    for name in param_names {
        parameters.insert(name.clone(), finite_or_zero(get_parameter(&ind.parameters, name)));
    }
    let metrics = ind
        .metrics
        .iter()
        .map(|(k, v)| (k.clone(), finite_or_zero(*v)))
        .collect();
    ParetoSolution {
        objectives: ind.objectives.iter().map(|v| finite_or_zero(*v)).collect(),
        parameters,
        metrics,
        rank: ind.rank,
        crowding_distance: finite_or_zero(ind.crowding_distance),
    }
}

/// Kick off an NSGA-II run on a background thread. Returns the `run_id`
/// immediately; the UI should listen to `opt:gen` / `opt:done` events for
/// progress and final results.
#[tauri::command]
pub async fn start_optimization(
    strategy_key: String,
    market: String,
    timeframe: String,
    config: OptimizationConfig,
    state: State<'_, AppState>,
    app_handle: AppHandle,
) -> Result<i64, String> {
    // Reject if a run is already active — one-at-a-time keeps DB writes
    // and event streams unambiguous.
    {
        let guard = state.optimization.lock().map_err(|e| e.to_string())?;
        if guard.is_some() {
            return Err("Optimization already running. Cancel it first.".into());
        }
    }

    let registry_key = strategy_key.clone();
    let _strategy = state
        .registry
        .get(&registry_key)
        .ok_or_else(|| format!("Strategy '{}' not found", registry_key))?;

    // Any `oos_` objective means every individual must also be simulated
    // on the out-of-sample window — load it only in that case so the common
    // path keeps its original single-simulation cost.
    let wants_oos = config
        .objectives
        .as_ref()
        .is_some_and(|o| o.iter().any(|n| n.starts_with("oos_")));

    // Load market data up front (inside the Tauri command) so we can
    // release the DB lock before spawning work.
    // IS·OOS 모두 앞쪽 WARMUP_DAYS를 붙여 로드 — 성과는 각 구간 시작(`*_from`)부터만 매긴다.
    // OOS 목적함수가 없으면 같은 구간을 holdout으로 로드해 세대마다 front만 평가한다(표시용).
    let ((data, data_from), oos_data, holdout_data) = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        let is = load_window_with_warmup(&conn, &market, &timeframe, config.since.as_deref(), config.until.as_deref())?;
        let oos = if wants_oos {
            Some(load_window_with_warmup(&conn, &market, &timeframe, config.oos_since.as_deref(), config.oos_until.as_deref())?)
        } else {
            None
        };
        let holdout = if !wants_oos && config.oos_since.is_some() && config.oos_until.is_some() {
            load_window_with_warmup(&conn, &market, &timeframe, config.oos_since.as_deref(), config.oos_until.as_deref())
                .ok()
                .filter(|(d, f)| d.len() > *f)
        } else {
            None
        };
        (is, oos, holdout)
    };
    if data.len() <= data_from {
        return Err("No market data available for the selected range".into());
    }
    if oos_data.as_ref().is_some_and(|(d, f)| d.len() <= *f) {
        return Err("No market data available for the out-of-sample range".into());
    }

    let opt_config = OptimizerConfig {
        population_size: config.population_size.unwrap_or(50),
        generations: config.generations.unwrap_or(100),
        crossover_rate: config.crossover_rate.unwrap_or(0.9),
        mutation_rate: config.mutation_rate.unwrap_or(0.1),
        objectives: config.objectives.clone().unwrap_or_default(),
        min_win_rate: config.min_win_rate.unwrap_or(0.0),
        min_trades: config.min_trades.unwrap_or(0),
        min_return: config.min_return.unwrap_or(0.0),
        patience: config.patience.unwrap_or(0),
        slippage: config.slippage.unwrap_or(DEFAULT_SLIPPAGE).max(0.0),
        allow_short: config.allow_short.unwrap_or(false),
        short_size: config.short_size.unwrap_or(OptimizerConfig::default().short_size),
    };

    // Persist the run record upfront so even cancelled/errored runs are
    // recoverable from DB history.
    let run_id: i64 = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        let objectives_json = serde_json::to_string(&opt_config.objectives).unwrap_or_default();
        let constraints_json = serde_json::to_string(&serde_json::json!({
            "min_win_rate": opt_config.min_win_rate,
            "min_trades": opt_config.min_trades,
            "min_return": opt_config.min_return,
            "patience": opt_config.patience,
            "slippage": opt_config.slippage,
            "allow_short": opt_config.allow_short,
            "short_size": opt_config.short_size,
            "since": config.since,
            "until": config.until,
            "oos_since": if wants_oos { config.oos_since.clone() } else { None },
            "oos_until": if wants_oos { config.oos_until.clone() } else { None },
            "market": market,
            "timeframe": timeframe,
        }))
        .unwrap_or_default();
        conn.execute(
            "INSERT INTO optimization_runs
             (strategy_key, population_size, generations, objectives, constraints, status)
             VALUES (?1, ?2, ?3, ?4, ?5, 'running')",
            params![
                registry_key,
                opt_config.population_size as i64,
                opt_config.generations as i64,
                objectives_json,
                constraints_json,
            ],
        )
        .map_err(|e| e.to_string())?;
        conn.last_insert_rowid()
    };

    // Continue button: pull the last run's final population out of the
    // process-global cache. `None` if this is a fresh start or the previous
    // run never completed.
    let seed_population: Option<Vec<Individual>> = if config.continue_previous.unwrap_or(false) {
        last_seed().lock().ok().and_then(|mut g| g.take())
    } else {
        // Non-continue starts clear the cache so stale data doesn't linger.
        if let Ok(mut g) = last_seed().lock() {
            *g = None;
        }
        None
    };

    let cancel_token = Arc::new(AtomicBool::new(false));
    let last_population = Arc::new(Mutex::new(None::<Vec<Individual>>));
    let last_generation = Arc::new(Mutex::new(0usize));
    {
        let mut guard = state.optimization.lock().map_err(|e| e.to_string())?;
        *guard = Some(OptimizationHandle {
            cancel_token: cancel_token.clone(),
            run_id: Some(run_id),
            last_population: last_population.clone(),
            last_generation: last_generation.clone(),
        });
    }

    // Background task — DB handle gets re-opened inside to avoid holding
    // the main lock for the whole run. Uses a dedicated Connection.
    let db_path = crate::db::paths::local_db_path();
    let registry = crate::strategies::StrategyRegistry::new();

    tauri::async_runtime::spawn(async move {
        let started = std::time::Instant::now();
        let strategy = registry.get(&registry_key).expect("strategy registered");
        let ranges = optimizable_ranges_for(strategy, opt_config.short());
        let param_names: Vec<String> = ranges.iter().map(|r| r.name.clone()).collect();

        let worker_db = rusqlite::Connection::open(&db_path).ok();
        let cancel_for_cb = cancel_token.clone();
        let app_for_cb = app_handle.clone();
        let param_names_for_cb = param_names.clone();
        let last_saved = AtomicUsize::new(0);
        let last_population_for_cb = last_population.clone();
        let last_generation_for_cb = last_generation.clone();
        let holdout_w = holdout_data.as_ref().map(|(d, f)| Window { data: d, from: *f });
        let holdout_cache = Mutex::new(HashMap::new());
        let with_holdout = |front: &[Individual]| {
            let mut front = front.to_vec();
            if let Some(w) = holdout_w {
                attach_holdout(&mut front, strategy, w, opt_config.slippage, &param_names, &holdout_cache);
            }
            front
        };

        let callback = |gr: &GenerationResult| {
            // 표시·저장은 인구 전체(rank로 front 구분) — UI에서 전체 / Pareto만 토글.
            let shown = with_holdout(gr.population);

            // 0+1. DB 저장 — 최대 ~50개 시점만(store_every 세대마다 + 마지막), 세대당
            //      트랜잭션 1회. 이전에는 매 세대 front 전체(최대 500행)를 행마다 커밋해
            //      세대당 ~1초가 fsync에 쓰였고 run 1건이 ~340MB를 차지했다.
            //      중간에 멈추거나 조기 종료한 마지막 세대는 실행 후 따로 저장한다.
            let store_every = gr.total_generations.div_ceil(STORED_GENERATIONS).max(1);
            if gr.generation % store_every == 0 || gr.generation == gr.total_generations {
                if let Some(conn) = worker_db.as_ref() {
                    write_front(conn, run_id, gr.generation, &shown, gr.best_return, &param_names_for_cb);
                    last_saved.store(gr.generation, Ordering::Relaxed);
                }
            }

            // 2. Frontend event — emit the whole population (front = rank 0) so the
            //    live view (and the final generation) shows every solution.
            let front: Vec<ParetoSolution> = shown
                .iter()
                .map(|ind| individual_to_solution(ind, &param_names_for_cb))
                .collect();
            let _ = app_for_cb.emit(
                "opt:gen",
                GenerationEvent {
                    run_id,
                    generation: gr.generation,
                    total_generations: gr.total_generations,
                    best_return: gr.best_return,
                    best_win_rate: gr.best_win_rate,
                    front_size: gr.front_size,
                    front,
                },
            );

            // 3. Snapshot for Continue
            if let Ok(mut lp) = last_population_for_cb.lock() {
                *lp = Some(gr.front.to_vec());
            }
            if let Ok(mut lg) = last_generation_for_cb.lock() {
                *lg = gr.generation;
            }

            // 4. Early-exit signalling (optimizer itself polls each gen)
            let _ = cancel_for_cb; // token read inside optimizer
        };

        let optimizer = Nsga2Optimizer::new(opt_config.clone());
        let final_pop = optimizer.run_windows(
            Window { data: &data, from: data_from },
            oos_data.as_ref().map(|(d, f)| Window { data: d, from: *f }),
            strategy,
            seed_population,
            0,
            Some(cancel_token.clone()),
            Some(&callback),
        );

        let cancelled = cancel_token.load(Ordering::Relaxed);
        let status = if cancelled { "cancelled" } else { "completed" };
        let generations_run = last_generation.lock().map(|g| *g).unwrap_or(0);
        let final_front_size = final_pop.iter().filter(|i| i.rank == 0).count();
        // 취소·조기 종료로 끝난 마지막 세대가 저장 시점이 아니었으면 여기서 저장.
        if generations_run > 0 && last_saved.load(Ordering::Relaxed) != generations_run {
            if let Some(conn) = worker_db.as_ref() {
                let best = final_pop
                    .iter()
                    .filter(|i| i.rank == 0)
                    .map(|i| i.objectives.first().copied().unwrap_or(f64::NEG_INFINITY))
                    .fold(f64::NEG_INFINITY, f64::max);
                write_front(conn, run_id, generations_run, &with_holdout(&final_pop), best, &param_names);
            }
        }

        // Store for Continue button — hold on to the final full population.
        if let Ok(mut lp) = last_population.lock() {
            *lp = Some(final_pop.clone());
        }
        // Mirror into the process-global cache so "Continue" can reseed
        // even after the AppState handle is cleared below.
        if let Ok(mut seed) = last_seed().lock() {
            *seed = Some(final_pop);
        }

        // Update run record
        if let Some(conn) = worker_db.as_ref() {
            let _ = conn.execute(
                "UPDATE optimization_runs SET status = ?1, completed_at = datetime('now') WHERE id = ?2",
                params![status, run_id],
            );
        }

        // Emit completion
        let _ = app_handle.emit(
            "opt:done",
            CompletionEvent {
                run_id,
                status: status.into(),
                generations_run,
                final_front_size,
                elapsed_ms: started.elapsed().as_millis(),
                error: None,
            },
        );

        // Clear the running-handle so a new run (or Continue) is accepted.
        // `.map()` consumes the Result immediately so the MutexGuard temporary
        // doesn't outlive the `state` binding (borrow-check issue otherwise).
        {
            let state = app_handle.state::<AppState>();
            let _ = state.optimization.lock().map(|mut g| *g = None);
        }
    });

    Ok(run_id)
}

/// Signal the active optimization to stop at the next generation boundary.
#[tauri::command]
pub fn cancel_optimization(state: State<'_, AppState>) -> Result<bool, String> {
    let guard = state.optimization.lock().map_err(|e| e.to_string())?;
    if let Some(handle) = guard.as_ref() {
        handle.cancel_token.store(true, Ordering::Relaxed);
        Ok(true)
    } else {
        Ok(false)
    }
}

/// Delete a single optimization run and all its stored generations.
/// Rejects the delete if `run_id` is currently running (the UI should
/// disable the button in that case, but we guard server-side too).
#[tauri::command]
pub fn delete_optimization_run(
    state: State<'_, AppState>,
    run_id: i64,
) -> Result<(), String> {
    // Refuse to delete the active run — would leave the OptimizationHandle
    // pointing to dropped DB rows and produce misleading events.
    {
        let guard = state.optimization.lock().map_err(|e| e.to_string())?;
        if let Some(h) = guard.as_ref() {
            if h.run_id == Some(run_id) {
                return Err("Cannot delete a currently-running optimization.".into());
            }
        }
    }
    let mut conn = state.db.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "DELETE FROM optimization_results WHERE run_id = ?1",
        params![run_id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "DELETE FROM optimization_runs WHERE id = ?1",
        params![run_id],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

/// Basic introspection — is a run active right now?
#[tauri::command]
pub fn get_optimization_status(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let guard = state.optimization.lock().map_err(|e| e.to_string())?;
    Ok(match guard.as_ref() {
        Some(h) => {
            let gen = h.last_generation.lock().map(|g| *g).unwrap_or(0);
            serde_json::json!({
                "running": true,
                "run_id": h.run_id,
                "last_generation": gen,
            })
        }
        None => serde_json::json!({ "running": false }),
    })
}

/// List past optimization runs for the history panel.
#[derive(Debug, Clone, Serialize)]
pub struct OptimizationRunSummary {
    pub id: i64,
    pub strategy_key: String,
    pub population_size: i64,
    pub generations: i64,
    pub objectives: String,
    /// Serialized JSON produced at insert time — contains `market`,
    /// `timeframe`, `since`, `until`, and the min_* thresholds. The UI uses
    /// it to re-hydrate the form when loading a past run so that
    /// "Apply → Simulation" carries the same context the run was built with.
    pub constraints: Option<String>,
    pub status: String,
    pub started_at: String,
    pub completed_at: Option<String>,
    pub best_return: Option<f64>,
}

#[tauri::command]
pub fn list_optimization_runs(
    state: State<'_, AppState>,
    limit: Option<i64>,
) -> Result<Vec<OptimizationRunSummary>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    // `best_return` is now a cached column on optimization_runs — updated
    // by the generation callback every time a new peak is observed. This
    // turns the listing query from a 400ms+ correlated subquery into a
    // plain indexed read against the runs table.
    // `None`/non-positive `limit` → return every run so the history panel
    // can show the full optimization history.
    let base = "SELECT r.id, r.strategy_key, r.population_size, r.generations,
                    r.objectives, r.constraints, r.status, r.started_at,
                    r.completed_at, r.best_return
             FROM optimization_runs r
             ORDER BY r.id DESC";
    let sql = match limit {
        Some(n) if n > 0 => format!("{base} LIMIT {n}"),
        _ => base.to_string(),
    };
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(OptimizationRunSummary {
                id: row.get(0)?,
                strategy_key: row.get(1)?,
                population_size: row.get(2)?,
                generations: row.get(3)?,
                objectives: row.get(4)?,
                constraints: row.get(5)?,
                status: row.get(6)?,
                started_at: row.get(7)?,
                completed_at: row.get(8)?,
                best_return: row.get(9)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let out: Vec<OptimizationRunSummary> = rows
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// A single generation's Pareto front plus the run's true maximum stored
/// generation. The UI draws the chart from `solutions` and uses
/// `max_generation` to drive the scrub slider's upper bound — loading only
/// one generation at a time makes the initial "Load" response sub-second
/// even when the run has ~250k stored solutions across 5000 generations.
#[derive(Debug, Clone, Serialize)]
pub struct OptimizationGenerationView {
    pub generation: i64,
    pub max_generation: i64,
    pub solutions: Vec<ParetoSolution>,
}

/// Fetch one generation's Pareto front on demand.
/// * `generation = None` → returns the latest (MAX) generation's front. The
///   UI calls this on Load.
/// * `generation = Some(g)` → returns generation `g`'s front. The UI calls
///   this as the slider scrubs to an un-cached generation.
#[tauri::command]
pub fn get_optimization_run_generation(
    state: State<'_, AppState>,
    run_id: i64,
    generation: Option<i64>,
) -> Result<OptimizationGenerationView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;

    let max_gen: Option<i64> = conn
        .query_row(
            "SELECT MAX(generation) FROM optimization_results WHERE run_id = ?1",
            params![run_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let Some(max_gen) = max_gen else {
        return Ok(OptimizationGenerationView {
            generation: 0,
            max_generation: 0,
            solutions: Vec::new(),
        });
    };

    // 세대는 샘플링 저장되므로 요청 세대 이하의 가장 가까운 저장 세대로 스냅
    // (그보다 앞선 저장 세대가 없으면 첫 저장 세대). 응답의 `generation`이 실제 세대.
    let target_gen = match generation {
        None => max_gen,
        Some(g) => conn
            .query_row(
                "SELECT COALESCE(
                    (SELECT MAX(generation) FROM optimization_results WHERE run_id = ?1 AND generation <= ?2),
                    (SELECT MIN(generation) FROM optimization_results WHERE run_id = ?1))",
                params![run_id, g],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?,
    };

    // Read the run's selected objectives so we can reconstruct the
    // objectives vec in its original order (legacy rows had objectives[2..]
    // in memory but never persisted — we only recover the first two from
    // DB columns, but at least label them correctly).
    let objectives_list: Vec<String> = conn
        .query_row(
            "SELECT objectives FROM optimization_runs WHERE id = ?1",
            params![run_id],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let mut stmt = conn
        .prepare(
            "SELECT rank, parameters, total_return, win_rate, crowding_distance,
                    metrics_json, total_trades, max_drawdown
             FROM optimization_results WHERE run_id = ?1 AND generation = ?2
             ORDER BY total_return DESC",
        )
        .map_err(|e| e.to_string())?;
    let solutions: Vec<ParetoSolution> = stmt
        .query_map(params![run_id, target_gen], |row| {
            let rank: i64 = row.get(0)?;
            let params_json: String = row.get(1)?;
            let total_return: f64 = row.get(2)?;
            let win_rate: f64 = row.get(3)?;
            let crowding: f64 = row.get(4)?;
            let metrics_json: Option<String> = row.get(5)?;
            let total_trades: i64 = row.get(6).unwrap_or(0);
            let max_drawdown: f64 = row.get(7).unwrap_or(0.0);

            let parameters: HashMap<String, f64> =
                serde_json::from_str(&params_json).unwrap_or_default();

            let mut metrics: HashMap<String, f64> = HashMap::new();
            metrics.insert("total_return".into(), total_return);
            metrics.insert("win_rate".into(), win_rate);
            metrics.insert("total_trades".into(), total_trades as f64);
            metrics.insert("max_drawdown".into(), max_drawdown);
            if let Some(blob) = metrics_json.as_deref() {
                if let Ok(full) = serde_json::from_str::<HashMap<String, f64>>(blob) {
                    for (k, v) in full {
                        metrics.insert(k, v);
                    }
                }
            }

            let objectives: Vec<f64> = if objectives_list.is_empty() {
                vec![total_return, win_rate]
            } else {
                objectives_list
                    .iter()
                    .map(|name| metrics.get(name).copied().unwrap_or(0.0))
                    .collect()
            };

            Ok(ParetoSolution {
                objectives,
                parameters,
                metrics,
                rank: rank as usize,
                crowding_distance: crowding,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    Ok(OptimizationGenerationView {
        generation: target_gen,
        max_generation: max_gen,
        solutions,
    })
}

/// Out-of-sample metrics for a single optimization solution, re-backtested on
/// a holdout window. Returned in the same order as the input `solutions` so
/// the UI can align them with the displayed Pareto front by index.
#[derive(Debug, Clone, Serialize)]
pub struct HoldoutMetrics {
    pub total_return: f64,
    pub win_rate: f64,
    pub total_trades: i64,
    pub max_drawdown: f64,
    /// 파라미터를 범위 폭 ±5%로 섭동한 이웃들의 같은 구간 수익률 평균 / 최저.
    /// 원래 수익과 차이가 크면 학습 구간에 뾰족하게 맞춘 해(과적합).
    pub robust_mean_return: f64,
    pub robust_min_return: f64,
}

/// Evaluate a batch of solutions on a holdout (out-of-sample) window so the
/// UI can compare in-sample vs out-of-sample performance and spot overfitting.
///
/// The holdout data is loaded once and reused for every solution — calling
/// `run_simulation` per solution would reload + recompute indicators each time.
/// The holdout window NEVER touches the optimization itself, so there is no
/// data leakage: this is a pure post-hoc evaluation.
#[tauri::command]
pub fn evaluate_holdout(
    strategy_key: String,
    market: String,
    timeframe: String,
    since: Option<String>,
    until: Option<String>,
    solutions: Vec<HashMap<String, f64>>,
    slippage: Option<f64>,
    state: State<'_, AppState>,
) -> Result<Vec<HoldoutMetrics>, String> {
    let slippage = slippage.unwrap_or(DEFAULT_SLIPPAGE).max(0.0);
    let strategy = state
        .registry
        .get(&strategy_key)
        .ok_or_else(|| format!("Strategy '{}' not found", strategy_key))?;

    // Load the holdout window once — reusing it across every solution.
    // `run_simulation` per solution would otherwise reload + recompute
    // indicators each time.
    // 최적화와 같이 지표 워밍업을 붙여 로드하고 holdout 구간만 평가한다.
    let (data, from) = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        load_window_with_warmup(&conn, &market, &timeframe, since.as_deref(), until.as_deref())?
    };
    if data.len() <= from {
        return Err("No market data available for the holdout range".into());
    }
    let w = Window { data: &data, from };

    const ROBUST_SAMPLES: u64 = 8;
    const ROBUST_SCALE: f64 = 0.05;
    // 숏을 쓰는 해면 이웃 평가에서도 숏을 켠 채 숏 기준까지 흔든다
    // 숏 규모는 그 해에 저장된 값(이전 실행의 해에는 없으므로 당시 평가값 0.5)
    let short = solutions.first().filter(|m| m.get("v15_short").is_some_and(|v| *v >= 0.5))
        .map(|m| m.get("v15_short_size").copied().unwrap_or(OptimizerConfig::default().short_size));
    let ranges = optimizable_ranges_for(strategy, short);

    let results = solutions
        .par_iter()
        .enumerate()
        .map(|(i, params_map)| {
            let mut tp = TradingParameters::default_for_market(&market);
            for (name, value) in params_map {
                set_parameter(&mut tp, name, *value);
            }
            let (r, _) = simulate_window(strategy, w, &with_slippage(&tp, slippage));
            // 솔루션 index 고정 시드 — 다시 눌러도 같은 이웃으로 재현된다.
            let mut rng = StdRng::seed_from_u64(i as u64);
            let neighbors: Vec<f64> = (0..ROBUST_SAMPLES)
                .map(|_| {
                    let p = perturb(&tp, &ranges, ROBUST_SCALE, &mut rng);
                    finite_or_zero(simulate_window(strategy, w, &with_slippage(&p, slippage)).0.total_return)
                })
                .collect();
            HoldoutMetrics {
                total_return: finite_or_zero(r.total_return),
                win_rate: finite_or_zero(r.win_rate),
                total_trades: r.total_trades as i64,
                max_drawdown: finite_or_zero(r.max_drawdown),
                robust_mean_return: neighbors.iter().sum::<f64>() / neighbors.len() as f64,
                robust_min_return: neighbors.iter().copied().fold(f64::INFINITY, f64::min),
            }
        })
        .collect();
    Ok(results)
}
