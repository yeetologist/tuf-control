use crate::policy::{
    CoolingCurve, CoolingPreset, PlatformProfile, Resolved, ResolvedCooling, ResolvedWorkload,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FanState {
    pub enabled: bool,
    pub temp_c: [u8; 8],
    pub pwm: [u8; 8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub profile: PlatformProfile,
    pub cpu: FanState,
    pub gpu: FanState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub profile: PlatformProfile,
    pub curves: Option<CoolingPreset>,
}

impl FanState {
    fn curve(self) -> Option<CoolingCurve> {
        let mut duty_percent = [0; 8];
        for (duty, pwm) in duty_percent.iter_mut().zip(self.pwm) {
            *duty = u8::try_from(u16::from(pwm) * 100 / 255).ok()?;
        }
        Some(CoolingCurve {
            temp_c: self.temp_c,
            duty_percent,
        })
    }

    fn custom(curve: CoolingCurve) -> Option<Self> {
        if !curve.valid() || curve.duty_percent[0] == 0 {
            return None;
        }
        let mut pwm = [0; 8];
        for (raw, duty) in pwm.iter_mut().zip(curve.duty_percent) {
            *raw = u8::try_from((u16::from(duty) * 255).div_ceil(100)).ok()?;
        }
        Some(Self {
            enabled: true,
            temp_c: curve.temp_c,
            pwm,
        })
    }
}

impl State {
    #[must_use]
    pub fn restore_target(self) -> Option<Target> {
        let curves = match (self.cpu.enabled, self.gpu.enabled) {
            (true, true) => Some(CoolingPreset {
                cpu: self.cpu.curve()?,
                gpu: self.gpu.curve()?,
            }),
            (false, false) => None,
            _ => return None,
        };
        let target = Target {
            profile: self.profile,
            curves,
        };
        (target.resolve(self)? == self).then_some(target)
    }

    #[must_use]
    pub const fn factory(self) -> Self {
        Self {
            cpu: FanState {
                enabled: false,
                ..self.cpu
            },
            gpu: FanState {
                enabled: false,
                ..self.gpu
            },
            ..self
        }
    }
}

impl Target {
    #[must_use]
    pub fn from_workload(workload: &ResolvedWorkload, current: PlatformProfile) -> Option<Self> {
        let profile = match workload.platform {
            Resolved::Set(p) => p,
            Resolved::Preserve | Resolved::Unmanaged => current,
            Resolved::Stock => return None,
        };
        let curves = match workload.cooling {
            ResolvedCooling::Factory => None,
            ResolvedCooling::Custom { curves, .. } => Some(curves),
            ResolvedCooling::Preserve | ResolvedCooling::Unmanaged => return None,
        };
        Some(Self { profile, curves })
    }

    #[must_use]
    pub fn resolve(self, before: State) -> Option<State> {
        let mut next = State {
            profile: self.profile,
            ..before.factory()
        };
        if let Some(curves) = self.curves {
            next.cpu = FanState::custom(curves.cpu)?;
            next.gpu = FanState::custom(curves.gpu)?;
        }
        Some(next)
    }
}

#[test]
fn every_allowed_percentage_survives_driver_truncation() {
    for duty in 1..=100 {
        let mut curve = CoolingPreset::default().cpu;
        curve.duty_percent = [duty, duty, duty, duty, 100, 100, 100, 100];
        let state = FanState::custom(curve).unwrap();
        assert_eq!(u16::from(state.pwm[0]) * 100 / 255, u16::from(duty));
    }
}

#[test]
fn firmware_data_and_saved_zero_duty_cannot_bypass_custom_validation() {
    let mut curve = CoolingPreset::default().gpu;
    for (index, value) in [(0, 0), (2, 99), (7, 99), (4, 49)] {
        let mut invalid = curve;
        invalid.duty_percent[index] = value;
        assert!(FanState::custom(invalid).is_none());
    }
    curve.temp_c[1] = curve.temp_c[0];
    assert!(FanState::custom(curve).is_none());
}

#[test]
fn restore_requires_both_flags_and_exact_validated_curve_round_trip() {
    let fan = FanState::custom(CoolingPreset::default().cpu).unwrap();
    let mut state = State {
        cpu: fan,
        gpu: fan,
        profile: PlatformProfile::Quiet,
    };
    assert_eq!(state.restore_target().unwrap().resolve(state), Some(state));
    state.cpu.pwm[2] -= 1;
    assert!(state.restore_target().is_none());
    state.cpu.enabled = false;
    assert!(state.restore_target().is_none());
    assert_eq!(state.factory().restore_target().unwrap().curves, None);
    state.cpu.enabled = true;
    state.cpu.pwm[0] = 0;
    assert!(state.restore_target().is_none());
}
