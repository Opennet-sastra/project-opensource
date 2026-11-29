//! Request layer: host pin, read-only guard, pacing, redirects and retry.

mod reqwest_client;
mod transport;

pub use reqwest_client::ReqwestClient;
pub(crate) use transport::Transport;
pub use transport::{BASE_URL, HOST};
