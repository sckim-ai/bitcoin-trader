use serde::{Deserialize, Serialize};

/// 기간 분석 한 행 — 수익·낙폭은 % (낙폭은 양수 크기).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeriodRow {
    pub start: String,
    pub end: String,
    pub ret: f64,
    pub bh: f64,
    pub trades: usize,
    pub wins: usize,
    pub max_dd: f64,
}

/// 일 단위 자산 곡선 점 — 성장 배수(시작 1.0).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EquityPoint {
    pub ts: String,
    pub strategy: f64,
    pub bh: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeriodSummary {
    pub cum: f64,
    pub bh_cum: f64,
    pub max_dd: f64,
    pub bh_max_dd: f64,
    pub worst: f64,
    pub best: f64,
    pub beat: usize,
    pub up_capture: Option<f64>,
    pub down_defense: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeriodReport {
    pub rows: Vec<PeriodRow>,
    pub equity: Vec<EquityPoint>,
    pub summary: PeriodSummary,
}

/// 워크포워드 실행 요약. `strategies`는 fold에 등장하는 전략 키(알파벳순).
/// `config_json`은 실행 생성 시 저장한 원문 JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalkforwardRunSummary {
    pub id: i64,
    pub created_at: String,
    pub status: String,
    pub config_json: String,
    pub strategies: Vec<String>,
}

/// 워크포워드 fold 한 행 — 수익·낙폭은 워크포워드가 산출한 단위 그대로(비율, 0.05 = 5%).
/// `repeat`·`fold_index`는 0부터 (`wf:progress` 이벤트의 `repeat`·`fold`와 같다).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalkforwardFoldRow {
    pub strategy_key: String,
    pub repeat: i64,
    pub fold_index: i64,
    pub test_start: String,
    pub test_end: String,
    pub ret: f64,
    pub bh: f64,
    pub trades: i64,
    pub wins: i64,
    pub max_dd: f64,
    pub params: std::collections::HashMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalkforwardRunDetail {
    pub summary: WalkforwardRunSummary,
    pub folds: Vec<WalkforwardFoldRow>,
}
