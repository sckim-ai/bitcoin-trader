use jsonwebtoken::{encode, EncodingKey, Header};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};
use uuid::Uuid;

/// Single fill record returned in `OrderResponse.trades`. Upbit fills a
/// limit order across multiple `trades` when the limit price crosses several
/// orderbook levels — each level becomes one TradeFill with its own price.
/// Used to compute the volume-weighted average fill price.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeFill {
    /// String per Upbit convention ("0.00150000"). Parse with `f64::from_str`.
    #[serde(default)]
    pub price: Option<String>,
    #[serde(default)]
    pub volume: Option<String>,
    #[serde(default)]
    pub funds: Option<String>,
}

/// Subset of Upbit /v1/orders response fields we actually use.
/// All numeric fields ship as strings — Upbit returns "0.00150000" style
/// formatted decimals, not numbers. Optional everywhere because market
/// buys omit `volume` and market sells omit `price`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderResponse {
    pub uuid: String,
    pub side: String,         // "bid" | "ask"
    pub ord_type: String,     // "limit" | "price" | "market"
    pub state: String,        // "wait" | "done" | "cancel"
    pub market: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub volume: Option<String>,
    #[serde(default)]
    pub remaining_volume: Option<String>,
    /// LIMIT price the order was placed at — NOT the average fill price.
    /// Use `avg_fill_price()` for what actually happened.
    #[serde(default)]
    pub price: Option<String>,
    #[serde(default)]
    pub executed_volume: Option<String>,
    #[serde(default)]
    pub paid_fee: Option<String>,
    #[serde(default)]
    pub trades_count: Option<i32>,
    /// Per-fill records. Empty until Upbit returns the final state — typically
    /// the response to `/v1/orders` (place) has trades=[] even for done orders
    /// in some edge cases. Re-fetch via `/v1/order?uuid=` (get_order) to get
    /// the populated trades array.
    #[serde(default)]
    pub trades: Vec<TradeFill>,
}

impl OrderResponse {
    /// Helper: parse `executed_volume` as f64 (defaults to 0.0).
    pub fn executed_volume_f64(&self) -> f64 {
        self.executed_volume
            .as_deref()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0.0)
    }

    /// `state == "done"` — Upbit's "fully executed" indicator.
    pub fn is_done(&self) -> bool {
        self.state == "done"
    }

    /// Volume-weighted average fill price.
    ///
    /// Resolution order:
    ///   1. `trades` array — sum of (price × volume) / sum of volume.
    ///      Most accurate when Upbit returns the populated array.
    ///   2. `paid_fee / fee_rate / executed_volume` fallback — relies on the
    ///      known fee_rate (0.0005). Off if the user has a non-default
    ///      maker/taker rate, but better than the limit price.
    ///   3. None — caller should fall back to the limit price.
    ///
    /// `fee_rate` is the per-trade rate (e.g. 0.0005 for Upbit's standard
    /// 0.05% schedule). Callers in this codebase use the same constant.
    pub fn avg_fill_price(&self, fee_rate: f64) -> Option<f64> {
        // 1. trades 가중평균.
        if !self.trades.is_empty() {
            let (sum_pv, sum_v) = self.trades.iter().fold((0.0_f64, 0.0_f64), |acc, t| {
                let p: f64 = t.price.as_deref().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let v: f64 = t.volume.as_deref().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                (acc.0 + p * v, acc.1 + v)
            });
            if sum_v > 0.0 {
                return Some(sum_pv / sum_v);
            }
        }

        // 2. paid_fee 역산. fee = price × volume × fee_rate
        //    → price = fee / (fee_rate × volume).
        if fee_rate > 0.0 {
            let fee: f64 = self.paid_fee.as_deref().and_then(|s| s.parse().ok()).unwrap_or(0.0);
            let vol = self.executed_volume_f64();
            if fee > 0.0 && vol > 0.0 {
                return Some(fee / (fee_rate * vol));
            }
        }

        // 3. Give up.
        None
    }
}

