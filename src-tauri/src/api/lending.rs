//! Upbit 코인빌리기(Lending) API. 메인포켓 키 + 코인빌리기 권한이 필요하다(없으면 403 `out_of_scope`).
//!
//! 주문 API와 다른 점 두 가지:
//!   * `query_hash`는 본문 필드를 **보낸 순서대로** `k=v&k=v`로 이어 해시한다(주문은 키 이름순).
//!     배열은 공백 없는 JSON 그대로 넣는다. 2026-11-29 실계정에서 이름순은 401 `invalid_query_payload` 확인.
//!   * 신청·상환은 비동기다. 202와 `request_uuid`만 오고, 결과는 `lending_request_*`로 `done` / `failed`를
//!     확인해야 한다. **응답을 못 받았다고 다시 보내면 중복 대여·상환이 된다** — 먼저 식별자로 조회한다.
//!
//! 금액·비율은 모두 문자열로 오간다. 명세: Manual/strategy-v15-ml.md, plans/features/20261129_V15_Real_Short_Lending.md

use super::upbit::UpbitClient;
use serde::Deserialize;

const BASE: &str = "https://api.upbit.com";

#[derive(Debug, Clone, Deserialize)]
pub struct LendingFailure {
    pub name: String,
    #[serde(default)]
    pub message: String,
}

/// 신청·상환 요청의 접수 / 처리 상태.
#[derive(Debug, Clone, Deserialize)]
pub struct LendingRequest {
    pub request_uuid: String,
    #[serde(default)]
    pub identifier: Option<String>,
    /// `borrow` | `borrow_more` | `add_collateral` | `repay` | `repay_with_collateral`
    pub action: String,
    /// `processing` | `failed` | `done`
    pub state: String,
    #[serde(default)]
    pub failure: Option<LendingFailure>,
    #[serde(default)]
    pub lending_uuid: Option<String>,
    #[serde(default)]
    pub lending_state: Option<String>,
    /// 신청 테스트 응답에만 있다.
    #[serde(default)]
    pub estimated_ltv: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LendingAmount {
    pub currency: String,
    pub amount: String,
}

/// 대여 한 건. 목록(`ongoing`)에는 `current_ltv`·수수료가 없고 개별 조회에만 있다.
#[derive(Debug, Clone, Deserialize)]
pub struct Lending {
    pub uuid: String,
    /// `active` | `suspended` | `liquidating` | `repaid` | `liquidated`
    pub state: String,
    pub borrowed_currency: String,
    /// 남은 대여 수량 (종료 뒤에는 종료 직전 수량).
    pub borrowed_amount: String,
    #[serde(default)]
    pub current_ltv: Option<String>,
    #[serde(default)]
    pub liquidation_ltv: Option<String>,
    #[serde(default)]
    pub collaterals: Vec<LendingAmount>,
    #[serde(default)]
    pub estimated_fee: Option<LendingAmount>,
    #[serde(default)]
    pub final_fee: Option<LendingAmount>,
    #[serde(default)]
    pub closure_type: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub expire_at: String,
    #[serde(default)]
    pub closed_at: Option<String>,
}

impl Lending {
    pub fn borrowed(&self) -> f64 {
        self.borrowed_amount.parse().unwrap_or(0.0)
    }

