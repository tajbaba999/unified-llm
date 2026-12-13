//! Single sign-on with OpenID Connect (Okta, Entra ID, Google Workspace, Keycloak, Auth0…).
//! It only signs in people an admin already added: the identity provider's verified email
//! must match an active user. Set up with `SSO_ISSUER`, `SSO_CLIENT_ID`, `SSO_CLIENT_SECRET`
//! and `SSO_REDIRECT_URL`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::http::{HeaderMap, StatusCode, header};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::OnceCell;
use ullm_core::tokens::random_token;

/// Remembers one sign-in attempt between leaving for the identity provider and coming back
const COOKIE: &str = "ullm_sso";

pub struct Sso {
    issuer: String,
    client_id: String,
    client_secret: String,
    redirect_url: String,
    http: Client,
    /// The provider's endpoints, fetched on first use
    discovery: OnceCell<Discovery>,
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
}

impl Sso {
    /// `None` when `SSO_ISSUER` isn't set. Panics when it is but the rest is missing, so a
    /// half-done setup fails at startup instead of at someone's first sign-in.
    pub fn from_env() -> Option<Self> {
        let var = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let issuer = var("SSO_ISSUER")?;
        let (Some(client_id), Some(client_secret), Some(redirect_url)) = (
            var("SSO_CLIENT_ID"),
            var("SSO_CLIENT_SECRET"),
            var("SSO_REDIRECT_URL"),
        ) else {
            panic!(
                "SSO_ISSUER is set: also set SSO_CLIENT_ID, SSO_CLIENT_SECRET and SSO_REDIRECT_URL"
            );
        };
        Some(Self::new(issuer, client_id, client_secret, redirect_url))
    }

    pub(crate) fn new(
        issuer: String,
        client_id: String,
        client_secret: String,
        redirect_url: String,
    ) -> Self {
        Self {
            issuer: issuer.trim_end_matches('/').to_string(),
            client_id,
            client_secret,
            redirect_url,
            http: Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .expect("Failed to build the HTTP client"),
            discovery: OnceCell::new(),
        }
    }

    async fn discovery(&self) -> Result<&Discovery, String> {
        self.discovery
            .get_or_try_init(|| async {
                let url = format!("{}/.well-known/openid-configuration", self.issuer);
                let resp = self
                    .http
                    .get(&url)
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;
                let resp = resp.error_for_status().map_err(|e| e.to_string())?;
                resp.json::<Discovery>().await.map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| format!("reading the identity provider's configuration: {e}"))
    }

    /// Where to send the browser, and the attempt to remember in a cookie
    pub async fn start(&self, next: &str) -> Result<(String, Attempt), String> {
        let d = self.discovery().await?;
        let attempt = Attempt {
            state: random_token(),
            nonce: random_token(),
            verifier: random_token(),
            next: safe_next(next).to_string(),
        };
        let mut url = Url::parse(&d.authorization_endpoint).map_err(|e| e.to_string())?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", &self.redirect_url)
            .append_pair("scope", "openid email profile")
            .append_pair("state", &attempt.state)
            .append_pair("nonce", &attempt.nonce)
            .append_pair("code_challenge", &challenge(&attempt.verifier))
            .append_pair("code_challenge_method", "S256");
        Ok((url.into(), attempt))
    }

    /// Trades the provider's code for the signed-in person's verified email (lowercase)
    pub async fn finish(&self, code: &str, attempt: &Attempt) -> Result<String, String> {
        let d = self.discovery().await?;
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &self.redirect_url),
            ("code_verifier", &attempt.verifier),
        ];
        // The client secret goes in HTTP Basic (OAuth's default, Okta's too); a provider set
        // up for it in the form instead (Auth0's default) refuses that, so try the form next
        let mut resp = self
            .http
            .post(&d.token_endpoint)
            .basic_auth(&self.client_id, Some(&self.client_secret))
            .form(&form)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if matches!(
            resp.status(),
            StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED
        ) {
            let body: Value = resp.json().await.unwrap_or_default();
            if body["error"] != "invalid_client" {
                return Err(format!("the token endpoint refused the code: {body}"));
            }
            let with_secret = [
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
            ];
            resp = self
                .http
                .post(&d.token_endpoint)
                .form(&[&form[..], &with_secret[..]].concat())
                .send()
                .await
                .map_err(|e| e.to_string())?;
        }
        let status = resp.status();
        let tokens: Value = resp.json().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!("the token endpoint answered {status}: {tokens}"));
        }
        let id_token = tokens["id_token"]
            .as_str()
            .ok_or("no id_token in the reply")?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        email_from(id_token, &d.issuer, &self.client_id, &attempt.nonce, now)
    }
}