/// One level of the orderbook. `ask_*` = sell side, `bid_*` = buy side.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderbookUnit {
    pub ask_price: f64,
    pub bid_price: f64,
    #[serde(default)]
    pub ask_size: f64,
    #[serde(default)]
    pub bid_size: f64,
}

/// Upbit /v1/orderbook response: array of one market with N orderbook units.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Orderbook {
    pub market: String,
    pub orderbook_units: Vec<OrderbookUnit>,
}

impl Orderbook {
    /// (best_bid, best_ask). Errors if the book has no units.
    pub fn top_of_book(&self) -> Option<(f64, f64)> {
        self.orderbook_units
            .first()
            .map(|u| (u.bid_price, u.ask_price))
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct JwtPayload {
    access_key: String,
    nonce: String,
    timestamp: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    query_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    query_hash_alg: Option<String>,
}

// ── Outbound proxy (static egress IP for Upbit's IP allowlist) ───────────────
//
// Upbit matches an API key against the egress IP *it* observes. On a dynamic
// connection (mobile / CGNAT) that address keeps changing, so every
// authenticated call eventually fails with 401 `no_authorization_ip` and
// trading stops silently. Routing outbound requests through a VPS that owns a
// static IP fixes the observed address once and for all: register the VPS IP
// with Upbit and the local machine's address stops mattering.
//
// Resolution order mirrors the API keys (see `commands::upbit_keys`):
// keyring entry first, then the UPBIT_PROXY env var.

const PROXY_SERVICE: &str = "bitcoin-trader";
const PROXY_USER: &str = "upbit_proxy_url";

/// Proxy URL plus where it came from ("keyring" / "env" / "none") for the
/// settings UI. Mirrors `load_upbit_keys_full` in the key module.
pub fn load_proxy_url_full() -> (Option<String>, &'static str) {
    let from_keyring = keyring::Entry::new(PROXY_SERVICE, PROXY_USER)
        .ok()
        .and_then(|e| e.get_password().ok())
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    if let Some(url) = from_keyring {
        return (Some(url), "keyring");
    }

    let from_env = std::env::var("UPBIT_PROXY")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    match from_env {
        Some(url) => (Some(url), "env"),
        None => (None, "none"),
    }
}

pub fn load_proxy_url() -> Option<String> {
    load_proxy_url_full().0
}

/// Persist (or, for a blank value, clear) the proxy URL in the OS secret
/// store. The URL embeds the proxy password, which is why it lives in the
/// keyring next to the API keys rather than in the database.
pub fn store_proxy_url(url: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(PROXY_SERVICE, PROXY_USER)
        .map_err(|e| format!("keyring open proxy: {e}"))?;
    let url = url.trim();
    if url.is_empty() {
        return match entry.delete_credential() {
            Ok(()) => Ok(()),
            // Clearing something that was never set is the desired end state.
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("keyring delete proxy: {e}")),
        };
    }
    entry
        .set_password(url)
        .map_err(|e| format!("keyring write proxy: {e}"))
}

/// `scheme://user:pass@host:port` → `scheme://user:***@host:port`, so the URL
/// can be shown in the UI and written to logs without leaking the password.
pub fn mask_proxy_url(url: &str) -> String {
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) => (s, r),
        None => ("", url),
    };
    // Split on the LAST '@': the host is what follows it, so a password that
    // itself contains '@' is still masked in full.
    let masked = match rest.rsplit_once('@') {
        Some((credentials, host)) => {
            let user = credentials.split_once(':').map_or(credentials, |(u, _)| u);
            format!("{user}:***@{host}")
        }
        None => rest.to_string(),
    };
    if scheme.is_empty() {
        masked
    } else {
        format!("{scheme}://{masked}")
    }
}

