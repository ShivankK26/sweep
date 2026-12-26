//! Which TCP ports a process serves, and whether somebody is connected. Only reads.

use std::{io, net::SocketAddr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TcpSocket {
    pub local: SocketAddr,
    pub state: SocketState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocketState {
    Listening,
    Connected,
    /// Opening or closing.
    Other,
}

impl TcpSocket {
    /// Whether this Mac itself can reach it as "localhost".
    pub fn is_local(&self) -> bool {
        let address = self.local.ip().to_canonical();
        address.is_loopback() || address.is_unspecified()
    }
}

/// All TCP sockets of a process. An error means that it is not known, never "none".
pub fn of_process(pid: i32) -> io::Result<Vec<TcpSocket>> {
    os::of_process(pid)
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod os {
    use std::{
        ffi::c_int,
        io,
        net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    };

    use super::{SocketState, TcpSocket};
    use crate::in_use::macos::{checked, open_files};

    // From <sys/proc_info.h>; not in the libc crate.
    const FD_SOCKET: u32 = 2;
    const PROC_PIDFDSOCKETINFO: c_int = 3;
    const KIND_TCP: u32 = 2;

    /// Where the fields are in `struct socket_fdinfo`, which has 792 bytes and many
    /// parts that do not matter here. A test compares the result with a real socket.
    mod offset {
        pub const FAMILY: usize = 184;
        pub const KIND: usize = 256;
        /// Of `insi_lport`.
        pub const PORT: usize = 268;
        /// 16 bytes; an IPv4 address is in the last 4.
        pub const ADDRESS: usize = 312;
        pub const STATE: usize = 344;
        pub const END: usize = 348;
    }

    pub fn of_process(pid: i32) -> io::Result<Vec<TcpSocket>> {
        let mut sockets = Vec::new();
        for file in open_files(pid)? {
            if file.kind == FD_SOCKET {
                sockets.extend(socket(pid, file.fd)?);
            }
        }
        Ok(sockets)
    }

    /// `None` if it is not TCP, or was closed in the meantime.
    fn socket(pid: i32, fd: i32) -> io::Result<Option<TcpSocket>> {
        // Aligned for the numbers in it, and larger than needed.
        let mut info = [0u64; 128];
        let size = size_of_val(&info) as c_int;
        let buffer = info.as_mut_ptr().cast();
        // SAFETY: `buffer` is valid for writes of `size` bytes.
        let used = checked(|| unsafe {
            libc::proc_pidfdinfo(pid, fd, PROC_PIDFDSOCKETINFO, buffer, size)
        });
        match used {
            Err(e) if matches!(e.raw_os_error(), Some(libc::EBADF | libc::ENOENT)) => {
                return Ok(None);
            }
            Err(e) => return Err(e),
            Ok(used) if used < offset::END => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected socket info size",
                ));
            }
            Ok(_) => {}
        }
        let bytes: Vec<u8> = info.iter().flat_map(|part| part.to_ne_bytes()).collect();
        Ok(parse(&bytes))
    }

    fn parse(info: &[u8]) -> Option<TcpSocket> {
        let number = |at: usize| {
            let bytes = info.get(at..at + 4)?.try_into().ok()?;
            Some(u32::from_ne_bytes(bytes))
        };
        if number(offset::KIND)? != KIND_TCP {
            return None;
        }
        let address: [u8; 16] = info.get(offset::ADDRESS..offset::ADDRESS + 16)?.try_into().ok()?;
        let address = match number(offset::FAMILY)? as c_int {
            libc::AF_INET => {
                let [.., a, b, c, d] = address;
                IpAddr::V4(Ipv4Addr::new(a, b, c, d))
            }
            _ => IpAddr::V6(Ipv6Addr::from(address)),
        };
        // In the order of the network, at the start of a larger number.
        let port = u16::from_be(number(offset::PORT)? as u16);
        Some(TcpSocket {
            local: SocketAddr::new(address, port),
            state: match number(offset::STATE)? {
                1 => SocketState::Listening,
                3 | 4 => SocketState::Connected,
                _ => SocketState::Other,
            },
        })
    }
}

