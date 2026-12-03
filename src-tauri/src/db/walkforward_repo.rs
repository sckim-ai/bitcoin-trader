//! 워크포워드 실행·fold 결과 저장소. 백그라운드 워커가 자기 Connection으로 호출한다.

use crate::core::walkforward::{Fold, FoldOutcome};
use crate::models::analysis::{WalkforwardFoldRow, WalkforwardRunDetail, WalkforwardRunSummary};
use rusqlite::{params, Connection, Result};

pub fn insert_run(conn: &Connection, config_json: &str) -> Result<i64> {
    conn.execute(
        "INSERT INTO walkforward_runs (status, config_json) VALUES ('running', ?1)",
        params![config_json],
    )?;
    Ok(conn.last_insert_rowid())
}

/// 'running'이 아닌 상태(완료·취소·실패 등)로 바꿀 때 `finished_at`을 기록한다.
pub fn set_run_status(conn: &Connection, id: i64, status: &str) -> Result<()> {
    conn.execute(
        "UPDATE walkforward_runs
         SET status = ?2,
             finished_at = CASE WHEN ?2 = 'running' THEN NULL ELSE CURRENT_TIMESTAMP END
         WHERE id = ?1",
        params![id, status],
    )?;
    Ok(())
}

/// 반복 1회 분량(fold 전체)을 트랜잭션 1회로 저장. `folds[i]`와 `outcomes[i]`가 짝.
pub fn insert_repeat(
    conn: &Connection,
    run_id: i64,
    strategy_key: &str,
    repeat: usize,
    folds: &[Fold],
    outcomes: &[FoldOutcome],
) -> Result<()> {
    if folds.len() != outcomes.len() {
        return Err(rusqlite::Error::InvalidParameterName(format!(
            "folds({}) / outcomes({}) 길이 불일치",
            folds.len(),
            outcomes.len()
        )));
    }
    let tx = conn.unchecked_transaction()?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO walkforward_folds
             (run_id, strategy_key, repeat, fold_index, test_start, test_end, ret, bh, trades, wins, max_dd, params_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )?;
        for (i, (f, o)) in folds.iter().zip(outcomes).enumerate() {
            let params_json = serde_json::to_string(&o.params)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            stmt.execute(params![
                run_id,
                strategy_key,
                repeat as i64,
                i as i64,
                f.test_start.format("%Y-%m-%d").to_string(),
                f.test_end.format("%Y-%m-%d").to_string(),
                o.test.ret,
                o.bh,
                o.test.trades as i64,
                o.test.wins as i64,
                o.test.max_dd,
                params_json,
            ])?;
        }
    }
    tx.commit()
}

