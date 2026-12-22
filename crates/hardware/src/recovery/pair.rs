use crate::{
    discovery::attribute,
    graphics::{
        audio,
        branch::{self, Branch},
    },
    recovery::DgpuEnable,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Error, Result, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use tuf_core::graphics::recovery::AmdConsole;

const ROOT: &str = "devices/pci0000:00/0000:00:01.1";
const DISPLAY: &str = "0000:01:00.0";
const AUDIO: &str = "0000:01:00.1";
const FLAG: &str = "devices/platform/asus-nb-wmi/dgpu_disable";
const AMD: &str = "0000:66:00.0";

type Node = (u64, u64);

fn require(ok: bool, message: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::other(message))
    }
}

fn attr(path: &Path, name: &str) -> Result<String> {
    attribute(&path.join(name)).ok_or_else(|| Error::other(format!("missing PCI {name}")))
}

fn endpoint(path: &Path) -> Result<Node> {
    let m = path.symlink_metadata()?;
    require(m.is_file() && m.nlink() == 1, "unexpected sysfs attribute")?;
    Ok((m.dev(), m.ino()))
}

struct Request {
    file: File,
    path: PathBuf,
    identity: Node,
}
impl Request {
    fn pin(path: PathBuf) -> Result<Self> {
        let identity = endpoint(&path)?;
        let file = File::options().write(true).open(&path)?;
        let m = file.metadata()?;
        require((m.dev(), m.ino()) == identity, "changed sysfs endpoint")?;
        Ok(Self {
            file,
            path,
            identity,
        })
    }
    fn once(mut self) -> Result<()> {
        require(
            endpoint(&self.path)? == self.identity,
            "replaced sysfs endpoint",
        )?;
        require(self.file.write(b"1")? == 1, "short sysfs request")
    }
}

