use crate::config::{AppSettings, SPOTIFY_SCOPES, StoredAuth, save_auth};
use anyhow::{Context, Result, anyhow};
use librespot_oauth::OAuthClientBuilder;
use serde::Deserialize;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const SPOTIFY_TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
// librespot sends this page before exchanging the code, without a charset header.
fn login_page() -> String {
    include_str!("../assets/login.html").replace("<!--mark-->", include_str!("../assets/mark.svg"))
}

#[derive(Debug, Deserialize)]
struct TokenRefreshResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    expires_in: u64,
}

pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Runs Spotify OAuth2 PKCE authorization in the user's system browser.
pub fn login_with_browser_blocking(settings: &AppSettings) -> Result<StoredAuth> {
    let scopes: Vec<&str> = SPOTIFY_SCOPES.to_vec();
    let client = OAuthClientBuilder::new(&settings.client_id, &settings.redirect_uri, scopes)
        .open_in_browser()
        .with_custom_message(&login_page())
        .build()
        .map_err(|e| anyhow!("Failed to initialize OAuth client: {e}"))?;

    let token = client
        .get_access_token()
        .map_err(|e| anyhow!("Browser OAuth login failed: {e}"))?;

    let remaining = token
        .expires_at
        .saturating_duration_since(Instant::now())
        .as_secs();
    let expires_at_epoch_secs = now_epoch_secs().saturating_add(remaining);

    let auth = StoredAuth {
        access_token: token.access_token,
        refresh_token: token.refresh_token,
        expires_at_epoch_secs,
        client_id: settings.client_id.clone(),
    };
    save_auth(&auth)?;
    Ok(auth)
}

/// Refreshes the Spotify access token using the stored PKCE refresh token.
pub async fn refresh_access_token(
    http: &reqwest::Client,
    current: &StoredAuth,
) -> Result<StoredAuth> {
    if current.refresh_token.is_empty() {
        return Err(anyhow!("No refresh token available; please log in again"));
    }

    let params = [
        ("grant_type", "refresh_token"),
        ("refresh_token", current.refresh_token.as_str()),
        ("client_id", current.client_id.as_str()),
    ];

    let resp = http
        .post(SPOTIFY_TOKEN_URL)
        .form(&params)
        .send()
        .await
        .context("Failed to contact Spotify token endpoint")?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!("Token refresh failed ({status}): {body}"));
    }

    let parsed: TokenRefreshResponse = resp
        .json()
        .await
        .context("Invalid token refresh response JSON")?;

    let new_refresh = parsed
        .refresh_token
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| current.refresh_token.clone());

    let updated = StoredAuth {
        access_token: parsed.access_token,
        refresh_token: new_refresh,
        expires_at_epoch_secs: now_epoch_secs().saturating_add(parsed.expires_in),
        client_id: current.client_id.clone(),
    };
    save_auth(&updated)?;
    Ok(updated)
}

pub fn needs_refresh(auth: &StoredAuth) -> bool {
    now_epoch_secs().saturating_add(120) >= auth.expires_at_epoch_secs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_declares_utf8_before_russian_text() {
        let page = login_page();
        let (_, body) = page.split_once(r#"<meta charset="utf-8">"#).unwrap();
        assert!(page.len() - body.len() <= 1024);
        assert!(body.contains("Можно закрыть эту вкладку"));
        assert!(body.contains("<svg") && body.contains("Volna</h1>"));
    }

    #[test]
    fn needs_refresh_respects_buffer_window() {
        let now = now_epoch_secs();
        let fresh = StoredAuth {
            access_token: "a".into(),
            refresh_token: "r".into(),
            expires_at_epoch_secs: now + 600,
            client_id: "c".into(),
        };
        assert!(!needs_refresh(&fresh));

        let expiring = StoredAuth {
            access_token: "a".into(),
            refresh_token: "r".into(),
            expires_at_epoch_secs: now + 60,
            client_id: "c".into(),
        };
        assert!(needs_refresh(&expiring));
    }
}
