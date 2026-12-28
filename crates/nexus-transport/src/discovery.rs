//! Untrusted discovery only. A response never grants access.
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use std::{
    collections::BTreeSet,
    io,
    net::{IpAddr, SocketAddr, ToSocketAddrs},
    time::Duration,
};
use tokio::{net::UdpSocket, task::JoinSet};

const SERVICE: &str = "_nexus._udp.local.";
const REQUEST: &[u8; 8] = b"NXDISC1?";
const RESPONSE: &[u8; 8] = b"NXHERE1!";
/// In one search, whatever others in the network announce.
const MAX_PROBES: usize = 128;

/// Advertise `name` and answer probes until `stop` completes.
pub async fn listen(
    name: &str,
    stop: impl std::future::Future<Output = ()>,
    ready: impl FnOnce(u16),
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    let port = socket.local_addr()?.port();
    let hostname = format!("nexus-{:08x}.local.", std::process::id());
    let service = ServiceInfo::new(SERVICE, name, &hostname, "", port, None)?.enable_addr_auto();
    let daemon = ServiceDaemon::new()?;
    daemon.register(service)?;
    ready(port);
    tokio::pin!(stop);
    let mut buffer = [0u8; 24];
    loop {
        tokio::select! {
            result=socket.recv_from(&mut buffer)=> {
                // One unreachable or malformed sender must not stop the listener.
                let Ok((size,peer))=result else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                if size==24 && &buffer[..8]==REQUEST {
                    buffer[..8].copy_from_slice(RESPONSE);
                    let _=socket.send_to(&buffer,peer).await;
                }
            }
            _=&mut stop=>break,
        }
    }
    let _ = daemon.shutdown();
    Ok(())
}

pub async fn probe(address: SocketAddr) -> io::Result<bool> {
    let socket = UdpSocket::bind(if address.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    })
    .await?;
    let mut request = [0u8; 24];
    request[..8].copy_from_slice(REQUEST);
    getrandom::fill(&mut request[8..]).map_err(io::Error::other)?;
    socket.send_to(&request, address).await?;
    let mut response = [0u8; 24];
    let result =
        tokio::time::timeout(Duration::from_millis(750), socket.recv_from(&mut response)).await;
    match result {
        Ok(Ok((24, source)))
            if source == address && &response[..8] == RESPONSE && response[8..] == request[8..] =>
        {
            Ok(true)
        }
        Ok(Ok(_)) | Err(_) => Ok(false),
        Ok(Err(error)) => Err(error),
    }
}

pub fn resolve(address: &str) -> io::Result<SocketAddr> {
    address
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no address found"))
}

/// A link-local IPv6 address means nothing without the network card, which mDNS leaves out.
fn worth_asking(ip: &IpAddr) -> bool {
    !matches!(ip, IpAddr::V6(ip) if ip.is_unicast_link_local())
}

/// Asks twice, because Wi-Fi loses a packet now and then.
async fn answers(address: SocketAddr) -> bool {
    probe(address).await.unwrap_or(false) || probe(address).await.unwrap_or(false)
}

pub async fn discover(
) -> Result<Vec<(String, SocketAddr)>, Box<dyn std::error::Error + Send + Sync>> {
    let daemon = ServiceDaemon::new()?;
    let receiver = daemon.browse(SERVICE)?;
    let deadline = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(deadline);
    let mut asked = BTreeSet::new();
    let mut found = BTreeSet::new();
    // All at once: a computer has many addresses, is reported again and again, and an address
    // that does not answer takes its time. One after the other, the first computer, often this
    // one, would leave no time for the rest.
    let mut probes = JoinSet::new();
    loop {
        tokio::select! {
            event = receiver.recv_async() => match event {
                Ok(ServiceEvent::ServiceResolved(info)) => {
                    for ip in info.get_addresses() {
                        let entry = (
                            info.get_fullname().to_string(),
                            SocketAddr::new(*ip, info.get_port()),
                        );
                        if worth_asking(ip) && asked.len() < MAX_PROBES && asked.insert(entry.clone()) {
                            probes.spawn(async move { answers(entry.1).await.then_some(entry) });
                        }
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            },
            Some(answer) = probes.join_next() => found.extend(answer.ok().flatten()),
            _ = &mut deadline => break,
        }
    }
    while let Some(answer) = probes.join_next().await {
        found.extend(answer.ok().flatten());
    }
    let _ = daemon.shutdown();
    Ok(found.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_only_addresses_that_can_be_reached() {
        for (address, worth) in [
            ("192.168.1.9", true),
            ("2001:db8::1", true),
            ("fe80::1", false),
        ] {
            assert_eq!(worth_asking(&address.parse().unwrap()), worth, "{address}");
        }
    }
}
