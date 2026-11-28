//! The HTTPS transport `lunar` gives jetpack: reqwest's blocking client, which runs on
//! hyper with rustls for TLS.
use crate::{
    config::RegistryConfig,
    transport::{BodyTooLarge, Request, Response, Transport},
};
use anyhow::{Context, Result};
use reqwest::header::{ACCEPT, AUTHORIZATION, LOCATION};
use std::{io::Read, time::Duration};

/// Single-hop GETs over reqwest.
///
/// Decisions:
/// - Redirects are off: jetpack follows them itself ([`crate::transport::fetch_all`]),
///   deciding per hop which credentials go along.
/// - A body longer than the request's limit fails with [`BodyTooLarge`]; it is never
///   truncated.
/// - `cafile=` roots from `.npmrc` replace the built-in roots, as
///   [`RegistryConfig::ca`] says.
/// - 30 s to connect, 10 min for one whole request (a large tarball on a slow line).
pub struct Http {
    /// The client; it pools connections across requests and threads.
    client: reqwest::blocking::Client,
}

impl Http {
    /// Builds the transport for a registry configuration.
    ///
    /// # Arguments
    /// * `config` - the loaded `.npmrc` settings; only its CA roots are used here.
    ///
    /// # Returns
    /// The transport.
    ///
    /// # Errors
    /// An unreadable `cafile` bundle, or a TLS setup failure.
    pub fn new(config: &RegistryConfig) -> Result<Self> {
        let mut builder = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("lunar/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(600));
        if let Some(pem) = config.ca() {
            builder = builder.tls_certs_only(
                reqwest::Certificate::from_pem_bundle(pem).context("invalid cafile")?,
            );
        }
        Ok(Self {
            client: builder.build().context("cannot start the HTTPS client")?,
        })
    }

    /// Performs one GET.
    ///
    /// # Arguments
    /// * `request` - the URL, headers and body limit.
    ///
    /// # Returns
    /// The status, the `Location` header and the body.
    ///
    /// # Errors
    /// A network failure, or [`BodyTooLarge`].
    fn get(&self, request: Request) -> Result<Response> {
        let mut builder = self.client.get(&request.url);
        if let Some(accept) = request.accept {
            builder = builder.header(ACCEPT, accept);
        }
        if let Some(authorization) = &request.authorization {
            builder = builder.header(AUTHORIZATION, authorization);
        }
        let response = builder.send()?;
        let status = response.status().as_u16();
        let location = response
            .headers()
            .get(LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let mut body = Vec::new();
        response.take(request.limit + 1).read_to_end(&mut body)?;
        if body.len() as u64 > request.limit {
            return Err(BodyTooLarge {
                limit: request.limit,
            }
            .into());
        }
        Ok(Response {
            status,
            location,
            body,
        })
    }
}

impl Transport for Http {
    /// # Arguments
    /// * `batch` - the requests, performed in order.
    ///
    /// # Returns
    /// One result per request, in request order.
    fn fetch(&self, batch: Vec<Request>) -> Vec<Result<Response>> {
        batch.into_iter().map(|request| self.get(request)).collect()
    }
}
