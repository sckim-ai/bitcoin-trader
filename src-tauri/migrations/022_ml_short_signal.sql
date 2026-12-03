-- V15-ML 숏(코인빌리기 공매도) 목표 비중. tools/ml_signal/ml_signal.py가 채운다(같은 ALTER를 스스로도 실행).
ALTER TABLE ml_signals ADD COLUMN short_signal REAL NOT NULL DEFAULT 0;
