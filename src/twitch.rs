//! Twitch: sign in with the Device Code flow (the app shows a code, you approve it in the browser),
//! then read the channel's chat and events (follows, subs, bits, raids…) over an EventSub WebSocket and ask every half a minute how many
//! watch and who is in the chat. Everything lands in `chat::Feed`.
//!
//! One background thread does everything: sign in (or reuse/refresh the saved token), connect,
//! subscribe within the 10 s window after `session_welcome`, read until stopped. A
//! `session_reconnect` moves to the new URL without losing the subscription; a lost connection (no
//! message within the keepalive timeout) reconnects and subscribes again.
//!
//! The tokens are kept in %APPDATA%\GameProjector\twitch.dat, encrypted with DPAPI (only this
//! Windows user can read them).

use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use crate::chat::{self, Feed};
use crate::song::Orders;

/// The owner's app "GMark Game Projector" (dev.twitch.tv/console, a Public client): an identifier,
/// not a secret. Public clients have no secret.
const CLIENT_ID: &str = "om4omgf5f7ycfs93ewc05o2zybut5g";

/// Read the chat; see who is in it; follows, subs, bits, channel points (raids need none).
const SCOPES: &str =
    "user:read:chat moderator:read:chatters moderator:read:followers channel:read:subscriptions bits:read channel:read:redemptions";

const HELIX: &str = "https://api.twitch.tv/helix";
/// How often to ask for the viewer count and the people in the chat.
const POLL: Duration = Duration::from_secs(30);

const EVENTSUB_URL: &str = "wss://eventsub.wss.twitch.tv/ws?keepalive_timeout_seconds=10";
/// Twitch sends a keepalive at least this often (seconds) when nothing else happens.
const KEEPALIVE: u64 = 10;
/// Channel points: what we call them in the status, and Twitch's event.
const POINTS: &str = "taškai";
const REDEMPTION: &str = "channel.channel_points_custom_reward_redemption.add";

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Off,
    /// Waiting for you to approve the code in the browser.
    Code {
        user_code: String,
        uri: String,
    },
    Connecting,
    Live {
        login: String,
        /// Why the viewer count or the people may be out of date, or which events won't come.
        problem: Option<String>,
    },
    /// Trying again shortly.
    Error(String),
}

pub struct Twitch {
    pub feed: Arc<Feed>,
    /// Channel points purchases, for the stream PC (`song`).
    pub orders: Arc<Orders>,
    pub phase: Mutex<Phase>,
    pub stop: AtomicBool,
    pub running: AtomicBool,
}

impl Default for Twitch {
    fn default() -> Self {
        Twitch {
            feed: Arc::default(),
            orders: Arc::default(),
            phase: Mutex::new(Phase::Off),
            stop: AtomicBool::new(false),
            running: AtomicBool::new(false),
        }
    }
}

impl Twitch {
    pub fn phase(&self) -> Phase {
        self.phase.lock().map(|p| p.clone()).unwrap_or(Phase::Off)
    }