/// A reqwest builder with the configured egress proxy already applied.
/// Callers add their own timeouts before `.build()`.
///
/// A proxy that fails to parse falls back to a DIRECT connection rather than
/// killing the client — but loudly, because a silent fallback is exactly the
/// failure this feature exists to prevent. `save_proxy_url` validates before
/// storing, so reaching this log means the value was tampered with.
pub fn http_client_builder() -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder();
    let Some(url) = load_proxy_url() else {
        return builder;
    };
    match reqwest::Proxy::all(&url) {
        Ok(proxy) => builder.proxy(proxy),
        Err(e) => {
            crate::core::file_logger::write_with_stamp(&format!(
                "[ERROR] Upbit 프록시 설정을 사용할 수 없어 직결로 연결합니다 ({}: {e}). \
                 Upbit가 no_authorization_ip(401)로 거부할 수 있습니다.",
                mask_proxy_url(&url)
            ));
            builder
        }
    }
}

/// Per-request ceiling for Upbit calls. reqwest's default is no timeout at
/// all, so a proxy that stalls (e.g. a 500MB VPS thrashing on swap) would
/// hang a real cycle forever with nothing in the log. Every Upbit endpoint
/// answers in well under a second, so 15s only ever trips on a dead path —
/// and turns it into an error the cycle logs and recovers from next tick.
const UPBIT_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Default HTTP client for Upbit traffic, proxy applied when configured.
pub fn build_http_client() -> reqwest::Client {
    http_client_builder()
        .timeout(UPBIT_REQUEST_TIMEOUT)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

/// reqwest's Display stops at "error sending request for url (...)"; the real
/// cause (timeout / connection reset / DNS / proxy refusal) lives in the
/// source() chain, so append it — otherwise every network fault looks alike.
fn send_err(e: reqwest::Error) -> String {
    let mut msg = e.to_string();
    let mut src = std::error::Error::source(&e);
    while let Some(cause) = src {
        msg.push_str(" ← ");
        msg.push_str(&cause.to_string());
        src = cause.source();
    }
    msg
}

pub struct UpbitClient {
    access_key: String,
    secret_key: String,
    pub(crate) client: reqwest::Client,
}

impl UpbitClient {
    pub fn new(access_key: String, secret_key: String) -> Self {
        Self {
            access_key,
            secret_key,
            client: build_http_client(),
        }
    }

    /// Generate JWT token for Upbit API auth.
    /// If query_hash is provided, it's included in the payload for order endpoints.
    pub fn generate_token(
        &self,
        query_hash: Option<&str>,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as u64;

        let payload = JwtPayload {
            access_key: self.access_key.clone(),
            nonce: Uuid::new_v4().to_string(),
            timestamp: now,
            query_hash: query_hash.map(|h| h.to_string()),
            query_hash_alg: query_hash.map(|_| "SHA512".to_string()),
        };

        let token = encode(
            &Header::default(),
            &payload,
            &EncodingKey::from_secret(self.secret_key.as_bytes()),
        )?;

        Ok(token)
    }

    /// SHA512 hash of a query string for authenticated order requests.
    pub(crate) fn hash_query(query: &str) -> String {
        let mut hasher = Sha512::new();
        hasher.update(query.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    /// Build a query string from (key, value) pairs, **sorted by key**.
    /// Upbit's JWT query_hash requires alphabetic order — body is a JSON
    /// object (unordered) but the hash they verify against is computed from
    /// a deterministic, sorted form. Mismatch → 401 invalid_query_payload.
    fn build_sorted_query(mut pairs: Vec<(&'static str, String)>) -> String {
        pairs.sort_by_key(|(k, _)| *k);
        pairs
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect::<Vec<_>>()
            .join("&")
    }

    /// GET `url` (optionally Bearer-authenticated) and deserialize the JSON
    /// body into `T`, surfacing the HTTP status + body text on failure.
    ///
    /// The naive `send().await?.json().await?` path collapses every failure
    /// — rate-limit (429), block (418), auth (401), maintenance (5xx) — into
    /// the opaque reqwest "error decoding response body", because Upbit returns
    /// a JSON *object* `{"error":{...}}` where an array was expected. Reading
    /// the body as text first lets the real cause reach the live log.
    ///
    /// Transport failures (connection reset, timeout, line drop) are retried:
    /// a GET is safe to repeat, and on a flaky line one dropped request would
    /// otherwise skip a whole hourly cycle. HTTP error statuses are not retried.
    /// `authed` mints a fresh token per attempt — Upbit rejects a reused nonce.
    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        authed: bool,
    ) -> Result<T, Box<dyn std::error::Error>> {
        const RETRY_DELAYS_SECS: [u64; 2] = [2, 5];
        let mut attempt = 0;
        let resp = loop {
            let mut req = self.client.get(url);
            if authed {
                let token = self.generate_token(None)?;
                req = req.header("Authorization", format!("Bearer {}", token));
            }
            let err = match req.send().await {
                Ok(r) => break r,
                Err(e) => send_err(e),
            };
            let Some(&delay) = RETRY_DELAYS_SECS.get(attempt) else {
                return Err(err.into());
            };
            attempt += 1;
            crate::live_log!(
                "[upbit] GET {url} 실패 — {delay}s 후 재시도 ({attempt}/{}): {err}",
                RETRY_DELAYS_SECS.len()
            );
            tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
        };
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(format!("Upbit {} — {}", status, text).into());
        }
        serde_json::from_str::<T>(&text).map_err(|e| -> Box<dyn std::error::Error> {
            format!("decode {}: {} — body: {}", url, e, text).into()
        })
    }

    // ─── Market data (no auth) ───

    pub async fn get_current_price(
        &self,
        market: &str,
    ) -> Result<f64, Box<dyn std::error::Error>> {
        let url = format!(
            "https://api.upbit.com/v1/ticker?markets={}",
            market
        );
        let resp: Vec<serde_json::Value> = self.get_json(&url, false).await?;
        let price = resp
            .first()
            .and_then(|v| v.get("trade_price"))
            .and_then(|v| v.as_f64())
            .ok_or("Failed to parse price")?;
        Ok(price)
    }

    /// Fetch top-N orderbook for a market. Used by the maker-queue limit
    /// pricing policy: BUY pegs at best_bid, SELL at best_ask so the order
    /// never crosses the spread (zero slippage, may wait or expire).
    ///
    /// Returns the parsed `Orderbook` (one market). Errors on HTTP failure
    /// or empty response.
    pub async fn get_orderbook(
        &self,
        market: &str,
    ) -> Result<Orderbook, Box<dyn std::error::Error>> {
        let url = format!(
            "https://api.upbit.com/v1/orderbook?markets={}",
            market
        );
        let resp: Vec<Orderbook> = self.get_json(&url, false).await?;
        resp.into_iter()
            .next()
            .ok_or_else(|| "empty orderbook response".into())
    }

    pub async fn get_candles(
        &self,
        market: &str,
        interval: &str,
        count: u32,
    ) -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error>> {
        self.get_candles_before(market, interval, count, None).await
    }

    /// Fetch candles with optional `to` parameter for pagination.
    /// `to`: ISO 8601 timestamp — returns candles before this time.
    pub async fn get_candles_before(
        &self,
        market: &str,
        interval: &str,
        count: u32,
        to: Option<&str>,
    ) -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error>> {
        let path = match interval {
            "1" | "3" | "5" | "15" | "30" | "60" | "240" => {
                format!("minutes/{}", interval)
            }
            "day" => "days".to_string(),
            "week" => "weeks".to_string(),
            _ => format!("minutes/{}", interval),
        };
        let mut url = format!(
            "https://api.upbit.com/v1/candles/{}?market={}&count={}",
            path, market, count
        );
        if let Some(to_ts) = to {
            url.push_str(&format!("&to={}", to_ts));
        }
        let resp: Vec<serde_json::Value> = self.get_json(&url, false).await?;
        Ok(resp)
    }

    // ─── Trading (auth needed) ───

    pub async fn place_limit_buy(
        &self,
        market: &str,
        volume: f64,
        price: f64,
    ) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        self.place_order(market, "bid", volume, price).await
    }

    pub async fn place_limit_sell(
        &self,
        market: &str,
        volume: f64,
        price: f64,
    ) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        self.place_order(market, "ask", volume, price).await
    }

    async fn place_order(
        &self,
        market: &str,
        side: &str,
        volume: f64,
        price: f64,
    ) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        let volume_str = volume.to_string();
        let price_str = price.to_string();
        let query = Self::build_sorted_query(vec![
            ("market", market.to_string()),
            ("side", side.to_string()),
            ("volume", volume_str.clone()),
            ("price", price_str.clone()),
            ("ord_type", "limit".to_string()),
        ]);
        let query_hash = Self::hash_query(&query);
        let token = self.generate_token(Some(&query_hash))?;

        let body = serde_json::json!({
            "market": market,
            "side": side,
            "volume": volume_str,
            "price": price_str,
            "ord_type": "limit",
        });

        let resp: serde_json::Value = self
            .client
            .post("https://api.upbit.com/v1/orders")
            .header("Authorization", format!("Bearer {}", token))
            .json(&body)
            .send()
            .await?
            .json()
            .await?;

        Ok(resp)
    }

    // ─── Market orders + parsed responses (Phase 4A.4) ─────────────────────
    //
    // Upbit market-order semantics:
    //   - Market BUY: ord_type="price", price=KRW_AMOUNT (no volume).
    //     Buy as much coin as `price` KRW will get at current ask.
    //   - Market SELL: ord_type="market", volume=COIN_AMOUNT (no price).
    //     Sell `volume` coin at current bid.
    //
    // Errors are stringified up front so callers can use the result inside
    // async tasks without dragging non-Send dyn Error trait objects across
    // .await boundaries.

    /// Limit BUY at a target price. `volume` × `target_price` ≈ KRW spent.
    /// Returns parsed OrderResponse (Send-safe String error). Used by 4A.x's
    /// post-4A.7 limit-mode order_executor; immediate response may be
    /// `state="wait"` if the book has no matching ask at target_price.
    pub async fn place_limit_buy_typed(
        &self,
        market: &str,
        volume: f64,
        target_price: f64,
    ) -> Result<OrderResponse, String> {
        self.place_limit_typed(market, "bid", volume, target_price).await
    }

    /// Limit SELL at a target price.
    pub async fn place_limit_sell_typed(
        &self,
        market: &str,
        volume: f64,
        target_price: f64,
    ) -> Result<OrderResponse, String> {
        self.place_limit_typed(market, "ask", volume, target_price).await
    }

    async fn place_limit_typed(
        &self,
        market: &str,
        side: &str,
        volume: f64,
        target_price: f64,
    ) -> Result<OrderResponse, String> {
        let volume_str = format!("{:.8}", volume);
        let price_str = format!("{}", target_price.round() as u64);
        let query = Self::build_sorted_query(vec![
            ("market", market.to_string()),
            ("side", side.to_string()),
            ("volume", volume_str.clone()),
            ("price", price_str.clone()),
            ("ord_type", "limit".to_string()),
        ]);
        let query_hash = Self::hash_query(&query);
        let token = self
            .generate_token(Some(&query_hash))
            .map_err(|e| format!("token: {e}"))?;

        let body = serde_json::json!({
            "market": market,
            "side": side,
            "volume": volume_str,
            "price": price_str,
            "ord_type": "limit",
        });

        self.send_order(&token, body).await
    }

    /// Market BUY using KRW. `krw_amount` is the total quote currency to spend.
    pub async fn place_market_buy(
        &self,
        market: &str,
        krw_amount: f64,
    ) -> Result<OrderResponse, String> {
        // Upbit truncates to integer KRW; pass as integer string to avoid
        // "Decimal precision" rejection.
        let price_str = format!("{}", krw_amount.floor() as u64);
        let query = Self::build_sorted_query(vec![
            ("market", market.to_string()),
            ("side", "bid".to_string()),
            ("price", price_str.clone()),
            ("ord_type", "price".to_string()),
        ]);
        let query_hash = Self::hash_query(&query);
        let token = self
            .generate_token(Some(&query_hash))
            .map_err(|e| format!("token: {e}"))?;

        let body = serde_json::json!({
            "market": market,
            "side": "bid",
            "price": price_str,
            "ord_type": "price",
        });

        self.send_order(&token, body).await
    }

    /// Market SELL given a coin volume.
    pub async fn place_market_sell(
        &self,
        market: &str,
        volume: f64,
    ) -> Result<OrderResponse, String> {
        let volume_str = format!("{:.8}", volume);
        let query = Self::build_sorted_query(vec![
            ("market", market.to_string()),
            ("side", "ask".to_string()),
            ("volume", volume_str.clone()),
            ("ord_type", "market".to_string()),
        ]);
        let query_hash = Self::hash_query(&query);
        let token = self
            .generate_token(Some(&query_hash))
            .map_err(|e| format!("token: {e}"))?;

        let body = serde_json::json!({
            "market": market,
            "side": "ask",
            "volume": volume_str,
            "ord_type": "market",
        });

        self.send_order(&token, body).await
    }

    async fn send_order(
        &self,
        token: &str,
        body: serde_json::Value,
    ) -> Result<OrderResponse, String> {
        let resp = self
            .client
            .post("https://api.upbit.com/v1/orders")
            .header("Authorization", format!("Bearer {}", token))
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("send: {}", send_err(e)))?;

        let status = resp.status();
        let text = resp.text().await.map_err(|e| format!("body read: {e}"))?;
        if !status.is_success() {
            return Err(format!("Upbit {} — {}", status, text));
        }
        serde_json::from_str::<OrderResponse>(&text)
            .map_err(|e| format!("parse OrderResponse: {e} — body: {text}"))
    }

    /// Cancel an open order by uuid. Used by 4A.5's stale-order timeout.
    /// Returns the cancelled order's final state.
    pub async fn cancel_order(&self, uuid: &str) -> Result<OrderResponse, String> {
        let query = format!("uuid={}", uuid);
        let query_hash = Self::hash_query(&query);
        let token = self
            .generate_token(Some(&query_hash))
            .map_err(|e| format!("token: {e}"))?;

        let url = format!("https://api.upbit.com/v1/order?uuid={}", uuid);
        let resp = self
            .client
            .delete(&url)
            .header("Authorization", format!("Bearer {}", token))
            .send()
            .await
            .map_err(|e| format!("send: {}", send_err(e)))?;

        let status = resp.status();
        let text = resp.text().await.map_err(|e| format!("body read: {e}"))?;
        if !status.is_success() {
            return Err(format!("Upbit {} — {}", status, text));
        }
        serde_json::from_str::<OrderResponse>(&text)
            .map_err(|e| format!("parse OrderResponse: {e} — body: {text}"))
    }

    /// Fetch a single order's current state by uuid. Used by 4A.5 to track
    /// pending limit orders and by 4A.4 to confirm execution.
    pub async fn get_order(&self, uuid: &str) -> Result<OrderResponse, String> {
        let query = format!("uuid={}", uuid);
        let query_hash = Self::hash_query(&query);
        let token = self
            .generate_token(Some(&query_hash))
            .map_err(|e| format!("token: {e}"))?;

        let url = format!("https://api.upbit.com/v1/order?uuid={}", uuid);
        let resp = self
            .client
            .get(&url)
            .header("Authorization", format!("Bearer {}", token))
            .send()
            .await
            .map_err(|e| format!("send: {}", send_err(e)))?;

        let status = resp.status();
        let text = resp.text().await.map_err(|e| format!("body read: {e}"))?;
        if !status.is_success() {
            return Err(format!("Upbit {} — {}", status, text));
        }
        serde_json::from_str::<OrderResponse>(&text)
            .map_err(|e| format!("parse OrderResponse: {e} — body: {text}"))
    }

    // ─── Account (auth needed) ───

    /// Extract a currency's free balance from a pre-fetched /v1/accounts
    /// response. Lets a caller fetch accounts once and read several balances,
    /// avoiding redundant /v1/accounts calls against the exchange rate-limit.
    pub fn balance_of(accounts: &[serde_json::Value], currency: &str) -> f64 {
        accounts
            .iter()
            .find(|b| b.get("currency").and_then(|v| v.as_str()) == Some(currency))
            .and_then(|b| b.get("balance"))
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0)
    }

    pub async fn get_balance(
        &self,
        currency: &str,
    ) -> Result<f64, Box<dyn std::error::Error>> {
        let balances = self.get_all_balances().await?;
        Ok(Self::balance_of(&balances, currency))
    }

    pub async fn get_all_balances(
        &self,
    ) -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error>> {
        self.get_json("https://api.upbit.com/v1/accounts", true).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_client() {
        let client = UpbitClient::new("test_access".to_string(), "test_secret".to_string());
        assert_eq!(client.access_key, "test_access");
        assert_eq!(client.secret_key, "test_secret");
    }

    #[test]
    fn test_generate_token_without_query_hash() {
        let client = UpbitClient::new("my_access_key".to_string(), "my_secret_key".to_string());
        let token = client.generate_token(None).expect("should generate token");
        // JWT has 3 parts separated by dots
        assert_eq!(token.split('.').count(), 3);
    }

    #[test]
    fn test_generate_token_with_query_hash() {
        let client = UpbitClient::new("my_access_key".to_string(), "my_secret_key".to_string());
        let hash = UpbitClient::hash_query("market=KRW-BTC&side=bid&volume=1&price=100&ord_type=limit");
        let token = client
            .generate_token(Some(&hash))
            .expect("should generate token with hash");
        assert_eq!(token.split('.').count(), 3);
    }

    #[test]
    fn test_hash_query() {
        let hash = UpbitClient::hash_query("test_query");
        // SHA512 produces 128 hex characters
        assert_eq!(hash.len(), 128);
        // Same input should produce same hash
        assert_eq!(hash, UpbitClient::hash_query("test_query"));
        // Different input should produce different hash
        assert_ne!(hash, UpbitClient::hash_query("other_query"));
    }

    #[test]
    fn test_mask_proxy_url_hides_password() {
        assert_eq!(
            mask_proxy_url("http://bot:s3cr3t@203.0.113.7:3128"),
            "http://bot:***@203.0.113.7:3128"
        );
    }

    #[test]
    fn test_mask_proxy_url_without_credentials() {
        assert_eq!(
            mask_proxy_url("http://203.0.113.7:3128"),
            "http://203.0.113.7:3128"
        );
    }

    #[test]
    fn test_mask_proxy_url_password_containing_at_sign() {
        // rsplit on '@' — the host is whatever follows the LAST '@', so a
        // password containing '@' still masks correctly.
        assert_eq!(
            mask_proxy_url("http://bot:p@ss@203.0.113.7:3128"),
            "http://bot:***@203.0.113.7:3128"
        );
    }

    #[test]
    fn test_mask_proxy_url_no_scheme() {
        assert_eq!(mask_proxy_url("bot:pw@1.2.3.4:3128"), "bot:***@1.2.3.4:3128");
    }

    #[test]
    fn test_env_proxy_resolution() {
        // Keyring has no entry during tests, so this exercises the env leg of
        // the resolution order. Both cases live in ONE test: Rust runs tests
        // in parallel threads of a single process, so two tests mutating the
        // same env var would race.
        std::env::set_var("UPBIT_PROXY", "http://127.0.0.1:3128");
        let (url, source) = load_proxy_url_full();
        assert_eq!(url.as_deref(), Some("http://127.0.0.1:3128"));
        assert_eq!(source, "env");

        // Blank / whitespace-only means "not configured", not an empty proxy.
        std::env::set_var("UPBIT_PROXY", "   ");
        let (url, source) = load_proxy_url_full();
        assert!(url.is_none());
        assert_eq!(source, "none");

        std::env::remove_var("UPBIT_PROXY");
    }
}
