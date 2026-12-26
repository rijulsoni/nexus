//! The hardware addresses of the network cards that are in a local network now. Another computer
//! needs one to wake this one up.
use std::net::Ipv4Addr;

const MOST: usize = 4;

#[cfg(target_os = "macos")]
pub fn cards() -> Vec<[u8; 6]> {
    use std::{collections::HashMap, ffi::CStr, mem::offset_of, ptr};
    let mut used = Vec::new();
    let mut all = HashMap::new();
    let mut first: *mut libc::ifaddrs = ptr::null_mut();
    // SAFETY: the list is only read before it is freed, and every address is read as the type
    // its family names, within its length.
    unsafe {
        if libc::getifaddrs(&mut first) != 0 {
            return Vec::new();
        }
        let mut next = first;
        while let Some(entry) = next.as_ref() {
            next = entry.ifa_next;
            let Some(address) = entry.ifa_addr.as_ref() else {
                continue;
            };
            let name = CStr::from_ptr(entry.ifa_name).to_owned();
            match i32::from(address.sa_family) {
                libc::AF_INET => {
                    let address = &*entry.ifa_addr.cast::<libc::sockaddr_in>();
                    let ip = Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr));
                    if ip.is_private() && !used.contains(&name) {
                        used.push(name);
                    }
                }
                libc::AF_LINK => {
                    let link = entry.ifa_addr.cast::<libc::sockaddr_dl>();
                    let start =
                        offset_of!(libc::sockaddr_dl, sdl_data) + usize::from((*link).sdl_nlen);
                    if (*link).sdl_alen == 6 && start + 6 <= usize::from((*link).sdl_len) {
                        let mut card = [0; 6];
                        ptr::copy_nonoverlapping(
                            link.cast::<u8>().add(start),
                            card.as_mut_ptr(),
                            6,
                        );
                        all.insert(name, card);
                    }
                }
                _ => {}
            }
        }
        libc::freeifaddrs(first);
    }
    let found = used.iter().filter_map(|name| all.get(name).copied());
    found.take(MOST).collect()
}

#[cfg(windows)]
pub fn cards() -> Vec<[u8; 6]> {
    use windows_sys::Win32::{
        Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS},
        NetworkManagement::{
            IpHelper::{GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH},
            Ndis::IfOperStatusUp,
        },
        Networking::WinSock::{AF_INET, SOCKADDR_IN},
    };
    let mut size = 16 * 1024u32;
    let mut found = Vec::new();
    for _ in 0..3 {
        // Numbers of eight bytes, so that the entries are aligned.
        let mut room = vec![0u64; size as usize / 8 + 1];
        let first = room.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: the room is as large as the size says, and stays until the entries were read.
        let result =
            unsafe { GetAdaptersAddresses(AF_INET.into(), 0, std::ptr::null(), first, &mut size) };
        if result == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if result != ERROR_SUCCESS {
            break;
        }
        // SAFETY: Windows filled in the list, whose entries point into the room or are null.
        unsafe {
            let mut next = first.cast_const();
            while let Some(entry) = next.as_ref() {
                next = entry.Next;
                let mut address = entry.FirstUnicastAddress;
                let mut local = false;
                while let Some(one) = address.as_ref() {
                    address = one.Next;
                    let socket = one.Address.lpSockaddr.cast::<SOCKADDR_IN>();
                    if let Some(socket) = socket.as_ref().filter(|s| s.sin_family == AF_INET) {
                        let ip = u32::from_be(socket.sin_addr.S_un.S_addr);
                        local |= Ipv4Addr::from(ip).is_private();
                    }
                }
                if local && entry.OperStatus == IfOperStatusUp && entry.PhysicalAddressLength == 6 {
                    let [a, b, c, d, e, f, ..] = entry.PhysicalAddress;
                    found.push([a, b, c, d, e, f]);
                }
            }
        }
        break;
    }
    found.truncate(MOST);
    found
}

#[cfg(test)]
mod tests {
    /// A computer without a network has none, so only their form is checked.
    #[test]
    fn cards_are_real_addresses() {
        let cards = super::cards();
        println!("{} cards", cards.len());
        assert!(cards.len() <= super::MOST);
        assert!(cards.iter().all(|card| card[0] & 1 == 0 && *card != [0; 6]));
    }
}
