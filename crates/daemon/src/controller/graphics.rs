mod switch;
use super::{Controller, LactAccess, lact::Session};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{Error, Result, Write},
    os::unix::net::UnixStream,
    time::Duration,
};
use tuf_core::graphics::{Action, AsusGraphics, BackendVendor, Hotplug, Mode, Switching};
use tuf_hardware::graphics::asus_graphics;
use tuf_protocol::{Request, curve::UniqueValue};
use zbus::{
    blocking::{Connection, Proxy, connection::Builder, fdo::DBusProxy},
    names::BusName,
    zvariant::{OwnedObjectPath, OwnedValue},
};

const GFX: &str = "org.supergfxctl.Daemon";

const UNITS: [&str; 5] = [
    "nvidia-powerd.service",
    "supergfxd.service",
    "lactd.service",
    "asusd.service",
    "asus-shutdown.service",
];

fn mode(n: u32) -> Option<Mode> {
    [
        Mode::Hybrid,
        Mode::Integrated,
        Mode::NvidiaNoModeset,
        Mode::Vfio,
        Mode::AsusEgpu,
        Mode::AsusMuxDgpu,
    ]
    .get(usize::try_from(n).ok()?)
    .copied()
}
fn switching(proxy: &Proxy<'_>) -> Option<Switching> {
    let reported = mode(proxy.call("Mode", &()).ok()?)?;
    let advertised: Vec<u32> = proxy.call("Supported", &()).ok()?;
    let mut supported = Vec::new();
    for n in advertised {
        let m = mode(n)?;
        if supported.contains(&m) {
            return None;
        }
        supported.push(m);
    }
    if supported.is_empty() {
        return None;
    }
    let pending = match proxy.call("PendingMode", &()).ok()? {
        6 => None,
        n => Some(mode(n)?),
    };
    let action: u32 = proxy.call("PendingUserAction", &()).ok()?;
    let required = *[
        Action::Logout,
        Action::Reboot,
        Action::SwitchToIntegrated,
        Action::AsusEgpuDisable,
        Action::Nothing,
    ]
    .get(usize::try_from(action).ok()?)?;
    let (configured, _, _, always_reboot, no_logind, _, hotplug): (
        u32,
        bool,
        bool,
        bool,
        bool,
        u64,
        u32,
    ) = proxy.call("Config", &()).ok()?;
    let vendor = proxy
        .call::<_, _, String>("Vendor", &())
        .ok()
        .and_then(BackendVendor::decode);
    Some(Switching {
        vendor,
        reported,
        configured: mode(configured)?,
        supported,
        pending,
        required,
        always_reboot,
        no_logind,
        hotplug_type: match hotplug {
            0 => Hotplug::Std,
            1 => Hotplug::Asus,
            2 => Hotplug::None,
            _ => return None,
        },
    })
}

pub(super) fn backend(c: &Connection) -> Option<(String, Switching)> {
    let bus = DBusProxy::new(c).ok()?;
    let name = BusName::try_from(GFX).ok()?;
    let owner = bus.get_name_owner(name.clone()).ok()?;
    if bus
        .get_connection_unix_user(BusName::try_from(owner.as_str()).ok()?)
        .ok()?
        != 0
    {
        return None;
    }
    let p = Proxy::new(c, owner.as_str(), "/org/supergfxctl/Gfx", GFX).ok()?;
    if p.call::<_, _, String>("Version", &()).ok()? != "5.2.7" {
        return None;
    }
    let s = switching(&p)?;
    if switching(&p)? != s || bus.get_name_owner(name).ok()? != owner {
        return None;
    }
    Some((owner.to_string(), s))
}

type Unit = (
    String,
    String,
    String,
    String,
    String,
    String,
    OwnedObjectPath,
    u32,
    String,
    OwnedObjectPath,
);
#[derive(PartialEq, Eq)]
struct ServiceIdentity {
    invocation: [u8; 16],
    main_pid: u32,
}

#[derive(PartialEq, Eq)]
struct Services {
    states: Value,
    identities: HashMap<String, ServiceIdentity>,
    job_pending: bool,
}