    fn set(&self, p: Phase, ui: &eframe::egui::Context) {
        if let Ok(mut ph) = self.phase.lock() {
            *ph = p;
        }
        ui.request_repaint();
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Tokens {
    client_id: String,
    /// What was approved: when `SCOPES` changes, sign in again.
    #[serde(default)]
    scopes: String,
    access: String,
    refresh: String,
}

/// Who the token belongs to.
struct Me {
    id: String,
    login: String,
}

type Res<T> = Result<T, String>;

pub fn spawn(tw: Arc<Twitch>, ui: eframe::egui::Context) -> Option<JoinHandle<()>> {
    tw.stop.store(false, Ordering::SeqCst);
    tw.running.store(true, Ordering::SeqCst);
    let thread = std::thread::Builder::new().name("twitch".into()).spawn(move || {
        run(&tw, &ui);
        tw.feed.clear();
        tw.set(Phase::Off, &ui);
        tw.running.store(false, Ordering::SeqCst);
    });
    thread.ok()
}

/// Forget the saved sign-in.
pub fn sign_out() {
    if let Some(p) = token_path() {
        let _ = std::fs::remove_file(p);
    }
}

/// Sleep in small steps; false when asked to stop.
fn nap(tw: &Twitch, secs: f32) -> bool {
    let until = Instant::now() + Duration::from_secs_f32(secs);
    while Instant::now() < until {
        if tw.stop.load(Ordering::SeqCst) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    !tw.stop.load(Ordering::SeqCst)
}

fn run(tw: &Twitch, ui: &eframe::egui::Context) {
    let http = agent();
    let mut tokens = load_tokens().filter(|t| t.client_id == CLIENT_ID && t.scopes == SCOPES);
    let mut wait = 2.0f32;
    while !tw.stop.load(Ordering::SeqCst) {
        tw.set(Phase::Connecting, ui);
        let result = sign_in(&http, &mut tokens, tw, ui).and_then(|me| session(&http, &mut tokens, &me, tw, ui));
        tw.orders.live.store(false, Ordering::SeqCst);
        match result {
            Ok(()) => break,
            Err(e) => {
                tw.set(Phase::Error(format!("{e} – bandau iš naujo")), ui);
                if !nap(tw, wait) {
                    break;
                }
                wait = (wait * 2.0).min(60.0);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// HTTP

fn agent() -> ureq::Agent {
    use ureq::tls::{TlsConfig, TlsProvider};
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).build())
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into()
}

fn reply(r: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Res<(u16, Value)> {
    let r = r.map_err(|e| format!("Twitch nepasiekiamas: {e}"))?;
    let status = r.status().as_u16();
    let body = r.into_body().read_json::<Value>().unwrap_or(Value::Null);
    Ok((status, body))
}

fn post_form(http: &ureq::Agent, url: &str, form: &[(&str, &str)]) -> Res<(u16, Value)> {
    reply(http.post(url).send_form(form.iter().copied()))
}

fn message_of(v: &Value) -> String {
    v.get("message").and_then(|m| m.as_str()).unwrap_or("nežinoma klaida").to_string()
}

// ---------------------------------------------------------------------------------------------
// Sign-in

/// A valid token and whose it is: the saved one, refreshed if it expired, else a new sign-in.
fn sign_in(http: &ureq::Agent, tokens: &mut Option<Tokens>, tw: &Twitch, ui: &eframe::egui::Context) -> Res<Me> {
    if let Some(t) = tokens.as_ref() {
        if let Some(me) = validate(http, &t.access)? {
            return Ok(me);
        }
        if let Ok(fresh) = refresh(http, &t.refresh) {
            save_tokens(&fresh);
            *tokens = Some(fresh);
            if let Some(me) = tokens.as_ref().map(|t| validate(http, &t.access)).transpose()?.flatten() {
                return Ok(me);
            }
        }
        *tokens = None;
    }
    let fresh = device_flow(http, tw, ui)?;
    save_tokens(&fresh);
    let me = validate(http, &fresh.access)?.ok_or("Twitch atmetė naują prisijungimą")?;
    *tokens = Some(fresh);
    tw.set(Phase::Connecting, ui);
    Ok(me)
}

/// `None` when the token is no longer valid.
fn validate(http: &ureq::Agent, access: &str) -> Res<Option<Me>> {
    let (status, v) = reply(
        http.get("https://id.twitch.tv/oauth2/validate")
            .header("Authorization", format!("OAuth {access}"))
            .call(),
    )?;
    if status == 401 {
        return Ok(None);
    }
    if status != 200 {
        return Err(format!("validate: {}", message_of(&v)));
    }
    let id = v.get("user_id").and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let login = v.get("login").and_then(|x| x.as_str()).unwrap_or_default().to_string();
    Ok(Some(Me { id, login }))
}

fn tokens_from(v: &Value) -> Res<Tokens> {
    let access = v.get("access_token").and_then(|x| x.as_str()).ok_or("nėra access_token")?;
    let refresh = v.get("refresh_token").and_then(|x| x.as_str()).unwrap_or_default();
    Ok(Tokens {
        client_id: CLIENT_ID.into(),
        scopes: SCOPES.into(),
        access: access.into(),
        refresh: refresh.into(),
    })
}

fn refresh(http: &ureq::Agent, refresh_token: &str) -> Res<Tokens> {
    if refresh_token.is_empty() {
        return Err("nėra refresh token".into());
    }
    let (status, v) = post_form(
        http,
        "https://id.twitch.tv/oauth2/token",
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", CLIENT_ID),
        ],
    )?;
    if status != 200 {
        return Err(format!("refresh: {}", message_of(&v)));
    }
    tokens_from(&v)
}

/// Device Code Grant: show the code, open the browser, poll until approved.
fn device_flow(http: &ureq::Agent, tw: &Twitch, ui: &eframe::egui::Context) -> Res<Tokens> {
    let (status, v) = post_form(
        http,
        "https://id.twitch.tv/oauth2/device",
        &[("client_id", CLIENT_ID), ("scopes", SCOPES)],
    )?;
    if status != 200 {
        return Err(format!(
            "Prisijungimas: {} (ar programėlė dar yra dev.twitch.tv/console?)",
            message_of(&v)
        ));
    }
    let device_code = v.get("device_code").and_then(|x| x.as_str()).ok_or("nėra device_code")?.to_string();
    let user_code = v.get("user_code").and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let uri = v
        .get("verification_uri")
        .and_then(|x| x.as_str())
        // Opened in the browser: only ever a Twitch page.
        .filter(|u| u.starts_with("https://www.twitch.tv/"))
        .unwrap_or("https://www.twitch.tv/activate")
        .to_string();
    let mut interval = v.get("interval").and_then(|x| x.as_u64()).unwrap_or(5).max(1) as f32;
    let deadline = Instant::now() + Duration::from_secs(v.get("expires_in").and_then(|x| x.as_u64()).unwrap_or(1800));
    crate::sys::open_url(&uri);
    tw.set(Phase::Code { user_code, uri }, ui);

    while Instant::now() < deadline {
        if !nap(tw, interval) {
            return Err("Atšaukta".into());
        }
        let (status, v) = post_form(
            http,
            "https://id.twitch.tv/oauth2/token",
            &[
                ("client_id", CLIENT_ID),
                ("scopes", SCOPES),
                ("device_code", &device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ],
        )?;
        if status == 200 {
            return tokens_from(&v);
        }
        match message_of(&v).as_str() {
            "authorization_pending" => {}
            "slow_down" => interval += 5.0,
            other => return Err(format!("Prisijungimas nepavyko: {other}")),
        }
    }
    Err("Kodas nebegalioja – prisijunk iš naujo".into())
}

// ---------------------------------------------------------------------------------------------
// EventSub

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

fn connect(url: &str) -> Res<Socket> {
    let (ws, _) = tungstenite::connect(url).map_err(|e| format!("EventSub: {e}"))?;
    // No message within the keepalive timeout (plus slack) means the connection is gone.
    let timeout = Some(Duration::from_secs(KEEPALIVE + 5));
    match ws.get_ref() {
        MaybeTlsStream::Plain(s) => {
            let _ = s.set_read_timeout(timeout);
        }
        MaybeTlsStream::NativeTls(s) => {
            let _ = s.get_ref().set_read_timeout(timeout);
        }
        _ => {}
    }
    Ok(ws)
}

/// The next JSON message (answering pings on the way).
fn next(ws: &mut Socket) -> Res<Value> {
    loop {
        match ws.read() {
            Ok(Message::Text(t)) => return serde_json::from_str(t.as_str()).map_err(|e| format!("EventSub JSON: {e}")),
            Ok(Message::Close(c)) => {
                return Err(format!(
                    "EventSub uždarė ryšį ({})",
                    c.map(|c| c.code.to_string()).unwrap_or_default()
                ));
            }
            Ok(_) => continue,
            Err(e) => return Err(format!("Ryšys su EventSub nutrūko: {e}")),
        }
    }
}

fn message_type(v: &Value) -> &str {
    v.pointer("/metadata/message_type").and_then(|x| x.as_str()).unwrap_or_default()
}

/// Wait for `session_welcome`; returns the session id.
fn welcome(ws: &mut Socket) -> Res<String> {
    let v = next(ws)?;
    if message_type(&v) != "session_welcome" {
        return Err(format!("EventSub: tikėjausi welcome, gavau {}", message_type(&v)));
    }
    v.pointer("/payload/session/id")
        .and_then(|x| x.as_str())
        .map(String::from)
        .ok_or_else(|| "EventSub: nėra session id".into())
}

/// Call the Twitch API as the signed-in user: GET, or POST with `body`. A 401 refreshes the token
/// once and retries.
fn helix(http: &ureq::Agent, tokens: &mut Option<Tokens>, path: &str, body: Option<&Value>) -> Res<Value> {
    let mut retried = false;
    loop {
        let (access, refresh_token) = tokens.as_ref().map(|t| (t.access.clone(), t.refresh.clone())).unwrap_or_default();
        let url = format!("{HELIX}{path}");
        let bearer = format!("Bearer {access}");
        let (status, v) = match body {
            Some(b) => reply(
                http.post(url)
                    .header("Authorization", bearer)
                    .header("Client-Id", CLIENT_ID)
                    .send_json(b),
            ),
            None => reply(http.get(url).header("Authorization", bearer).header("Client-Id", CLIENT_ID).call()),
        }?;
        match status {
            200..=299 => return Ok(v),
            401 if !retried => {
                let fresh = refresh(http, &refresh_token)?;
                save_tokens(&fresh);
                *tokens = Some(fresh);
                retried = true;
            }
            _ => return Err(format!("Twitch ({status}): {}", message_of(&v))),
        }
    }
}

/// The chat and the events go to this session. Fails without the chat; events that can't be had
/// are returned (channel points, for one, need an Affiliate channel).
fn subscribe(http: &ureq::Agent, tokens: &mut Option<Tokens>, me: &Me, session_id: &str) -> Res<Vec<&'static str>> {
    let id = &me.id;
    let mut add = |kind: &str, version: &str, condition: Value| {
        let body = json!({
            "type": kind,
            "version": version,
            "condition": condition,
            "transport": { "method": "websocket", "session_id": session_id },
        });
        helix(http, tokens, "/eventsub/subscriptions", Some(&body))
    };
    add("channel.chat.message", "1", json!({ "broadcaster_user_id": id, "user_id": id }))?;
    let own = json!({ "broadcaster_user_id": id });
    let events = [
        (
            "follow",
            "channel.follow",
            "2",
            json!({ "broadcaster_user_id": id, "moderator_user_id": id }),
        ),
        ("sub", "channel.subscribe", "1", own.clone()),
        ("resub", "channel.subscription.message", "1", own.clone()),
        ("gift", "channel.subscription.gift", "1", own.clone()),
        ("bits", "channel.cheer", "1", own.clone()),
        ("raid", "channel.raid", "1", json!({ "to_broadcaster_user_id": id })),
        (POINTS, REDEMPTION, "1", own),
    ];
    Ok(events
        .into_iter()
        .filter_map(|(name, kind, version, condition)| add(kind, version, condition).err().map(|_| name))
        .collect())
}

/// Ask for the viewer count and who is in the chat.
fn poll(http: &ureq::Agent, tokens: &mut Option<Tokens>, me: &Me, feed: &Feed) -> Res<()> {
    let id = &me.id;
    let v = helix(http, tokens, &format!("/streams?user_id={id}"), None)?;
    feed.set_viewers(v.pointer("/data/0/viewer_count").and_then(|n| n.as_u64()));
    let v = helix(
        http,
        tokens,
        &format!("/chat/chatters?broadcaster_id={id}&moderator_id={id}&first=1000"),
        None,
    )?;
    let people = v.get("data").and_then(|d| d.as_array()).map(Vec::as_slice).unwrap_or_default();
    feed.set_people(
        people
            .iter()
            .filter(|p| p.get("user_id").and_then(|x| x.as_str()) != Some(id))
            .filter_map(|p| p.get("user_name")?.as_str().map(String::from))
            .collect(),
    );
    Ok(())
}

/// One EventSub session until stopped (Ok) or broken (Err: the caller reconnects).
fn session(http: &ureq::Agent, tokens: &mut Option<Tokens>, me: &Me, tw: &Twitch, ui: &eframe::egui::Context) -> Res<()> {
    let mut ws = connect(EVENTSUB_URL)?;
    let session_id = welcome(&mut ws)?;
    let missing = subscribe(http, tokens, me, &session_id)?;
    tw.orders.live.store(!missing.contains(&POINTS), Ordering::SeqCst);
    let missing = (!missing.is_empty()).then(|| format!("Twitch neduoda: {}", missing.join(", ")));
    let mut polled: Option<Instant> = None;

    loop {
        if tw.stop.load(Ordering::SeqCst) {
            let _ = ws.close(None);
            return Ok(());
        }
        // Keepalives come every 10 s, so this is reached often enough.
        if polled.is_none_or(|t| t.elapsed() >= POLL) {
            let problem = poll(http, tokens, me, &tw.feed).err().or_else(|| missing.clone());
            tw.set(
                Phase::Live {
                    login: me.login.clone(),
                    problem,
                },
                ui,
            );
            polled = Some(Instant::now());
        }
        let v = next(&mut ws)?;
        match message_type(&v) {
            "notification" => {
                let kind = v.pointer("/payload/subscription/type").and_then(|x| x.as_str()).unwrap_or_default();
                if kind == REDEMPTION
                    && let Some(event) = v.pointer("/payload/event")
                {
                    tw.orders.add(event);
                }
                if let Some(line) = v.pointer("/payload/event").and_then(|e| chat::from_event(kind, e)) {
                    tw.feed.push(line);
                    ui.request_repaint();
                }
            }
            "session_reconnect" => {
                // Move to the new URL; subscriptions come along. Keep the old socket until the new
                // one says welcome.
                let url = v
                    .pointer("/payload/session/reconnect_url")
                    .and_then(|x| x.as_str())
                    .ok_or("reconnect be URL")?;
                let mut fresh = connect(url)?;
                welcome(&mut fresh)?;
                let _ = ws.close(None);
                ws = fresh;
            }
            "revocation" => {
                let why = v.pointer("/payload/subscription/status").and_then(|x| x.as_str()).unwrap_or("?");
                return Err(format!("Twitch atšaukė prenumeratą ({why})"));
            }
            _ => {} // session_keepalive
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Token storage (DPAPI)

fn token_path() -> Option<std::path::PathBuf> {
    Some(
        std::path::PathBuf::from(std::env::var_os("APPDATA")?)
            .join("GameProjector")
            .join("twitch.dat"),
    )
}

fn load_tokens() -> Option<Tokens> {
    let data = std::fs::read(token_path()?).ok()?;
    let plain = crate::sys::unprotect(&data)?;
    serde_json::from_slice(&plain).ok()
}

fn save_tokens(t: &Tokens) {
    let Some(path) = token_path() else { return };
    let Ok(plain) = serde_json::to_vec(t) else { return };
    let Some(data) = crate::sys::protect(&plain) else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, data);
}
