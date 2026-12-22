mod scene;
use rustix::process::{geteuid, getuid};
use serde_json::{Value, json};
use std::{
    io::{Error, Read, Result, Write},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tuf_core::benchmark::gpu;
use tuf_protocol::benchmark::GpuLease;

fn stats(times: &mut [Duration], mode: gpu::Mode) -> Result<Value> {
    let frames = u32::try_from(times.len()).map_err(Error::other)?;
    let duration: Duration = times.iter().sum();
    if frames == 0
        || duration < Duration::from_millis(mode.seconds() * 1000)
        || duration > Duration::from_millis(mode.seconds() * 1000 + 1000)
    {
        return Err(Error::other("incomplete GPU timing"));
    }
    let window = |samples: &[Duration]| {
        let mut elapsed = Duration::ZERO;
        let mut count = 0_u32;
        for value in samples {
            elapsed += *value;
            count += 1;
            if elapsed >= Duration::from_secs(5) {
                break;
            }
        }
        f64::from(count) / elapsed.as_secs_f64()
    };
    let first_fps = window(times);
    times.reverse();
    let last_fps = window(times);
    times.sort_unstable();
    let percentile = |n: usize| times[(times.len() * n).div_ceil(100) - 1].as_secs_f64() * 1000.0;
    Ok(
        json!({"frames":frames,"duration_us":duration.as_micros(),"fps_avg":f64::from(frames)/duration.as_secs_f64(),
        "first_window_fps":first_fps,"last_window_fps":last_fps,"p50_ms":percentile(50),"p99_ms":percentile(99),"width":1280,"height":720,"offscreen":true}),
    )
}

fn measure(
    mut check: impl FnMut() -> Result<Option<gpu::Observation>>,
    scene: &scene::Scene,
    mode: gpu::Mode,
) -> Result<Value> {
    check()?;
    scene.frame(0)?;
    scene.verify(0)?;
    check()?;
    let mut times = Vec::with_capacity(8192);
    let mut frame = 0_u32;
    let start = Instant::now();
    let mut last = start;
    let mut progress = start;
    let mut count = 0;
    let mut verified = start;
    while last.duration_since(start) < Duration::from_millis(mode.seconds() * 1000) {
        let reading = check()?;
        if frame >= 4_000_000 {
            return Err(Error::other("GPU frame budget exceeded"));
        }
        frame += 1;
        scene.frame(frame)?;
        let now = Instant::now();
        times.push(now.duration_since(last));
        last = now;
        if mode != gpu::Mode::Quick && now.duration_since(progress) >= Duration::from_secs(1) {
            if let Some(observation) = reading {
                let fps = f64::from(frame - count) / now.duration_since(progress).as_secs_f64();
                let status = json!({"seconds":now.duration_since(start).as_secs(),"fps":fps,"reading":observation});
                writeln!(std::io::stdout().lock(), "{status}")?;
            }
            progress = now;
            count = frame;
        }
        if mode != gpu::Mode::Quick
            && now.duration_since(verified) >= Duration::from_secs(5)
            && now.duration_since(start) < Duration::from_secs(mode.seconds())
        {
            check()?;
            scene.verify(frame)?;
            verified = now;
        }
    }
    check()?;
    scene.verify(frame)?;
    let mut report = stats(&mut times, mode)?;
    report["adapter"] = json!(scene.info.name);
    report["driver"] = json!(scene.info.driver_info);
    report["pci"] = json!(scene.info.device_pci_bus_id);
    Ok(report)
}

fn run() -> Result<Value> {
    let mut args = std::env::args().skip(1);
    let flag = args.next();
    let seconds = args.next().and_then(|s| s.parse::<u64>().ok());
    let mode = match (seconds, args.next().as_deref()) {
        (Some(5), Some("--dynamic-boost")) => gpu::Mode::BoostQuick,
        (_, None) => gpu::Mode::FACTORY
            .into_iter()
            .find(|m| Some(m.seconds()) == seconds)
            .ok_or_else(|| Error::other("invalid GPU duration"))?,
        _ => return Err(Error::other("invalid GPU power mode")),
    };
    if flag.as_deref() != Some("--confirm-stress")
        || geteuid().is_root()
        || geteuid() != getuid()
        || args.next().is_some()
    {
        return Err(Error::other("use tufctl bench gpu as a normal user"));
    }
    let (tx, rx) = mpsc::sync_channel(8);
    thread::Builder::new().spawn(move || {
        let mut input = std::io::stdin().lock();
        let mut tag = [0];
        while input.read_exact(&mut tag).is_ok() && tag[0] == b'Y' {
            let _ = tx.try_send(Instant::now());
        }
    })?;
    let mut last = rx
        .recv_timeout(Duration::from_secs(1))
        .map_err(|_| Error::other("missing benchmark client"))?;
    let mut lease = GpuLease::start(mode)?;
    let scene = scene::Scene::open()?;
    let report = measure(
        || {
            loop {
                match rx.try_recv() {
                    Ok(t) => last = t,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        return Err(Error::other("benchmark client disconnected"));
                    }
                }
            }
            if last.elapsed() >= Duration::from_secs(1) {
                return Err(Error::other("benchmark client timeout"));
            }
            lease.check()?;
            Ok(lease.reading())
        },
        &scene,
        mode,
    )?;
    let mut receipt = lease.finish()?;
    receipt["report"] = report;
    Ok(receipt)
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(receipt) => {
            println!("{receipt}");
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            println!("{}", json!({"error":error.to_string()}));
            std::process::ExitCode::FAILURE
        }
    }
}

#[test]
fn fps_from_total_elapsed_time_not_mean_of_rates() -> Result<()> {
    let mut times = [Duration::from_millis(10); 500];
    times[0] = Duration::from_millis(100);
    let result = stats(&mut times, gpu::Mode::Quick)?;
    assert_eq!(result["duration_us"], 5_090_000);
    assert_eq!(result["p99_ms"], 10.0);
    assert!((result["fps_avg"].as_f64().unwrap() - 500.0 / 5.09).abs() < 0.0001);
    assert!(stats(&mut times[..3], gpu::Mode::Quick).is_err());
    Ok(())
}

#[test]
fn stress_windows_expose_decay_without_averaging_rates() -> Result<()> {
    let mut times = vec![Duration::from_millis(10); 500];
    times.resize(3250, Duration::from_millis(20));
    assert!(stats(&mut times.clone(), gpu::Mode::Stress5).is_err());
    let report = stats(&mut times, gpu::Mode::Standard)?;
    assert_eq!(report["first_window_fps"], 100.0);
    assert_eq!(report["last_window_fps"], 50.0);
    Ok(())
}