fn services(c: &Connection, pin: bool) -> Option<Services> {
    let mut names = UNITS.to_vec();
    names.push("tuf-powerd@*.service");
    let mut states = json!({});
    let mut identities = HashMap::new();
    let mut job_pending = false;
    for unit in list_units(c, &names)? {
        job_pending |= unit.7 != 0;
        if pin && unit.3 == "active" {
            let props = Proxy::new(
                c,
                "org.freedesktop.systemd1",
                unit.6.as_str(),
                "org.freedesktop.DBus.Properties",
            )
            .ok()?;
            let id: OwnedValue = props
                .call("Get", &("org.freedesktop.systemd1.Unit", "InvocationID"))
                .ok()?;
            let bytes: [u8; 16] = Vec::<u8>::try_from(id).ok()?.try_into().ok()?;
            if bytes == [0; 16] {
                return None;
            }
            let pid: OwnedValue = props
                .call("Get", &("org.freedesktop.systemd1.Service", "MainPID"))
                .ok()?;
            let main_pid = u32::try_from(pid).ok()?;
            if !matches!(
                (unit.4.as_str(), main_pid),
                ("running", 2..) | ("exited", 0)
            ) {
                return None;
            }
            identities.insert(
                unit.0.clone(),
                ServiceIdentity {
                    invocation: bytes,
                    main_pid,
                },
            );
        }
        states[unit.0] = json!(unit.3);
    }
    for key in UNITS {
        if states.get(key).is_none() {
            states[key] = json!("not_loaded");
        }
    }
    Some(Services {
        states,
        identities,
        job_pending,
    })
}

fn list_units(c: &Connection, names: &[&str]) -> Option<Vec<Unit>> {
    let p = Proxy::new(
        c,
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
    )
    .ok()?;
    p.call("ListUnitsByPatterns", &(Vec::<String>::new(), names))
        .ok()
}

pub(super) struct UnitState {
    pub(super) active_state: String,
    pub(super) job_pending: bool,
}

pub(super) fn unit_states(c: &Connection, names: &[&str]) -> Option<HashMap<String, UnitState>> {
    let mut data = HashMap::new();
    for u in list_units(c, names)? {
        data.insert(
            u.0,
            UnitState {
                active_state: u.3,
                job_pending: u.7 != 0,
            },
        );
    }
    Some(data)
}
fn sessions(c: &Connection) -> Option<usize> {
    let bus = DBusProxy::new(c).ok()?;
    let service = BusName::try_from("org.freedesktop.login1").ok()?;
    let owner = bus.get_name_owner(service.clone()).ok()?;
    let p = Proxy::new(
        c,
        owner.as_str(),
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .ok()?;
    let list: Vec<(String, u32, String, String, OwnedObjectPath)> =
        p.call("ListSessions", &()).ok()?;
    if list.len() > 12 {
        return None;
    }
    let mut count = 0;
    for (_, _, _, _, path) in list {
        let props = Proxy::new(
            c,
            owner.as_str(),
            path.as_str(),
            "org.freedesktop.DBus.Properties",
        )
        .ok()?;
        let v: HashMap<String, OwnedValue> = props
            .call("GetAll", &("org.freedesktop.login1.Session",))
            .ok()?;
        let get = |k: &str| <&str>::try_from(v.get(k)?).ok();
        if get("Class")? == "user"
            && matches!(get("Type")?, "wayland" | "x11" | "mir")
            && matches!(get("State")?, "active" | "online")
        {
            count += 1;
        }
    }
    (bus.get_name_owner(service).ok()? == owner).then_some(count)
}

pub(super) fn sample(path: &std::path::Path, address: &str) -> Result<Value> {
    helper(path, address, false)
}
pub(super) fn audit_sample(path: &std::path::Path, address: &str) -> Result<Value> {
    helper(path, address, true)
}
fn helper(path: &std::path::Path, address: &str, audit: bool) -> Result<Value> {
    use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
    let fd = net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        None,
    )?;
    net::connect(&fd, &SocketAddrUnix::new(path)?)?;
    let mut socket = UnixStream::from(fd);
    socket.set_nonblocking(false)?;
    if rustix::net::sockopt::socket_peercred(&socket)?.uid.as_raw() != 0 {
        return Err(Error::other("untrusted probe socket"));
    }
    socket.set_write_timeout(Some(Duration::from_millis(500)))?;
    if audit {
        socket.write_all(b"audit:")?;
    }
    socket.write_all(address.as_bytes())?;
    socket.shutdown(std::net::Shutdown::Write)?;
    read_sample(&mut socket, address, audit)
}

