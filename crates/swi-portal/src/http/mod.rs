//! Request layer: host pin, read-only guard, pacing, redirects and retry.

mod reqwest_client;
mod transport;

pub use reqwest_client::ReqwestClient;
pub(crate) use transport::Transport;
pub use transport::{
    is_allowed_read_post, is_forbidden_path, BASE_URL, FORBIDDEN_PATH_FRAGMENTS,
    FORBIDDEN_RESOURCE_IDS, HOST, HOSTEL_ATTENDANCE_DATA_PATH,
};
