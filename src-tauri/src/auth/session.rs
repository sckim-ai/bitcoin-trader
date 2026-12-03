use chrono::{Duration, NaiveDateTime, Utc};
use rusqlite::Connection;
use uuid::Uuid;

/// Create a new session for a user, returning the session token. Expires in 24 hours.
pub fn create_session(conn: &Connection, user_id: i64) -> Result<String, String> {
    let token = Uuid::new_v4().to_string();
    let expires_at = (Utc::now() + Duration::hours(24))
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();

    conn.execute(
        "INSERT INTO sessions (id, user_id, expires_at) VALUES (?1, ?2, ?3)",
        rusqlite::params![token, user_id, expires_at],
    )
    .map_err(|e| format!("Failed to create session: {e}"))?;

    Ok(token)
}

/// Validate a session token. Returns Some(user_id) if valid and not expired.
///
/// Sliding renewal: expiry is measured from *last activity*, not from login.
/// On each successful validation with less than 12h of lifetime remaining, the
/// expiry is pushed back to now+24h. So an actively-used session never dies
/// mid-operation — a session only expires after ~24h of genuine idle. The
/// 12h threshold means at most one UPDATE per 12h, not one per request.
pub fn validate_session(conn: &Connection, token: &str) -> Result<Option<i64>, String> {
    let now = Utc::now();
    let now_str = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let result = conn.query_row(
        "SELECT user_id, expires_at FROM sessions WHERE id = ?1 AND expires_at > ?2",
        rusqlite::params![token, now_str],
        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
    );

    match result {
        Ok((user_id, expires_at)) => {
            if let Ok(exp) = NaiveDateTime::parse_from_str(&expires_at, "%Y-%m-%d %H:%M:%S") {
                if exp.and_utc() - now < Duration::hours(12) {
                    let new_exp = (now + Duration::hours(24))
                        .format("%Y-%m-%d %H:%M:%S")
                        .to_string();
                    let _ = conn.execute(
                        "UPDATE sessions SET expires_at = ?1 WHERE id = ?2",
                        rusqlite::params![new_exp, token],
                    );
                }
            }
            Ok(Some(user_id))
        }
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Session validation error: {e}")),
    }
}

/// Delete a session (logout).
pub fn delete_session(conn: &Connection, token: &str) -> Result<(), String> {
    conn.execute("DELETE FROM sessions WHERE id = ?1", [token])
        .map_err(|e| format!("Failed to delete session: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        let schema_v1 = include_str!("../../migrations/001_initial.sql");
        conn.execute_batch(schema_v1).unwrap();
        let schema_v2 = include_str!("../../migrations/002_users.sql");
        conn.execute_batch(schema_v2).unwrap();
        // Insert a test user
        conn.execute(
            "INSERT INTO users (username, password_hash, role) VALUES ('testuser', 'hash', 'trader')",
            [],
        )
        .unwrap();
        conn
    }

    #[test]
    fn test_create_and_validate_session() {
        let conn = setup_db();
        let token = create_session(&conn, 1).unwrap();
        assert!(!token.is_empty());

        let user_id = validate_session(&conn, &token).unwrap();
        assert_eq!(user_id, Some(1));
    }

    #[test]
    fn test_invalid_token() {
        let conn = setup_db();
        let user_id = validate_session(&conn, "nonexistent-token").unwrap();
        assert_eq!(user_id, None);
    }

    #[test]
    fn test_sliding_renewal_extends_near_expiry() {
        let conn = setup_db();
        // Session expiring in 1h — below the 12h threshold, so validation renews it.
        let soon = (Utc::now() + Duration::hours(1))
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        conn.execute(
            "INSERT INTO sessions (id, user_id, expires_at) VALUES ('tok', 1, ?1)",
            rusqlite::params![soon],
        )
        .unwrap();

        assert_eq!(validate_session(&conn, "tok").unwrap(), Some(1));

        let exp: String = conn
            .query_row("SELECT expires_at FROM sessions WHERE id = 'tok'", [], |r| {
                r.get(0)
            })
            .unwrap();
        let exp = NaiveDateTime::parse_from_str(&exp, "%Y-%m-%d %H:%M:%S")
            .unwrap()
            .and_utc();
        assert!(exp - Utc::now() > Duration::hours(12));
    }

    #[test]
    fn test_fresh_session_not_renewed() {
        let conn = setup_db();
        let token = create_session(&conn, 1).unwrap(); // 24h out — above threshold
        let before: String = conn
            .query_row(
                "SELECT expires_at FROM sessions WHERE id = ?1",
                [&token],
                |r| r.get(0),
            )
            .unwrap();
        validate_session(&conn, &token).unwrap();
        let after: String = conn
            .query_row(
                "SELECT expires_at FROM sessions WHERE id = ?1",
                [&token],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(before, after, "fresh session should not be rewritten");
    }

    #[test]
    fn test_delete_session() {
        let conn = setup_db();
        let token = create_session(&conn, 1).unwrap();
        assert!(validate_session(&conn, &token).unwrap().is_some());

        delete_session(&conn, &token).unwrap();
        assert!(validate_session(&conn, &token).unwrap().is_none());
    }
}