fn read_sample(socket: &mut UnixStream, address: &str, audit: bool) -> Result<Value> {
    let invalid = || Error::other("invalid NVML helper reply");
    let UniqueValue(data) = tuf_protocol::session::receive(socket, Duration::from_secs(6))?;
    let fields = data.as_object().ok_or_else(invalid)?;
    if let Some(error) = fields.get("error") {
        if fields.len() != 1 {
            return Err(invalid());
        }
        return Err(Error::other(error.as_str().ok_or_else(invalid)?.to_owned()));
    }
    if data["address"] != address {
        return Err(Error::other("NVML returned a different device"));
    }
    if audit {
        if fields.len() != 3 || !data["lact_target"].is_string() || !data["settings"].is_object() {
            return Err(Error::other("missing recovery settings sample"));
        }
    } else if fields.contains_key("lact_target") || fields.contains_key("settings") {
        return Err(invalid());
    }
    Ok(data)
}

impl Controller {
    fn eligible_gpu(
        &self,
        v: &Value,
        backend_state: Option<&Switching>,
        asus: AsusGraphics,
    ) -> bool {
        v["active_nvidia"].is_string()
            && backend_state.is_some_and(|s| {
                s.idle()
                    && asus.blocker(s.reported).is_none()
                    && s.supported.contains(&s.reported)
                    && matches!(s.reported, Mode::Hybrid | Mode::AsusMuxDgpu)
            })
            && tuf_hardware::discovery::supported(&self.paths.sys, &self.paths.cpuinfo)
    }

    fn inspect_graphics(
        &self,
        request: &Request,
        bus: Option<&Connection>,
        session: Option<&mut Session>,
        mut recheck: impl FnMut() -> Result<()>,
        v: &mut Value,
    ) -> Result<()> {
        let address = v["active_nvidia"]
            .as_str()
            .ok_or_else(|| Error::other("no active NVIDIA target"))?
            .to_owned();
        if matches!(request, Request::GpuProbe {}) {
            if v["can_probe"] != true {
                return Err(Error::other(
                    "requires active supported NVIDIA and stable Hybrid or dedicated mode",
                ));
            }
            v["nvml"] = sample(
                self.paths
                    .nvml
                    .as_deref()
                    .ok_or_else(|| Error::other("NVML disabled"))?,
                &address,
            )?;
        } else {
            let audit = matches!(request, Request::GpuAudit {});
            if v["can_read_curve"] != true || (audit && v["can_audit"] != true) {
                return Err(Error::other(
                    "requires trusted LACT and an active supported NVIDIA GPU in a stable mode",
                ));
            }
            let c = bus.ok_or_else(|| Error::other("missing system bus"))?;
            let session = session.ok_or_else(|| Error::other("missing LACT session"))?;
            let helper = if audit {
                Some((
                    self.paths
                        .nvml
                        .as_deref()
                        .ok_or_else(|| Error::other("NVML disabled"))?,
                    self.paths
                        .journal
                        .parent()
                        .ok_or_else(|| Error::other("missing controller state dir"))?,
                ))
            } else {
                None
            };
            v["vf_curve"] = session.curve(
                c,
                &self.paths.sys,
                &address,
                &v["services"],
                helper,
                &mut recheck,
            )?;
        }
        if tuf_hardware::graphics::inventory(&self.paths.sys)?["active_nvidia"] != address {
            return Err(Error::other("GPU changed during inspection"));
        }
        recheck()
    }

    fn stage_switch(
        &self,
        c: Option<&Connection>,
        observation: Option<&(String, Switching)>,
        pending_job: Option<bool>,
        req: switch::Transition,
        tracker: &mut tuf_core::graphics::Tracker,
        v: &mut Value,
    ) -> Result<()> {
        if pending_job != Some(false) {
            return Err(Error::other(
                "graphics service state unavailable or job pending",
            ));
        }
        let run_dir = self
            .paths
            .graphics_switch
            .as_deref()
            .ok_or_else(|| Error::other("controller graphics switching disabled"))?;
        let c = c.ok_or_else(|| Error::other("missing system bus"))?;
        let (owner, state) =
            observation.ok_or_else(|| Error::other("supergfxd unavailable or unstable"))?;
        let receipt = switch::execute(c, owner, state, req, v.get("previews"), run_dir)?;
        let refreshed = backend(c);
        v["last_transition"] =
            json!(tracker.observe(refreshed.as_ref().map(|(o, s)| (o.as_str(), s))));
        let refreshed_state = refreshed.as_ref().map(|(_, s)| s);
        v["supergfxd"] = json!(refreshed_state);
        let asus = asus_graphics(&self.paths.sys);
        v["asus_graphics"] = json!(asus);
        let open = sessions(c);
        v["graphical_sessions"] = json!(open);
        let previews = refreshed_state
            .map(|s| s.previews(open, &v["services"], pending_job, asus, &v["devices"]));
        v["previews"] = json!(previews);
        let targets = switch::switchable_targets(
            true,
            refreshed_state,
            v.get("previews"),
            std::path::Path::new(switch::JOURNAL),
        );
        v["can_switch"] = json!(!targets.is_empty());
        v["switchable_targets"] = json!(targets);
        v["can_probe"] = json!(false);
        v["can_read_curve"] = json!(false);
        v["can_audit"] = json!(false);
        v["switched"] = receipt;
        Ok(())
    }

