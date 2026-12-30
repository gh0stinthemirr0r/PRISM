//! A simulated Cisco network that PRISM talks to over real protocols.
//!
//! It exists for three reasons: to try PRISM without any hardware, to rehearse a
//! change before it touches production, and to test the whole engine end to end.
//! Everything listens on the loopback interface only.
#![forbid(unsafe_code)]

mod catalyst;
pub mod device;
pub mod estate;
pub mod grammar;
mod show;
mod ssh;
mod template;

use device::Device;
use estate::{Fault, Spec};
use prism_core::model::OsFamily;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpSocket};
use tokio_util::sync::{CancellationToken, DropGuard};

#[derive(Debug, Clone)]
pub struct Options {
    pub seed: u64,
    /// Extra access switches on top of the fixed set, for load tests.
    pub extra: usize,
    /// How long a device thinks before it answers a command.
    pub latency: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self { seed: 42, extra: 0, latency: Duration::from_millis(15) }
    }
}

/// A simulated copy of one real device, made from its configuration, for trying a
/// change before it is made. It knows the configuration but not the cabling.
pub struct Replica {
    pub device: Arc<Device>,
    pub endpoint: SocketAddr,
    _stop: DropGuard,
}

impl Replica {
    pub async fn start(hostname: &str, os: OsFamily, config: String) -> anyhow::Result<Self> {
        let device = Arc::new(Device::new(Spec {
            hostname: hostname.into(),
            site: String::new(),
            role: "REPLICA",
            os,
            version: "replica",
            model: "replica",
            members: 1,
            address: "127.0.0.1".into(),
            serials: Vec::new(),
            uptime: 0,
            fault: Fault::None,
            links: Vec::new(),
            config,
        }));
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await?;
        let endpoint = listener.local_addr()?;
        let stop = CancellationToken::new();
        ssh::serve(device.clone(), listener, Duration::ZERO, stop.clone()).await?;
        Ok(Self { device, endpoint, _stop: stop.drop_guard() })
    }
}

pub struct Host {
    pub device: Arc<Device>,
    /// Where this device's SSH server really listens.
    pub endpoint: SocketAddr,
    /// Keeps the port of an unreachable device reserved, so connections to it are refused.
    _reserved: Option<TcpSocket>,
}

pub struct Lab {
    pub hosts: Vec<Host>,
    /// Base address of the mock Catalyst Center.
    pub controller: String,
    /// SHA-256 of its self-signed certificate.
    pub controller_fingerprint: String,
    _stop: DropGuard,
}

impl Lab {
    /// Start every device and the controller. Dropping the lab stops them.
    pub async fn start(options: Options) -> anyhow::Result<Self> {
        let stop = CancellationToken::new();
        let guard = stop.clone().drop_guard();
        let mut hosts = Vec::new();
        let mut starting = tokio::task::JoinSet::new();
        for spec in estate::build(options.seed, options.extra) {
            let device = Arc::new(Device::new(spec));
            let any = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
            if device.spec.fault == Fault::Unreachable {
                let socket = TcpSocket::new_v4()?;
                socket.bind(any)?;
                hosts.push(Host {
                    endpoint: socket.local_addr()?,
                    device,
                    _reserved: Some(socket),
                });
                continue;
            }
            let listener = TcpListener::bind(any).await?;
            hosts.push(Host {
                endpoint: listener.local_addr()?,
                device: device.clone(),
                _reserved: None,
            });
            starting.spawn(ssh::serve(device, listener, options.latency, stop.clone()));
        }
        while let Some(started) = starting.join_next().await {
            started??;
        }
        let devices: Vec<_> = hosts.iter().map(|h| h.device.clone()).collect();
        let controller = catalyst::serve(&devices, stop)?;
        Ok(Self {
            hosts,
            controller: format!("https://{}", controller.address),
            controller_fingerprint: controller.fingerprint,
            _stop: guard,
        })
    }

    pub fn host(&self, hostname: &str) -> Option<&Host> {
        self.hosts.iter().find(|h| h.device.spec.hostname == hostname)
    }

    /// Where to connect for a management address.
    pub fn endpoint(&self, address: &str) -> Option<SocketAddr> {
        self.hosts.iter().find(|h| h.device.spec.address == address).map(|h| h.endpoint)
    }
}
