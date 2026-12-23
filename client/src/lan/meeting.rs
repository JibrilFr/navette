//! Finding the device that shows a short code (`docs/protocol.md` §9.2), before the two devices know each other.

use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo, instance_name_unescaped};
use std::collections::HashMap;
use std::net::SocketAddr;

const SERVICE: &str = "_navette-pair._tcp.local.";
/// Anyone can announce anything.
const MAX_ADDRESSES: usize = 8;

/// Stops the service when it is dropped.
struct Daemon(ServiceDaemon);

impl Drop for Daemon {
    fn drop(&mut self) {
        // It says goodbye first.
        let _ = self.0.shutdown();
    }
}

fn daemon() -> Option<Daemon> {
    let daemon = Daemon(ServiceDaemon::new().ok()?);
    // Every device of a home network has an IPv4 address.
    daemon.0.disable_interface(IfKind::IPv6).ok()?;
    Some(daemon)
}

/// Announces a name until it is dropped.
pub(crate) struct Announcement {
    _daemon: Daemon,
}

/// Announces where this device waits. Nothing is announced where multicast does not work.
pub(crate) fn announce(name: &str, port: u16) -> Option<Announcement> {
    let daemon = daemon()?;
    let host = format!("{name}.local.");
    let service = ServiceInfo::new(SERVICE, name, &host, "", port, None::<HashMap<String, String>>).ok()?;
    daemon.0.register(service.enable_addr_auto()).ok()?;
    Some(Announcement { _daemon: daemon })
}

/// Waits for the device that announces this name.
pub(crate) async fn find(name: &str) -> Option<Vec<SocketAddr>> {
    let daemon = daemon()?;
    let services = daemon.0.browse(SERVICE).ok()?;
    while let Ok(event) = services.recv_async().await {
        let ServiceEvent::ServiceResolved(service) = event else { continue };
        if instance_name_unescaped(service.get_fullname()).split('.').next() != Some(name) {
            continue;
        }
        let addresses = service.get_addresses_v4().into_iter();
        let mut addresses: Vec<_> = addresses.map(|ip| SocketAddr::from((ip, service.get_port()))).collect();
        if !addresses.is_empty() {
            addresses.sort_unstable();
            addresses.truncate(MAX_ADDRESSES);
            return Some(addresses);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    #[ignore = "multicast does not work everywhere"]
    async fn a_device_finds_the_other() {
        let _announcement = announce("0123456789abcdef", 4_242).unwrap();
        let found = tokio::time::timeout(Duration::from_secs(8), find("0123456789abcdef")).await.unwrap().unwrap();
        assert!(found.iter().all(|address| address.port() == 4_242));
    }
}
