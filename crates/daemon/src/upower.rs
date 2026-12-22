use serde::Serialize;
use std::{collections::HashMap, time::Duration};
use zbus::{
    blocking::{Connection, Proxy, connection::Builder, fdo::DBusProxy},
    zvariant::{OwnedObjectPath, OwnedValue},
};

const SERVICE: &str = "org.freedesktop.UPower";
const CHARGE_SERVICES: [&str; 3] = ["tlp.service", "asusd.service", "asus-shutdown.service"];

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum Policy {
    Absent,
    Unavailable,
    NoControl {
        saved_enabled: bool,
    },
    Competing {
        enabled: bool,
        end_percent: Option<u32>,
    },
}

impl Policy {
    pub(super) fn blocker(self) -> Option<&'static str> {
        match self {
            Self::Absent | Self::NoControl { .. } => None,
            Self::Unavailable => Some(
                "Cannot verify UPower charge ownership. Check the system bus and battery discovery.",
            ),
            Self::Competing { enabled: true, .. } => Some(
                "UPower charge control is enabled. Use an isolated managed boot before changing the threshold.",
            ),
            Self::Competing { enabled: false, .. } => Some(
                "UPower can still set this threshold. Use an isolated managed boot before changing it.",
            ),
        }
    }
}

fn properties(name: &str, values: &HashMap<String, OwnedValue>) -> Option<Policy> {
    let native = <&str>::try_from(values.get("NativePath")?).ok()?;
    if native != name
        || !bool::try_from(values.get("IsPresent")?).ok()?
        || u32::try_from(values.get("Type")?).ok()? != 2
    {
        return None;
    }
    let enabled = bool::try_from(values.get("ChargeThresholdEnabled")?).ok()?;
    Some(
        if bool::try_from(values.get("ChargeThresholdSupported")?).ok()? {
            let end_percent = values
                .get("ChargeEndThreshold")
                .and_then(|v| u32::try_from(v).ok())
                .filter(|n| *n <= 100);
            Policy::Competing {
                enabled,
                end_percent,
            }
        } else {
            Policy::NoControl {
                saved_enabled: enabled,
            }
        },
    )
}

#[derive(Clone, Copy)]
pub(super) struct Writers {
    pub upower: Policy,
    pub asusd: Option<bool>,
    pub charge_service: Option<bool>,
}

impl Writers {
    pub(super) fn blocker(self) -> Option<&'static str> {
        if self.asusd == Some(true) {
            return Some("xyz.ljones.Asusd owns its bus name and can restore charge limits");
        }
        if self.charge_service == Some(true) {
            return Some(
                "Competing charge writer service is active or pending (tlp, asusd or asus-shutdown)",
            );
        }
        self.upower.blocker().or_else(|| {
            (self.asusd.is_none() || self.charge_service.is_none())
                .then_some("Cannot verify ASUS or TLP charge ownership")
        })
    }

    pub(super) fn shared(self) -> bool {
        self.asusd == Some(true)
            || self.charge_service == Some(true)
            || matches!(self.upower, Policy::Competing { .. })
    }
}

fn query(connection: &Connection, bus: &DBusProxy<'_>, name: &str) -> Option<Policy> {
    let service = zbus::names::BusName::try_from(SERVICE).ok()?;
    if !bus.name_has_owner(service.clone()).ok()? {
        if std::env::var_os("TUF_UPOWER_EXPECTED").is_some()
            || bus
                .list_activatable_names()
                .ok()?
                .iter()
                .any(|n| n.as_str() == SERVICE)
        {
            return None;
        }
        return Some(Policy::Absent);
    }
    let owner = bus.get_name_owner(service.clone()).ok()?;
    let id = name
        .replace(['-', '@'], "_")
        .replace('.', "x")
        .replace(':', "o");
    let path = format!("/org/freedesktop/UPower/devices/battery_{id}");
    let reply = connection
        .call_method(
            Some(owner.as_str()),
            path.as_str(),
            Some("org.freedesktop.DBus.Properties"),
            "GetAll",
            &("org.freedesktop.UPower.Device",),
        )
        .ok()?;
    if bus.get_name_owner(service).ok()? != owner {
        return None;
    }
    properties(name, &reply.body().deserialize().ok()?)
}