/// One sign-in attempt: `state` (the reply belongs to it), `nonce` (so does the ID token),
/// the PKCE verifier, and where to go afterwards
pub struct Attempt {
    pub state: String,
    nonce: String,
    verifier: String,
    pub next: String,
}

impl Attempt {
    /// Every part is hex or base64url, so the value needs no quoting
    pub fn cookie(&self, secure: bool) -> String {
        format!(
            "{COOKIE}={}.{}.{}.{}; Path=/api/v1/auth/sso; HttpOnly; SameSite=Lax; Max-Age=600{}",
            self.state,
            self.nonce,
            self.verifier,
            URL_SAFE_NO_PAD.encode(&self.next),
            if secure { "; Secure" } else { "" }
        )
    }

    pub fn from_headers(headers: &HeaderMap) -> Option<Self> {
        let value = headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('='))?;
        let mut parts = value.split('.');
        let (state, nonce, verifier, next) =
            (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        let next = String::from_utf8(URL_SAFE_NO_PAD.decode(next).ok()?).ok()?;
        Some(Self {
            state: state.into(),
            nonce: nonce.into(),
            verifier: verifier.into(),
            next: safe_next(&next).into(),
        })
    }
}

pub fn clear_cookie(secure: bool) -> String {
    format!(
        "{COOKIE}=; Path=/api/v1/auth/sso; HttpOnly; SameSite=Lax; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    )
}

/// Only paths on this site ("/keys"), never "//evil.com" or "/\evil.com"
fn safe_next(next: &str) -> &str {
    if next.starts_with('/') && !next.starts_with("//") && !next.starts_with("/\\") {
        next
    } else {
        "/"
    }
}

/// PKCE S256: the provider gets this, and the token request proves it with the verifier
fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// The verified email in an ID token. The signature isn't checked: the token came straight
/// from the provider's token endpoint over TLS, which OIDC Core §3.1.3.7 accepts instead.
fn email_from(
    id_token: &str,
    issuer: &str,
    client_id: &str,
    nonce: &str,
    now: u64,
) -> Result<String, String> {
    let payload = id_token.split('.').nth(1).ok_or("malformed ID token")?;
    let claims: Value = URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .ok_or("malformed ID token")?;
    if claims["iss"] != issuer {
        return Err(format!("ID token from {}, not {issuer}", claims["iss"]));
    }
    let for_us = match &claims["aud"] {
        Value::String(aud) => aud == client_id,
        Value::Array(auds) => auds.iter().any(|a| a == client_id),
        _ => false,
    };
    if !for_us {
        return Err("ID token is for another client".into());
    }
    // A minute of leeway for clock drift
    if claims["exp"].as_u64().is_none_or(|exp| exp + 60 < now) {
        return Err("ID token expired".into());
    }
    if claims["nonce"] != nonce {
        return Err("ID token is from another sign-in".into());
    }
    if claims["email_verified"] == false {
        return Err("the provider hasn't verified this email".into());
    }
    claims["email"]
        .as_str()
        .filter(|e| !e.is_empty())
        .map(str::to_lowercase)
        .ok_or_else(|| "no `email` claim: have the identity provider include it".into())
}

#[cfg(test)]
mod tests {
    use axum::{Form, Json, Router, routing::get, routing::post};
    use serde_json::json;

    use super::*;

    fn id_token(claims: &Value) -> String {
        let b64 = |v: &Value| URL_SAFE_NO_PAD.encode(v.to_string());
        format!("{}.{}.sig", b64(&json!({ "alg": "RS256" })), b64(claims))
    }

    fn claims() -> Value {
        json!({ "iss": "https://idp.test", "aud": "client-1", "exp": 2_000, "nonce": "n1",
                "email": "Ada@Example.com", "email_verified": true })
    }

    #[test]
    fn checks_every_id_token_claim() {
        let check =
            |c: Value| email_from(&id_token(&c), "https://idp.test", "client-1", "n1", 1_000);
        assert_eq!(check(claims()).unwrap(), "ada@example.com");

        let with = |k: &str, v: Value| {
            let mut c = claims();
            c[k] = v;
            c
        };
        // Entra leaves out email_verified; an `aud` list is fine if it includes us
        let mut entra = claims();
        entra.as_object_mut().unwrap().remove("email_verified");
        assert!(check(entra).is_ok());
        assert!(check(with("aud", json!(["other", "client-1"]))).is_ok());
        assert!(
            check(with("exp", json!(1_000 - 30))).is_ok(),
            "within the leeway"
        );

        for bad in [
            with("iss", json!("https://evil.test")),
            with("aud", json!("client-2")),
            with("exp", json!(1_000 - 61)),
            with("nonce", json!("n2")),
            with("email_verified", json!(false)),
            with("email", json!("")),
        ] {
            assert!(check(bad.clone()).is_err(), "{bad} should be refused");
        }
        assert!(email_from("not-a-jwt", "https://idp.test", "client-1", "n1", 1_000).is_err());
    }

    #[test]
    fn attempt_survives_the_cookie_and_next_stays_on_site() {
        let a = Attempt {
            state: "s".into(),
            nonce: "n".into(),
            verifier: "v".into(),
            next: "/keys?tab=1".into(),
        };
        let cookie = a.cookie(true);
        assert!(cookie.contains("; HttpOnly; SameSite=Lax") && cookie.ends_with("; Secure"));
        let mut headers = HeaderMap::new();
        let value = format!("other=1; {}", cookie.split(';').next().unwrap());
        headers.insert(header::COOKIE, value.parse().unwrap());
        let back = Attempt::from_headers(&headers).unwrap();
        assert_eq!(
            (back.state, back.nonce, back.verifier),
            ("s".into(), "n".into(), "v".into())
        );
        assert_eq!(back.next, "/keys?tab=1");

        for bad in ["https://evil.test", "//evil.test", "/\\evil.test", ""] {
            assert_eq!(safe_next(bad), "/");
        }
    }

    /// A fake identity provider whose token endpoint takes the secret only in the form
    async fn fake_idp() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let issuer = base.clone();
        let app = Router::new()
            .route(
                "/.well-known/openid-configuration",
                get(move || async move {
                    Json(json!({ "issuer": issuer, "authorization_endpoint": format!("{issuer}/authorize"),
                                 "token_endpoint": format!("{issuer}/token") }))
                }),
            )
            .route(
                "/token",
                post(|headers: HeaderMap, Form(f): Form<std::collections::HashMap<String, String>>| async move {
                    if headers.contains_key(header::AUTHORIZATION) || f.get("client_secret").map(String::as_str) != Some("secret") {
                        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "invalid_client" })));
                    }
                    // The test's code is "<challenge sent at the start>~<ID token to hand back>"
                    let (sent, id_token) = f["code"].split_once('~').unwrap();
                    if challenge(&f["code_verifier"]) != sent {
                        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid_grant" })));
                    }
                    (StatusCode::OK, Json(json!({ "id_token": id_token })))
                }),
            );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        base
    }

    #[tokio::test]
    async fn signs_in_through_the_provider() {
        let idp = fake_idp().await;
        let sso = Sso::new(
            idp.clone(),
            "client-1".into(),
            "secret".into(),
            "https://app.test/cb".into(),
        );

        let (url, attempt) = sso.start("/keys").await.unwrap();
        let url = Url::parse(&url).unwrap();
        assert_eq!(
            url.as_str().split('?').next(),
            Some(format!("{idp}/authorize").as_str())
        );
        let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(q["client_id"], "client-1");
        assert_eq!(q["redirect_uri"], "https://app.test/cb");
        assert_eq!(
            (q["state"].as_str(), q["nonce"].as_str()),
            (attempt.state.as_str(), attempt.nonce.as_str())
        );
        assert_eq!(q["code_challenge"], challenge(&attempt.verifier));
        assert_eq!(attempt.next, "/keys");

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let token = id_token(&json!({ "iss": idp, "aud": "client-1", "exp": now + 300,
                                      "nonce": attempt.nonce, "email": "ada@example.com" }));
        let code = format!("{}~{token}", q["code_challenge"]);
        assert_eq!(
            sso.finish(&code, &attempt).await.unwrap(),
            "ada@example.com"
        );

        // Basic was refused (invalid_client), the form worked; a wrong verifier fails
        let wrong = Attempt {
            verifier: "other".into(),
            ..attempt
        };
        assert!(sso.finish(&code, &wrong).await.is_err());
    }
}
