//! Outgoing mail: the few messages that matter (an address to verify, a
//! way back in, a new passkey, an address changed, an invitation), sent
//! through JMAP (RFC 8620, RFC 8621) to the mail server the operator
//! runs. No third-party service; no mail at all when none is configured,
//! and then nothing that needs one is offered.
//!
//! [`Mailer`] is the seam another transport would plug into; [`Jmap`] is
//! the one there is. For one message it:
//! 1. discovers the session (`/.well-known/jmap`, one redirect followed,
//!    on the same origin only), its `apiUrl` and the account that holds
//!    `urn:ietf:params:jmap:submission`;
//! 2. finds, in one request, the identity whose address is the configured
//!    From, and the account's Drafts mailbox (RFC 8621 wants an Email in a
//!    mailbox; Drafts is where an unsent message belongs);
//! 3. in one request, creates the Email in Drafts and an EmailSubmission
//!    for it, with `onSuccessDestroyEmail`: the server keeps no copy once
//!    it is on its way.
//!
//! The session and the identity are cached, and dropped when a response
//! names another `sessionState`, or the server refuses the credentials.
//! Authentication is Stalwart's two non-interactive ones: an API key as
//! a Bearer token (preferred: scoped and revocable on its own), or an
//! app password over Basic. Bodies and secrets are never logged.

use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

use axum::http::{HeaderValue, Method, Request, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use serde_json::{Value, json};

/// One message, in both its forms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub html: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailError {
    /// The session could not be had (unreachable, not JMAP, refused).
    Unavailable(String),
    /// No identity of the account sends as the configured From.
    NoIdentity,
    /// The server refused the message or its submission (its error type).
    Rejected(String),
    /// Too much, too fast: the server said so. Try again later.
    RateLimited,
    TimedOut,
}

impl std::fmt::Display for MailError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MailError::Unavailable(why) => write!(f, "mail server unavailable: {why}"),
            MailError::NoIdentity => write!(f, "no identity sends as the configured From address"),
            MailError::Rejected(why) => write!(f, "message refused: {why}"),
            MailError::RateLimited => write!(f, "the mail server asks to slow down"),
            MailError::TimedOut => write!(f, "the mail server did not answer in time"),
        }
    }
}

pub type Sending<'a> = Pin<Box<dyn Future<Output = Result<(), MailError>> + Send + 'a>>;

/// What sends a message. One implementation today: [`Jmap`].
pub trait Mailer: Send + Sync {
    fn send<'a>(&'a self, message: &'a Message) -> Sending<'a>;
}

#[derive(Clone)]
pub enum Credentials {
    /// `Authorization: Bearer` (a Stalwart API key, an access token).
    Bearer(String),
    /// `Authorization: Basic` (an account name and an app password).
    Basic { user: String, password: String },
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Credentials::Bearer(_) => "Bearer(…)",
            Credentials::Basic { .. } => "Basic(…)",
        })
    }
}

#[derive(Clone, Debug)]
struct Session {
    api_url: String,
    account: String,
    state: String,
    identity: String,
    drafts: String,
}

type Client = hyper_util::client::legacy::Client<
    hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>,
    Full<Bytes>,
>;

pub struct Jmap {
    /// The server's origin, `https://mail.example.org`.
    url: String,
    credentials: Credentials,
    from: String,
    timeout: Duration,
    client: Client,
    session: Mutex<Option<Session>>,
}

const CORE: &str = "urn:ietf:params:jmap:core";
const MAIL: &str = "urn:ietf:params:jmap:mail";
const SUBMISSION: &str = "urn:ietf:params:jmap:submission";

