use super::{AmdConsole, AsusGraphics, AudioClients, DgpuBranch, DgpuReturn};
use serde_json::{Value, json};

fn console() -> Value {
    let mut graphics = super::tests::pair();
    graphics["devices"][0]["driver"] = Value::Null;
    graphics["devices"][1]["external"] = json!([{"enabled":false,"status":"disconnected"}]);
    json!({"recovery_boot":true,"power":{"source":"ac"},"graphics":graphics})
}

fn observe(
    report: &Value,
    disabled: bool,
    branch: DgpuBranch,
    link: Option<bool>,
    clients: AudioClients,
    endpoints: &Value,
) -> AmdConsole {
    let flags = [AsusGraphics {
        mux_optimus: Some(true),
        dgpu_disabled: Some(disabled),
    }; 2];
    let evidence = DgpuReturn::observe(true, flags, flags, &report["graphics"]);
    AmdConsole::observe(report, evidence, branch, link, clients, endpoints)
}

#[test]
fn pair_requires_an_isolated_display_and_the_complete_audio_baseline() {
    let mut data = console();
    let endpoints = json!({"playback":[3,7,8,9],"capture":[]});
    let pair = |d: &Value, link, clients, pcm: &Value| {
        observe(d, false, DgpuBranch::PairObserved, link, clients, pcm)
    };
    let quiet = AudioClients::NoneObserved;
    let check = |d: &Value| pair(d, Some(true), quiet, &endpoints);
    assert_eq!(check(&data), AmdConsole::PairObserved);
    for link in [Some(false), None] {
        assert_eq!(
            pair(&data, link, quiet, &endpoints),
            AmdConsole::Unconfirmed
        );
    }
    for client in [AudioClients::Incomplete, AudioClients::InUse] {
        assert_eq!(
            pair(&data, Some(true), client, &endpoints),
            AmdConsole::Unconfirmed
        );
    }
    for pcm in [
        Value::Null,
        json!({"playback":[3,7,8],"capture":[]}),
        json!({"playback":[3,7,8,9],"capture":[0]}),
    ] {
        assert_eq!(
            pair(&data, Some(true), quiet, &pcm),
            AmdConsole::Unconfirmed
        );
    }
    for (path, bad) in [
        ("/recovery_boot", json!(false)),
        ("/power/source", json!("battery")),
        ("/graphics/devices/1/external", json!([])),
        ("/graphics/devices/1/external/0/status", json!("connected")),
        ("/graphics/devices/1/external/0/enabled", Value::Null),
        ("/graphics/devices/1/edp/0/enabled", json!(false)),
        ("/graphics/devices/0/driver", json!("nvidia")),
        ("/graphics/devices/0/runtime", json!("resuming")),
        ("/graphics/nvidia_audio/0/driver", Value::Null),
    ] {
        let mut changed = data.clone();
        assert!(changed.pointer_mut(path).map(|v| *v = bad).is_some());
        assert_eq!(check(&changed), AmdConsole::Unconfirmed, "{path}");
    }
    data["graphics"]["nvidia_audio"][0]["runtime"] = json!("suspended");
    assert_eq!(check(&data), AmdConsole::PairObserved);
}

#[test]
fn removed_devices_are_not_a_firmware_transition() {
    let mut data = console();
    let check = |d: &Value, flag, branch| {
        observe(
            d,
            flag,
            branch,
            None,
            AudioClients::Incomplete,
            &Value::Null,
        )
    };
    data["graphics"]["nvidia_audio"] = json!([]);
    assert_eq!(
        check(&data, false, DgpuBranch::DisplayOnly),
        AmdConsole::DisplayOnly
    );
    assert_eq!(
        check(&data, true, DgpuBranch::DisplayOnly),
        AmdConsole::Unconfirmed
    );
    data["graphics"]["devices"] = json!([data["graphics"]["devices"][1]]);
    for disabled in [false, true] {
        for branch in [
            DgpuBranch::Unconfirmed,
            DgpuBranch::AudioOnly,
            DgpuBranch::PairObserved,
            DgpuBranch::DisplayOnly,
        ] {
            assert_eq!(check(&data, disabled, branch), AmdConsole::Unconfirmed);
        }
    }
    assert_eq!(
        check(&data, false, DgpuBranch::EmptyObserved),
        AmdConsole::EmptyFlagClear
    );
    assert_eq!(
        check(&data, true, DgpuBranch::EmptyObserved),
        AmdConsole::EmptyFlagSet
    );
}

#[test]
fn missing_pci_pair_stays_blocked_for_recovery_and_mux_return() {
    use super::mux_returned;
    use crate::graphics::Mode::{AsusMuxDgpu, Hybrid};

    let mut absent_pair = console();
    absent_pair["graphics"]["devices"] = json!([absent_pair["graphics"]["devices"][1]]);
    absent_pair["graphics"]["nvidia_audio"] = json!([]);
    let flags_clear = [AsusGraphics {
        mux_optimus: Some(true),
        dgpu_disabled: Some(false),
    }; 2];
    assert_eq!(
        DgpuReturn::observe(true, flags_clear, flags_clear, &absent_pair["graphics"]),
        DgpuReturn::IncompletePciPair
    );
    assert_eq!(
        observe(
            &absent_pair,
            false,
            DgpuBranch::EmptyObserved,
            None,
            AudioClients::Incomplete,
            &Value::Null,
        ),
        AmdConsole::EmptyFlagClear
    );
    assert!(!mux_returned(Hybrid, &absent_pair["graphics"]));
    assert!(!mux_returned(AsusMuxDgpu, &absent_pair["graphics"]));

    let mut display_only = console();
    display_only["graphics"]["nvidia_audio"] = json!([]);
    assert_eq!(
        DgpuReturn::observe(true, flags_clear, flags_clear, &display_only["graphics"]),
        DgpuReturn::IncompletePciPair
    );
    assert_eq!(
        observe(
            &display_only,
            false,
            DgpuBranch::DisplayOnly,
            None,
            AudioClients::Incomplete,
            &Value::Null,
        ),
        AmdConsole::DisplayOnly
    );
    assert!(!mux_returned(Hybrid, &display_only["graphics"]));
    assert!(!mux_returned(AsusMuxDgpu, &display_only["graphics"]));

    let mut audio_only = console();
    audio_only["graphics"]["devices"] = json!([audio_only["graphics"]["devices"][1]]);
    assert_eq!(
        DgpuReturn::observe(true, flags_clear, flags_clear, &audio_only["graphics"]),
        DgpuReturn::IncompletePciPair
    );
    assert_eq!(
        observe(
            &audio_only,
            false,
            DgpuBranch::AudioOnly,
            None,
            AudioClients::NoneObserved,
            &json!({"playback":[3,7,8,9],"capture":[]}),
        ),
        AmdConsole::Unconfirmed
    );
    assert!(!mux_returned(Hybrid, &audio_only["graphics"]));
}
