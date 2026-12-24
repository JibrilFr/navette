//! Plain requests to web servers, for Cloudflare and for the updates. They wait for the answer.

use crate::app::{Failure, Result};
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body, http::Response};

/// Nobody waits longer for a server that does not answer.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long it can stay silent.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);

/// An answer, whatever its status.
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) body: Vec<u8>,
}

/// Only opens `https` addresses, and only trusts the usual certificate authorities.
pub(crate) fn agent() -> Agent {
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .build();
    let config = Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .http_status_as_error(false)
        // The same for everybody: it says nothing about the person.
        .user_agent("Navette")
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_send_body(Some(ANSWER_TIMEOUT))
        .timeout_recv_response(Some(ANSWER_TIMEOUT))
        .build();
    config.into()
}

/// Why a server did not answer does not matter to the person.
pub(crate) fn unreachable<E>(_: E) -> Failure {
    Failure::Unreachable
}

/// Reads a whole answer, if it has at most `limit` bytes.
pub(crate) fn read(response: Response<Body>, limit: u64) -> Result<Answer> {
    let status = response.status().as_u16();
    let mut body = Vec::new();
    response.into_body().into_reader().take(limit + 1).read_to_end(&mut body).map_err(unreachable)?;
    if u64::try_from(body.len()).is_ok_and(|length| length <= limit) {
        Ok(Answer { status, body })
    } else {
        Err(Failure::Unexpected)
    }
}