    pub fn ltv(&self) -> Option<f64> {
        self.current_ltv.as_deref().and_then(|s| s.parse().ok())
    }
}

#[derive(Debug, Deserialize)]
struct OngoingPage {
    #[serde(default)]
    lendings: Vec<Lending>,
}

/// 요청 본문의 값. 문자열은 따옴표를 붙이고, 배열·객체는 공백 없는 JSON을 그대로 쓴다.
enum Field {
    Str(String),
    Json(String),
}

/// 필드 목록 하나에서 (해시할 문자열, JSON 본문)을 같이 만든다 — 순서가 어긋나지 않게.
fn hash_source_and_body(fields: &[(&str, Field)]) -> (String, String) {
    let query = fields
        .iter()
        .map(|(k, v)| match v {
            Field::Str(s) | Field::Json(s) => format!("{k}={s}"),
        })
        .collect::<Vec<_>>()
        .join("&");
    let body = fields
        .iter()
        .map(|(k, v)| match v {
            Field::Str(s) => format!("{}:{}", serde_json::Value::from(*k), serde_json::Value::from(s.as_str())),
            Field::Json(s) => format!("{}:{}", serde_json::Value::from(*k), s),
        })
        .collect::<Vec<_>>()
        .join(",");
    (query, format!("{{{body}}}"))
}

/// 빌릴 수량 문자열: 소수 8자리에서 **내림** (반올림하면 한도·잔고를 넘길 수 있다).
pub fn coin_amount(volume: f64) -> String {
    format!("{:.8}", (volume * 1e8).floor() / 1e8)
}

/// KRW 담보 하나짜리 `collaterals` 값.
fn krw_collateral(krw: f64) -> Field {
    Field::Json(format!(r#"[{{"currency":"KRW","amount":"{}"}}]"#, krw.floor() as u64))
}

/// 요청 식별자. 같은 세션·봉·동작이면 항상 같은 값이라, 재시작·재시도에도 요청이 한 번만 나간다.
/// Upbit 규칙: `^[A-Za-z0-9_.-]{1,64}$`, 한 번 쓴 값은 요청이 실패했어도 다시 못 쓴다.
pub fn lending_identifier(session_id: i64, candle_ts: &chrono::DateTime<chrono::Utc>, action: &str) -> String {
    format!("s{session_id}-{}-{action}", candle_ts.format("%Y%m%dT%H%M"))
}

impl UpbitClient {
    async fn lending_get_text(&self, path: &str, query: &str) -> Result<(reqwest::StatusCode, String), String> {
        let hash = Self::hash_query(query);
        let token = self
            .generate_token(if query.is_empty() { None } else { Some(&hash) })
            .map_err(|e| format!("token: {e}"))?;
        let url = if query.is_empty() { format!("{BASE}{path}") } else { format!("{BASE}{path}?{query}") };
        let resp = self
            .client
            .get(&url)
            .header("Authorization", format!("Bearer {token}"))
            .send()
            .await
            .map_err(|e| format!("send: {e}"))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| format!("body read: {e}"))?;
        Ok((status, text))
    }

    async fn lending_get_as<T: serde::de::DeserializeOwned>(&self, path: &str, query: &str) -> Result<T, String> {
        let (status, text) = self.lending_get_text(path, query).await?;
        if !status.is_success() {
            return Err(format!("Upbit {status} — {text}"));
        }
        serde_json::from_str(&text).map_err(|e| format!("parse {path}: {e} — body: {text}"))
    }

    /// POST 한 번. **재시도하지 않는다** — 실패(전송 오류 포함) 뒤의 처리는 호출자가 식별자 조회로 정한다.
    async fn lending_post(&self, path: &str, fields: &[(&str, Field)]) -> Result<LendingRequest, String> {
        let (query, body) = hash_source_and_body(fields);
        let token = self
            .generate_token(Some(&Self::hash_query(&query)))
            .map_err(|e| format!("token: {e}"))?;
        let resp = self
            .client
            .post(format!("{BASE}{path}"))
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .body(body)
            .send()
            .await
            .map_err(|e| format!("send: {e}"))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| format!("body read: {e}"))?;
        if !status.is_success() {
            return Err(format!("Upbit {status} — {text}"));
        }
        serde_json::from_str(&text).map_err(|e| format!("parse {path}: {e} — body: {text}"))
    }

    // ─── 조회 (계정 상태를 바꾸지 않음) ───

    /// 빌리기 가능 정보: 자산별 수수료·LTV 한도, 담보 인정비율, 계정 한도.
    pub async fn lending_chance(&self) -> Result<serde_json::Value, String> {
        self.lending_get_as("/v1/lendings/chance", "").await
    }

    /// 진행 중(`active` / `suspended` / `liquidating`) 대여 목록. 동시 대여 한도가 1건이라 한 쪽만 읽는다.
    pub async fn lending_ongoing(&self) -> Result<Vec<Lending>, String> {
        Ok(self.lending_get_as::<OngoingPage>("/v1/lendings/ongoing", "").await?.lendings)
    }

    /// 대여 한 건의 상세(현재 LTV, 예상·최종 수수료 포함). 종료된 대여도 조회된다.
    pub async fn lending_get(&self, uuid: &str) -> Result<Lending, String> {
        self.lending_get_as("/v1/lending", &format!("uuid={uuid}")).await
    }

    /// 식별자로 요청 조회. 그런 요청이 없으면(아직 보낸 적 없음) `Ok(None)`.
    pub async fn lending_request_by_identifier(&self, identifier: &str) -> Result<Option<LendingRequest>, String> {
        let (status, text) = self.lending_get_text("/v1/lendings/request", &format!("identifier={identifier}")).await?;
        if status == reqwest::StatusCode::NOT_FOUND && text.contains("request_not_found") {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(format!("Upbit {status} — {text}"));
        }
        serde_json::from_str(&text).map(Some).map_err(|e| format!("parse lending request: {e} — body: {text}"))
    }

    /// 요청이 `done` / `failed`가 될 때까지(또는 `timeout_secs` 동안) 1초마다 조회한다.
    /// 시간 안에 안 끝나면 마지막으로 본 상태(`processing`)를 돌려준다.
    pub async fn lending_wait(&self, identifier: &str, timeout_secs: u64) -> Result<LendingRequest, String> {
        let mut last = None;
        for _ in 0..=timeout_secs {
            if let Some(r) = self.lending_request_by_identifier(identifier).await? {
                if r.state != "processing" {
                    return Ok(r);
                }
                last = Some(r);
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
        last.ok_or_else(|| format!("lending request {identifier}: {timeout_secs}초 안에 조회되지 않음"))
    }

    /// 대여 한 건의 거래 내역(세부 항목 포함) — 수수료·담보 반환 확인용.
    pub async fn lending_transactions(&self, lending_uuid: &str) -> Result<serde_json::Value, String> {
        self.lending_get_as("/v1/lendings/transactions", &format!("lending_uuid={lending_uuid}&include_entries=true")).await
    }

    // ─── 신청 테스트 (검증만, 대여를 만들지 않음) ───

    pub async fn lending_test(&self, currency: &str, amount: f64, collateral_krw: f64) -> Result<LendingRequest, String> {
        self.lending_post("/v1/lendings/test", &[
            ("borrow_currency", Field::Str(currency.into())),
            ("borrow_amount", Field::Str(coin_amount(amount))),
            ("collaterals", krw_collateral(collateral_krw)),
        ]).await
    }

    // ─── 실제 대여·상환 (계정 상태가 바뀐다) ───

    /// 빌리기 신청. KRW를 담보로 `amount`만큼 빌린다. 확정 수량은 `lending_get().borrowed_amount`로 확인한다.
    pub async fn lending_borrow(&self, currency: &str, amount: f64, collateral_krw: f64, identifier: &str) -> Result<LendingRequest, String> {
        self.lending_post("/v1/lendings", &[
            ("borrow_currency", Field::Str(currency.into())),
            ("borrow_amount", Field::Str(coin_amount(amount))),
            ("collaterals", krw_collateral(collateral_krw)),
            ("identifier", Field::Str(identifier.into())),
        ]).await
    }

    /// 전액 상환. 빌린 자산을 계정이 그만큼 보유해야 한다. 수수료는 담보에서 정산되고 남은 담보가 돌아온다.
    pub async fn lending_repay_full(&self, lending_uuid: &str, identifier: &str) -> Result<LendingRequest, String> {
        self.lending_post("/v1/lendings/repay", &[
            ("uuid", Field::Str(lending_uuid.into())),
            ("repayment_mode", Field::Str("full".into())),
            ("identifier", Field::Str(identifier.into())),
        ]).await
    }

    /// 담보로 상환(비상용). 빌린 자산을 되살 KRW가 모자랄 때 쓴다. 남은 대여 수량의 1%가 수수료로 붙는다.
    pub async fn lending_repay_with_collateral(&self, lending_uuid: &str, identifier: &str) -> Result<LendingRequest, String> {
        self.lending_post("/v1/lendings/repay_with_collateral", &[
            ("uuid", Field::Str(lending_uuid.into())),
            ("identifier", Field::Str(identifier.into())),
        ]).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_source_keeps_body_order_and_compact_json() {
        // 2026-11-29 실계정 신청 테스트에서 202를 받은 형식 그대로
        let (query, body) = hash_source_and_body(&[
            ("borrow_currency", Field::Str("ETH".into())),
            ("borrow_amount", Field::Str(coin_amount(0.01))),
            ("collaterals", krw_collateral(30000.0)),
        ]);
        assert_eq!(query, r#"borrow_currency=ETH&borrow_amount=0.01000000&collaterals=[{"currency":"KRW","amount":"30000"}]"#);
        assert_eq!(body, r#"{"borrow_currency":"ETH","borrow_amount":"0.01000000","collaterals":[{"currency":"KRW","amount":"30000"}]}"#);
        // 본문은 올바른 JSON이고 필드 순서가 해시 문자열과 같다
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["collaterals"][0]["amount"], "30000");
    }

    #[test]
    fn coin_amount_rounds_down_to_8_places() {
        assert_eq!(coin_amount(0.013399999999), "0.01339999");
        assert_eq!(coin_amount(0.5), "0.50000000");
        // 반올림이면 0.12345679가 된다
        assert_eq!(coin_amount(0.123456789), "0.12345678");
    }

    #[test]
    fn identifier_is_stable_and_within_upbit_rules() {
        let ts = "2026-11-29T07:00:00Z".parse().unwrap();
        let id = lending_identifier(53, &ts, "borrow");
        assert_eq!(id, "s53-20261129T0700-borrow");
        assert_eq!(id, lending_identifier(53, &ts, "borrow"));
        assert!(id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)));
        assert_ne!(id, lending_identifier(53, &ts, "repay"));
    }

    #[test]
    fn parses_real_responses() {
        // 신청 테스트 응답 (실계정, 2026-11-29)
        let r: LendingRequest = serde_json::from_str(
            r#"{"action":"borrow","completed_at":null,"created_at":"2026-11-29T07:44:25+09:00","estimated_ltv":"0.74605337710556000000",
                "failure":null,"identifier":null,"lending_state":null,"lending_uuid":null,
                "request_uuid":"6716eea0-a47f-480f-b54a-20667de41e65","state":"processing","transaction_uuid":null}"#,
        ).unwrap();
        assert_eq!((r.action.as_str(), r.state.as_str()), ("borrow", "processing"));
        assert!(r.failure.is_none() && r.lending_uuid.is_none());
        assert_eq!(r.estimated_ltv.as_deref(), Some("0.74605337710556000000"));
        // 진행 중 대여 없음 (실계정)
        let page: OngoingPage = serde_json::from_str(r#"{"lendings":[],"next_cursor":null}"#).unwrap();
        assert!(page.lendings.is_empty());
        // 실패한 요청 (문서 형식)
        let f: LendingRequest = serde_json::from_str(
            r#"{"request_uuid":"u","identifier":"s1-x-borrow","action":"borrow","state":"failed",
                "failure":{"name":"invalid_lending_ratio","message":"m"},"lending_uuid":null,"lending_state":null}"#,
        ).unwrap();
        assert_eq!(f.failure.unwrap().name, "invalid_lending_ratio");
        // 대여 상세 (문서 필드, 일부만 있어도 읽힌다)
        let l: Lending = serde_json::from_str(
            r#"{"uuid":"l","state":"active","borrowed_currency":"ETH","borrowed_amount":"0.01339999","current_ltv":"0.6012",
                "collaterals":[{"currency":"KRW","amount":"50000","factor":"1.0"}],"expire_at":"2026-12-29T08:00:00+09:00"}"#,
        ).unwrap();
        assert_eq!((l.borrowed(), l.ltv()), (0.01339999, Some(0.6012)));
    }
}
