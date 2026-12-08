//! Name lookups that get past ISP blocklists.
//!
//! Some networks answer the exchanges' names with a block page — Indonesia's
//! list covers Binance and Bybit — while the exchanges themselves answer fine:
//! only the lookup lies. Exchange names are therefore looked up over HTTPS at
//! Cloudflare, then Google, reached by address so no local resolver is asked.
//! Every other name goes to the system as usual.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore};
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, Uri};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::inflate::{self, Inflating};

/// A socket to an exchange, compressed where it was asked to be (see inflate).
pub type Socket = WebSocketStream<Inflating<MaybeTlsStream<TcpStream>>>;

/// Names under these are looked up over HTTPS.
const EXCHANGE_DOMAINS: [&str; 28] = [
    "binance.com",
    "binance.vision",
    "bybit.com",
    "okx.com",
    "bitget.com",
    "hyperliquid.xyz",
    "kraken.com",
    "elliot.ai",
    "deribit.com",
    "gateio.ws",
    "hbdm.com",
    "bitfinex.com",
    "asterdex.com",
    "huobi.pro",
    "coinbase.com",
    "bitstamp.net",
    "bingx.com",
    "blofin.com",
    "bitunix.com",
    "upbit.com",
    "bithumb.com",
    "kucoin.com",
    "crypto.com",
    "hashkey.com",
    "mexc.com",
    "orderly.org",
    "nado.xyz",
    "poloniex.com",
];
/// DNS-over-HTTPS endpoints, by address: asking a resolver for their names would defeat the point.
const ENDPOINTS: [&str; 2] = ["https://1.1.1.1/dns-query", "https://8.8.8.8/resolve"];

pub fn is_exchange_host(host: &str) -> bool {
    EXCHANGE_DOMAINS.iter().any(|d| host == *d || host.strip_suffix(d).is_some_and(|rest| rest.ends_with('.')))
}

pub struct Doh {
    http: reqwest::Client,
    cache: Mutex<HashMap<String, (Vec<IpAddr>, Instant)>>,
}

impl Doh {
    pub fn new() -> anyhow::Result<Arc<Self>> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(5)).build()?;
        Ok(Arc::new(Self { http, cache: Mutex::new(HashMap::new()) }))
    }

    /// `host`'s addresses: over HTTPS for an exchange, from the system otherwise.
    pub async fn lookup(&self, host: &str) -> Result<Vec<IpAddr>, String> {
        if host.parse::<IpAddr>().is_ok() || !is_exchange_host(host) {
            return system(host).await;
        }
        if let Some(ips) = self.cache.lock().ok().and_then(|c| c.get(host).filter(|(_, until)| *until > Instant::now()).map(|(ips, _)| ips.clone())) {
            return Ok(ips);
        }
        for endpoint in ENDPOINTS {
            let Ok(url) = reqwest::Url::parse_with_params(endpoint, &[("name", host), ("type", "A")]) else { continue };
            let Ok(res) = self.http.get(url).header("accept", "application/dns-json").send().await else { continue };
            let Ok(bytes) = res.bytes().await else { continue };
            let Ok(body) = serde_json::from_slice::<Value>(&bytes) else { continue };
            let answers = body["Answer"].as_array().cloned().unwrap_or_default();
            let ips: Vec<IpAddr> = answers.iter().filter(|a| a["type"] == 1).filter_map(|a| a["data"].as_str()?.parse().ok()).collect();
            if ips.is_empty() {
                continue;
            }
            let ttl = answers.iter().filter_map(|a| a["TTL"].as_u64()).min().unwrap_or(60).clamp(30, 600);
            if let Ok(mut cache) = self.cache.lock() {
                cache.insert(host.to_string(), (ips.clone(), Instant::now() + Duration::from_secs(ttl)));
            }
            return Ok(ips);
        }
        // Both endpoints unreachable: the system's answer is still better than none.
        system(host).await
    }

    /// A reqwest resolver that looks names up this way.
    pub fn resolver(self: &Arc<Self>) -> Arc<Resolver> {
        Arc::new(Resolver(self.clone()))
    }

    /// A WebSocket to `url`, its host looked up this way. A `bullet:` address
    /// (see tradoor_venues::feed::BULLET) is asked for the socket's own first;
    /// a `deflate:` one (feed::DEFLATE) is opened compressed.
    pub async fn connect_ws(&self, url: &str) -> anyhow::Result<Socket> {
        let (url, deflate) = match url.strip_prefix(tradoor_venues::feed::DEFLATE) {
            Some(rest) => (rest, true),
            None => (url, false),
        };
        let address;
        let url = match url.strip_prefix(tradoor_venues::feed::BULLET) {
            Some(bullet) => {
                address = self.socket_address(bullet).await?;
                address.as_str()
            }
            None => url,
        };
        let uri: Uri = url.parse()?;
        let host = uri.host().ok_or_else(|| anyhow::anyhow!("{url} has no host"))?;
        let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("wss") { 443 } else { 80 });
        let ips = self.lookup(host).await.map_err(|e| anyhow::anyhow!("looking up {host}: {e}"))?;
        let mut last = None;
        for ip in ips {
            match tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(SocketAddr::new(ip, port))).await {
                Ok(Ok(stream)) => return handshake(url, stream, deflate).await,
                Ok(Err(e)) => last = Some(e.to_string()),
                Err(_) => last = Some(format!("connecting to {ip} timed out")),
            }
        }
        anyhow::bail!("could not reach {host}: {}", last.unwrap_or_else(|| "no addresses".into()))
    }
}