impl Jmap {
    pub fn new(url: &str, credentials: Credentials, from: &str) -> Result<Self, String> {
        let url = url.trim_end_matches('/').to_string();
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(format!(
                "--jmap-url {url}: an http(s) origin, like https://mail.example.org"
            ));
        }
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_native_roots()
            .map_err(|e| format!("no trust roots for TLS: {e}"))?
            .https_or_http()
            .enable_http1()
            .build();
        let client =
            hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
                .build(https);
        Ok(Self {
            url,
            credentials,
            from: from.to_string(),
            timeout: Duration::from_secs(20),
            client,
            session: Mutex::new(None),
        })
    }

    /// The same, with a shorter patience (tests).
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn authorization(&self) -> HeaderValue {
        let value = match &self.credentials {
            Credentials::Bearer(token) => format!("Bearer {token}"),
            Credentials::Basic { user, password } => {
                format!("Basic {}", base64(format!("{user}:{password}").as_bytes()))
            }
        };
        let mut v = HeaderValue::from_str(&value).unwrap_or(HeaderValue::from_static(""));
        v.set_sensitive(true);
        v
    }

    async fn exchange(
        &self,
        method: Method,
        url: &str,
        body: Option<Value>,
    ) -> Result<(StatusCode, Option<String>, Value), MailError> {
        let mut req = Request::builder()
            .method(method)
            .uri(url)
            .header(header::AUTHORIZATION, self.authorization())
            .header(header::ACCEPT, "application/json");
        let bytes = match body {
            Some(b) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Bytes::from(serde_json::to_vec(&b).expect("json"))
            }
            None => Bytes::new(),
        };
        let req = req
            .body(Full::new(bytes))
            .map_err(|_| MailError::Unavailable("bad url".into()))?;
        let exchange = async {
            let resp = self.client.request(req).await.map_err(|e| {
                MailError::Unavailable(
                    if e.is_connect() {
                        "connection refused"
                    } else {
                        "transport error"
                    }
                    .to_string(),
                )
            })?;
            let status = resp.status();
            let location = resp
                .headers()
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let body = resp
                .into_body()
                .collect()
                .await
                .map_err(|_| MailError::Unavailable("body cut".into()))?
                .to_bytes();
            let json = serde_json::from_slice(&body).unwrap_or(Value::Null);
            Ok((status, location, json))
        };
        tokio::time::timeout(self.timeout, exchange)
            .await
            .map_err(|_| MailError::TimedOut)?
    }

    fn check_status(status: StatusCode) -> Result<(), MailError> {
        match status {
            s if s.is_success() => Ok(()),
            StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE => {
                Err(MailError::RateLimited)
            }
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                Err(MailError::Unavailable("credentials refused".into()))
            }
            s => Err(MailError::Unavailable(format!("http {}", s.as_u16()))),
        }
    }

    /// The session, its account, the identity and the Drafts mailbox.
    async fn discover(&self) -> Result<Session, MailError> {
        if let Some(s) = self.session.lock().expect("jmap lock").clone() {
            return Ok(s);
        }
        let mut url = format!("{}/.well-known/jmap", self.url);
        let mut answer = self.exchange(Method::GET, &url, None).await?;
        if answer.0.is_redirection() {
            let to = answer.1.clone().unwrap_or_default();
            url = if to.starts_with('/') {
                format!("{}{to}", self.url)
            } else {
                to
            };
            if !url.starts_with(&format!("{}/", self.url)) {
                return Err(MailError::Unavailable(
                    "session moved to another origin".into(),
                ));
            }
            answer = self.exchange(Method::GET, &url, None).await?;
        }
        let (status, _, session) = answer;
        Self::check_status(status)?;
        let api_url = session["apiUrl"]
            .as_str()
            .ok_or_else(|| MailError::Unavailable("not a JMAP session".into()))?;
        // the API may be named relative to the server
        let api_url = if api_url.starts_with('/') {
            format!("{}{api_url}", self.url)
        } else {
            api_url.to_string()
        };
        let account = session["primaryAccounts"][SUBMISSION]
            .as_str()
            .or(session["primaryAccounts"][MAIL].as_str())
            .ok_or_else(|| MailError::Unavailable("no account may submit mail".into()))?
            .to_string();
        let state = session["state"].as_str().unwrap_or_default().to_string();

        let request = json!({
            "using": [CORE, MAIL, SUBMISSION],
            "methodCalls": [
                ["Identity/get", { "accountId": account, "ids": null }, "i"],
                ["Mailbox/query", { "accountId": account, "filter": { "role": "drafts" } }, "m"]
            ]
        });
        let (status, _, reply) = self.exchange(Method::POST, &api_url, Some(request)).await?;
        Self::check_status(status)?;
        Self::method_errors(&reply)?;
        let identity = Self::response(&reply, "i")
            .and_then(|r| r["list"].as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .find(|i| {
                i["email"]
                    .as_str()
                    .is_some_and(|e| e.eq_ignore_ascii_case(&self.from))
            })
            .and_then(|i| i["id"].as_str().map(str::to_string))
            .ok_or(MailError::NoIdentity)?;
        let drafts = Self::response(&reply, "m")
            .and_then(|r| r["ids"][0].as_str().map(str::to_string))
            .ok_or_else(|| MailError::Unavailable("the account has no Drafts mailbox".into()))?;
        let found = Session {
            api_url,
            account,
            state,
            identity,
            drafts,
        };
        *self.session.lock().expect("jmap lock") = Some(found.clone());
        Ok(found)
    }

    fn response<'a>(reply: &'a Value, tag: &str) -> Option<&'a Value> {
        reply["methodResponses"]
            .as_array()?
            .iter()
            .find(|r| r[2].as_str() == Some(tag) && r[0].as_str() != Some("error"))
            .map(|r| &r[1])
    }

    /// A request-level or method-level error, worded.
    fn method_errors(reply: &Value) -> Result<(), MailError> {
        // a request-level problem (RFC 8620 §3.6.1) comes as a problem document
        if let Some(kind) = reply["type"].as_str() {
            return Err(
                if kind.ends_with(":limit") || kind.contains("requestTooLarge") {
                    MailError::RateLimited
                } else {
                    MailError::Rejected(kind.rsplit(':').next().unwrap_or(kind).to_string())
                },
            );
        }
        for r in reply["methodResponses"].as_array().into_iter().flatten() {
            if r[0].as_str() == Some("error") {
                let kind = r[1]["type"].as_str().unwrap_or("serverFail");
                return Err(match kind {
                    "limit" | "rateLimit" | "tooManyRequests" | "requestTooLarge" => {
                        MailError::RateLimited
                    }
                    other => MailError::Rejected(other.to_string()),
                });
            }
        }
        Ok(())
    }

    fn forget_session(&self) {
        *self.session.lock().expect("jmap lock") = None;
    }

    async fn submit(&self, message: &Message) -> Result<(), MailError> {
        let s = self.discover().await?;
        let request = json!({
            "using": [CORE, MAIL, SUBMISSION],
            "methodCalls": [
                ["Email/set", {
                    "accountId": s.account,
                    "create": { "e": {
                        "mailboxIds": { (s.drafts.clone()): true },
                        "keywords": { "$draft": true, "$seen": true },
                        "from": [{ "email": self.from, "name": "Clapier" }],
                        "to": [{ "email": message.to }],
                        "subject": message.subject,
                        "textBody": [{ "partId": "t", "type": "text/plain" }],
                        "htmlBody": [{ "partId": "h", "type": "text/html" }],
                        "bodyValues": {
                            "t": { "value": message.text },
                            "h": { "value": message.html }
                        }
                    } }
                }, "0"],
                ["EmailSubmission/set", {
                    "accountId": s.account,
                    "create": { "s": { "emailId": "#e", "identityId": s.identity } },
                    "onSuccessDestroyEmail": ["#s"]
                }, "1"]
            ]
        });
        let (status, _, reply) = self
            .exchange(Method::POST, &s.api_url, Some(request))
            .await?;
        if matches!(
            status,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
        ) {
            self.forget_session();
        }
        Self::check_status(status)?;
        if reply["sessionState"]
            .as_str()
            .is_some_and(|state| state != s.state)
        {
            // the session changed (an identity, a mailbox, the API): asked again next time
            self.forget_session();
        }
        Self::method_errors(&reply)?;
        for (tag, what) in [("0", "e"), ("1", "s")] {
            let r = Self::response(&reply, tag)
                .ok_or_else(|| MailError::Rejected("no answer".into()))?;
            if let Some(err) = r["notCreated"].get(what) {
                let kind = err["type"].as_str().unwrap_or("notCreated");
                if kind == "invalidProperties" && tag == "0" {
                    // a mailbox or identity gone since: asked again next time
                    self.forget_session();
                }
                return Err(MailError::Rejected(kind.to_string()));
            }
        }
        Ok(())
    }
}

