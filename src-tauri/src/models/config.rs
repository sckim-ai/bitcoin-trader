use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParameterRange {
    pub name: String,
    pub min: f64,
    pub max: f64,
    /// UI hint only — HTML <input step> 화살표 증감 단위로 SimulationPage에서 사용.
    /// NSGA-II 옵티마이저는 [min, max] 연속 공간에서 샘플링하므로 step 값을 무시한다.
    pub step: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizerConfig {
    pub population_size: usize,
    pub generations: usize,
    pub crossover_rate: f64,
    pub mutation_rate: f64,
    pub objectives: Vec<String>,
    pub min_win_rate: f64,
    pub min_trades: usize,
    pub min_return: f64,
    /// 조기 종료: front의 목적함수별 최고값이 이 세대 수 동안 안 오르면 중단 (0 = 끔).
    pub patience: usize,
    /// 체결 슬리피지(편도, 비율 — 0.0005 = 0.05%). 최적화 평가에서 수수료에 더한다.
    /// 없으면 수수료만 반영돼 잦은 매매 전략이 비용을 과소평가한 채 고빈도로 쏠린다(2026-10-28 발견).
    #[serde(default)]
    pub slippage: f64,
    /// 숏(코인빌리기 공매도)을 탐색에 포함할지. 켜면 숏을 지원하는 전략(V15-ML)의 숏 스위치를 1로
    /// 고정하고 숏 진입·청산 기준을 함께 탐색한다. 끄면 스위치를 0으로 고정하고 숏 기준은 탐색하지 않는다.
    #[serde(default)]
    pub allow_short: bool,
    /// 숏을 포함할 때 평가에 쓰는 숏 규모(자금 대비). 탐색하지 않고 이 값으로 고정하며, 해의 파라미터에
    /// `v15_short_size`로 저장된다.
    #[serde(default = "d_short_size")]
    pub short_size: f64,
}

fn d_short_size() -> f64 {
    0.5
}

impl OptimizerConfig {
    /// 숏을 포함하면 그 규모, 아니면 `None` (`optimizable_ranges_for`의 인자).
    pub fn short(&self) -> Option<f64> {
        self.allow_short.then_some(self.short_size)
    }
}

impl Default for OptimizerConfig {
    fn default() -> Self {
        Self {
            population_size: 50,
            generations: 100,
            crossover_rate: 0.9,
            mutation_rate: 0.1,
            objectives: Vec::new(),
            min_win_rate: 0.0,
            min_trades: 0,
            min_return: 0.0,
            patience: 0,
            slippage: 0.0,
            allow_short: false,
            short_size: d_short_size(),
        }
    }
}
