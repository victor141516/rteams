//! Teams' web services: the chat service, the chat service aggregator, the
//! middle tier, and Trouter, the push socket.

pub mod api;
pub mod trouter;

/// The Teams web client version rteams presents itself as (the media
/// service reads the platform from it).
const CLIENT_VERSION: &str = "1415/26120106447";
