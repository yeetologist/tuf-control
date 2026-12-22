pub mod automation;
pub mod benchmark;
pub mod control_map;
pub mod curve;
pub mod graphics;
pub mod session;
mod snapshot;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{Error, Read, Result, Write},
    os::unix::net::UnixStream,
    time::Duration,
};
use tuf_core::{
    Config, Profile,
    cooling::{State, Target},
    policy::{Domain, PolicyStore, PowerSource, Workload},
};
pub const MAX: u64 = 262_144;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Status,
    Inspect,
    Capabilities,
    DisplayPolicy,
    GpuStatus {},
    GpuProbe {},
    GpuCurve {},
    GpuAudit {},
    GpuReviewMux {
        origin_boot: String,
        target: tuf_core::graphics::Mode,
    },
    GpuSwitch {
        target: tuf_core::graphics::Mode,
        expected_source: tuf_core::graphics::Mode,
    },
    PowerdStatus {},
    PowerdPreview {
        workload: Option<String>,
    },
    RenderStart {
        expected: Box<tuf_core::powerd::Preview>,
    },
    RenderPulse {
        id: String,
    },
    RenderFinish {
        id: String,
    },
    PowerdSessionPreview {},
    PowerdSessionStart {
        expected: Box<tuf_core::powerd::Preview>,
    },
    PowerdStart {
        expected: Box<tuf_core::powerd::Preview>,
    },
    PowerdRevert {
        id: String,
    },
    AccessoriesStatus,
    AccessoryApply {
        change: tuf_core::accessory::Change,
        expected: tuf_core::accessory::Observation,
        sequence: u64,
    },
    BenchmarkHistory {},
    BenchmarkSensors {},
    BenchmarkWindow {},
    BenchmarkCandidate {
        workload: String,
        revision: u64,
    },
    BenchmarkBaseline {},
    BenchmarkGpu {
        #[serde(default)]
        mode: tuf_core::benchmark::gpu::Mode,
    },
    CpuStatus,
    CpuProbe,
    CpuApply {
        preview: tuf_core::cpu::Preview,
        confirm_co: bool,
    },
    CpuRestore {
        expected: tuf_core::cpu::Snapshot,
    },
    CpuRestoreReduced {
        expected: tuf_core::cpu::Snapshot,
    },
    CpuReduce,
    CpuReduceKeep {
        expected: tuf_core::cpu::Snapshot,
    },
    CoolingStatus,
    CoolingRevalidate {
        expected: State,
    },
    CoolingApply {
        target: Target,
        expected: State,
        source: PowerSource,
        workload: Option<(String, u64)>,
    },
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
    Explain {},
    CommandPreview {
        workload: String,
    },
    ApplicationRules {},
    ExplainApps {
        apps: tuf_core::automation::Applications,
    },
    WorkloadRestore {
        expected: tuf_core::automation::WorkloadRestore,
    },
    WorkloadActivate {
        expected: tuf_core::automation::Activation,
    },
    AutomationPreview {
        change: tuf_core::automation::Action,
    },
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
    let timeout = if matches!(request, Request::RenderPulse { .. }) {
        Duration::from_millis(1050)
    } else if matches!(
        request,
        Request::DisplayPolicy | Request::ApplicationRules {} | Request::ExplainApps { .. }
    ) {
        Duration::from_millis(600)
    } else {
        Duration::from_secs(48)
    };
    exchange(request, timeout)
}

#[doc = include_str!("../docs/transport.md")]
pub fn render_journal() -> Result<Value> {
    let mut value = exchange(Request::PowerdStatus {}, Duration::from_millis(500))?;
    value
        .get_mut("journal")
        .map(Value::take)
        .ok_or_else(|| Error::other("missing trial journal"))
}

fn exchange(request: Request, timeout: Duration) -> Result<Value> {
    if matches!(
        request,
        Request::CommandPreview { .. }
            | Request::BenchmarkBaseline {}
            | Request::BenchmarkGpu { .. }
    ) {
        return Err(Error::other("request requires an open scope"));
    }
    let s = submit(request, timeout)?;
    result(&serde_json::from_reader(s.take(MAX * 2))?)
}

