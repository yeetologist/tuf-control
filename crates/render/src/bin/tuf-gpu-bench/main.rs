mod scene;
use rustix::process::{geteuid, getuid};
use serde_json::{Value, json};
use std::{
    io::{Error, Read, Result},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tuf_core::benchmark::gpu;
use tuf_protocol::benchmark::GpuLease;

fn stats(times: &mut [Duration]) -> Result<Value> {
    let frames = u32::try_from(times.len()).map_err(Error::other)?;
    let duration: Duration = times.iter().sum();
    if frames == 0
        || duration < Duration::from_millis(gpu::DURATION_MS)
        || duration > Duration::from_millis(gpu::DURATION_MS + 1000)
    {
        return Err(Error::other("incomplete GPU timing"));
    }
    times.sort_unstable();
    let percentile = |n: usize| times[(times.len() * n).div_ceil(100) - 1].as_secs_f64() * 1000.0;
    Ok(
        json!({"frames":frames,"duration_us":duration.as_micros(),"fps_avg":f64::from(frames)/duration.as_secs_f64(),
        "p50_ms":percentile(50),"p99_ms":percentile(99),"width":1280,"height":720,"offscreen":true}),
    )
}

fn measure(mut check: impl FnMut() -> Result<()>, scene: &scene::Scene) -> Result<Value> {
    check()?;
    scene.frame(0)?;
    scene.verify(0)?;
    check()?;
    let mut times = Vec::with_capacity(8192);
    let mut frame = 0_u32;
    let start = Instant::now();
    let mut last = start;
    while last.duration_since(start) < Duration::from_millis(gpu::DURATION_MS) {
        check()?;
        frame += 1;
        scene.frame(frame)?;
        let now = Instant::now();
        times.push(now.duration_since(last));
        last = now;
    }
    check()?;
    scene.verify(frame)?;
    let mut report = stats(&mut times)?;
    report["adapter"] = json!(scene.info.name);
    report["driver"] = json!(scene.info.driver_info);
    report["pci"] = json!(scene.info.device_pci_bus_id);
    Ok(report)
}

fn run() -> Result<Value> {
    if geteuid().is_root()
        || geteuid() != getuid()
        || !std::env::args_os().skip(1).eq(["--confirm-stress"])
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
    let mut lease = GpuLease::start()?;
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
            lease.check()
        },
        &scene,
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
    let result = stats(&mut times)?;
    assert_eq!(result["duration_us"], 5_090_000);
    assert_eq!(result["p99_ms"], 10.0);
    assert!((result["fps_avg"].as_f64().unwrap() - 500.0 / 5.09).abs() < 0.0001);
    assert!(stats(&mut times[..3]).is_err());
    Ok(())
}