/// A WebSocket to `url`, looked up by the system: for tests on this machine.
pub async fn connect_plain(url: &str) -> anyhow::Result<Socket> {
    let uri: Uri = url.parse()?;
    let host = uri.host().ok_or_else(|| anyhow::anyhow!("{url} has no host"))?;
    let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("wss") { 443 } else { 80 });
    handshake(url, TcpStream::connect((host, port)).await?, false).await
}

/// TLS where the address says so, as the socket library would do it, then
/// the WebSocket over it, with the compressed reader between where asked.
async fn handshake(url: &str, stream: TcpStream, deflate: bool) -> anyhow::Result<Socket> {
    let mut request = url.into_client_request()?;
    if deflate {
        request.headers_mut().insert("Sec-WebSocket-Extensions", HeaderValue::from_static(inflate::OFFER));
    }
    let stream = if request.uri().scheme_str() == Some("wss") {
        let host = request.uri().host().unwrap_or_default().trim_start_matches('[').trim_end_matches(']').to_string();
        let name = ServerName::try_from(host)?;
        MaybeTlsStream::Rustls(TlsConnector::from(tls()?).connect(name, stream).await?)
    } else {
        MaybeTlsStream::Plain(stream)
    };
    let (ws, _) = tokio_tungstenite::client_async(request, Inflating::new(stream, deflate)).await?;
    Ok(ws)
}

/// The system's root certificates, read once.
fn tls() -> anyhow::Result<Arc<ClientConfig>> {
    static CONFIG: OnceLock<Option<Arc<ClientConfig>>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let found = rustls_native_certs::load_native_certs();
            if !found.errors.is_empty() {
                tracing::warn!(errors = ?found.errors, "reading the system's root certificates");
            }
            let mut roots = RootCertStore::empty();
            roots.add_parsable_certificates(found.certs);
            (!roots.is_empty()).then(|| Arc::new(ClientConfig::builder().with_root_certificates(roots).with_no_client_auth()))
        })
        .clone()
        .ok_or_else(|| anyhow::anyhow!("no root certificates on this system"))
}

impl Doh {
    /// KuCoin's socket address and token, from a POST to `bullet`.
    async fn socket_address(&self, bullet: &str) -> anyhow::Result<String> {
        let parsed = reqwest::Url::parse(bullet)?;
        let host = parsed.host_str().ok_or_else(|| anyhow::anyhow!("{bullet} has no host"))?;
        let ips = self.lookup(host).await.map_err(|e| anyhow::anyhow!("looking up {host}: {e}"))?;
        let addrs: Vec<SocketAddr> = ips.into_iter().map(|ip| SocketAddr::new(ip, 443)).collect();
        let http = reqwest::Client::builder().timeout(Duration::from_secs(10)).resolve_to_addrs(host, &addrs).build()?;
        let answer = http.post(parsed).send().await?.error_for_status()?.text().await?;
        tradoor_venues::kucoin::socket_address(&answer).ok_or_else(|| anyhow::anyhow!("no socket address in {bullet}'s answer"))
    }
}

async fn system(host: &str) -> Result<Vec<IpAddr>, String> {
    tokio::net::lookup_host((host, 0)).await.map(|addrs| addrs.map(|a| a.ip()).collect()).map_err(|e| e.to_string())
}

pub struct Resolver(Arc<Doh>);

impl Resolve for Resolver {
    fn resolve(&self, name: Name) -> Resolving {
        let doh = self.0.clone();
        let host = name.as_str().to_string();
        Box::pin(async move {
            let ips = doh.lookup(&host).await.map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            Ok(Box::new(ips.into_iter().map(|ip| SocketAddr::new(ip, 0))) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exchange_names_go_over_https() {
        assert!(is_exchange_host("fapi.binance.com") && is_exchange_host("data-api.binance.vision") && is_exchange_host("stream.bybit.com") && is_exchange_host("bybit.com"));
        assert!(!is_exchange_host("notbinance.com"), "a suffix must be a whole label");
        assert!(!is_exchange_host("github.com") && !is_exchange_host("localhost"));
    }
}
