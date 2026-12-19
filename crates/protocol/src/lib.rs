use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{Error, Read, Result, Write},
    os::unix::net::UnixStream,
    time::Duration,
};
use tuf_core::{
    Config, Profile,
    policy::{Domain, PolicyStore, PowerSource, Workload},
};
pub const MAX: u64 = 262_144;
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Status,
    Inspect,
    Capabilities,
    BatteryStatus,
    Charge {
        percent: u8,
    },
    RestoreCharge,
    SaveCharge {
        percent: u8,
    },
    FullOnce {
        minutes: u16,
    },
    CancelFull,
    PolicyStatus,
    PolicyPlan {
        id: String,
        draft: Option<Workload>,
        source: Option<PowerSource>,
    },
    PolicySave {
        store: PolicyStore,
        note: Option<String>,
    },
    PolicyHistory,
    PolicyRestoreRevision {
        revision: u64,
    },
    PolicyMigrate {
        legacy: Config,
        apply: bool,
    },
    PolicyImport {
        store: PolicyStore,
    },
    PolicyExport {
        id: String,
    },
    PolicyPresetUsers {
        domain: Domain,
        id: String,
    },
    Save {
        config: Config,
    },
    Apply {
        id: String,
        draft: Option<Profile>,
        pin: bool,
    },
    Safe,
    Restore,
    ResetCo,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub version: u8,
    pub request: Request,
}
#[doc = include_str!("../docs/transport.md")]
pub fn decode(r: impl Read) -> Result<Request> {
    let mut bytes = vec![];
    r.take(MAX + 1).read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).map_err(Error::other)? > MAX {
        return Err(Error::other("request too large"));
    }
    let m: Message = serde_json::from_slice(&bytes)?;
    if m.version != 1 {
        return Err(Error::other("protocol version mismatch"));
    }
    Ok(m.request)
}
#[doc = include_str!("../docs/transport.md")]
pub fn call(request: Request) -> Result<Value> {
    let mut s = match UnixStream::connect("/run/tuf-control/control.sock") {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            UnixStream::connect("/run/tuf-control.sock")?
        }
        result => result?,
    };
    s.set_read_timeout(Some(Duration::from_secs(48)))?;
    s.set_write_timeout(Some(Duration::from_secs(3)))?;
    s.write_all(&serde_json::to_vec(&Message {
        version: 1,
        request,
    })?)?;
    s.shutdown(std::net::Shutdown::Write)?;
    let v: Value = serde_json::from_reader(s.take(MAX * 2))?;
    if let Some(e) = v["error"].as_str() {
        return Err(Error::other(e.to_owned()));
    }
    v.get("result")
        .cloned()
        .ok_or_else(|| Error::other("invalid reply"))
}
#[test]
fn reject_unknown() -> Result<()> {
    for s in [
        r#"{"version":2,"request":{"op":"safe"}}"#,
        r#"{"version":1,"request":{"op":"exec"}}"#,
    ] {
        assert!(decode(s.as_bytes()).is_err());
    }
    assert!(decode(vec![0; usize::try_from(MAX).map_err(Error::other)? + 1].as_slice()).is_err());
    Ok(())
}