pub(super) fn peers(sys: &Path) -> Result<Value> {
    let pci = sys.join("bus/pci/devices");
    let mut nodes = BTreeMap::new();
    for entry in fs::read_dir(&pci)? {
        let entry = entry?;
        let id = entry
            .file_name()
            .into_string()
            .map_err(|_| Error::other("invalid PCI name"))?;
        if matches!(id.as_str(), DISPLAY | AUDIO) {
            continue;
        }
        let p = entry.path().canonicalize()?;
        let m = p.metadata()?;
        let driver = match fs::read_link(p.join("driver")) {
            Ok(d) => Some(d),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let mut row = json!([
            m.dev(),
            m.ino(),
            driver,
            attr(&p, "vendor")?,
            attr(&p, "device")?,
            attr(&p, "class")?,
            attr(&p, "power/control")?
        ]);
        if matches!(id.as_str(), "0000:66:00.1" | "0000:66:00.6") {
            let display = id.ends_with(".1");
            let expected = if display {
                ("0x1002", "0x1640")
            } else {
                ("0x1022", "0x15e3")
            };
            require(
                row[3] == expected.0
                    && row[4] == expected.1
                    && row[5] == "0x040300"
                    && attr(&p, "driver_override")? == "(null)"
                    && p.join("driver").canonicalize()?
                        == sys.join("bus/pci/drivers/snd_hda_intel"),
                "unexpected AMD HDA peer",
            )?;
            row = json!([
                row,
                audio::peer(&p, display).ok_or_else(|| Error::other("missing peer endpoints"))?
            ]);
        }
        nodes.insert(id, row);
    }
    require(
        nodes.contains_key("0000:66:00.1")
            && nodes.contains_key("0000:66:00.6")
            && sys.join("class/graphics/fb0/device").canonicalize()?
                == pci.join(AMD).canonicalize()?
            && attr(&sys.join("class/dmi/id"), "bios_version")? == "FA507UI.313",
        "AMD framebuffer, firmware or HDA peer missing",
    )?;
    Ok(json!(nodes))
}

fn policy(root: &Path) -> Result<Value> {
    let mut values = Vec::new();
    for addr in [DISPLAY, AUDIO] {
        let p = root.join(addr);
        let power = attr(&p, "power/control")?;
        require(
            matches!(power.as_str(), "auto" | "on") && attr(&p, "driver_override")? == "(null)",
            "unexpected NVIDIA driver override or power policy",
        )?;
        values.push(json!([attr(&p, "class")?, power]));
    }
    Ok(json!(values))
}

fn branch(sys: &Path) -> Result<Branch> {
    branch::observe(sys).ok_or_else(|| Error::other("unverified NVIDIA branch"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PairLeg {
    Pci,
    FirmwareCycle,
    EcoHold,
}

#[doc=include_str!("../../docs/pair.md")]
pub struct PairTrial {
    sys: PathBuf,
    baseline: Branch,
    peer_state: Value,
    policies: Value,
    audio: Request,
    display: Request,
    scan: Request,
    disable: Option<Request>,
    leg: PairLeg,
}

impl PairTrial {
    #[doc=include_str!("../../docs/pair.md")]
    pub fn prepare(leg: PairLeg) -> Result<Self> {
        let sys = PathBuf::from("/sys");
        let root = sys.join(ROOT);
        let baseline = branch(&sys)?;
        require(baseline.identity().is_some(), "both functions required")?;
        let trial = Self {
            baseline,
            peer_state: peers(&sys)?,
            policies: policy(&root)?,
            audio: Request::pin(root.join(AUDIO).join("remove"))?,
            display: Request::pin(root.join(DISPLAY).join("remove"))?,
            scan: Request::pin(root.join("pci_bus/0000:01/rescan"))?,
            leg,
            disable: (leg != PairLeg::Pci)
                .then(|| Request::pin(sys.join(FLAG)))
                .transpose()?,
            sys,
        };
        trial.identity()?;
        Ok(trial)
    }

    #[doc=include_str!("../../docs/pair.md")]
    pub fn identity(&self) -> Result<String> {
        let current = branch(&self.sys)?;
        require(
            current == self.baseline
                && peers(&self.sys)? == self.peer_state
                && policy(&self.sys.join(ROOT))? == self.policies,
            "PCI baseline drift",
        )?;
        let id = current
            .identity()
            .ok_or_else(|| Error::other("missing NVIDIA pair"))?;
        Ok(format!(
            "{id}:{}:{}:{}",
            self.audio.identity.1, self.display.identity.1, self.scan.identity.1
        ))
    }

    #[must_use]
    pub fn evidence(&self) -> Value {
        json!({"neighbors":self.peer_state,"nvidia":self.policies})
    }

    #[doc=include_str!("../../docs/pair.md")]
    pub fn execute(self, check: impl Fn() -> Result<AmdConsole>) -> Result<Value> {
        use AmdConsole::{DisplayOnly, EmptyFlagClear, EmptyFlagSet, PairObserved};
        let before = self.identity()?;
        let sys = &self.sys;
        let guard = |expected| -> Result<Branch> {
            let current = branch(sys)?;
            require(
                self.baseline.same_bus(&current) && peers(sys)? == self.peer_state,
                "bridge or neighboring devices changed",
            )?;
            let observed = check()?;
            require(
                observed == expected && branch(sys)? == current && peers(sys)? == self.peer_state,
                "AMD console or PCI checkpoint changed",
            )?;
            Ok(current)
        };
        require(
            guard(PairObserved)? == self.baseline && policy(&sys.join(ROOT))? == self.policies,
            "pair replaced",
        )?;
        self.audio.once()?;
        let display = settle(|| guard(DisplayOnly))?;
        require(
            self.baseline.display_survived(&display) && guard(DisplayOnly)? == display,
            "display replaced",
        )?;
        self.display.once()?;
        settle(|| guard(EmptyFlagClear))?;
        let firmware = self.disable.is_some();
        let mut scan = true;
        if let Some(disable) = self.disable {
            guard(EmptyFlagClear)?;
            disable.once()?;
            settle(|| guard(EmptyFlagSet))?;
            let enable = DgpuEnable::prepare(sys, Path::new("/proc/cpuinfo"))?;
            guard(EmptyFlagSet)?;
            if self.leg == PairLeg::EcoHold {
                thread::sleep(Duration::from_millis(500));
                enable.verify()?;
                guard(EmptyFlagSet)?;
                return Ok(
                    json!({"baseline":before,"eco_observed":true,"firmware_cycle":false,"scoped_scan":false,"pair_observed":false,"peers_unchanged":true,"review_required":true}),
                );
            }
            let (_, clear) = enable.execute()?;
            require(clear, "enable not independently confirmed; review firmware")?;
            scan = match check()? {
                PairObserved => false,
                EmptyFlagClear => true,
                _ => return Err(Error::other("partial or unverified spontaneous return")),
            };
        }
        if scan {
            guard(EmptyFlagClear)?;
            self.scan.once()?;
        }
        let after = settle(|| guard(PairObserved))?;
        thread::sleep(Duration::from_millis(500));
        require(
            guard(PairObserved)? == after && policy(&sys.join(ROOT))? == self.policies,
            "unstable return or changed power policy",
        )?;
        Ok(
            json!({"baseline":before,"firmware_cycle":firmware,"scoped_scan":scan,"pair_observed":true,"peers_unchanged":true,"review_required":true}),
        )
    }
}

fn settle<T>(read: impl Fn() -> Result<T>) -> Result<T> {
    for _ in 0..20 {
        if let Ok(value) = read() {
            return Ok(value);
        }
        thread::sleep(Duration::from_millis(200));
    }
    read()
}