    fn graphics_access(
        &self,
        request: &Request,
    ) -> Result<(bool, bool, bool, bool, Option<std::fs::File>)> {
        let managed = self.mode == "managed";
        let switch_enabled = managed && self.paths.graphics_switch.is_some();
        let private = managed && self.paths.lact == LactAccess::Private;
        let vf = managed
            && self.paths.lact != LactAccess::Profiles
            && !self.paths.cooling
            && self.paths.powerd.is_none();
        let enabled = managed && self.paths.nvml.is_some();
        match request {
            Request::GpuSwitch { .. } if !switch_enabled => {
                return Err(Error::other("controller graphics switching disabled"));
            }
            Request::GpuAudit {} if !(private && vf && self.paths.nvml.is_some()) => {
                return Err(Error::other("private LACT audit disabled"));
            }
            Request::GpuCurve {} if !vf => {
                return Err(Error::other("LACT V/F inspection disabled"));
            }
            Request::GpuProbe {}
                if self.powerd_enabled()
                    && matches!(
                        self.powerd_status()["journal"]["stage"].as_str(),
                        Some("running" | "starting" | "stopping")
                    ) =>
            {
                return Err(Error::other("NVML reserved for Dynamic Boost supervision"));
            }
            Request::GpuProbe {} if !enabled => {
                return Err(Error::other("NVML inspection disabled"));
            }
            _ => {}
        }
        let lease = if matches!(request, Request::GpuAudit {} | Request::GpuSwitch { .. }) {
            Some(self.paths.lock()?)
        } else {
            None
        };
        Ok((switch_enabled, private, vf, enabled, lease))
    }

