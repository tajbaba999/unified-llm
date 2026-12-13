//! Google access tokens for Vertex AI, minted from a service-account key (JSON) and cached
//! until a minute before they expire (Google's last an hour).

use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use reqwest::{Client, header};
use ring::{
    rand::SystemRandom,
    signature::{RSA_PKCS1_SHA256, RsaKeyPair},
};
use serde::Deserialize;
use serde_json::json;

use super::Failure;
use crate::error::LlmError;

const SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";

/// Access token and when to stop using it, by service account
static TOKENS: LazyLock<Mutex<HashMap<String, (String, Instant)>>> =
    LazyLock::new(Default::default);

#[derive(Deserialize)]
struct ServiceAccount {
    client_email: String,
    private_key: String,
    #[serde(default = "default_token_uri")]
    token_uri: String,
}

fn default_token_uri() -> String {
    "https://oauth2.googleapis.com/token".into()
}

#[derive(Deserialize)]
struct Token {
    access_token: String,
    expires_in: u64,
}

pub async fn access_token(http: &Client, key_json: &str) -> Result<String, Failure> {
    let bad_key = |why: &str| {
        Failure::fatal(LlmError::unavailable(format!(
            "The provider's service-account key is unusable ({why}): ask an admin to check it"
        )))
    };
    let key: ServiceAccount =
        serde_json::from_str(key_json).map_err(|_| bad_key("not a service-account JSON key"))?;
    let cached = TOKENS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key.client_email)
        .filter(|(_, until)| *until > Instant::now())
        .map(|(token, _)| token.clone());
    if let Some(token) = cached {
        return Ok(token);
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let jwt = assertion(&key, now).map_err(|e| bad_key(&e))?;
    let resp = http
        .post(&key.token_uri)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(format!(
            "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={jwt}"
        ))
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(Failure::network)?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        tracing::warn!(%status, "Google refused a token for {}: {body}", key.client_email);
        return Err(Failure {
            // Reads as the provider rejecting the gateway's credentials
            error: LlmError::from_upstream(401, ""),
            retryable: status.is_server_error(),
            retry_after: None,
            detail: Some(format!(
                "Google refused a token for {}: HTTP {status}: {body}",
                key.client_email
            )),
        });
    }
    let token: Token = resp.json().await.map_err(Failure::network)?;
    let until = Instant::now() + Duration::from_secs(token.expires_in.saturating_sub(60));
    TOKENS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key.client_email, (token.access_token.clone(), until));
    Ok(token.access_token)
}

/// The signed JWT that Google trades for an access token
fn assertion(key: &ServiceAccount, now: u64) -> Result<String, String> {
    let b64 = |bytes: &[u8]| URL_SAFE_NO_PAD.encode(bytes);
    let header = b64(br#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = json!({ "iss": key.client_email, "scope": SCOPE, "aud": key.token_uri,
                         "iat": now, "exp": now + 3600 });
    let message = format!("{header}.{}", b64(claims.to_string().as_bytes()));

    let pem: String = key
        .private_key
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .collect();
    let der = STANDARD
        .decode(pem.trim())
        .map_err(|_| "the private key isn't valid PEM")?;
    let pair = RsaKeyPair::from_pkcs8(&der).map_err(|e| format!("the private key: {e}"))?;
    let mut signature = vec![0; pair.public().modulus_len()];
    pair.sign(
        &RSA_PKCS1_SHA256,
        &SystemRandom::new(),
        message.as_bytes(),
        &mut signature,
    )
    .map_err(|_| "signing failed")?;
    Ok(format!("{message}.{}", b64(&signature)))
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use axum::{Router, routing::post};
    use ring::signature::{RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
    use serde_json::Value;

    use super::*;

    /// Made for this test only; it signs nothing anywhere else
    const KEY: &str = include_str!("testdata/throwaway-test-key.pem");

    #[tokio::test]
    async fn mints_a_signed_token_and_reuses_it() {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let app = Router::new().route(
            "/token",
            post(move |body: String| async move {
                count.fetch_add(1, Ordering::SeqCst);
                let jwt = body.split("assertion=").nth(1).unwrap().to_string();
                axum::Json(json!({ "access_token": jwt, "expires_in": 3600 }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let token_uri = format!("http://{}/token", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let key_json = json!({ "type": "service_account", "client_email": "gw@test.iam",
                               "private_key": KEY, "token_uri": token_uri })
        .to_string();
        let http = Client::new();
        // The fake server hands back the JWT it got, so the token is the assertion itself
        let jwt = access_token(&http, &key_json).await.ok().unwrap();
        let [_, claims, signature] = jwt.split('.').collect::<Vec<_>>()[..] else {
            panic!("a JWT has three parts: {jwt}");
        };
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
        assert_eq!(claims["iss"], "gw@test.iam");
        assert_eq!(claims["scope"], SCOPE);
        assert_eq!(claims["aud"], token_uri.as_str());

        // Signed with the key's RSA private key: its public half verifies the signature
        let pem: String = KEY.lines().filter(|l| !l.starts_with("-----")).collect();
        let pair = RsaKeyPair::from_pkcs8(&STANDARD.decode(pem).unwrap()).unwrap();
        let signed = jwt.rsplit_once('.').unwrap().0;
        UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, pair.public().as_ref())
            .verify(
                signed.as_bytes(),
                &URL_SAFE_NO_PAD.decode(signature).unwrap(),
            )
            .expect("a valid RS256 signature");

        // The second call is served from the cache
        assert_eq!(access_token(&http, &key_json).await.ok().unwrap(), jwt);
        assert_eq!(asked.load(Ordering::SeqCst), 1);

        let err = access_token(&http, "not json").await.err().unwrap();
        assert!(!err.retryable && err.error.message.contains("service-account"));
    }
}