#[cfg(not(target_os = "macos"))]
mod os {
    use std::{
        collections::HashSet,
        fs, io,
        net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    };

    use super::{SocketState, TcpSocket};

    pub fn of_process(pid: i32) -> io::Result<Vec<TcpSocket>> {
        let mut own = HashSet::new();
        for file in fs::read_dir(format!("/proc/{pid}/fd"))? {
            // Closed in the meantime.
            let Ok(target) = fs::read_link(file?.path()) else { continue };
            let target = target.to_string_lossy();
            own.extend(
                target
                    .strip_prefix("socket:[")
                    .and_then(|rest| rest.strip_suffix(']')?.parse::<u64>().ok()),
            );
        }
        let mut sockets = Vec::new();
        for table in ["tcp", "tcp6"] {
            let table = match fs::read_to_string(format!("/proc/{pid}/net/{table}")) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                table => table?,
            };
            let rows = table.lines().skip(1).filter_map(parse);
            sockets.extend(rows.filter(|(id, _)| own.contains(id)).map(|(_, socket)| socket));
        }
        Ok(sockets)
    }

    /// One line, with the inode of the socket.
    fn parse(line: &str) -> Option<(u64, TcpSocket)> {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let (address, port) = fields.get(1)?.split_once(':')?;
        // Numbers of 32 bits in the order of this machine.
        let bytes: Vec<u8> = (0..address.len() / 8)
            .filter_map(|n| u32::from_str_radix(address.get(n * 8..n * 8 + 8)?, 16).ok())
            .flat_map(u32::to_ne_bytes)
            .collect();
        let address = match bytes.as_slice() {
            &[a, b, c, d] => IpAddr::V4(Ipv4Addr::new(a, b, c, d)),
            bytes => IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?)),
        };
        let state = match *fields.get(3)? {
            "0A" => SocketState::Listening,
            "01" | "03" => SocketState::Connected,
            _ => SocketState::Other,
        };
        let local = SocketAddr::new(address, u16::from_str_radix(port, 16).ok()?);
        Some((fields.get(9)?.parse().ok()?, TcpSocket { local, state }))
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::net::{TcpListener, TcpStream};

    use super::*;

    /// With real sockets, on macOS and on Linux.
    #[test]
    fn sees_what_this_process_listens_to_and_who_is_connected() {
        let me = std::process::id() as i32;
        for address in ["127.0.0.1:0", "0.0.0.0:0", "[::1]:0"] {
            let Ok(server) = TcpListener::bind(address) else {
                assert!(address.starts_with('['), "every machine has IPv4");
                continue;
            };
            let local = server.local_addr().unwrap();
            let states = || -> Vec<SocketState> {
                let mut found = of_process(me).unwrap();
                found.retain(|socket| socket.local.port() == local.port());
                assert!(found.iter().all(TcpSocket::is_local), "{found:?}");
                assert!(found.iter().any(|socket| socket.local == local), "{found:?}");
                found.iter().map(|socket| socket.state).collect()
            };
            assert_eq!(states(), [SocketState::Listening], "{address}");

            let _client = TcpStream::connect(("localhost", local.port()))
                .or_else(|_| TcpStream::connect(local))
                .unwrap();
            let _served = server.accept().unwrap();
            let mut states = states();
            states.sort_by_key(|state| *state as u8);
            assert_eq!(states, [SocketState::Listening, SocketState::Connected], "{address}");
        }
    }

    #[test]
    fn an_unknown_process_is_an_error_and_not_an_empty_list() {
        assert!(of_process(i32::MAX).is_err());
    }

    #[test]
    fn local_means_reachable_as_localhost() {
        let is_local = |address: &str| {
            TcpSocket { local: address.parse().unwrap(), state: SocketState::Listening }.is_local()
        };
        for address in ["127.0.0.1:1", "0.0.0.0:1", "[::1]:1", "[::]:1", "[::ffff:127.0.0.1]:1"] {
            assert!(is_local(address), "{address}");
        }
        for address in ["192.168.1.4:1", "[fe80::1]:1"] {
            assert!(!is_local(address), "{address}");
        }
    }
}
