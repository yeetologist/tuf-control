use super::{
    AtomicBool, Command, Duration, Error, Guard, Ordering, Result, Value, geteuid, getuid, thread,
};
use serde_json::json;
use tuf_core::benchmark::gpu::{Mode, Observation};
use tuf_protocol::{BootInstant, Request, call};

pub const SCOPE: &str = "Filaments v1 · Vulkan 1280×720 offscreen · Dedicated NVIDIA · factory power unless explicitly boosted";

fn command(mode: Mode) -> Result<Command> {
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
        .arg(mode.seconds().to_string())
        .env_clear()
        .current_dir("/")
        .env(
            "VK_DRIVER_FILES",
            "/run/opengl-driver/share/vulkan/icd.d/nvidia_icd.json",
        )
        .env("__GL_SHADER_DISK_CACHE", "0");
    if mode == Mode::BoostQuick {
        cmd.arg("--dynamic-boost");
    }
    Ok(cmd)
}

#[doc=include_str!("../native.md")]
pub fn preview(mode: Mode) -> Result<Value> {
    let _ = command(mode)?;
    if !available(&call(Request::Inspect)?, mode) {
        return Err(Error::other(
            "requires a matching Managed daemon with CPU control, cooling and NVML",
        ));
    }
    let scope = if mode == Mode::BoostQuick {
        "Filaments v1 · 1280×720 · starts temporary NVIDIA Dynamic Boost and verifies 55 W restoration"
    } else {
        SCOPE
    };
    Ok(
        json!({"scope":scope,"mode":mode,"duration_seconds":mode.seconds(),"started":false,"applied":false,"warning":"GPU stress: save work, clear vents and supervise. AC, routing and sensors checked on start. Ctrl-C cancels."}),
    )
}

#[doc=include_str!("../native.md")]
pub fn run(mode: Mode, cancel: &AtomicBool, mut progress: impl FnMut(String)) -> Result<Value> {
    if mode == Mode::BoostQuick {
        preview(mode)?;
        if cancel.load(Ordering::Acquire) {
            return Err(Error::other("cancelled before boost"));
        }
    }
    let mut cmd = command(mode)?;
    let start = BootInstant::now();
    let mut child = Guard::launch(&mut cmd)?;
    let mut bytes = Vec::new();
    let mut next = Duration::ZERO;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::other("GPU benchmark cancelled"));
        }
        let elapsed = start.elapsed();
        if elapsed >= Duration::from_secs(mode.seconds() + 9) {
            return Err(Error::other("GPU worker timeout"));
        }
        let result = child.collect(&mut bytes);
        while let Some(end) = bytes.iter().position(|b| *b == b'\n') {
            let line: Value = serde_json::from_slice(&bytes[..end])?;
            if line.get("reading").is_none() {
                break;
            }
            progress(live(&line, mode)?);
            bytes.drain(..=end);
        }
        match result {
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
pub fn available(data: &Value, mode: Mode) -> bool {
    data["native_gpu_benchmark"] == true
        && (mode != Mode::BoostQuick
            || (data["powerd"]["enabled"] == true && data["powerd"]["manual_only"] != true))
        && data["native_gpu_modes"]
            .as_array()
            .is_some_and(|modes| modes.contains(&json!(mode)))
}

fn live(line: &Value, mode: Mode) -> Result<String> {
    let obs: Observation = serde_json::from_value(line["reading"].clone())?;
    let sample = obs.sample;
    let gpu = sample.gpu;
    let fps = line["fps"]
        .as_f64()
        .ok_or_else(|| Error::other("missing frame rate"))?;
    let cap = if obs.power_capped {
        " · Power limited"
    } else {
        ""
    };
    Ok(format!(
        "{} / {} s · {fps:.1} FPS · {}% GPU · {} MHz · {:.1} W · GPU {} °C · CPU {:.1} °C · fans {} / {} RPM{cap}",
        line["seconds"],
        mode.seconds(),
        gpu.busy_percent,
        obs.graphics_mhz,
        f64::from(gpu.draw_mw) / 1000.,
        gpu.temperature_c,
        f64::from(sample.tctl_mc) / 1000.,
        sample.rpm[0],
        sample.rpm[1]
    ))
}

#[must_use]
pub fn summary(data: &Value) -> String {
    let report = &data["report"];
    let (Some(fps), Some(median), Some(p99), Some(mw), Some(peak_cpu), Some(first), Some(last)) = (
        report["fps_avg"].as_f64(),
        report["p50_ms"].as_f64(),
        report["p99_ms"].as_f64(),
        data["peak_draw_mw"].as_f64(),
        data["peak_tctl_mc"].as_f64(),
        report["first_window_fps"].as_f64(),
        report["last_window_fps"].as_f64(),
    ) else {
        return "GPU result unavailable".into();
    };
    let mode: Mode = match serde_json::from_value(data["mode"].clone()) {
        Ok(m) => m,
        Err(_) => return "GPU mode unavailable".into(),
    };
    let count = &data["sample_count"];
    let windows = if mode == Mode::BoostQuick {
        " · Dynamic Boost stopped, 55 W restored".to_owned()
    } else if mode == Mode::Quick {
        String::new()
    } else {
        format!(" · First / last 5 s: {first:.1} / {last:.1} FPS")
    };
    format!(
        "{} · {fps:.1} FPS offscreen · {} frames · {median:.2} ms median · {p99:.2} ms p99{windows} · peaks GPU {} °C / CPU {:.1} °C / {:.1} W · ≥90% load: {}/{count} samples · Power limited: {}/{count} samples",
        mode.label(),
        report["frames"],
        data["peak_gpu_c"],
        peak_cpu / 1000.,
        mw / 1000.,
        data["high_load_samples"],
        data["power_capped_samples"]
    )
}
