//! Codex reset-credit ledger and consume flow, ported from the Electron coordinator: an attempt is
//! persisted as `providerPending` *before* the redeem call so a lost answer can never spend twice.

use serde_json::{json, Value};

pub const LEDGER_DOMAIN: &str = "codexResetCreditAttemptLedger";
const CONSUME_URL: &str = "https://chatgpt.com/backend-api/wham/rate-limit-reset-credits/consume";
const MAX_ATTEMPTS: usize = 10_000;
const MAX_OFFER_REVISION_LEN: usize = 4_096;

pub const OUTCOMES: [&str; 4] = ["reset", "nothingToReset", "noCredit", "alreadyRedeemed"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub runtime: String,
    pub wsl_distro: Option<String>,
}

impl Target {
    pub fn host() -> Self {
        Self {
            runtime: "host".to_string(),
            wsl_distro: None,
        }
    }

    fn to_value(&self) -> Value {
        json!({ "runtime": self.runtime, "wslDistro": self.wsl_distro })
    }

    fn from_value(value: &Value) -> Result<Self, String> {
        let runtime = value
            .get("runtime")
            .and_then(Value::as_str)
            .ok_or("reset scope target.runtime is required")?;
        let wsl_distro = match value.get("wslDistro") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => {
                let trimmed = text.trim();
                if trimmed.is_empty() || trimmed.len() > 255 {
                    return Err("reset scope target.wslDistro is invalid".to_string());
                }
                Some(trimmed.to_string())
            }
            Some(_) => return Err("reset scope target.wslDistro is invalid".to_string()),
        };
        match (runtime, &wsl_distro) {
            ("host", None) | ("wsl", Some(_)) => Ok(Self {
                runtime: runtime.to_string(),
                wsl_distro,
            }),
            _ => Err("reset scope target does not match the selected runtime".to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub target: Target,
    pub account_id: String,
    pub account_revision: i64,
    pub offer_revision: String,
}

impl Scope {
    fn to_value(&self) -> Value {
        json!({
            "target": self.target.to_value(),
            "accountId": self.account_id,
            "accountRevision": self.account_revision,
            "offerRevision": self.offer_revision,
        })
    }

    fn from_value(value: &Value) -> Result<Self, String> {
        let target = Target::from_value(value.get("target").unwrap_or(&Value::Null))?;
        let account_id = value
            .get("accountId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if account_id.trim().is_empty() || account_id.len() > 512 {
            return Err("reset scope accountId is invalid".to_string());
        }
        let account_revision = value
            .get("accountRevision")
            .and_then(Value::as_i64)
            .ok_or("reset scope accountRevision is required")?;
        if account_revision < 0 {
            return Err("reset scope accountRevision is invalid".to_string());
        }
        let offer_revision = value
            .get("offerRevision")
            .and_then(Value::as_str)
            .ok_or("reset scope offerRevision is required")?
            .to_string();
        if !offer_revision.starts_with("v1:") || offer_revision.len() > MAX_OFFER_REVISION_LEN {
            return Err("reset scope offerRevision is invalid".to_string());
        }
        Ok(Self {
            target,
            account_id,
            account_revision,
            offer_revision,
        })
    }
}

/// `resetScopeKey` in `codex-reset-credit-ledger.ts` — the same array JSON, so both hosts agree.
pub fn scope_key(scope: &Scope) -> String {
    json!([
        scope.target.runtime,
        scope.target.wsl_distro,
        scope.account_id,
        scope.account_revision,
        scope.offer_revision,
    ])
    .to_string()
}

pub fn account_scope_key(target: &Target, account_id: &str, account_revision: i64) -> String {
    json!([
        target.runtime,
        target.wsl_distro,
        account_id,
        account_revision
    ])
    .to_string()
}

fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 9_007_199_254_740_992.0 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

fn window_revision(window: Option<&Value>) -> Value {
    let Some(window) = window.filter(|value| value.is_object()) else {
        return Value::Null;
    };
    let used = window
        .get("usedPercent")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let minutes = window
        .get("windowMinutes")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let resets_at = window.get("resetsAt").cloned().unwrap_or(Value::Null);
    json!([number(used), number(minutes), resets_at])
}

/// `buildOfferRevision`: the opaque CAS token a confirmation was shown against.
pub fn build_offer_revision(limits: &Value) -> String {
    let credits = limits.get("rateLimitResetCredits");
    let available = credits
        .and_then(|value| value.get("availableCount"))
        .cloned()
        .unwrap_or(json!(0));
    let total = credits
        .and_then(|value| value.get("totalEarnedCount"))
        .cloned()
        .unwrap_or(Value::Null);
    let next_expires_at = credits
        .and_then(|value| value.get("nextExpiresAt"))
        .cloned()
        .unwrap_or(Value::Null);
    let mut rows: Vec<(String, Value)> = credits
        .and_then(|value| value.get("credits"))
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .map(|credit| {
                    let row = json!([
                        credit
                            .get("status")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown"),
                        credit.get("expiresAt").cloned().unwrap_or(Value::Null),
                        credit.get("grantedAt").cloned().unwrap_or(Value::Null),
                    ]);
                    (row.to_string(), row)
                })
                .collect()
        })
        .unwrap_or_default();
    rows.sort_by(|left, right| left.0.cmp(&right.0));
    let credit_rows: Vec<Value> = rows.into_iter().map(|(_, row)| row).collect();
    let updated_at = limits
        .get("updatedAt")
        .and_then(Value::as_f64)
        .map(number)
        .unwrap_or(json!(0));
    let payload = json!([
        available,
        total,
        next_expires_at,
        credit_rows,
        window_revision(limits.get("session")),
        window_revision(limits.get("weekly")),
        updated_at,
    ]);
    format!("v1:{payload}")
}

