use anyhow::{bail, Result};
use reqwest::{redirect::Policy, Client, Url};
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};
use tracing::{error, info, warn};

use crate::models::Webhook;

fn is_forbidden_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || octets[0] == 0
        // Carrier-grade NAT 100.64.0.0/10
        || (octets[0] == 100 && (64..=127).contains(&octets[1]))
        // 192.0.0.0/24 special-purpose range
        || (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
}

fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_ipv4(v4),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
        }
    }
}

/// Reject non-HTTP schemes and any URL that resolves to localhost, a private
/// range, or a link-local/cloud-metadata address. This is the SSRF gate for
/// both outbound event dispatch and the admin "trigger test" action.
pub async fn validate_url(raw: &str) -> Result<()> {
    if raw.trim().is_empty() {
        bail!("Webhook URL is required");
    }
    let url = Url::parse(raw).map_err(|_| anyhow::anyhow!("Invalid webhook URL"))?;
    match url.scheme() {
        "http" | "https" => {}
        _ => bail!("Webhook URL must use http or https"),
    }

    let host = url
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("Webhook URL must include a host"))?;
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".localhost") {
        bail!("Webhook URL cannot target localhost");
    }

    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            bail!("Webhook URL cannot target a private or link-local address");
        }
        return Ok(());
    }

    let port = url.port_or_known_default().unwrap_or(80);
    let addrs = tokio::net::lookup_host((host, port))
        .await
        .map_err(|_| anyhow::anyhow!("Could not resolve webhook host"))?;
    let mut resolved_any = false;
    for addr in addrs {
        resolved_any = true;
        if is_forbidden_ip(addr.ip()) {
            bail!("Webhook URL resolves to a private or link-local address");
        }
    }
    if !resolved_any {
        bail!("Could not resolve webhook host");
    }
    Ok(())
}

#[derive(Clone)]
pub struct WebhookDispatcher {
    client: Client,
}

impl WebhookDispatcher {
    pub fn new() -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(5))
            // Never follow redirects: a public URL must not be able to bounce
            // the request into the internal network.
            .redirect(Policy::none())
            .build()
            .unwrap_or_default();
        Self { client }
    }

    /// Dispatch an event asynchronously to all matching enabled webhooks
    pub async fn dispatch(
        &self,
        webhooks: &[Webhook],
        event: &str,
        model: &str,
        entry: Value,
    ) {
        for wh in webhooks {
            if !wh.is_enabled {
                continue;
            }
            // Check if webhook is subscribed to this event
            let subscribed = wh.events.is_empty()
                || wh.events.iter().any(|e| e == event || e == "*" || e.starts_with(&format!("{}.", event)));
            if !subscribed {
                continue;
            }

            let client = self.client.clone();
            let url = wh.url.clone();
            let headers = wh.headers.clone();
            let event_name = event.to_string();
            let model_name = model.to_string();
            let payload = json!({
                "event": event_name,
                "createdAt": chrono::Utc::now().to_rfc3339(),
                "model": model_name,
                "entry": entry
            });

            tokio::spawn(async move {
                if let Err(e) = validate_url(&url).await {
                    warn!("Skipping webhook dispatch to {}: {}", url, e);
                    return;
                }

                let mut req = client.post(&url).json(&payload);
                req = req.header("X-Strapi-Event", &event_name);
                for (k, v) in headers {
                    if k.eq_ignore_ascii_case("host") || k.eq_ignore_ascii_case("content-length") {
                        continue;
                    }
                    req = req.header(&k, &v);
                }

                match req.send().await {
                    Ok(resp) => {
                        info!("Webhook dispatched to {} - Status: {}", url, resp.status());
                    }
                    Err(e) => {
                        error!("Failed to dispatch webhook to {}: {:?}", url, e);
                    }
                }
            });
        }
    }

    /// Trigger a single webhook for testing purposes, returning status code,
    /// elapsed time and the response body (the caller must not echo the body).
    pub async fn trigger_test(&self, webhook: &Webhook) -> Result<(u16, String, u64)> {
        validate_url(&webhook.url).await?;

        let start = Instant::now();
        let payload = json!({
            "event": "trigger-test",
            "createdAt": chrono::Utc::now().to_rfc3339(),
            "data": {
                "message": "Webhook trigger test"
            }
        });

        let mut req = self.client.post(&webhook.url).json(&payload);
        req = req.header("X-Strapi-Event", "trigger-test");
        for (k, v) in &webhook.headers {
            if k.eq_ignore_ascii_case("host") || k.eq_ignore_ascii_case("content-length") {
                continue;
            }
            req = req.header(k, v);
        }

        let resp = req.send().await?;
        let elapsed_ms = start.elapsed().as_millis() as u64;
        let status = resp.status().as_u16();
        let body_preview = resp.text().await.unwrap_or_default();

        Ok((status, body_preview, elapsed_ms))
    }
}
