//! The provider. Discovery is fetched when first needed, so the app starts while the provider is down.
use crate::platform::config::{Config, Oidc};
use openidconnect::core::{CoreAuthenticationFlow, CoreClient};
use openidconnect::{
    AuthorizationCode, ClientId, ClientSecret, CsrfToken, IssuerUrl, Nonce, OAuth2TokenResponse, PkceCodeChallenge,
    PkceCodeVerifier, ProviderMetadataWithLogout, RedirectUrl, Scope, TokenResponse, reqwest,
};
use serde_json::{Map, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// After a failed discovery, this long before the next try.
const RETRY: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Provider {
    found: Mutex<(Option<Arc<ProviderMetadataWithLogout>>, Option<Instant>)>,
}

/// What a sign-in on its way to the provider must remember.
pub struct Authorization {
    pub url: String,
    pub state: String,
    pub nonce: String,
    pub verifier: String,
}

pub struct Identified {
    /// Claims of the ID token, with those of the user-info endpoint over them.
    pub claims: Map<String, Value>,
    pub id_token: String,
}

fn http() -> Result<reqwest::Client, String> {
    reqwest::ClientBuilder::new()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())
}

fn redirect_uri(config: &Config) -> Result<RedirectUrl, String> {
    RedirectUrl::new(format!("{}/login/oauth2/code/oidc", config.base_url())).map_err(|e| e.to_string())
}

macro_rules! client {
    ($provider:expr, $oidc:expr, $config:expr) => {
        CoreClient::from_provider_metadata(
            (*$provider).clone(),
            ClientId::new($oidc.client_id.clone()),
            Some(ClientSecret::new($oidc.client_secret.clone())),
        )
        .set_redirect_uri(redirect_uri($config)?)
    };
}

impl Provider {
    pub async fn metadata(&self, oidc: &Oidc) -> Result<Arc<ProviderMetadataWithLogout>, String> {
        let mut found = self.found.lock().await;
        if let Some(metadata) = &found.0 {
            return Ok(metadata.clone());
        }
        if found.1.is_some_and(|at| at.elapsed() < RETRY) {
            return Err("the provider did not answer a moment ago".into());
        }
        let issuer = IssuerUrl::new(oidc.issuer.clone()).map_err(|e| e.to_string())?;
        match ProviderMetadataWithLogout::discover_async(issuer, &http()?).await {
            Ok(metadata) => {
                let metadata = Arc::new(metadata);
                *found = (Some(metadata.clone()), None);
                Ok(metadata)
            }
            Err(e) => {
                found.1 = Some(Instant::now());
                Err(format!("discovery failed: {e}"))
            }
        }
    }

    /// Read again next time: the provider may have changed its keys.
    async fn forget(&self) {
        *self.found.lock().await = (None, None);
    }

    pub async fn authorization(&self, config: &Config, oidc: &Oidc) -> Result<Authorization, String> {
        let provider = self.metadata(oidc).await?;
        let client = client!(provider, oidc, config);
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let mut request = client.authorize_url(
            CoreAuthenticationFlow::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        );
        for scope in oidc.scopes.iter().filter(|s| *s != "openid") {
            request = request.add_scope(Scope::new(scope.clone()));
        }
        let (url, state, nonce) = request.set_pkce_challenge(challenge).url();
        Ok(Authorization {
            url: url.to_string(),
            state: state.secret().clone(),
            nonce: nonce.secret().clone(),
            verifier: verifier.secret().clone(),
        })
    }

    /// Exchanges the code and verifies the ID token.
    pub async fn identify(
        &self,
        config: &Config,
        oidc: &Oidc,
        code: String,
        nonce: String,
        verifier: String,
    ) -> Result<Identified, String> {
        let provider = self.metadata(oidc).await?;
        let client = client!(provider, oidc, config);
        let http = http()?;
        let tokens = client
            .exchange_code(AuthorizationCode::new(code))
            .map_err(|e| e.to_string())?
            .set_pkce_verifier(PkceCodeVerifier::new(verifier))
            .request_async(&http)
            .await
            .map_err(|e| format!("code exchange failed: {e}"))?;
        let id_token = tokens.id_token().ok_or("no ID token")?;
        let subject = match id_token.claims(&client.id_token_verifier(), &Nonce::new(nonce)) {
            Ok(claims) => claims.subject().as_str().to_string(),
            Err(e) => {
                self.forget().await;
                return Err(format!("ID token refused: {e}"));
            }
        };
        let raw = id_token.to_string();
        // verified just above; read again for the claims whose names are configurable
        let mut claims = payload(&raw).ok_or("ID token cannot be read")?;
        if let Some(endpoint) = provider.userinfo_endpoint() {
            let response = http
                .get(endpoint.url().as_str())
                .bearer_auth(tokens.access_token().secret())
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(|e| format!("user info failed: {e}"))?;
            let body = response.bytes().await.map_err(|e| format!("user info failed: {e}"))?;
            let info: Map<String, Value> = serde_json::from_slice(&body).map_err(|e| format!("user info failed: {e}"))?;
            if info.get("sub").and_then(Value::as_str) != Some(subject.as_str()) {
                return Err("user info is about someone else".into());
            }
            claims.extend(info);
        }
        Ok(Identified { claims, id_token: raw })
    }

    /// Where to send a signed-out browser so that the provider signs out too; `None` when it cannot.
    pub async fn end_session_url(&self, config: &Config, oidc: &Oidc, id_token: &str) -> Option<String> {
        let provider = self.metadata(oidc).await.ok()?;
        let mut url = provider.additional_metadata().end_session_endpoint.as_ref()?.url().clone();
        url.query_pairs_mut()
            .append_pair("id_token_hint", id_token)
            .append_pair("post_logout_redirect_uri", &format!("{}/", config.base_url()));
        Some(url.to_string())
    }
}

fn payload(jwt: &str) -> Option<Map<String, Value>> {
    use base64::Engine;
    let part = jwt.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(part).ok()?;
    serde_json::from_slice(&bytes).ok()
}
