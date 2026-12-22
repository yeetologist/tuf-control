use super::{
    AtomicBool, Command, Duration, Error, Guard, Ordering, Result, Value, geteuid, getuid, thread,
};
use serde_json::json;
use tuf_protocol::{BootInstant, Request, call};

pub const SCOPE: &str = "Filaments v1 · Vulkan 1280×720 offscreen · 5 s · Dedicated NVIDIA · no tuning or Dynamic Boost";

fn command() -> Result<Command> {
    if geteuid().is_root() || getuid() != geteuid() {
        return Err(Error::other("GPU benchmark requires an unprivileged user"));
    }
    let path = std::env::current_exe()?.with_file_name("tuf-gpu-bench");
    if !path.is_file() {
        return Err(Error::other(
            "GPU worker missing; build the complete workspace",
        ));
    }
    let mut cmd = Command::new(path);
    cmd.arg("--confirm-stress")
        .env_clear()
        .current_dir("/")
        .env(
            "VK_DRIVER_FILES",
            "/run/opengl-driver/share/vulkan/icd.d/nvidia_icd.json",
        )
        .env("__GL_SHADER_DISK_CACHE", "0");
    Ok(cmd)
}

#[doc=include_str!("../native.md")]
pub fn preview() -> Result<Value> {
    let _ = command()?;
    if call(Request::Inspect)?["native_gpu_benchmark"] != true {
        return Err(Error::other(
            "requires a matching Managed daemon with CPU control, cooling and NVML",
        ));
    }
    Ok(
        json!({"scope":SCOPE,"started":false,"applied":false,"warning":"GPU stress: save work, clear vents and supervise. AC, routing and sensors checked on start. Ctrl-C cancels."}),
    )
}

#[doc=include_str!("../native.md")]
pub fn run(cancel: &AtomicBool) -> Result<Value> {
    let mut cmd = command()?;
    let start = BootInstant::now();
    let mut child = Guard::launch(&mut cmd)?;
    let mut bytes = Vec::new();
    let mut next = Duration::ZERO;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::other("GPU benchmark cancelled"));
        }
        let elapsed = start.elapsed();
        if elapsed >= Duration::from_secs(14) {
            return Err(Error::other("GPU worker timeout"));
        }
        match child.collect(&mut bytes) {
            Ok(true) => return serde_json::from_slice(&bytes).map_err(Error::other),
            Err(e) => {
                if let Ok(value) = serde_json::from_slice::<Value>(&bytes)
                    && let Some(msg) = value["error"].as_str()
                {
                    return Err(Error::other(msg.to_owned()));
                }
                return Err(e);
            }
            Ok(false) => (),
        }
        if elapsed >= next {
            child.permit()?;
            next = elapsed + Duration::from_millis(200);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[must_use]
pub fn summary(data: &Value) -> String {
    let report = &data["report"];
    let (Some(fps), Some(median), Some(p99), Some(mw)) = (
        report["fps_avg"].as_f64(),
        report["p50_ms"].as_f64(),
        report["p99_ms"].as_f64(),
        data["peak_draw_mw"].as_f64(),
    ) else {
        return "GPU result unavailable".into();
    };
    let load = if data["saturation_observed"] == true {
        "High load observed"
    } else {
        "Saturation unconfirmed"
    };
    format!(
        "{fps:.1} FPS offscreen · {} frames · {median:.2} ms median · {p99:.2} ms p99 · sampled peaks {} °C / {:.1} W · {load}",
        report["frames"],
        data["peak_gpu_c"],
        mw / 1000.0
    )
}
