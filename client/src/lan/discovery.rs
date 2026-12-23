//! Finding the devices around with multicast DNS (`docs/protocol.md` §10.2).

use super::LanEvent;
use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo, instance_name_unescaped};
use std::collections::HashMap;
use std::net::SocketAddr;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const SERVICE: &str = "_navette._tcp.local.";

/// Listens and announces until it is dropped.
pub(super) struct Discovery {
    daemon: ServiceDaemon,
    /// The full name announced now, and its short form.
    announced: Option<(String, String)>,
    listening: JoinHandle<()>,
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.listening.abort();
        // It says goodbye first.
        let _ = self.daemon.shutdown();
    }
}

impl Discovery {
    /// Nothing is found where multicast does not work.
    pub(super) fn start(events: &mpsc::Sender<LanEvent>) -> Option<Self> {
        let daemon = ServiceDaemon::new().ok()?;
        // Every device of a home network has an IPv4 address.
        daemon.disable_interface(IfKind::IPv6).ok()?;
        let services = daemon.browse(SERVICE).ok()?;
        let events = events.clone();
        let listening = tokio::spawn(async move {
            while let Ok(event) = services.recv_async().await {
                let event = match event {
                    ServiceEvent::ServiceResolved(service) => {
                        let addresses = service.get_addresses_v4();
                        let mut addresses: Vec<_> =
                            addresses.into_iter().map(|ip| SocketAddr::from((ip, service.get_port()))).collect();
                        addresses.sort_unstable();
                        // Anyone can announce anything.
                        addresses.truncate(8);
                        LanEvent::Found(instance_name_unescaped(service.get_fullname()), addresses)
                    }
                    ServiceEvent::ServiceRemoved(_, name) => LanEvent::Lost(instance_name_unescaped(&name)),
                    _ => continue,
                };
                if events.send(event).await.is_err() {
                    return;
                }
            }
        });
        Some(Self { daemon, announced: None, listening })
    }

    /// Announces this name instead of the previous one.
    pub(super) fn announce(&mut self, name: &str, port: u16) {
        if self.announced.as_ref().is_some_and(|(_, announced)| announced == name) {
            return;
        }
        if let Some((previous, _)) = self.announced.take() {
            let _ = self.daemon.unregister(&previous);
        }
        // The name of the host says nothing more. The addresses are those of every interface.
        let service =
            ServiceInfo::new(SERVICE, name, &format!("{name}.local."), "", port, None::<HashMap<String, String>>);
        if let Ok(service) = service.map(ServiceInfo::enable_addr_auto) {
            let full_name = service.get_fullname().to_owned();
            if self.daemon.register(service).is_ok() {
                self.announced = Some((full_name, name.to_owned()));
            }
        }
    }
}