    pub(super) fn graphics(&self, request: &Request) -> Result<Value> {
        let probe = matches!(request, Request::GpuProbe {});
        let curve = matches!(request, Request::GpuCurve {});
        let audit = matches!(request, Request::GpuAudit {});
        let (switch_enabled, private, vf, enabled, _lease) = self.graphics_access(request)?;
        let mut tracker = self
            .graphics_lock
            .try_lock()
            .map_err(|_| Error::other("graphics observation busy"))?;
        let mut v = tuf_hardware::graphics::inventory(&self.paths.sys)?;
        v["writable"] = json!(false);
        v["owner"] = json!("unmanaged");
        v["manual_cap_mw"] = Value::Null;
        v["dynamic_boost_active"] = Value::Null;
        let c = Builder::system()
            .ok()
            .and_then(|b| b.method_timeout(Duration::from_millis(500)).build().ok());
        let open = c.as_ref().and_then(sessions);
        v["graphical_sessions"] = json!(open);
        let observed_services = c.as_ref().and_then(|bus| services(bus, curve || audit));
        v["services"] = json!(observed_services.as_ref().map(|s| &s.states));
        let pending = observed_services.as_ref().map(|s| s.job_pending);
        v["graphics_service_job_pending"] = json!(pending);
        if (curve || audit) && pending == Some(true) {
            return Err(Error::other("graphics service job pending"));
        }
        let mut session = None;
        if v["services"]["lactd.service"] == "active" {
            session = c.as_ref().and_then(|bus| Session::open(bus, private));
            v["lact"] = json!(session.as_ref().map(|s| &s.profiles));
        }
        let observation = c.as_ref().and_then(backend);
        v["last_transition"] =
            json!(tracker.observe(observation.as_ref().map(|(owner, s)| (owner.as_str(), s))));
        let backend_state = observation.as_ref().map(|(_, state)| state);
        v["supergfxd"] = json!(backend_state);
        let asus = asus_graphics(&self.paths.sys);
        v["asus_graphics"] = json!(asus);
        let previews =
            backend_state.map(|s| s.previews(open, &v["services"], pending, asus, &v["devices"]));
        v["previews"] = json!(previews);
        let eligible = self.eligible_gpu(&v, backend_state, asus);
        let can_probe = enabled && eligible;
        let can_curve = vf && eligible && pending == Some(false) && v["lact"].is_object();
        v["lact_curve_enabled"] = json!(vf);
        v["can_read_curve"] = json!(can_curve);
        v["nvml_enabled"] = json!(enabled);
        v["can_probe"] = json!(can_probe);
        v["private_lact"] = json!(private);
        v["can_audit"] = json!(private && can_curve && enabled);
        let targets = switch::switchable_targets(
            switch_enabled,
            backend_state,
            v.get("previews"),
            std::path::Path::new(switch::JOURNAL),
        );
        v["graphics_switch_enabled"] = json!(switch_enabled);
        v["can_switch"] = json!(!targets.is_empty());
        v["switchable_targets"] = json!(targets);
        if let Request::GpuSwitch {
            target,
            expected_source,
        } = *request
        {
            self.stage_switch(
                c.as_ref(),
                observation.as_ref(),
                pending,
                switch::Transition {
                    target,
                    expected_source,
                },
                &mut tracker,
                &mut v,
            )?;
            return Ok(v);
        }
        if probe || curve || audit {
            let recheck = || {
                if (curve || audit)
                    && c.as_ref().and_then(|bus| services(bus, true)) != observed_services
                {
                    return Err(Error::other(
                        "graphics service state changed during inspection",
                    ));
                }
                let current = c.as_ref().and_then(backend);
                if current != observation || asus_graphics(&self.paths.sys) != asus {
                    tracker.observe(current.as_ref().map(|(owner, s)| (owner.as_str(), s)));
                    return Err(Error::other("graphics mode changed during inspection"));
                }
                Ok(())
            };
            self.inspect_graphics(request, c.as_ref(), session.as_mut(), recheck, &mut v)?;
        }
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDRESS: &str = "0000:02:00.0";

    fn reply(fields: &str, audit: bool) -> Result<Value> {
        let (mut client, mut server) = UnixStream::pair()?;
        writeln!(server, r#"{{{fields},"address":"{ADDRESS}"}}"#)?;
        read_sample(&mut client, ADDRESS, audit)
    }

    #[test]
    fn nvml_probe_rejects_private_or_ambiguous_replies() {
        for fields in [
            r#""settings":{"power_limit_mw":95000},"lact_target":"private-id""#,
            r#""lact_target":"private-id""#,
            r#""settings":null"#,
            r#""address":"0000:0b:00.0""#,
            r#""hardware_or_thermal_slowdown":true,"hardware_or_thermal_slowdown":false"#,
            r#""temperature_c":99,"temperature_c":50"#,
            r#""error":null,"draw_mw":10000"#,
        ] {
            assert!(reply(fields, false).is_err(), "{fields}");
        }
    }

    #[test]
    fn nvml_audit_rejects_ambiguous_settings() {
        let fields = r#""lact_target":"private-id","settings":{"offsets":{"0":{"graphics":{"current":120,"current":0}}}}"#;
        let error = reply(fields, true).unwrap_err();
        assert!(!error.to_string().contains("private-id"));
        assert!(reply(r#""temperature_c":50"#, true).is_err());
        assert!(
            reply(
                r#""settings":{},"lact_target":"private-id","draw_mw":10000"#,
                true
            )
            .is_err()
        );
    }

    #[test]
    fn nvml_readers_keep_valid_samples_and_helper_failures_distinct() -> Result<()> {
        assert_eq!(reply(r#""temperature_c":50"#, false)?["temperature_c"], 50);
        let audit = reply(
            r#""lact_target":"private-id","settings":{"offsets":null}"#,
            true,
        )?;
        assert_eq!(audit["settings"], json!({"offsets":null}));
        let (mut client, mut server) = UnixStream::pair()?;
        server.write_all(b"{\"error\":\"NVML identity mismatch\"}\n")?;
        let error = read_sample(&mut client, ADDRESS, true).unwrap_err();
        assert_eq!(error.to_string(), "NVML identity mismatch");
        Ok(())
    }
}
