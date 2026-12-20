//! An account's username: what it goes by where others see it — the chat and
//! the Frost Scripts it shares — in place of its Telegram name, which it need
//! not give away. A new account gets one of tradoor's making (`tradoor-k3x`),
//! and changes it in Settings when it likes. A name it leaves stays its own, so
//! no one else can take it and pass for it in old messages. Plain letters,
//! digits and `_`, so that no two look alike; the `-` is tradoor's alone.
use axum::extract::State;
use axum::http::HeaderMap;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use tradoor_store::now_ms;

use crate::api::{owner, ApiError, ApiResult, AppState};
use crate::limits::Rate;

/// A username's length, in characters.
const LENGTH: std::ops::RangeInclusive<usize> = 3..=20;
/// Names no account may take, wherever they fall in it and whatever the capitals: tradoor's own, and its moderator's.
const NOT_YOURS: [&str; 7] = ["tradoor", "admin", "moderator", "official", "support", "staff", "telegram"];

/// A username as it is kept, or why it cannot be one.
pub fn checked(raw: &str) -> Result<String, String> {
    let name = raw.trim().trim_start_matches('@');
    if !LENGTH.contains(&name.chars().count()) {
        return Err(format!("a username is {} to {} characters", LENGTH.start(), LENGTH.end()));
    }
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err("a username is letters a to z, digits and _ only".into());
    }
    if !name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic()) {
        return Err("a username starts with a letter".into());
    }
    let bare = name.replace('_', "").to_ascii_lowercase();
    if NOT_YOURS.iter().any(|w| bare.contains(w)) {
        return Err("that name is tradoor's own: choose another".into());
    }
    Ok(name.to_string())
}

/// The username this account chose, if it has.
pub async fn of(client: &deadpool_postgres::Client, owner: &str) -> ApiResult<Option<String>> {
    Ok(client.query_opt("SELECT name FROM account_username WHERE owner = $1", &[&owner]).await?.map(|r| r.get(0)))
}

/// What an account tradoor named starts with: a user's own name can't (`checked`).
const MADE: &str = "tradoor-";
/// Letters a made name is drawn from: none that read as another.
const DRAWN: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";

/// A name of tradoor's making, `letters` long after its start.
fn made(letters: usize) -> String {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("the system's randomness");
    let tail: String = bytes.iter().take(letters).map(|b| DRAWN[*b as usize % DRAWN.len()] as char).collect();
    format!("{MADE}{tail}")
}

/// The account's Telegram user, if it has one; None for no account at all.
async fn telegram_user(client: &deadpool_postgres::Client, owner: &str) -> ApiResult<Option<Option<i64>>> {
    Ok(client
        .query_opt("SELECT max(telegram_user), count(*) FROM account WHERE owner = $1", &[&owner])
        .await?
        .filter(|r| r.get::<_, i64>(1) > 0)
        .map(|r| r.get::<_, Option<i64>>(0)))
}

/// The account's username, one of tradoor's making given first if it has none.
/// None for a browser that is no account.
pub async fn ensure(client: &deadpool_postgres::Client, owner: &str) -> ApiResult<Option<String>> {
    if let Some(had) = of(client, owner).await? {
        return Ok(Some(had));
    }
    let Some(user) = telegram_user(client, owner).await? else { return Ok(None) };
    // Three letters while there are plenty free, then more.
    for letters in [3, 3, 3, 3, 4, 4, 5, 6] {
        let name = made(letters);
        let kept = client
            .query_opt(
                "INSERT INTO account_username (owner, telegram_user, name, created_at)
                 SELECT $1, $2, $3, $4 WHERE NOT EXISTS (SELECT 1 FROM account_username_past WHERE name = lower($3))
                 ON CONFLICT DO NOTHING RETURNING name",
                &[&owner, &user, &name, &now_ms()],
            )
            .await?;
        if let Some(r) = kept {
            tracing::info!(owner = crate::api::short_owner(&owner), "username made");
            return Ok(Some(r.get(0)));
        }
        // Another tab made one at the same time: that one.
        if let Some(had) = of(client, owner).await? {
            return Ok(Some(had));
        }
    }
    Err(ApiError(axum::http::StatusCode::SERVICE_UNAVAILABLE, "no name could be made: try again".into()))
}

/// Whether the username reads as the account's Telegram name (`@name`, else its first name): it gives it away.
pub fn as_telegram(username: &str, telegram: &str) -> bool {
    username.eq_ignore_ascii_case(telegram.trim().trim_start_matches('@'))
}

