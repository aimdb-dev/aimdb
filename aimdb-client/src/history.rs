//! History queries: what the CLI's `record history` and the MCP `query_record`
//! tool share.
//!
//! A thin layer over [`AimxConnection::query`]: the default row limit, the
//! `--since` / `--until` forms (`24h` or RFC 3339), and the error a server
//! without `with_persistence()` answers with. The `record.query` method itself
//! is unchanged.

use crate::{AimxConnection, ClientError, ClientResult};
use aimdb_core::remote::QueryRecord;
use serde_json::json;

/// Rows a history query asks for when the caller gives no limit.
///
/// The server's own default is the newest row per record, so the front ends
/// send this instead. 50 rows of one record with small values (about 150
/// bytes per row, topic and timestamp included) fit the serial transport's
/// 8 KiB frame, the smallest of any transport. A larger limit, or a pattern
/// that matches several records, can exceed a frame; frame limits are UDS
/// none, TCP 64 KiB, serial 8 KiB.
pub const DEFAULT_LIMIT: usize = 50;

/// What a history query reports when the server has no query handler.
pub const NOT_ENABLED: &str = "history is not enabled on this instance (no `with_persistence`)";

/// Why a history query may fail without a useful server message: a reply over
/// the transport's frame limit is not delivered. TCP answers `internal`, serial
/// sends nothing, so the request times out.
pub const TOO_LARGE_HINT: &str = "the reply may be larger than the transport's frame limit \
(serial 8 KiB, TCP 64 KiB); lower the limit or narrow the time range";

/// The largest limit sent: backends store it as a signed 64-bit integer (the
/// SQLite backend refuses more), and no store holds more rows than that.
const MAX_SENT_LIMIT: usize = i64::MAX as usize;

/// One history query: a record name or pattern, an optional time range, and
/// the number of rows to keep per matching record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryQuery {
    /// Record name, or a pattern (`temp.*`, `#`).
    pub pattern: String,
    /// Start of the range, Unix milliseconds, inclusive.
    pub start: Option<u64>,
    /// End of the range, Unix milliseconds, inclusive.
    pub end: Option<u64>,
    /// Rows per matching record: the **newest** ones in the range.
    pub limit: usize,
}

impl HistoryQuery {
    /// A query for `pattern` over all stored time, with [`DEFAULT_LIMIT`].
    pub fn new(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            start: None,
            end: None,
            limit: DEFAULT_LIMIT,
        }
    }

    /// Build a query from the front ends' arguments: `since` / `until` in any
    /// form [`parse_time`] accepts, relative ones measured back from `now_ms`.
    /// Fails on an unreadable time or a range that ends before it starts.
    pub fn from_args(
        pattern: impl Into<String>,
        since: Option<&str>,
        until: Option<&str>,
        limit: Option<usize>,
        now_ms: u64,
    ) -> Result<Self, String> {
        let start = since.map(|s| parse_time(s, now_ms)).transpose()?;
        let end = until.map(|s| parse_time(s, now_ms)).transpose()?;
        if let (Some(start), Some(end)) = (start, end) {
            if start > end {
                return Err(format!(
                    "the range ends before it starts (since {}, until {})",
                    since.unwrap_or_default(),
                    until.unwrap_or_default()
                ));
            }
        }
        Ok(Self {
            pattern: pattern.into(),
            start,
            end,
            limit: limit.unwrap_or(DEFAULT_LIMIT),
        })
    }

    /// The `record.query` params: `{name, limit, start?, end?}`.
    pub fn params(&self) -> serde_json::Value {
        let limit = self.limit.min(MAX_SENT_LIMIT);
        let mut params = json!({ "name": self.pattern, "limit": limit });
        if let Some(start) = self.start {
            params["start"] = json!(start);
        }
        if let Some(end) = self.end {
            params["end"] = json!(end);
        }
        params
    }
}

/// Parse a `--since` / `--until` value into Unix milliseconds.
///
/// Either a duration back from `now_ms` (`90s`, `15m`, `24h`, `7d`) or an
/// RFC 3339 timestamp (`2026-12-12T08:00:00Z`).
pub fn parse_time(arg: &str, now_ms: u64) -> Result<u64, String> {
    let arg = arg.trim();
    if let Some(ago) = parse_duration_ms(arg) {
        return Ok(now_ms.saturating_sub(ago));
    }
    let ts = chrono::DateTime::parse_from_rfc3339(arg).map_err(|_| {
        format!("invalid time `{arg}`: expected a duration (`24h`, `15m`) or an RFC 3339 timestamp (`2026-12-12T08:00:00Z`)")
    })?;
    u64::try_from(ts.timestamp_millis()).map_err(|_| format!("invalid time `{arg}`: before 1970"))
}

/// `<n><unit>` with unit `s`, `m`, `h` or `d`, in milliseconds.
fn parse_duration_ms(arg: &str) -> Option<u64> {
    let unit_at = arg.len().checked_sub(1)?;
    let (n, unit) = arg.split_at_checked(unit_at)?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let per_unit: u64 = match unit {
        "s" => 1_000,
        "m" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        _ => return None,
    };
    Some(n.parse::<u64>().ok()?.saturating_mul(per_unit))
}

