-- V15-ML: 외부 학습 모델(tools/ml_signal)이 쓰는 시간별 목표 비중(0 ~ 1)
CREATE TABLE IF NOT EXISTS ml_signals (
    market TEXT NOT NULL,
    timestamp TEXT NOT NULL,
    signal REAL NOT NULL,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (market, timestamp)
);