type SystemdUnit = (
    String,
    String,
    String,
    String,
    String,
    String,
    OwnedObjectPath,
    u32,
    String,
    OwnedObjectPath,
);

fn unit_competing(active_state: &str, job_id: u32) -> bool {
    job_id != 0 || !matches!(active_state, "inactive" | "failed")
}

fn charge_service_active(connection: &Connection) -> Option<bool> {
    let manager = Proxy::new(
        connection,
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
    )
    .ok()?;
    let units: Vec<SystemdUnit> = manager
        .call(
            "ListUnitsByPatterns",
            &(Vec::<String>::new(), CHARGE_SERVICES.as_slice()),
        )
        .ok()?;
    Some(units.iter().any(|u| unit_competing(&u.3, u.7)))
}

fn inspect(name: &str) -> Option<Writers> {
    let connection = Builder::system()
        .ok()?
        .method_timeout(Duration::from_secs(1))
        .build()
        .ok()?;
    let bus = DBusProxy::new(&connection).ok()?;
    let upower = query(&connection, &bus, name).unwrap_or(Policy::Unavailable);
    let asusd = crate::asusd_owner(&bus);
    let charge_service = charge_service_active(&connection);
    Some(Writers {
        upower,
        asusd,
        charge_service,
    })
}

pub(super) fn policy(name: &str) -> Writers {
    inspect(name).unwrap_or(Writers {
        upower: Policy::Unavailable,
        asusd: None,
        charge_service: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Str;

    #[test]
    fn distinguish_active_potential_and_dormant_writers() {
        let mut p = HashMap::from([
            ("NativePath".to_owned(), OwnedValue::from(Str::from("BAT1"))),
            ("IsPresent".to_owned(), true.into()),
            ("Type".to_owned(), 2_u32.into()),
            ("ChargeThresholdSupported".to_owned(), true.into()),
            ("ChargeThresholdEnabled".to_owned(), true.into()),
            ("ChargeEndThreshold".to_owned(), 80_u32.into()),
        ]);
        assert_eq!(
            properties("BAT1", &p),
            Some(Policy::Competing {
                enabled: true,
                end_percent: Some(80)
            })
        );
        assert!(properties("BAT9", &p).is_none());
        p.insert("ChargeThresholdSupported".into(), false.into());
        assert_eq!(
            properties("BAT1", &p),
            Some(Policy::NoControl {
                saved_enabled: true
            })
        );
        p.insert("ChargeThresholdSupported".into(), true.into());
        p.insert("ChargeThresholdEnabled".into(), false.into());
        assert!(properties("BAT1", &p).unwrap().blocker().is_some());
        p.remove("ChargeThresholdEnabled");
        assert!(properties("BAT1", &p).is_none());
        assert!(Policy::Unavailable.blocker().is_some());
    }

    #[test]
    fn competing_or_unverified_charge_services_block_writes() {
        assert!(!unit_competing("inactive", 0));
        assert!(!unit_competing("failed", 0));
        assert!(unit_competing("inactive", 42));
        assert!(unit_competing("active", 0));
        assert!(unit_competing("activating", 0));
        assert!(unit_competing("deactivating", 0));
        let clear = Writers {
            upower: Policy::NoControl {
                saved_enabled: false,
            },
            asusd: Some(false),
            charge_service: Some(false),
        };
        assert!(!clear.shared());
        assert!(clear.blocker().is_none());
        let competing = Writers {
            charge_service: Some(true),
            ..clear
        };
        assert!(competing.shared());
        assert!(competing.blocker().is_some());
        let unknown = Writers {
            charge_service: None,
            ..clear
        };
        assert!(!unknown.shared());
        assert!(unknown.blocker().is_some());
    }
}