impl Mailer for Jmap {
    fn send<'a>(&'a self, message: &'a Message) -> Sending<'a> {
        Box::pin(self.submit(message))
    }
}

fn base64(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(A[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The messages, in the person's language. Plain text first; the HTML
/// part says the same with the link as a link.
pub mod words {
    use super::Message;

    fn escape(s: &str) -> String {
        clapier_pages::escape(s)
    }

    fn build(to: &str, subject: String, lines: &[String], link: Option<(&str, String)>) -> Message {
        let mut text = lines.join("\n\n");
        let mut html = String::from(
            "<!doctype html><html><body style=\"font-family:system-ui,sans-serif;line-height:1.5\">",
        );
        for l in lines {
            html.push_str(&format!("<p>{}</p>", escape(l)));
        }
        if let Some((url, label)) = link {
            text.push_str(&format!("\n\n{url}\n"));
            html.push_str(&format!(
                "<p><a href=\"{}\">{}</a></p>",
                escape(url),
                escape(&label)
            ));
        }
        text.push_str("\n\n-- \nClapier\n");
        html.push_str("<p style=\"color:#525a66\">Clapier</p></body></html>");
        Message {
            to: to.to_string(),
            subject,
            text,
            html,
        }
    }

    fn fr(locale: &str) -> bool {
        locale != "en"
    }

    pub fn verify(locale: &str, to: &str, login: &str, url: &str) -> Message {
        if fr(locale) {
            build(to, "Clapier : confirme ton adresse".into(), &[
                format!("Bonjour {login},"),
                "Pour confirmer que cette adresse est bien la tienne, ouvre le lien ci-dessous dans les 24 heures.".into(),
                "Si tu n’as rien demandé, ignore ce message : rien ne change.".into(),
            ], Some((url, "Confirmer mon adresse".into())))
        } else {
            build(
                to,
                "Clapier: confirm your address".into(),
                &[
                    format!("Hello {login},"),
                    "To confirm this address is yours, open the link below within 24 hours.".into(),
                    "If you asked for nothing, ignore this message: nothing changes.".into(),
                ],
                Some((url, "Confirm my address".into())),
            )
        }
    }

    pub fn recover(locale: &str, to: &str, login: &str, url: &str) -> Message {
        if fr(locale) {
            build(to, "Clapier : revenir dans ton compte".into(), &[
                format!("Bonjour {login},"),
                "Quelqu’un (toi, sans doute) a demandé à revenir dans ton compte. Ce lien sert une fois, pendant 30 minutes : il te laisse enregistrer une nouvelle clé d’accès. Tes anciennes clés seront retirées et tous tes appareils déconnectés.".into(),
                "Si ce n’est pas toi, ignore ce message : sans ce lien, personne n’entre.".into(),
            ], Some((url, "Revenir dans mon compte".into())))
        } else {
            build(to, "Clapier: back into your account".into(), &[
                format!("Hello {login},"),
                "Someone (you, most likely) asked to get back into your account. This link works once, for 30 minutes: it lets you register a new passkey. Your old passkeys will be removed and every device signed out.".into(),
                "If it was not you, ignore this message: without this link, nobody gets in.".into(),
            ], Some((url, "Back into my account".into())))
        }
    }

    pub fn passkey_added(locale: &str, to: &str, login: &str, name: &str, origin: &str) -> Message {
        if fr(locale) {
            build(to, "Clapier : nouvelle clé d’accès".into(), &[
                format!("Bonjour {login},"),
                format!("Une nouvelle clé d’accès, « {name} », vient d’être ajoutée à ton compte."),
                "Si ce n’est pas toi, ouvre Clapier, retire-la et déconnecte tous tes appareils ; sans accès, utilise un de tes codes de secours.".into(),
            ], Some((origin, "Ouvrir Clapier".into())))
        } else {
            build(to, "Clapier: a new passkey".into(), &[
                format!("Hello {login},"),
                format!("A new passkey, “{name}”, was just added to your account."),
                "If it was not you, open Clapier, remove it and sign out everywhere; locked out, use one of your recovery codes.".into(),
            ], Some((origin, "Open Clapier".into())))
        }
    }

    pub fn address_changed(locale: &str, to: &str, login: &str, new: &str) -> Message {
        if fr(locale) {
            build(to, "Clapier : ton adresse a changé".into(), &[
                format!("Bonjour {login},"),
                format!("L’adresse de ton compte devient {new}. Ce message part vers l’ancienne pour que tu le saches."),
                "Si ce n’est pas toi, ouvre Clapier et remets ton adresse, puis déconnecte tous tes appareils.".into(),
            ], None)
        } else {
            build(to, "Clapier: your address changed".into(), &[
                format!("Hello {login},"),
                format!("Your account's address becomes {new}. This message goes to the old one so that you know."),
                "If it was not you, open Clapier, set your address back, then sign out everywhere.".into(),
            ], None)
        }
    }

    pub fn invitation(locale: &str, to: &str, from: &str, household: &str, url: &str) -> Message {
        if fr(locale) {
            build(to, format!("Clapier : {from} t’invite"), &[
                "Bonjour,".into(),
                format!("{from} t’invite à rejoindre « {household} » sur Clapier : voir ses lapins, les faire danser, leur donner des sons."),
                "Le lien sert une fois et pendant 7 jours. Si tu ne connais pas cette personne, ignore ce message.".into(),
            ], Some((url, "Rejoindre".into())))
        } else {
            build(to, format!("Clapier: {from} invites you"), &[
                "Hello,".into(),
                format!("{from} invites you to join “{household}” on Clapier: see its rabbits, make them dance, give them sounds."),
                "The link works once, for 7 days. If you do not know this person, ignore this message.".into(),
            ], Some((url, "Join".into())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_credentials_are_base64() {
        assert_eq!(base64(b"lea:app_x"), "bGVhOmFwcF94");
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
    }

    #[test]
    fn messages_escape_and_carry_their_link() {
        let m = words::invitation(
            "en",
            "tom@example.org",
            "Léa <x>",
            "Chez Léa",
            "https://clapier.example/join#abc",
        );
        assert!(m.text.contains("https://clapier.example/join#abc"));
        assert!(m.html.contains("Léa &lt;x&gt;"));
        assert!(!m.html.contains("<x>"));
        let f = words::verify("fr", "lea@example.org", "Léa", "https://c/verify#t");
        assert!(f.subject.contains("confirme"));
    }

    #[test]
    fn secrets_do_not_print() {
        let c = Credentials::Bearer("API_secret".into());
        assert!(!format!("{c:?}").contains("secret"));
    }
}
