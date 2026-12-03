use crate::core::optimizer::Individual;
use crate::services::tick_broker::TickBrokerHandle;
use crate::strategies::StrategyRegistry;
use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// Handle for a running auto-trading session.
pub struct AutoTradingHandle {
    pub cancel_token: Arc<AtomicBool>,
    pub market: String,
    pub strategy_key: String,
}

/// Live state of a running NSGA-II optimization. Serves two purposes:
///   1. Cancel — UI can flip `cancel_token` to stop the loop at the next
///      generation boundary; the partial Pareto front is still returned.
///   2. Continue — after the loop exits (naturally or via cancel), the
///      final population is retained so a "Continue" click reseeds the
///      next run instead of re-randomising.
pub struct OptimizationHandle {
    pub cancel_token: Arc<AtomicBool>,
    pub run_id: Option<i64>,
    pub last_population: Arc<Mutex<Option<Vec<Individual>>>>,
    pub last_generation: Arc<Mutex<usize>>,
}

/// 실행 중인 워크포워드 검증 — `cancel_token`을 켜면 진행 중인 fold에서 멈추고, 끝난 반복까지만 남는다.
pub struct WalkforwardHandle {
    pub cancel_token: Arc<AtomicBool>,
    pub run_id: i64,
}

pub struct AppState {
    pub db: Mutex<Connection>,
    pub registry: StrategyRegistry,
    pub auto_trading: Mutex<Option<AutoTradingHandle>>,
    pub optimization: Mutex<Option<OptimizationHandle>>,
    pub walkforward: Mutex<Option<WalkforwardHandle>>,
    /// Phase 1: 실행 중인 페이퍼 세션 id 집합. 스케줄러가 DB에서 직접
    /// 로드하지만, UI의 즉시성을 위한 캐시.
    pub paper_session_ids: Mutex<HashMap<i64, ()>>,
    /// Phase 2: Upbit ticker stream broker. `None` only in test contexts
    /// (`AppState::empty()`); real runtime always has `Some`.
    pub tick_broker: Option<TickBrokerHandle>,
}

impl AppState {
    /// Create an empty AppState with an in-memory DB (for middleware type resolution).
    /// The actual state is provided by the Router.
    pub fn empty() -> Self {
        Self {
            db: Mutex::new(Connection::open_in_memory().expect("in-memory DB")),
            registry: StrategyRegistry::new(),
            auto_trading: Mutex::new(None),
            optimization: Mutex::new(None),
            walkforward: Mutex::new(None),
            paper_session_ids: Mutex::new(HashMap::new()),
            tick_broker: None,
        }
    }
}
