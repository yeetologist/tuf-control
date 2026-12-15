use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Limits(pub [i32; 6]);
impl Limits {
    pub fn valid(&self) -> bool {
        let [s, l, f, t, co, b] = self.0;
        (10..=45).contains(&s)
            && s <= l
            && l <= 50
            && l <= f
            && f <= 55
            && (70..=93).contains(&t)
            && (-30..=0).contains(&co)
            && co % 5 == 0
            && (0..=1).contains(&b)
    }
    pub fn args(self) -> Vec<String> {
        self.0.map(|n| n.to_string()).to_vec()
    }
    #[allow(dead_code)]
    pub fn parse(args: &[String]) -> Option<Self> {
        Some(Self(
            args.iter()
                .map(|a| a.parse().ok())
                .collect::<Option<Vec<_>>>()?
                .try_into()
                .ok()?,
        ))
    }
}
pub const MODES: [&str; 3] = ["quiet", "balanced", "performance"];
pub const EPP: [&str; 5] = [
    "power",
    "balance_power",
    "balance_performance",
    "performance",
    "platform",
];
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub mode: String,
    pub cpu: Limits,
    pub epp: String,
    pub fan: String,
    pub gpu: Option<String>,
    pub hz: Option<u16>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fan {
    pub temp: [u8; 8],
    pub cpu: [u8; 8],
    pub gpu: [u8; 8],
}
impl Fan {
    pub fn valid(&self) -> bool {
        self.temp[0] >= 20
            && self.temp[7] <= 90
            && self.temp.windows(2).all(|x| x[0] < x[1])
            && [&self.cpu, &self.gpu].iter().all(|v| {
                v[7] == 100
                    && v.windows(2).all(|x| x[0] <= x[1])
                    && self.temp.iter().zip(*v).all(|(&t, &p)| t < 75 || p >= 50)
            })
    }
    pub fn data(&self, gpu: bool) -> String {
        self.temp
            .iter()
            .zip(if gpu { self.gpu } else { self.cpu })
            .map(|(t, p)| format!("{t}c:{p}%"))
            .collect::<Vec<_>>()
            .join(",")
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u8,
    pub revision: u64,
    pub profiles: BTreeMap<String, Profile>,
    pub fans: BTreeMap<String, Fan>,
    pub mapping: [String; 3],
    pub automatic: bool,
    pub allow_co: bool,
    pub restore_co: bool,
}
impl Default for Config {
    fn default() -> Self {
        let profiles = [
            ("Silent", 0, 0, [15, 15, 15, 75, 0, 0]),
            ("Balanced", 1, 1, [20, 20, 25, 80, 0, 0]),
            ("Compile", 1, 1, [20, 20, 20, 85, 0, 1]),
            ("Gaming", 2, 2, [25, 25, 30, 85, 0, 0]),
            ("Render", 2, 3, [35, 35, 40, 90, 0, 1]),
            ("AI", 2, 1, [15, 15, 20, 80, 0, 0]),
        ]
        .into_iter()
        .map(|(name, m, e, a)| {
            (
                name.to_lowercase(),
                Profile {
                    name: name.into(),
                    mode: MODES[m].into(),
                    cpu: Limits(a),
                    epp: EPP[e].into(),
                    fan: if m == 2 { "turbo_rust" } else { "factory" }.into(),
                    gpu: None,
                    hz: None,
                },
            )
        })
        .collect();
        Self {
            version: 1,
            revision: 0,
            profiles,
            fans: BTreeMap::from([(
                "turbo_rust".into(),
                Fan {
                    temp: [20, 56, 64, 70, 75, 80, 85, 88],
                    cpu: [2, 13, 35, 47, 61, 71, 84, 100],
                    gpu: [1, 13, 37, 51, 63, 74, 86, 100],
                },
            )]),
            mapping: ["silent", "balanced", "balanced"].map(String::from),
            automatic: false,
            allow_co: false,
            restore_co: false,
        }
    }
}
pub fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}
impl Config {
    pub fn valid_profile(&self, p: &Profile) -> bool {
        !p.name.trim().is_empty()
            && p.name.len() <= 60
            && !p.name.chars().any(char::is_control)
            && MODES.contains(&p.mode.as_str())
            && EPP.contains(&p.epp.as_str())
            && p.cpu.valid()
            && (p.fan == "factory" || p.fan == "unchanged" || self.fans.contains_key(&p.fan))
            && p.gpu
                .as_ref()
                .is_none_or(|s| valid_id(s) && !s.starts_with('-'))
            && matches!(p.hz, None | Some(60 | 165))
    }
    pub fn valid(&self) -> bool {
        self.version == 1
            && (!self.restore_co || self.allow_co)
            && self.mapping.iter().all(|id| self.profiles.contains_key(id))
            && self
                .profiles
                .iter()
                .all(|(id, p)| valid_id(id) && self.valid_profile(p))
            && self.fans.iter().all(|(k, v)| {
                valid_id(k) && !matches!(k.as_str(), "factory" | "unchanged") && v.valid()
            })
    }
    pub fn target(&self, p: &Profile, auto: bool) -> Profile {
        let mut t = p.clone();
        if !self.allow_co || (auto && !self.restore_co) {
            t.cpu.0[4] = 0
        }
        if t.epp == "platform" {
            t.epp = match t.mode.as_str() {
                "quiet" => "power",
                "performance" => "performance",
                _ => "balance_power",
            }
            .into()
        }
        t
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Active {
    pub id: String,
    pub source: usize,
    pub profile: Profile,
    pub pin: bool,
    pub warnings: Vec<String>,
}
impl Config {
    pub fn select(&self, source: usize, last: Option<&Active>) -> Option<String> {
        let default = self.mapping.get(source)?;
        if let Some(a) = last.filter(|p| p.source == source && self.profiles.contains_key(&p.id)) {
            return Some(a.id.clone());
        }
        self.automatic.then(|| default.clone())
    }
}
#[test]
fn profiles() {
    let mut c = Config::default();
    assert!(c.valid());
    assert_eq!(c.profiles.len(), 6);
    let mut p = c.profiles["compile"].clone();
    p.cpu.0[4] = -25;
    assert_eq!(c.target(&p, false).cpu.0[4], 0);
    c.allow_co = true;
    assert_eq!(c.target(&p, true).cpu.0[4], 0);
    c.restore_co = true;
    assert_eq!(c.target(&p, true).cpu.0[4], -25);
    c.fans.get_mut("turbo_rust").unwrap().cpu[7] = 25;
    assert!(!c.valid());
}
#[test]
fn sources() {
    let c = Config {
        automatic: true,
        ..Default::default()
    };
    let a = Active {
        id: "gaming".into(),
        source: 2,
        profile: c.profiles["gaming"].clone(),
        pin: false,
        warnings: vec![],
    };
    assert_eq!(c.select(2, Some(&a)).unwrap(), "gaming");
    assert_eq!(c.select(0, Some(&a)).unwrap(), "silent");
    assert!(c.select(3, None).is_none())
}
#[cfg(test)]
mod test {
    use super::*;
    #[test]
    fn guard() {
        for a in [[15, 15, 20, 93, 0, 0], [30, 30, 35, 85, -30, 1]] {
            let x = Limits(a);
            assert!(x.valid());
            assert_eq!(Limits::parse(&x.args()), Some(x))
        }
        for a in [
            [20, 15, 25, 93, 0, 0],
            [15, 15, 60, 90, 0, 0],
            [30, 30, 30, 94, 0, 0],
            [25, 25, 30, 90, -35, 1],
            [15, 15, 15, 90, 5, 0],
            [15, 15, 20, 90, 0, 2],
        ] {
            assert!(!Limits(a).valid())
        }
    }
}