fn submit(request: Request, timeout: Duration) -> Result<UnixStream> {
    let central_only = matches!(
        request,
        Request::BenchmarkHistory {}
            | Request::BenchmarkSensors {}
            | Request::BenchmarkWindow {}
            | Request::BenchmarkCandidate { .. }
            | Request::BenchmarkBaseline {}
            | Request::BenchmarkGpu { .. }
            | Request::Explain {}
            | Request::CommandPreview { .. }
            | Request::ApplicationRules {}
            | Request::ExplainApps { .. }
            | Request::WorkloadRestore { .. }
            | Request::WorkloadActivate { .. }
            | Request::AutomationPreview { .. }
            | Request::GpuCurve {}
            | Request::GpuAudit {}
            | Request::RenderStart { .. }
            | Request::RenderPulse { .. }
            | Request::RenderFinish { .. }
            | Request::PowerdSessionPreview {}
            | Request::PowerdSessionStart { .. }
            | Request::PowerdStatus {}
            | Request::PowerdRevert { .. }
    );
    let mut s = match UnixStream::connect("/run/tuf-control/control.sock") {
        Err(e) if !central_only && e.kind() == std::io::ErrorKind::NotFound => {
            UnixStream::connect("/run/tuf-control.sock")?
        }
        result => result?,
    };
    if central_only && !rustix::net::sockopt::socket_peercred(&s)?.uid.is_root() {
        return Err(Error::other("untrusted controller peer"));
    }
    s.set_read_timeout(Some(timeout))?;
    s.set_write_timeout(Some(timeout.min(Duration::from_secs(3))))?;
    let duplex = matches!(
        request,
        Request::BenchmarkBaseline {} | Request::BenchmarkGpu { .. }
    );
    s.write_all(&serde_json::to_vec(&Message {
        version: 1,
        request,
    })?)?;
    if duplex {
        s.write_all(&[0])?;
    } else {
        s.shutdown(std::net::Shutdown::Write)?;
    }
    Ok(s)
}

fn result(v: &Value) -> Result<Value> {
    if let Some(e) = v["error"].as_str() {
        return Err(Error::other(e.to_owned()));
    }
    v.get("result")
        .cloned()
        .ok_or_else(|| Error::other("invalid reply"))
}
#[doc = include_str!("../docs/transport.md")]
pub fn command_preview(workload: &str) -> Result<UnixStream> {
    use rustix::process::{geteuid, getuid};
    if geteuid().is_root() || getuid() != geteuid() || !tuf_core::valid_id(workload) {
        return Err(Error::other(
            "command previews require a normal user and valid workload ID",
        ));
    }
    let s = submit(
        Request::CommandPreview {
            workload: workload.to_owned(),
        },
        Duration::from_secs(3),
    )?;
    let mut input =
        serde_json::Deserializer::from_reader(std::io::BufReader::new((&s).take(MAX * 2)));
    let report = result(&Value::deserialize(&mut input)?)?;
    if report["preview_only"] != true
        || report["applied"] != false
        || report["command_preview"] != workload
        || report["decision"]["reason"] != "command"
        || report["decision"]["workload"] != workload
    {
        return Err(Error::other("command preview not confirmed"));
    }
    Ok(s)
}

#[test]
fn reject_unknown() -> Result<()> {
    for s in [
        r#"{"version":2,"request":{"op":"safe"}}"#,
        r#"{"version":1,"request":{"op":"exec"}}"#,
        r#"{"version":1,"request":{"op":"benchmark_baseline","batches":1}}"#,
        r#"{"version":1,"request":{"op":"benchmark_history","clear":true}}"#,
        r#"{"version":1,"request":{"op":"benchmark_window","duration":50}}"#,
        r#"{"version":1,"request":{"op":"benchmark_candidate","workload":"balanced","revision":1,"apply":true}}"#,
        r#"{"version":1,"request":{"op":"benchmark_sensors","apply":true}}"#,
        r#"{"version":1,"request":{"op":"command_preview","workload":"gaming","argv":["exec"]}}"#,
        r#"{"version":1,"request":{"op":"workload_activate","workload":"gaming","apply":true}}"#,
        r#"{"version":1,"request":{"op":"explain","source":"ac"}}"#,
        r#"{"version":1,"request":{"op":"automation_preview","change":{"action":"pin","workload":"gaming","apply":true}}}"#,
        r#"{"version":1,"request":{"op":"gpu_probe","wake":true}}"#,
        r#"{"version":1,"request":{"op":"gpu_audit","apply":true}}"#,
        r#"{"version":1,"request":{"op":"gpu_audit","id":"override"}}"#,
        r#"{"version":1,"request":{"op":"gpu_curve","id":"override"}}"#,
        r#"{"version":1,"request":{"op":"gpu_curve","apply":true}}"#,
        r#"{"version":1,"request":{"op":"gpu_status","limit":100}}"#,
        r#"{"version":1,"request":{"op":"gpu_apply"}}"#,
        r#"{"version":1,"request":{"op":"render_pulse","id":"x","exec":"run"}}"#,
        r#"{"version":1,"request":{"op":"render_finish","id":"x","watts":200}}"#,
        r#"{"version":1,"request":{"op":"powerd_start","unit":"nvidia-powerd.service"}}"#,
        r#"{"version":1,"request":{"op":"powerd_preview","watts":100}}"#,
        r#"{"version":1,"request":{"op":"powerd_revert","id":"x","force":true}}"#,
    ] {
        assert!(decode(s.as_bytes()).is_err());
    }
    assert!(decode(vec![0; usize::try_from(MAX).map_err(Error::other)? + 1].as_slice()).is_err());
    Ok(())
}