fn string_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn non_negative_int(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(Value::as_i64).filter(|n| *n >= 0)
}

/// `buildCodexResetCreditExpectedScope`: null whenever the offer can no longer be trusted.
pub fn build_scope(
    target: &Target,
    account: Option<&Value>,
    limits: &Value,
) -> Result<Scope, String> {
    let account = account.ok_or("The managed Codex reset-credit offer is no longer available.")?;
    if string_field(limits, "provider") != Some("codex") {
        return Err("The managed Codex reset-credit offer is no longer available.".to_string());
    }
    let available = limits
        .get("rateLimitResetCredits")
        .and_then(|value| value.get("availableCount"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    if available <= 0.0 {
        return Err("This Codex account has no reset credit to spend.".to_string());
    }
    let account_id = string_field(account, "id").unwrap_or("");
    if account_id.trim().is_empty() || account_id.len() > 512 {
        return Err("The Codex account is not resettable.".to_string());
    }
    let account_revision =
        non_negative_int(account, "updatedAt").ok_or("The Codex account is not resettable.")?;
    if non_negative_int(limits, "updatedAt").is_none() {
        return Err("The Codex usage reading is not resettable.".to_string());
    }
    let account_runtime = string_field(account, "managedHomeRuntime").unwrap_or("host");
    match target.runtime.as_str() {
        "host" => {
            if target.wsl_distro.is_some() || account_runtime != "host" {
                return Err("The Codex account does not belong to this runtime target.".to_string());
            }
        }
        _ => {
            let target_distro = target
                .wsl_distro
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty());
            let account_distro = string_field(account, "wslDistro")
                .map(str::trim)
                .filter(|text| !text.is_empty());
            if account_runtime != "wsl" || target_distro != account_distro {
                return Err("The Codex account does not belong to this runtime target.".to_string());
            }
        }
    }
    let offer_revision = build_offer_revision(limits);
    if offer_revision.len() > MAX_OFFER_REVISION_LEN {
        return Err("The Codex reset-credit offer could not be verified.".to_string());
    }
    Ok(Scope {
        target: target.clone(),
        account_id: account_id.to_string(),
        account_revision,
        offer_revision,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttemptState {
    ProviderPending,
    Settled(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub idempotency_key: String,
    pub scope: Scope,
    pub state: AttemptState,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    pub attempts: Vec<Attempt>,
}

impl Ledger {
    /// Rejects the same corruption the renderer's schema rejects, so a bad ledger never spends.
    pub fn parse(value: Option<&Value>) -> Result<Self, String> {
        let corrupt = || "Codex reset-credit attempt ledger is corrupt".to_string();
        let Some(value) = value else {
            return Ok(Self::default());
        };
        if value.is_null() {
            return Ok(Self::default());
        }
        if value.get("version").and_then(Value::as_i64) != Some(1) {
            return Err(corrupt());
        }
        let entries = value
            .get("attempts")
            .and_then(Value::as_array)
            .ok_or_else(corrupt)?;
        if entries.len() > MAX_ATTEMPTS {
            return Err(corrupt());
        }
        let mut keys = std::collections::HashSet::new();
        let mut offers = std::collections::HashSet::new();
        let mut pending_accounts = std::collections::HashSet::new();
        let mut attempts = Vec::with_capacity(entries.len());
        for entry in entries {
            let idempotency_key = entry
                .get("idempotencyKey")
                .and_then(Value::as_str)
                .ok_or_else(corrupt)?
                .to_string();
            let scope = Scope::from_value(entry.get("expectedScope").unwrap_or(&Value::Null))
                .map_err(|_| corrupt())?;
            let state = match entry.get("state").and_then(Value::as_str) {
                Some("providerPending") => AttemptState::ProviderPending,
                Some("settled") => {
                    let outcome = entry
                        .get("outcome")
                        .and_then(Value::as_str)
                        .ok_or_else(corrupt)?;
                    if !OUTCOMES.contains(&outcome) {
                        return Err(corrupt());
                    }
                    AttemptState::Settled(outcome.to_string())
                }
                _ => return Err(corrupt()),
            };
            let offer = scope_key(&scope);
            let account =
                account_scope_key(&scope.target, &scope.account_id, scope.account_revision);
            if !keys.insert(idempotency_key.clone()) || !offers.insert(offer) {
                return Err(corrupt());
            }
            if state == AttemptState::ProviderPending && !pending_accounts.insert(account) {
                return Err(corrupt());
            }
            attempts.push(Attempt {
                idempotency_key,
                scope,
                state,
            });
        }
        Ok(Self { attempts })
    }

    pub fn to_value(&self) -> Value {
        let attempts: Vec<Value> = self
            .attempts
            .iter()
            .map(|attempt| match &attempt.state {
                AttemptState::ProviderPending => json!({
                    "idempotencyKey": attempt.idempotency_key,
                    "expectedScope": attempt.scope.to_value(),
                    "state": "providerPending",
                }),
                AttemptState::Settled(outcome) => json!({
                    "idempotencyKey": attempt.idempotency_key,
                    "expectedScope": attempt.scope.to_value(),
                    "state": "settled",
                    "outcome": outcome,
                }),
            })
            .collect();
        json!({ "version": 1, "attempts": attempts })
    }

    fn position(&self, idempotency_key: &str) -> Option<usize> {
        self.attempts
            .iter()
            .position(|attempt| attempt.idempotency_key == idempotency_key)
    }

    /// `findAttemptFor`: reuse an unresolved attempt even when a refresh moved the offer revision.
    fn find(&self, idempotency_key: &str, offer: &str, account: &str) -> Option<usize> {
        self.position(idempotency_key)
            .or_else(|| {
                self.attempts
                    .iter()
                    .position(|attempt| scope_key(&attempt.scope) == offer)
            })
            .or_else(|| {
                self.attempts.iter().position(|attempt| {
                    attempt.state == AttemptState::ProviderPending
                        && account_scope_key(
                            &attempt.scope.target,
                            &attempt.scope.account_id,
                            attempt.scope.account_revision,
                        ) == account
                })
            })
    }
}

/// Everything `consume` touches, injected so the spend rules stay unit-testable.
pub struct ConsumePorts<'a> {
    pub persist: &'a dyn Fn(&Ledger) -> Result<(), String>,
    pub redeem: &'a dyn Fn(&str) -> Result<String, String>,
}

/// One write, one provider spend at most: a settled attempt replays and a pending one retries with
/// its original key, which is what keeps a lost answer from spending a second credit.
pub fn consume(
    ledger: &mut Ledger,
    ports: &ConsumePorts<'_>,
    idempotency_key: &str,
    scope: Scope,
) -> Result<String, String> {
    if idempotency_key.trim().is_empty() {
        return Err("Codex reset idempotency key is required".to_string());
    }
    let offer = scope_key(&scope);
    let account = account_scope_key(&scope.target, &scope.account_id, scope.account_revision);
    if let Some(index) = ledger.find(idempotency_key, &offer, &account) {
        let existing = &ledger.attempts[index];
        if existing.idempotency_key == idempotency_key && scope_key(&existing.scope) != offer {
            return Err("That idempotency key belongs to a different reset scope.".to_string());
        }
        if let AttemptState::Settled(outcome) = &existing.state {
            return Ok(outcome.clone());
        }
        let key = existing.idempotency_key.clone();
        let outcome = (ports.redeem)(&key)?;
        let attempt = &mut ledger.attempts[index];
        attempt.state = AttemptState::Settled(outcome.clone());
        (ports.persist)(ledger)?;
        return Ok(outcome);
    }

    ledger.attempts.push(Attempt {
        idempotency_key: idempotency_key.to_string(),
        scope,
        state: AttemptState::ProviderPending,
    });
    // Persist before the spend: a crash here leaves an unknown outcome, never a silent second spend.
    (ports.persist)(ledger)?;
    let outcome = (ports.redeem)(idempotency_key)?;
    let last = ledger.attempts.len() - 1;
    ledger.attempts[last].state = AttemptState::Settled(outcome.clone());
    (ports.persist)(ledger)?;
    Ok(outcome)
}

fn map_backend_outcome(code: Option<&str>) -> Result<String, String> {
    let outcome = match code {
        Some("reset") => "reset",
        Some("nothing_to_reset") => "nothingToReset",
        Some("no_credit") => "noCredit",
        Some("already_redeemed") => "alreadyRedeemed",
        other => {
            return Err(format!(
                "Unknown Codex reset outcome: {}",
                other.unwrap_or("missing")
            ))
        }
    };
    Ok(outcome.to_string())
}

/// One backend redeem against the account's own Codex home.
pub fn redeem_at_home(
    idempotency_key: &str,
    codex_home: &std::path::Path,
) -> Result<String, String> {
    let Some(tokens) = crate::rate_limit_providers::codex::read_tokens_at(codex_home) else {
        return Err("Codex not signed in".to_string());
    };
    let request = crate::rate_limit_providers::Request {
        url: CONSUME_URL.to_string(),
        headers: crate::rate_limit_providers::codex::backend_headers(&tokens),
        body: Some(json!({ "redeem_request_id": idempotency_key }).to_string()),
        timeout_secs: 30,
    };
    let response = crate::rate_limit_providers::request(&request)?;
    if !(200..300).contains(&response.status) {
        return Err(format!("Codex reset failed: HTTP {}", response.status));
    }
    let payload = crate::rate_limit_providers::json_body(&response)
        .ok_or("Codex reset response could not be parsed")?;
    map_backend_outcome(payload.get("code").and_then(Value::as_str))
}

/// The account whose usage a target shows: the selection for that runtime, else the only account.
pub fn selected_account<'a>(accounts: &'a Value, target: &Target) -> Option<&'a Value> {
    let rows = accounts.get("accounts").and_then(Value::as_array)?;
    let selection = accounts.get("activeAccountIdsByRuntime");
    let selected = match target.runtime.as_str() {
        "host" => selection
            .and_then(|value| value.get("host"))
            .and_then(Value::as_str),
        _ => target
            .wsl_distro
            .as_deref()
            .and_then(|distro| selection.and_then(|value| value.get("wsl"))?.get(distro))
            .and_then(Value::as_str),
    };
    match selected {
        Some(id) => rows.iter().find(|row| string_field(row, "id") == Some(id)),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn account() -> Value {
        json!({
            "id": "acct-1",
            "managedHomeRuntime": "host",
            "wslDistro": Value::Null,
            "updatedAt": 1_700_000_000_000i64,
        })
    }

    fn limits() -> Value {
        json!({
            "provider": "codex",
            "status": "ok",
            "updatedAt": 1_700_000_100_000i64,
            "session": { "usedPercent": 12.0, "windowMinutes": 300, "resetsAt": 1_796_378_400_000i64 },
            "weekly": Value::Null,
            "rateLimitResetCredits": {
                "availableCount": 2,
                "totalEarnedCount": 3,
                "nextExpiresAt": Value::Null,
                "credits": [
                    { "status": "available", "expiresAt": Value::Null, "grantedAt": 1 },
                    { "status": "spent", "expiresAt": Value::Null, "grantedAt": 0 }
                ]
            }
        })
    }

    #[test]
    fn offer_revision_matches_the_renderer_cas_token() {
        assert_eq!(
            build_offer_revision(&limits()),
            r#"v1:[2,3,null,[["available",null,1],["spent",null,0]],[12,300,1796378400000],null,1700000100000]"#
        );
        // A refreshed reading must invalidate a confirmation built from the old one.
        let mut moved = limits();
        moved["updatedAt"] = json!(1_700_000_200_000i64);
        assert_ne!(
            build_offer_revision(&moved),
            build_offer_revision(&limits())
        );
    }

    #[test]
    fn scope_keys_match_the_renderer_array_json() {
        let scope = build_scope(&Target::host(), Some(&account()), &limits()).unwrap();
        assert_eq!(
            account_scope_key(&scope.target, &scope.account_id, scope.account_revision),
            r#"["host",null,"acct-1",1700000000000]"#
        );
        assert!(scope_key(&scope).starts_with(r#"["host",null,"acct-1",1700000000000,"v1:"#));
    }

    #[test]
    fn rejects_a_target_the_account_does_not_belong_to() {
        let wsl = Target {
            runtime: "wsl".to_string(),
            wsl_distro: Some("Ubuntu".to_string()),
        };
        assert!(build_scope(&wsl, Some(&account()), &limits()).is_err());
        let no_credit = json!({ "provider": "codex", "updatedAt": 1, "rateLimitResetCredits": { "availableCount": 0 } });
        assert!(build_scope(&Target::host(), Some(&account()), &no_credit).is_err());
    }

    #[test]
    fn a_settled_attempt_replays_without_spending_again() {
        let scope = build_scope(&Target::host(), Some(&account()), &limits()).unwrap();
        let mut ledger = Ledger::default();
        let redeems = RefCell::new(0);
        let persist = |_: &Ledger| Ok(());
        let redeem = |_: &str| {
            *redeems.borrow_mut() += 1;
            Ok("reset".to_string())
        };
        let ports = ConsumePorts {
            persist: &persist,
            redeem: &redeem,
        };
        let key = "3f0a4c22-0d1e-4a53-9a34-63b0c9d5f0a1";
        assert_eq!(
            consume(&mut ledger, &ports, key, scope.clone()).unwrap(),
            "reset"
        );
        assert_eq!(
            consume(&mut ledger, &ports, key, scope.clone()).unwrap(),
            "reset"
        );
        // Another key that names the same offer replays the settled attempt instead of the provider.
        assert_eq!(
            consume(
                &mut ledger,
                &ports,
                "11111111-1111-4111-8111-111111111111",
                scope.clone()
            )
            .unwrap(),
            "reset"
        );
        assert_eq!(*redeems.borrow(), 1);
        // Reusing a key under a moved offer is refused: the confirmation described another quota.
        let moved_offer = Scope {
            offer_revision: "v1:[9]".to_string(),
            ..scope
        };
        assert!(consume(&mut ledger, &ports, key, moved_offer).is_err());
        assert_eq!(*redeems.borrow(), 1);
    }

    #[test]
    fn a_pending_attempt_is_persisted_before_the_spend_and_retried_with_its_original_key() {
        let scope = build_scope(&Target::host(), Some(&account()), &limits()).unwrap();
        let mut ledger = Ledger::default();
        let persisted = RefCell::new(Vec::<String>::new());
        let keys = RefCell::new(Vec::<String>::new());
        let persist = |current: &Ledger| {
            let pending = current
                .attempts
                .iter()
                .filter(|attempt| attempt.state == AttemptState::ProviderPending)
                .count();
            persisted.borrow_mut().push(format!("{pending}"));
            Ok(())
        };
        let key = "9a1f3a3c-aaaa-4bbb-8ccc-dddddddddddd";
        let fail_once = RefCell::new(true);
        let redeem = |requested: &str| {
            keys.borrow_mut().push(requested.to_string());
            if *fail_once.borrow() {
                *fail_once.borrow_mut() = false;
                return Err("network".to_string());
            }
            Ok("nothingToReset".to_string())
        };
        let ports = ConsumePorts {
            persist: &persist,
            redeem: &redeem,
        };
        assert!(consume(&mut ledger, &ports, key, scope.clone()).is_err());
        assert_eq!(persisted.borrow().first().map(String::as_str), Some("1"));
        // The unresolved attempt keeps the target busy: a new key retries with the original one.
        let outcome = consume(
            &mut ledger,
            &ports,
            "22222222-2222-4222-8222-222222222222",
            scope,
        )
        .unwrap();
        assert_eq!(outcome, "nothingToReset");
        assert_eq!(keys.borrow().as_slice(), [key.to_string(), key.to_string()]);
    }

    #[test]
    fn a_corrupt_ledger_is_rejected_rather_than_reset() {
        let scope = build_scope(&Target::host(), Some(&account()), &limits()).unwrap();
        let duplicate = json!({
            "version": 1,
            "attempts": [
                { "idempotencyKey": "a", "expectedScope": scope.to_value(), "state": "providerPending" },
                { "idempotencyKey": "b", "expectedScope": scope.to_value(), "state": "providerPending" }
            ]
        });
        assert!(Ledger::parse(Some(&duplicate)).is_err());
        let unknown_outcome = json!({
            "version": 1,
            "attempts": [
                { "idempotencyKey": "a", "expectedScope": scope.to_value(), "state": "settled", "outcome": "spent" }
            ]
        });
        assert!(Ledger::parse(Some(&unknown_outcome)).is_err());
        let round_trip = Ledger::parse(Some(&json!({
            "version": 1,
            "attempts": [
                { "idempotencyKey": "a", "expectedScope": scope.to_value(), "state": "settled", "outcome": "noCredit" }
            ]
        })))
        .unwrap();
        assert_eq!(
            Ledger::parse(Some(&round_trip.to_value())).unwrap(),
            round_trip
        );
    }

    #[test]
    fn picks_the_account_selected_for_the_target() {
        let accounts = json!({
            "accounts": [{ "id": "acct-1", "managedHomeRuntime": "host", "updatedAt": 1 }],
            "activeAccountIdsByRuntime": { "host": "acct-1", "wsl": { "Ubuntu": "acct-2" } }
        });
        assert_eq!(
            selected_account(&accounts, &Target::host()).and_then(|a| string_field(a, "id")),
            Some("acct-1")
        );
        let unselected =
            json!({ "accounts": [], "activeAccountIdsByRuntime": { "host": null, "wsl": {} } });
        assert!(selected_account(&unselected, &Target::host()).is_none());
    }
}
