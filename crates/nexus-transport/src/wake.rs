//! Wakes a sleeping computer on the same network with the packet its network card listens for.
//! The computer must allow that in its own settings, and the packet does not leave the network.
use if_addrs::{get_if_addrs, IfAddr};
use std::{
    io,
    net::{Ipv4Addr, UdpSocket},
    time::Duration,
};

/// The hardware address of a network card.
pub type Card = [u8; 6];
/// A computer has few that matter.
pub const MOST: usize = 4;

/// Whether it can be the address of one card, and not of many or of none.
pub fn real(card: &Card) -> bool {
    card[0] & 1 == 0 && *card != [0; 6]
}

fn packet(card: &Card) -> Vec<u8> {
    let mut packet = vec![0xff; 6];
    packet.extend(card.repeat(16));
    packet
}

/// Asks the computer with these cards to wake up, on every local network this one is in.
pub async fn wake(cards: &[Card]) -> io::Result<()> {
    let nets: Vec<_> = get_if_addrs()?
        .into_iter()
        .filter_map(|net| match net.addr {
            IfAddr::V4(net) if net.ip.is_private() => Some(net),
            _ => None,
        })
        .collect();
    let mut sent = false;
    let mut problem = io::Error::other("this computer is not in a local network");
    // Some get lost, above all on Wi-Fi.
    for turn in 0..3 {
        if turn > 0 {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        for net in &nets {
            let everyone = [
                net.broadcast.unwrap_or(Ipv4Addr::BROADCAST),
                Ipv4Addr::BROADCAST,
            ];
            let socket = UdpSocket::bind((net.ip, 0));
            let Ok(socket) = socket.and_then(|s| s.set_broadcast(true).map(|()| s)) else {
                continue;
            };
            for card in cards.iter().filter(|card| real(card)).take(MOST) {
                for to in everyone {
                    match socket.send_to(&packet(card), (to, 9)) {
                        Ok(_) => sent = true,
                        Err(error) => problem = error,
                    }
                }
            }
        }
    }
    if sent {
        Ok(())
    } else {
        Err(problem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_packet_names_the_card_sixteen_times() {
        let card = [0xa8, 1, 2, 3, 4, 5];
        let packet = packet(&card);
        assert_eq!(packet.len(), 102);
        assert_eq!(packet[..6], [0xff; 6]);
        assert!(packet[6..].chunks(6).all(|part| part == card));
        assert!(
            real(&card) && !real(&[0; 6]) && !real(&[0xff; 6]) && !real(&[1, 0, 0x5e, 0, 0, 1])
        );
    }
}
