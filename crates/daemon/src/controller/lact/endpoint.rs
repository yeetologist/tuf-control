use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
use std::{
    fs,
    io::ErrorKind,
    os::unix::{
        fs::{FileTypeExt, MetadataExt},
        net::UnixStream,
    },
    path::Path,
    time::Duration,
};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::OwnedValue,
};

const PUBLIC: &str = "/run/lactd.sock";
const DIRECTORY: &str = "/run/tuf-lact";
const PRIVATE: &str = "/run/tuf-lact/lactd.sock";

#[derive(PartialEq, Eq)]
pub(super) struct Endpoint {
    pub(super) private: bool,
    pid: u32,
    invocation: [u8; 16],
    directory_inode: Option<u64>,
    device: u64,
    inode: u64,
    mode: u32,
    group: u32,
}

fn matches_deployment(actual: &str, variable: &str) -> Option<bool> {
    let expected = std::env::var_os(variable)?;
    let expected = Path::new(&expected).canonicalize().ok()?;
    Some(
        expected.starts_with("/nix/store")
            && expected.is_file()
            && Path::new(actual).canonicalize().ok()? == expected,
    )
}

fn private_directory(props: &Proxy<'_>) -> Option<u64> {
    let dir = fs::symlink_metadata(DIRECTORY).ok()?;
    if !dir.is_dir()
        || dir.uid() != 0
        || dir.mode() & 0o7777 != 0o700
        || !matches!(fs::symlink_metadata(PUBLIC),Err(e) if e.kind()==ErrorKind::NotFound)
    {
        return None;
    }
    let service = |name: &str| {
        props
            .call::<_, _, OwnedValue>("Get", &("org.freedesktop.systemd1.Service", name))
            .ok()
    };
    let unit = |name: &str| {
        props
            .call::<_, _, OwnedValue>("Get", &("org.freedesktop.systemd1.Unit", name))
            .ok()
    };
    let (allow, families) =
        <(bool, Vec<String>)>::try_from(service("RestrictAddressFamilies")?).ok()?;
    let no_new_privileges = bool::try_from(service("NoNewPrivileges")?).ok()?;
    let fragment: String = String::try_from(unit("FragmentPath")?).ok()?;
    let drop_ins: Vec<String> = Vec::try_from(unit("DropInPaths")?).ok()?;
    let reload = bool::try_from(unit("NeedDaemonReload")?).ok()?;
    let [overrides] = drop_ins.as_slice() else {
        return None;
    };
    if !no_new_privileges
        || !matches_deployment(&fragment, "TUF_LACT_FRAGMENT")?
        || !matches_deployment(overrides, "TUF_LACT_OVERRIDE")?
        || reload
        || !allow
        || !families.iter().any(|s| s == "AF_UNIX")
        || families
            .iter()
            .any(|s| !matches!(s.as_str(), "AF_UNIX" | "AF_NETLINK"))
        || !bool::try_from(service("PrivateNetwork")?).ok()?
    {
        return None;
    }
    Some(dir.ino())
}

impl Endpoint {
    pub(super) fn read(c: &Connection, private: bool) -> Option<Self> {
        let props = Proxy::new(
            c,
            "org.freedesktop.systemd1",
            "/org/freedesktop/systemd1/unit/lactd_2eservice",
            "org.freedesktop.DBus.Properties",
        )
        .ok()?;
        let property =
            |iface: &str, name: &str| props.call::<_, _, OwnedValue>("Get", &(iface, name)).ok();
        let directory_inode = if private {
            Some(private_directory(&props)?)
        } else {
            None
        };
        let meta = fs::symlink_metadata(if private { PRIVATE } else { PUBLIC }).ok()?;
        if !meta.file_type().is_socket() || meta.uid() != 0 || meta.mode() & 0o007 != 0 {
            return None;
        }
        let pid = u32::try_from(property("org.freedesktop.systemd1.Service", "MainPID")?).ok()?;
        let active_state =
            String::try_from(property("org.freedesktop.systemd1.Unit", "ActiveState")?).ok()?;
        let sub_state =
            String::try_from(property("org.freedesktop.systemd1.Unit", "SubState")?).ok()?;
        if active_state != "active" || sub_state != "running" {
            return None;
        }
        let invocation: [u8; 16] =
            Vec::<u8>::try_from(property("org.freedesktop.systemd1.Unit", "InvocationID")?)
                .ok()?
                .try_into()
                .ok()?;
        if pid < 2 || invocation == [0; 16] {
            return None;
        }
        Some(Self {
            private,
            pid,
            invocation,
            directory_inode,
            device: meta.dev(),
            inode: meta.ino(),
            mode: meta.mode(),
            group: meta.gid(),
        })
    }

    pub(super) fn stable(&self, c: &Connection) -> bool {
        Self::read(c, self.private).as_ref() == Some(self)
    }

    pub(super) fn connect(&self, c: &Connection) -> Option<UnixStream> {
        let path = if self.private { PRIVATE } else { PUBLIC };
        let fd = net::socket_with(
            AddressFamily::UNIX,
            SocketType::STREAM,
            SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
            None,
        )
        .ok()?;
        net::connect(&fd, &SocketAddrUnix::new(path).ok()?).ok()?;
        let peer = net::sockopt::socket_peercred(&fd).ok()?;
        if peer.uid.as_raw() != 0
            || u32::try_from(peer.pid.as_raw_nonzero().get()).ok()? != self.pid
            || !self.stable(c)
        {
            return None;
        }
        let socket = UnixStream::from(fd);
        socket.set_nonblocking(false).ok()?;
        socket
            .set_write_timeout(Some(Duration::from_millis(500)))
            .ok()?;
        Some(socket)
    }
}
