use serde_json::{Value, json};
use std::io::{Error, Result};

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut matches = text
        .lines()
        .filter_map(|line| line.strip_prefix("- ")?.split_once(':'))
        .filter(|(label, _)| label.trim() == key);
    let (_, value) = matches.next()?;
    matches.next().is_none().then(|| value.trim())
}
fn stats(text: &str) -> Option<Value> {
    if text.matches("[ Demo Quick Stats ]").count() != 1
        || text.to_ascii_lowercase().contains("error")
        || field(text, "demo")? != "FurMark (VK) (built-in: YES)"
        || field(text, "renderer")? != "NVIDIA GeForce RTX 4070 Laptop GPU"
        || !field(text, "3D API")?.starts_with("Vulkan 1.")
        || field(text, "resolution")? != "800x600"
        || field(text, "GPU 0")? != "GeForce RTX 4070 Laptop GPU [10DE-2860]"
        || text.contains("- GPU 1:")
    {
        return None;
    }
    let frames = field(text, "frames")?.parse::<u32>().ok()?;
    let ms = field(text, "duration")?
        .strip_suffix(" ms")?
        .parse::<u32>()
        .ok()?;
    let fps = field(text, "FPS (min/avg/max)")?
        .split('/')
        .map(|v| v.trim().parse::<u32>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()?;
    let [lo, avg, hi] = fps.as_slice() else {
        return None;
    };
    if !(5000..=5250).contains(&ms)
        || frames == 0
        || *lo == 0
        || lo > avg
        || avg > hi
        || (u64::from(frames) * 1000 / u64::from(ms)).abs_diff(u64::from(*avg)) > 1
    {
        return None;
    }
    Some(
        json!({"frames":frames,"duration_ms":ms,"fps_min":lo,"fps_avg":avg,"fps_max":hi,"api":field(text,"3D API")}),
    )
}
pub(super) fn milestone(output: &[u8]) -> &'static str {
    let Some(line) = output
        .strip_suffix(b"\n")
        .and_then(|s| s.rsplit(|b| *b == b'\n').next())
    else {
        return "";
    };
    match line {
        b"tuf-render-log:monitor" => "; log: GPU scan started",
        b"tuf-render-log:vulkan" => "; log: Vulkan device listed",
        b"tuf-render-log:engine" => "; log: engine started",
        b"tuf-render-log:display-error" => "; log: cannot open display",
        b"tuf-render-log:display" => "; log: display size reported",
        b"tuf-render-log:window" => "; log: X11 window size reported",
        b"tuf-render-log:frame" => "; log: frame reported",
        _ => "",
    }
}

#[test]
fn failure_hints_only_use_known_terminal_markers() {
    assert_eq!(
        milestone(b"private\ntuf-render-log:display\n"),
        "; log: display size reported"
    );
    assert_eq!(
        milestone(b"tuf-render-log:display-error\n"),
        "; log: cannot open display"
    );
    for bytes in [
        b"tuf-render-log:engine".as_slice(),
        b"tuf-render-log:private\n",
        b"tuf-render-log:monitor\nmore\n",
        b"\xff\n",
        b"",
    ] {
        assert_eq!(milestone(bytes), "");
    }
}

pub(super) fn parse(bytes: &[u8]) -> Result<Value> {
    stats(&String::from_utf8_lossy(bytes))
        .ok_or_else(|| Error::other("missing or inconsistent FurMark completion report"))
}

#[test]
fn verifies_stats_not_just_process_exit() {
    let sample = "[ Demo Quick Stats ]\n- demo : FurMark (VK) (built-in: YES)\n- renderer : NVIDIA GeForce RTX 4070 Laptop GPU\n- 3D API : Vulkan 1.4.351\n- resolution : 800x600\n- frames : 1102\n- duration : 5002 ms\n- FPS (min/avg/max) : 217 / 220 / 233\n- GPU 0: GeForce RTX 4070 Laptop GPU [10DE-2860]\n";
    assert_eq!(stats(sample).unwrap()["fps_avg"], 220);
    for (a, b) in [
        ("5002", "4500"),
        ("1102", "0"),
        ("220", "223"),
        ("800x600", "640x480"),
        ("2860", "2870"),
        ("Vulkan", "OpenGL"),
        ("233", "210"),
        ("1102", "1102\n- frames : 1102"),
    ] {
        assert!(stats(&sample.replace(a, b)).is_none());
    }
    assert!(stats(&format!("{sample}Error")).is_none());
    assert!(parse(b"").is_err());
}
