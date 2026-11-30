//! Throwaway test app for the `swi-portal` login.
//!
//! Enter register number + password, type the captcha shown, and on success the scraped student profile
//! (name, register number, programme, semester, photo, CGPA) is shown. Nothing is stored; credentials live only in memory.

#![allow(non_snake_case, clippy::needless_pass_by_value)]

use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use dioxus::prelude::*;
use std::sync::Arc;
use swi_portal::modules::profile::Profile;
use swi_portal::{
    CaptchaImage, CaptchaSolver, ClientConfig, Credentials, Error, FetchResult, PortalClient,
    Session,
};
use tokio::sync::{mpsc, oneshot};

const CSS: &str = r"
html, body { margin: 0; height: 100%; font-family: sans-serif; }
.screen { min-height: 100vh; box-sizing: border-box; padding: 24px; background: #f4f5f7; color: #111; }
.card { max-width: 420px; margin: 0 auto; display: flex; flex-direction: column; gap: 12px; }
h1 { font-size: 22px; margin: 8px 0 0; }
input { font-size: 18px; padding: 12px; border: 1px solid #bbb; border-radius: 8px; }
button { font-size: 18px; padding: 12px; border: 0; border-radius: 8px; background: #2563eb; color: #fff; }
button.secondary { background: #6b7280; }
button:disabled { opacity: .5; }
img.captcha { width: 100%; background: #fff; border: 1px solid #bbb; border-radius: 8px; image-rendering: pixelated; }
.status { min-height: 1.4em; font-size: 15px; color: #374151; white-space: pre-wrap; }
.black { min-height: 100vh; background: #000; color: #fff; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 40px; }
.black .msg { font-size: 22px; }
.black button { background: #222; font-size: 14px; padding: 8px 14px; }
.profile { max-width: 420px; margin: 0 auto; background: #fff; border-radius: 12px; padding: 20px; display: flex; flex-direction: column; align-items: center; gap: 8px; box-shadow: 0 1px 4px rgba(0,0,0,.15); }
.profile img.photo { width: 140px; height: 140px; object-fit: cover; border-radius: 50%; background: #ddd; }
.profile .name { font-size: 22px; font-weight: bold; }
.profile dl { width: 100%; margin: 8px 0 0; }
.profile dt { font-size: 12px; color: #6b7280; margin-top: 8px; }
.profile dd { margin: 0; font-size: 16px; }
";

/// What the logged-in screen shows.
#[derive(Clone, PartialEq)]
enum ProfileView {
    Loading,
    Ready {
        profile: Profile,
        photo: Option<String>,
    },
    Problem(String),
}

async fn load_profile(client: &PortalClient, session: &mut Session) -> ProfileView {
    match client.profile(session).await {
        Ok(FetchResult::Fresh(profile)) => {
            let photo =
                match &profile.photo_url {
                    Some(url) => client.fetch_image(session, url).await.ok().map(|img| {
                        format!("data:{};base64,{}", img.mime, STANDARD.encode(&img.bytes))
                    }),
                    None => None,
                };
            ProfileView::Ready { profile, photo }
        }
        Ok(FetchResult::Empty) => ProfileView::Problem("The portal returned no profile.".into()),
        Ok(FetchResult::Failed { error, .. }) | Err(error) => {
            ProfileView::Problem(format!("Could not load profile: {error}"))
        }
    }
}

/// A captcha waiting for the user's answer.
struct CaptchaRequest {
    data_uri: String,
    reply: oneshot::Sender<Option<String>>,
}

/// Hands the captcha image to the UI and waits for what the user types.
struct UiSolver {
    requests: mpsc::UnboundedSender<CaptchaRequest>,
}

#[async_trait]
impl CaptchaSolver for UiSolver {
    async fn solve(&self, image: &CaptchaImage, _attempt: u32) -> Result<String, Error> {
        let (reply, answer) = oneshot::channel();
        let data_uri = format!("data:image/png;base64,{}", STANDARD.encode(&image.bytes));
        self.requests
            .send(CaptchaRequest { data_uri, reply })
            .map_err(|_| Error::Cancelled)?;
        match answer.await {
            Ok(Some(text)) => Ok(text),
            _ => Err(Error::Cancelled),
        }
    }
}

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let client = use_hook(|| {
        Arc::new(
            PortalClient::new(ClientConfig {
                // Manual testing only: skip the polite inter-request pacing.
                min_request_interval: std::time::Duration::ZERO,
                jitter: std::time::Duration::ZERO,
                ..ClientConfig::default()
            })
            .expect("HTTP client"),
        )
    });

    let mut reg_no = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut captcha_text = use_signal(String::new);
    let mut status = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut pending = use_signal(|| None::<CaptchaRequest>);
    let mut session = use_signal(|| None::<Session>);
    let mut view = use_signal(|| ProfileView::Loading);

    let login = {
        let client = client.clone();
        move |_| {
            if busy() {
                return;
            }
            let reg = reg_no().trim().to_owned();
            let pw = password();
            if reg.is_empty() || pw.is_empty() {
                status.set("Enter register number and password.".into());
                return;
            }
            busy.set(true);
            status.set("Contacting portal...".into());
            let client = client.clone();
            spawn(async move {
                let (tx, mut rx) = mpsc::unbounded_channel::<CaptchaRequest>();
                spawn(async move {
                    while let Some(request) = rx.recv().await {
                        status.set("Type the captcha shown below.".into());
                        pending.set(Some(request));
                    }
                });
                let solver = UiSolver { requests: tx };
                let result = client.login(&Credentials::new(reg, pw), &solver).await;
                drop(solver);
                pending.set(None);
                busy.set(false);
                match result {
                    Ok(mut s) => {
                        password.set(String::new());
                        status.set(String::new());
                        view.set(ProfileView::Loading);
                        session.set(Some(s.clone()));
                        let loaded = load_profile(&client, &mut s).await;
                        session.set(Some(s));
                        view.set(loaded);
                    }
                    Err(e) => status.set(format!("Login failed: {e}")),
                }
            });
        }
    };

    let submit_captcha = move |_| {
        let request = pending.write().take();
        if let Some(request) = request {
            let answer = captcha_text();
            captcha_text.set(String::new());
            status.set("Logging in...".into());
            let _ = request.reply.send(Some(answer));
        }
    };

    let cancel_captcha = move |_| {
        let request = pending.write().take();
        if let Some(request) = request {
            captcha_text.set(String::new());
            let _ = request.reply.send(None);
        }
    };

    let logout = {
        let client = client.clone();
        move |_| {
            let client = client.clone();
            spawn(async move {
                let current = session.write().take();
                view.set(ProfileView::Loading);
                if let Some(s) = current {
                    if let Err(e) = client.logout(&s).await {
                        status.set(format!("Logout problem: {e}"));
                    }
                }
            });
        }
    };

    if session.read().is_some() {
        let body = match view() {
            ProfileView::Loading => rsx! { div { class: "status", "Loading profile..." } },
            ProfileView::Problem(msg) => rsx! { div { class: "status", "{msg}" } },
            ProfileView::Ready { profile, photo } => {
                let specialization = profile.specialization.clone().unwrap_or_else(|| "-".into());
                let cgpa = profile
                    .cgpa
                    .as_ref()
                    .map_or("-".to_owned(), |c| c.raw.clone());
                rsx! {
                    div { class: "profile",
                        if let Some(uri) = photo {
                            img { class: "photo", src: "{uri}" }
                        }
                        div { class: "name", "{profile.name}" }
                        dl {
                            dt { "Register number" }
                            dd { "{profile.register_no}" }
                            dt { "Programme" }
                            dd { "{profile.programme}" }
                            dt { "Specialization" }
                            dd { "{specialization}" }
                            dt { "Current semester" }
                            dd { "{profile.semester.raw}" }
                            dt { "CGPA" }
                            dd { "{cgpa}" }
                        }
                    }
                }
            }
        };
        return rsx! {
            style { "{CSS}" }
            div { class: "screen",
                div { class: "card",
                    h1 { "Student profile" }
                    {body}
                    button { class: "secondary", onclick: logout, "Logout" }
                }
            }
        };
    }

    let captcha_uri = pending.read().as_ref().map(|r| r.data_uri.clone());

    rsx! {
        style { "{CSS}" }
        div { class: "screen",
            div { class: "card",
                h1 { "Portal login test" }
                input {
                    placeholder: "Register number",
                    value: "{reg_no}",
                    disabled: busy(),
                    oninput: move |e| reg_no.set(e.value()),
                }
                input {
                    r#type: "password",
                    placeholder: "Password",
                    value: "{password}",
                    disabled: busy(),
                    oninput: move |e| password.set(e.value()),
                }
                if let Some(uri) = captcha_uri {
                    img { class: "captcha", src: "{uri}" }
                    input {
                        placeholder: "Captcha",
                        value: "{captcha_text}",
                        oninput: move |e| captcha_text.set(e.value()),
                    }
                    button { onclick: submit_captcha, "Submit captcha" }
                    button { class: "secondary", onclick: cancel_captcha, "New captcha / cancel" }
                } else {
                    button { disabled: busy(), onclick: login, "Login" }
                }
                div { class: "status", "{status}" }
            }
        }
    }
}
