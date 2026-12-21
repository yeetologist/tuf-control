{ supergfxctl, lib, writeText, verifyMode ? null }:
assert supergfxctl.version == "5.2.7";
assert builtins.elem verifyMode [ null "AsusMuxDgpu" "Hybrid" ];
let
  verificationOnly = verifyMode != null;
  hybrid = verifyMode == "Hybrid";
  expected = writeText (if hybrid then "hybrid.json" else "dedicated.json") (builtins.toJSON {
    mode = verifyMode;
    vfio_enable = false;
    vfio_save = false;
    always_reboot = false;
    no_logind = false;
    logout_timeout_s = 180;
    hotplug_type = "None";
  });
in supergfxctl.overrideAttrs (old: {
  pname = if verificationOnly then "supergfx-verify${lib.optionalString hybrid "-hybrid"}-fa507ui" else "supergfxctl-fa507ui";
  cargoDeps = supergfxctl.cargoDeps;
  postPatch = old.postPatch + ''
    echo '285e570f9649b158d36b584b3a8abb3d0f59b60b5c294f623d6be2e3c2f359e5  src/pci_device.rs' | sha256sum -c -
    mkdir -p src/pci_device src/bin
    cp ${./fa507ui.rs} src/pci_device/fa507ui.rs
    cp ${./identify.rs} src/bin/supergfx-identify.rs
    sed -i '
      /use std::process::Command;/d
      s/do_driver_action, find_connected_displays, find_slot_power,/do_driver_action,/
      /^fn lscpi(/,/^}/d
      /^    pub fn find()/,/^    }$/c\    pub fn find() -> Result<Vec<Self>, GfxError> {\n        fa507ui::devices(std::path::Path::new("/sys"))\n    }
      /^    pub fn new()/,/^    }$/c\    pub fn new() -> Result<Self, GfxError> {\n        let devices = Device::find()?;\n        Ok(Self { vendor: GfxVendor::Nvidia, dgpu_index: 0, devices })\n    }
    ' src/pci_device.rs
    echo 'mod fa507ui;' >>src/pci_device.rs
    echo 'de7754444f96e02832f2e9c867b37d70ace52c95764e94dffe0aafb2ba585b7d  src/daemon.rs' | sha256sum -c -
    echo '2d76a6ecbcd08bb6c7f8494e26f8c7b57db5c6c465fd909ea0ac7e4b63642152  src/zbus_iface.rs' | sha256sum -c -
    cp ${./readback.rs} src/staging.rs
    chmod u+w src/staging.rs
    ${lib.optionalString (!verificationOnly) "cat ${./staging.rs} >>src/staging.rs"}
    echo 'pub mod staging;' >>src/lib.rs
    sed -i '
      s/{lock::Mutex, StreamExt}/lock::Mutex/
      s/{error, info, trace}/{info, trace}/
      /use logind_zbus/d
      s/{object_server::SignalEmitter, zvariant::ObjectPath}/object_server::SignalEmitter/
      /config::GfxConfig,/d
      s/DiscreetGpu, GfxMode, GfxPower, HotplugType/DiscreetGpu, GfxPower/
      /special_asus::/d
      s/CONFIG_PATH, //
      /async fn start_logind_tasks/,$d
      /async fn start_daemon()/,/^}$/d
    ' src/daemon.rs
    cat ${./start.rs} >>src/daemon.rs
    sed -i '
      /async fn mode(/,/^    }$/c\    async fn mode(&self) -> zbus::fdo::Result<GfxMode> { crate::staging::reported(&*self.config.lock().await) }
    ' src/zbus_iface.rs
  '' + (if verificationOnly then ''
    substituteInPlace src/lib.rs --replace-fail /etc/supergfxd.conf ${expected}
    sed -i '
      s/use log::{error, info, warn};/use log::{error, warn};/
      /async fn supported(/,/^    }$/c\    async fn supported(&self) -> zbus::fdo::Result<Vec<GfxMode>> { let mode = self.mode().await?; Ok(self.get_supported_modes().await.into_iter().filter(|m| *m == mode).collect()) }
      /async fn set_mode(/,/^    }$/d
      /async fn set_config(/,/^    }$/d
    ' src/zbus_iface.rs
  '' else ''
    sed -i '
      /async fn supported(/,/^    }$/c\    async fn supported(&self) -> zbus::fdo::Result<Vec<GfxMode>> { Ok(self.get_supported_modes().await.into_iter().filter(|m| matches!(m, GfxMode::Hybrid | GfxMode::AsusMuxDgpu)).collect()) }
      /async fn set_mode(/,/^    }$/ {
        /mode: GfxMode,/i\        #[zbus(header)] header: zbus::message::Header<\x27_>,
        s/self.set_gfx_mode(mode)/crate::staging::stage(self, ctxt.connection(), header, mode)/
        /Self::notify_gfx(&ctxt, &mode)/,/unwrap_or_else/d
      }
      /async fn set_config(/,/^    }$/c\    async fn set_config(&mut self, _config: GfxConfigDbus) -> zbus::fdo::Result<()> { Err(zbus::fdo::Error::AccessDenied("Configuration locked".into())) }
    ' src/zbus_iface.rs
  '');
  postInstall = lib.optionalString verificationOnly ''
    rm $out/bin/supergfxctl
    mv $out/bin/supergfxd $out/bin/supergfx-verify
  '' + ''
    install -Dm444 -t $out/share/dbus-1/system.d/ data/org.supergfxctl.Daemon.conf
    mkdir -p $out/share/doc/supergfxctl
    cp -r LICENSE Cargo.toml Cargo.lock src $out/share/doc/supergfxctl/
    test -x $out/bin/supergfx-identify
  '';
})