fn summary_from(conn: &Connection, id: i64, created_at: String, status: String, config_json: String) -> Result<WalkforwardRunSummary> {
    let mut stmt = conn.prepare("SELECT DISTINCT strategy_key FROM walkforward_folds WHERE run_id = ?1 ORDER BY strategy_key")?;
    let strategies = stmt.query_map([id], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>>>()?;
    Ok(WalkforwardRunSummary { id, created_at, status, config_json, strategies })
}

pub fn list_runs(conn: &Connection) -> Result<Vec<WalkforwardRunSummary>> {
    let mut stmt = conn.prepare(
        "SELECT id, COALESCE(created_at, ''), status, config_json FROM walkforward_runs ORDER BY id DESC",
    )?;
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<Vec<(i64, String, String, String)>>>()?;
    rows.into_iter().map(|(id, c, s, j)| summary_from(conn, id, c, s, j)).collect()
}

pub fn get_run(conn: &Connection, id: i64) -> Result<WalkforwardRunDetail> {
    let (created_at, status, config_json): (String, String, String) = conn.query_row(
        "SELECT COALESCE(created_at, ''), status, config_json FROM walkforward_runs WHERE id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let summary = summary_from(conn, id, created_at, status, config_json)?;
    let mut stmt = conn.prepare(
        "SELECT strategy_key, repeat, fold_index, test_start, test_end, ret, bh, trades, wins, max_dd, params_json
         FROM walkforward_folds WHERE run_id = ?1 ORDER BY strategy_key, repeat, fold_index",
    )?;
    let folds = stmt
        .query_map([id], |r| {
            let pj: String = r.get(10)?;
            let params = serde_json::from_str(&pj)
                .map_err(|e| rusqlite::Error::FromSqlConversionFailure(10, rusqlite::types::Type::Text, Box::new(e)))?;
            Ok(WalkforwardFoldRow {
                strategy_key: r.get(0)?,
                repeat: r.get(1)?,
                fold_index: r.get(2)?,
                test_start: r.get(3)?,
                test_end: r.get(4)?,
                ret: r.get(5)?,
                bh: r.get(6)?,
                trades: r.get(7)?,
                wins: r.get(8)?,
                max_dd: r.get(9)?,
                params,
            })
        })?
        .collect::<Result<Vec<_>>>()?;
    Ok(WalkforwardRunDetail { summary, folds })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::walkforward::TestResult;
    use chrono::NaiveDate;
    use std::collections::HashMap;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    /// 실제 마이그레이션 전체를 적용한 임시 파일 DB (FK ON).
    fn setup_db(name: &str) -> (Connection, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("wf_repo_{}_{}.db", name, std::process::id()));
        let _ = std::fs::remove_file(&path);
        let conn = crate::db::schema::initialize(&path).unwrap();
        (conn, path)
    }

    fn folds() -> Vec<Fold> {
        vec![
            Fold { is_start: d(2024, 1, 1), oos_start: d(2024, 4, 1), test_start: d(2024, 5, 1), test_end: d(2024, 6, 1) },
            Fold { is_start: d(2024, 2, 1), oos_start: d(2024, 5, 1), test_start: d(2024, 6, 1), test_end: d(2024, 7, 1) },
        ]
    }

    fn outcomes(base: f64) -> Vec<FoldOutcome> {
        (0..2)
            .map(|i| {
                let mut params = HashMap::new();
                params.insert("rsi_period".to_string(), 14.0 + i as f64);
                params.insert("buy_ratio".to_string(), base);
                FoldOutcome {
                    test: TestResult {
                        ret: base + i as f64,
                        trades: 3 + i,
                        wins: 2,
                        max_dd: 5.5,
                        start_hold: false,
                        end_hold: true,
                    },
                    bh: 1.25 * (i as f64 + 1.0),
                    is_return: 10.0,
                    is_p25: 1.0,
                    is_trades: 4.0,
                    params,
                }
            })
            .collect()
    }

    #[test]
    fn repo_roundtrip() {
        let (conn, path) = setup_db("roundtrip");
        let run_id = insert_run(&conn, r#"{"a":1}"#).unwrap();
        insert_repeat(&conn, run_id, "v9", 0, &folds(), &outcomes(2.0)).unwrap();
        insert_repeat(&conn, run_id, "v5", 1, &folds(), &outcomes(3.0)).unwrap();
        set_run_status(&conn, run_id, "completed").unwrap();

        let detail = get_run(&conn, run_id).unwrap();
        assert_eq!(detail.summary.id, run_id);
        assert_eq!(detail.summary.status, "completed");
        assert_eq!(detail.summary.config_json, r#"{"a":1}"#);
        assert_eq!(detail.summary.strategies, vec!["v5".to_string(), "v9".to_string()]);
        assert_eq!(detail.folds.len(), 4);
        let r = detail.folds.iter().find(|f| f.strategy_key == "v9" && f.fold_index == 1).unwrap();
        assert_eq!(r.repeat, 0);
        assert_eq!(r.test_start, "2024-06-01");
        assert_eq!(r.test_end, "2024-07-01");
        assert_eq!(r.ret, 3.0);
        assert_eq!(r.bh, 2.5);
        assert_eq!(r.trades, 4);
        assert_eq!(r.wins, 2);
        assert_eq!(r.max_dd, 5.5);
        assert_eq!(r.params["rsi_period"], 15.0);
        assert_eq!(r.params["buy_ratio"], 2.0);

        let finished: Option<String> = conn
            .query_row("SELECT finished_at FROM walkforward_runs WHERE id=?1", [run_id], |r| r.get(0))
            .unwrap();
        assert!(finished.is_some());
        let runs = list_runs(&conn).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].strategies.len(), 2);

        // 길이 불일치는 오류, 아무것도 저장하지 않는다
        assert!(insert_repeat(&conn, run_id, "v9", 2, &folds(), &outcomes(2.0)[..1]).is_err());
        assert_eq!(get_run(&conn, run_id).unwrap().folds.len(), 4);
        drop(conn);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn cascade_delete() {
        let (conn, path) = setup_db("cascade");
        let run_id = insert_run(&conn, "{}").unwrap();
        insert_repeat(&conn, run_id, "v9", 0, &folds(), &outcomes(2.0)).unwrap();
        conn.execute("DELETE FROM walkforward_runs WHERE id=?1", params![run_id]).unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM walkforward_folds WHERE run_id=?1", [run_id], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
        drop(conn);
        let _ = std::fs::remove_file(&path);
    }
}