/// The current time in Unix milliseconds.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or_default()
}

/// Say in words what a bare server error means for a history query: a server
/// without a query handler answers `not_found`; one whose reply did not fit a
/// frame answers `internal`.
fn explain(err: ClientError) -> ClientError {
    match err {
        ClientError::ServerError { code, details, .. } if code == "not_found" => {
            ClientError::server_error(code, NOT_ENABLED, details)
        }
        ClientError::ServerError {
            code,
            message,
            details,
        } if code == "internal" => {
            ClientError::server_error(code, format!("{message}; {TOO_LARGE_HINT}"), details)
        }
        e => e,
    }
}

impl AimxConnection {
    /// Stored history (`record.query`): the newest `query.limit` rows of each
    /// record matching `query.pattern` within the range, sorted by time.
    ///
    /// A server without `with_persistence()` gives a `not_found`
    /// [`ClientError::ServerError`] whose message is [`NOT_ENABLED`]. An
    /// `internal` error carries [`TOO_LARGE_HINT`]. A reply too large for a
    /// serial frame never arrives: the call fails with
    /// [`ClientError::Timeout`], which front ends explain with the same hint.
    pub async fn history(&self, query: &HistoryQuery) -> ClientResult<Vec<QueryRecord>> {
        let reply = self.query(query.params()).await.map_err(explain)?;
        let rows = reply
            .get("records")
            .cloned()
            .ok_or_else(|| ClientError::protocol("record.query reply without `records`"))?;
        Ok(serde_json::from_value(rows)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000_000;

    #[test]
    fn relative_times_count_back_from_now() {
        assert_eq!(parse_time("90s", NOW), Ok(NOW - 90_000));
        assert_eq!(parse_time("15m", NOW), Ok(NOW - 900_000));
        assert_eq!(parse_time("24h", NOW), Ok(NOW - 86_400_000));
        assert_eq!(parse_time("7d", NOW), Ok(NOW - 7 * 86_400_000));
        assert_eq!(parse_time("0s", NOW), Ok(NOW));
        // Further back than the epoch clamps to it.
        assert_eq!(parse_time("100000d", 1_000), Ok(0));
    }

    #[test]
    fn rfc3339_times_are_absolute() {
        assert_eq!(parse_time("1970-01-01T00:00:01Z", NOW), Ok(1_000));
        assert_eq!(
            parse_time("2026-12-12T08:00:00.250+01:00", NOW),
            Ok(1_797_058_800_250)
        );
    }

    #[test]
    fn unreadable_times_are_refused() {
        for arg in [
            "",
            "h",
            "24",
            "-5m",
            "1.5h",
            "24 h",
            "3w",
            "1日",
            "yesterday",
            "2026-12-12",
        ] {
            let err = parse_time(arg, NOW).unwrap_err();
            assert!(err.contains("invalid time"), "{arg}: {err}");
        }
        assert!(parse_time("1969-12-31T23:59:59Z", NOW)
            .unwrap_err()
            .contains("before 1970"));
    }

    #[test]
    fn args_map_to_params() {
        let q = HistoryQuery::from_args("temp.*", Some("1h"), Some("0s"), Some(5), NOW).unwrap();
        assert_eq!(
            q.params(),
            json!({"name": "temp.*", "limit": 5, "start": NOW - 3_600_000, "end": NOW})
        );
    }

    #[test]
    fn omitted_args_send_the_default_limit_and_no_range() {
        let q = HistoryQuery::from_args("temp.berlin", None, None, None, NOW).unwrap();
        assert_eq!(q, HistoryQuery::new("temp.berlin"));
        assert_eq!(
            q.params(),
            json!({"name": "temp.berlin", "limit": DEFAULT_LIMIT})
        );
    }

    /// Backends store the limit as `i64`; a larger one means "all rows".
    #[test]
    fn the_sent_limit_fits_an_i64() {
        let mut q = HistoryQuery::new("r");
        q.limit = usize::MAX;
        assert_eq!(q.params()["limit"], json!(i64::MAX));
    }

    #[test]
    fn a_backwards_range_is_refused() {
        let err = HistoryQuery::from_args("r", Some("1h"), Some("2h"), None, NOW).unwrap_err();
        assert!(err.contains("ends before it starts"), "{err}");
        assert!(HistoryQuery::from_args("r", Some("bogus"), None, None, NOW).is_err());
    }

    #[test]
    fn server_errors_are_explained() {
        let err = explain(ClientError::server_error("not_found", "not found", None));
        let ClientError::ServerError { code, message, .. } = err else {
            panic!("expected a server error");
        };
        assert_eq!(code, "not_found");
        assert_eq!(message, NOT_ENABLED);

        // `internal`: the reply may not have fit a frame.
        let err = explain(ClientError::server_error("internal", "boom", None));
        let ClientError::ServerError { code, message, .. } = err else {
            panic!("expected a server error");
        };
        assert_eq!(code, "internal");
        assert_eq!(message, format!("boom; {TOO_LARGE_HINT}"));

        // Every other error passes through.
        let err = explain(ClientError::server_error("denied", "no", None));
        assert_eq!(err.to_string(), "Server error (code denied): no");
    }
}
