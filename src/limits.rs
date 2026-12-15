#[cfg_attr(not(standalone), derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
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

// Order: off / last applied / by source; battery / USB-C / other AC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Policy {
    pub mode: usize,
    pub undervolt: bool,
    pub slots: [usize; 3],
    pub profiles: [Limits; 4],
}
impl Policy {
    pub fn encode(self) -> String {
        let mut fields = vec![self.mode.to_string(), (self.undervolt as usize).to_string()];
        fields.extend(self.slots.map(|i| i.to_string()));
        fields.extend(self.profiles.into_iter().flat_map(Limits::args));
        fields.join(" ")
    }
    pub fn decode(text: &str) -> Option<Self> {
        let a: Vec<String> = text.split_ascii_whitespace().map(String::from).collect();
        if a.len() != 29 {
            return None;
        }
        let mut p = Self::default();
        p.mode = a[0].parse().ok()?;
        p.undervolt = match a[1].as_str() {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        for (slot, s) in p.slots.iter_mut().zip(&a[2..5]) {
            *slot = s.parse().ok()?;
        }
        for (x, chunk) in p.profiles.iter_mut().zip(a[5..].chunks_exact(6)) {
            *x = Limits::parse(chunk)?;
        }
        (p.mode <= 2 && p.slots.iter().all(|i| *i < 4) && p.profiles.iter().all(Limits::valid))
            .then_some(p)
    }
    pub fn target(&self, source: usize) -> Option<Limits> {
        let mut x = match self.mode {
            1 => self.profiles[0],
            2 => self.profiles[self.slots[source]],
            _ => return None,
        };
        if !self.undervolt {
            x.0[4] = 0;
        }
        Some(x)
    }
}
#[test]
fn policy_roundtrip() {
    let mut p = Policy {
        mode: 2,
        undervolt: false,
        slots: [0, 1, 2],
        profiles: [15, 20, 25, 30].map(|w| Limits([w, w, w + 5, 93, -30, 0])),
    };
    assert_eq!(Policy::decode(&p.encode()), Some(p));
    assert_eq!(p.target(1).unwrap().0, [20, 20, 25, 93, 0, 0]);
    p.undervolt = true;
    assert_eq!(p.target(2).unwrap().0, [25, 25, 30, 93, -30, 0]);
    p.mode = 1;
    assert_eq!(p.target(2), Some(p.profiles[0]));
    p.mode = 0;
    assert_eq!(p.target(0), None);
    p.slots[0] = 4;
    assert!(Policy::decode(&p.encode()).is_none());
}