#[doc = include_str!("../docs/cooling.md")]
pub fn cooling_request(status: &Value, target: Target, id: Option<&str>) -> Result<Request> {
    if status["writable"] != true || status["owner"] != "tuf-control" {
        return Err(Error::other(
            status["error"]
                .as_str()
                .unwrap_or("cooling is read-only")
                .to_owned(),
        ));
    }
    let expected: State = serde_json::from_value(status["observed"].clone())?;
    if !status["choices"]
        .as_array()
        .is_some_and(|c| c.iter().any(|v| v == target.profile.as_str()))
        || target.resolve(expected).is_none()
    {
        return Err(Error::other("unsupported profile or invalid custom curves"));
    }
    let workload = if let Some(id) = id {
        if status["workloads"][id] != serde_json::to_value(target)? {
            return Err(Error::other("unknown or stale workload cooling target"));
        }
        Some((
            id.to_owned(),
            status["revision"]
                .as_u64()
                .ok_or_else(|| Error::other("missing policy revision"))?,
        ))
    } else {
        None
    };
    Ok(Request::CoolingApply {
        target,
        expected,
        source: serde_json::from_value(status["source"].clone())?,
        workload,
    })
}

#[doc = include_str!("../docs/cpu.md")]
pub fn cpu_preview(status: &Value, id: &str) -> Result<tuf_core::cpu::Preview> {
    if status["backend_enabled"] != true || !status["previews"][id].is_object() {
        return Err(Error::other(
            status["error"]
                .as_str()
                .unwrap_or("no eligible CPU target; check AC, cooling, policy and permissions")
                .to_owned(),
        ));
    }
    Ok(tuf_core::cpu::Preview {
        id: id.to_owned(),
        revision: serde_json::from_value(status["revision"].clone())?,
        frequency: serde_json::from_value(status["frequency"].clone())?,
        source: serde_json::from_value(status["source"].clone())?,
        cooling: serde_json::from_value(status["cooling"].clone())?,
        settings: serde_json::from_value(status["previews"][id].clone())?,
    })
}

#[doc = include_str!("../docs/cpu.md")]
pub fn cpu_restore(status: &Value) -> Result<Request> {
    let expected = serde_json::from_value(status["restore"].clone())?;
    match status["journal"]["stage"].as_str() {
        Some("applied") => Ok(Request::CpuRestore { expected }),
        Some("reduced_with_snapshot") => Ok(Request::CpuRestoreReduced { expected }),
        _ => Err(Error::other("no eligible CPU restore snapshot")),
    }
}

#[doc = include_str!("../docs/accessory.md")]
pub fn accessory_request(info: &Value, change: tuf_core::accessory::Change) -> Result<Request> {
    use tuf_core::accessory::Change;
    let item = &info[change.device().name()];
    let valid = match &change {
        Change::Set { device, value } => device.accepts(*value),
        Change::Restore { device, value } => device.accepts(*value) && item["previous"] == *value,
        Change::Manual { revision, .. } => info["revision"] == *revision,
        Change::Preset {
            id,
            revision,
            lighting,
        } => {
            info["revision"] == *revision && info["presets"][id] == serde_json::to_value(lighting)?
        }
    };
    if info["enabled"] != true || !valid || item["writable"] != true {
        return Err(Error::other("invalid or unavailable ASUS setting"));
    }
    let expected: tuf_core::accessory::Observation =
        serde_json::from_value(item["observed"].clone())?;
    let device = change.device();
    if expected.inode == 0
        || match device {
            tuf_core::accessory::Device::Rgb => expected.value.is_some(),
            _ => expected.value.is_none_or(|v| !device.accepts(v)),
        }
    {
        return Err(Error::other("invalid ASUS observation"));
    }
    Ok(Request::AccessoryApply {
        change,
        expected,
        sequence: item["sequence"]
            .as_u64()
            .ok_or_else(|| Error::other("missing ASUS sequence"))?,
    })
}

#[doc = include_str!("../docs/accessory.md")]
pub fn check_accessory(info: &Value, request: &Request) -> Result<()> {
    let Request::AccessoryApply {
        change,
        expected,
        sequence,
    } = request
    else {
        return Err(Error::other("not an accessory request"));
    };
    let fresh = accessory_request(info, change.clone())?;
    match fresh {
        Request::AccessoryApply {
            expected: observed,
            sequence: current,
            ..
        } if observed == *expected && current == *sequence => Ok(()),
        _ => Err(Error::other("stale ASUS preview")),
    }
}

#[must_use]
pub fn now_ms() -> u64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
    t.tv_sec.unsigned_abs() * 1000 + t.tv_nsec.unsigned_abs() / 1_000_000
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct BootInstant(u64);

impl BootInstant {
    #[must_use]
    pub fn now() -> Self {
        Self(now_ms())
    }

    #[must_use]
    pub fn elapsed(self) -> Duration {
        self.elapsed_at(now_ms())
    }

    fn elapsed_at(self, now: u64) -> Duration {
        now.checked_sub(self.0)
            .map_or(Duration::MAX, Duration::from_millis)
    }
}

#[test]
fn freshness_counts_suspend_and_fails_closed_on_clock_reversal() {
    let sample = BootInstant(500);
    let cutoff = Duration::from_secs(15);
    assert!(sample.elapsed_at(15_499) < cutoff);
    assert_eq!(sample.elapsed_at(15_500), cutoff);
    assert_eq!(sample.elapsed_at(90_500), Duration::from_secs(90));
    assert!(sample.elapsed_at(499) >= cutoff);
}
