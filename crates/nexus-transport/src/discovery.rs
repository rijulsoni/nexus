//! Untrusted discovery only. A response never grants access.
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use std::{
    collections::BTreeSet,
    io,
    net::{SocketAddr, ToSocketAddrs},
    time::{Duration, Instant},
};
use tokio::net::UdpSocket;

const SERVICE: &str = "_nexus._udp.local.";
const REQUEST: &[u8; 8] = b"NXDISC1?";
const RESPONSE: &[u8; 8] = b"NXHERE1!";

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

pub async fn discover(
) -> Result<Vec<(String, SocketAddr)>, Box<dyn std::error::Error + Send + Sync>> {
    let daemon = ServiceDaemon::new()?;
    let receiver = daemon.browse(SERVICE)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut found = BTreeSet::new();
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        let event = tokio::time::timeout(remaining, receiver.recv_async()).await;
        match event {
            Ok(Ok(ServiceEvent::ServiceResolved(info))) => {
                for ip in info.get_addresses() {
                    let addr = SocketAddr::new(*ip, info.get_port());
                    if probe(addr).await.unwrap_or(false) {
                        found.insert((info.get_fullname().to_string(), addr));
                    }
                }
            }
            Ok(Ok(_)) => {}
            Ok(Err(_)) | Err(_) => break,
        }
    }
    let _ = daemon.shutdown();
    Ok(found.into_iter().collect())
}
