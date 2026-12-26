//! Finds a paired computer again after its address on the local network changed. A computer that
//! accepts connections advertises only that, under a random name. What is found here is a guess:
//! a session opens only with the certificate that was paired.
use super::{session::Place, Result};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use std::{
    collections::VecDeque,
    future::Future,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

const SERVICE: &str = "_nexus-open._udp.local.";
const SEARCH: Duration = Duration::from_secs(3);
/// A computer that is off for days must not keep the network busy.
const BETWEEN: Duration = Duration::from_secs(30);
/// Anyone on the network can advertise, so only this many are tried after one search.
const MOST: usize = 8;

/// The name of this run. It says nothing about the computer or its owner.
fn own_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let mut random = [0u8; 8];
        let _ = getrandom::fill(&mut random);
        format!("{:016x}", u64::from_be_bytes(random))
    })
}

/// Advertises that a computer here accepts connections, until it is dropped.
pub struct Beacon(ServiceDaemon);
impl Beacon {
    pub fn start(port: u16) -> Result<Self> {
        let name = own_name();
        let host = format!("nexus-{name}.local.");
        let service = ServiceInfo::new(SERVICE, name, &host, "", port, None)?.enable_addr_auto();
        let beacon = Self(ServiceDaemon::new()?);
        beacon.0.register(service)?;
        Ok(beacon)
    }
}
impl Drop for Beacon {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}

/// Only addresses of local and private networks, so that nobody can point NEXUS at the internet.
fn local(ip: &IpAddr) -> Option<Ipv4Addr> {
    let IpAddr::V4(ip) = ip else { return None };
    let [a, b, ..] = ip.octets();
    let shared = a == 100 && (64..128).contains(&b);
    (ip.is_private() || ip.is_link_local() || shared).then_some(*ip)
}

/// Computers on this network that accept connections now.
pub async fn search() -> Vec<SocketAddr> {
    let mut found = Vec::new();
    let Ok(daemon) = ServiceDaemon::new() else {
        return found;
    };
    if let Ok(receiver) = daemon.browse(SERVICE) {
        let deadline = Instant::now() + SEARCH;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            let Ok(Ok(event)) = tokio::time::timeout(left, receiver.recv_async()).await else {
                break;
            };
            let ServiceEvent::ServiceResolved(info) = event else {
                continue;
            };
            if info.get_fullname().starts_with(own_name()) {
                continue;
            }
            for ip in info.get_addresses().iter().filter_map(local) {
                let address = SocketAddr::new(ip.into(), info.get_port());
                if found.len() < MOST && !found.contains(&address) {
                    found.push(address);
                }
            }
        }
    }
    let _ = daemon.shutdown();
    found
}

#[derive(Default)]
struct State {
    /// The address from the user was the last one tried.
    entered: Option<SocketAddr>,
    look: bool,
    guesses: VecDeque<SocketAddr>,
    /// Where the computer was really reached.
    reached: Option<SocketAddr>,
    searched: Option<Instant>,
}

/// Which address to try next for one computer. The one from the user always comes first.
#[derive(Clone, Default)]
pub struct Seeker(Arc<Mutex<State>>);
impl Seeker {
    /// The computer itself answered there.
    pub fn reached(&self, address: SocketAddr) {
        let mut state = self.0.lock().unwrap();
        state.reached = Some(address);
        state.guesses.clear();
        state.look = false;
    }

    pub async fn next(
        &self,
        entered: impl Future<Output = Result<SocketAddr>>,
        search: impl Future<Output = Vec<SocketAddr>>,
    ) -> Result<Place> {
        let due = {
            let mut state = self.0.lock().unwrap();
            if let Some(guess) = state.guesses.pop_front() {
                return Ok(Place::guess(guess));
            }
            let look = std::mem::take(&mut state.look);
            let due = look && state.searched.is_none_or(|at| at.elapsed() >= BETWEEN);
            if due {
                state.searched = Some(Instant::now());
            }
            look.then_some(due)
        };
        if let Some(due) = due {
            let found = if due { search.await } else { Vec::new() };
            let mut state = self.0.lock().unwrap();
            let known = state.reached;
            for guess in known.into_iter().chain(found) {
                if Some(guess) != state.entered && !state.guesses.contains(&guess) {
                    state.guesses.push_back(guess);
                }
            }
            if let Some(guess) = state.guesses.pop_front() {
                return Ok(Place::guess(guess));
            }
        }
        // Also when its name cannot be looked up, the network is searched next.
        self.0.lock().unwrap().look = true;
        let address = entered.await?;
        self.0.lock().unwrap().entered = Some(address);
        Ok(address.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(last: u8) -> SocketAddr {
        ([192, 168, 1, last], 49048).into()
    }
    async fn next(seeker: &Seeker, found: &[SocketAddr]) -> Option<SocketAddr> {
        let found = found.to_vec();
        let place = seeker.next(async { Ok(at(1)) }, async { found }).await;
        place.ok().map(|place| place.address)
    }

    #[tokio::test]
    async fn tries_the_entered_address_first_and_then_what_it_finds() {
        let seeker = Seeker::default();
        assert_eq!(next(&seeker, &[at(9)]).await, Some(at(1)));
        // The entered one is not tried twice in a row.
        let found = [at(1), at(7), at(8)];
        assert_eq!(next(&seeker, &found).await, Some(at(7)));
        assert_eq!(next(&seeker, &[]).await, Some(at(8)));
        assert_eq!(next(&seeker, &[]).await, Some(at(1)));
        // Too soon to search again.
        assert_eq!(next(&seeker, &[at(5)]).await, Some(at(1)));

        seeker.reached(at(8));
        assert_eq!(next(&seeker, &[]).await, Some(at(1)));
        assert_eq!(next(&seeker, &[]).await, Some(at(8)));
    }

    #[tokio::test]
    async fn searches_when_the_name_cannot_be_looked_up() {
        let seeker = Seeker::default();
        let fails = || async { Err(std::io::Error::other("no address found").into()) };
        assert!(seeker.next(fails(), async { vec![] }).await.is_err());
        let place = seeker.next(fails(), async { vec![at(7)] }).await.unwrap();
        assert_eq!(place.address, at(7));
    }

    #[test]
    fn only_local_addresses_are_tried() {
        let ok = |ip: &str| local(&ip.parse().unwrap()).is_some();
        assert!(ok("192.168.1.4") && ok("10.0.0.2") && ok("169.254.3.3") && ok("100.80.1.1"));
        assert!(!ok("8.8.8.8") && !ok("127.0.0.1") && !ok("224.0.0.1") && !ok("fe80::1"));
    }

    /// Uses the real network, so it runs only when asked for.
    #[tokio::test]
    #[ignore]
    async fn the_beacon_is_seen_on_the_network() {
        let service = ServiceInfo::new(SERVICE, "test", "nexus-test.local.", "", 5, None)
            .unwrap()
            .enable_addr_auto();
        let daemon = ServiceDaemon::new().unwrap();
        daemon.register(service).unwrap();
        let _own = Beacon::start(6).unwrap();
        let found = search().await;
        let _ = daemon.shutdown();
        assert!(found.iter().any(|address| address.port() == 5));
        assert!(found.iter().all(|address| address.port() != 6));
    }
}