/// Renames from one account: a few at once, then one in ten minutes.
const RENAME: Rate = Rate { name: "username", per_min: 0.1, burst: 3.0 };

#[derive(Deserialize)]
pub struct Claim {
    name: String,
}

/// `PUT /api/account/username`: this account's username, chosen or changed. One
/// another account has, or had, is refused. tradoor's developer keeps theirs:
/// it is what the admin's session is known by (crate::presence).
pub async fn claim(State(state): State<AppState>, headers: HeaderMap, Json(body): Json<Claim>) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    if !state.sessions.is_account(&owner) {
        return Err(ApiError::forbidden("sign in to choose a username"));
    }
    let name = checked(&body.name).map_err(ApiError::bad_request)?;
    let mut client = state.pool.get().await?;
    let Some(user) = telegram_user(&client, &owner).await? else {
        return Err(ApiError::forbidden("sign in to choose a username"));
    };
    let had = of(&client, &owner).await?;
    if had.as_deref() == Some(name.as_str()) {
        return Ok(Json(json!({ "username": name })));
    }
    if state.local.is_none() && had.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(crate::presence::ADMIN_USERNAME)) {
        return Err(ApiError::bad_request("the developer's name stays as it is"));
    }
    if !state.limits.take(RENAME, &owner) {
        return Err(ApiError(axum::http::StatusCode::TOO_MANY_REQUESTS, "changed a few times already: wait a few minutes".into()));
    }
    let someone_elses = || ApiError::bad_request(format!("@{name} is someone else's: choose another"));
    let tx = client.transaction().await?;
    let taken = tx
        .query_opt(
            "SELECT 1 FROM account_username WHERE lower(name) = lower($2) AND owner <> $1
             UNION ALL SELECT 1 FROM account_username_past WHERE name = lower($2) AND owner <> $1",
            &[&owner, &name],
        )
        .await?;
    if taken.is_some() {
        return Err(someone_elses());
    }
    let now = now_ms();
    match &had {
        Some(old) => {
            tx.execute("UPDATE account_username SET name = $2 WHERE owner = $1", &[&owner, &name]).await.map_err(|_| someone_elses())?;
            // The name left stays this account's; one it takes back is no longer only past.
            tx.execute("INSERT INTO account_username_past (name, owner, released_at) VALUES (lower($1), $2, $3) ON CONFLICT (name) DO NOTHING", &[old, &owner, &now]).await?;
        }
        None => {
            tx.execute("INSERT INTO account_username (owner, telegram_user, name, created_at) VALUES ($1, $2, $3, $4)", &[&owner, &user, &name, &now])
                .await
                .map_err(|_| someone_elses())?;
        }
    }
    tx.execute("DELETE FROM account_username_past WHERE name = lower($1) AND owner = $2", &[&name, &owner]).await?;
    tx.commit().await?;
    tracing::info!(owner = crate::api::short_owner(&owner), "username {}", if had.is_some() { "changed" } else { "chosen" });
    Ok(Json(json!({ "username": name })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_username_is_plain_short_and_not_tradoors() {
        assert_eq!(checked("  @Frost_Fox ").unwrap(), "Frost_Fox");
        assert_eq!(checked("rsa42").unwrap(), "rsa42");
        assert!(checked("ab").is_err() && checked(&"x".repeat(21)).is_err());
        assert!(checked("Ström").is_err(), "letters a to z only: none that look like another's");
        assert!(checked("frost fox").is_err() && checked("a.b").is_err() && checked("<b>x</b>").is_err());
        assert!(checked("_lead").is_err() && checked("4you").is_err());
        for taken in ["tradoor", "Tradoor_Team", "t_r_a_d_o_o_r", "TheAdmin", "Moderator1", "official", "tg_support"] {
            assert!(checked(taken).is_err(), "{taken}");
        }
        assert!(checked("tradoor-k3x").is_err(), "a made name is tradoor's alone");
    }

    #[test]
    fn a_made_name_is_tradoors_and_plain() {
        for letters in [3, 6] {
            let n = made(letters);
            assert!(n.starts_with(MADE) && n.len() == MADE.len() + letters, "{n}");
            assert!(n[MADE.len()..].bytes().all(|b| DRAWN.contains(&b)), "{n}");
        }
    }

    #[test]
    fn a_name_that_is_the_telegram_name() {
        assert!(as_telegram("Ricky", "@ricky") && as_telegram("ricky", "Ricky"));
        assert!(!as_telegram("tradoor-k3x", "@ricky") && !as_telegram("rick", "@ricky"));
    }
}
