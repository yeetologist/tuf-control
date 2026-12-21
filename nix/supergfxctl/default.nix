{ supergfxctl }:
assert supergfxctl.version == "5.2.7";
supergfxctl.overrideAttrs (old: {
  pname = "supergfxctl-fa507ui";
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
    substituteInPlace src/daemon.rs \
      --replace-fail 'let config = GfxConfig::load(CONFIG_PATH.into());' 'supergfxctl::pci_device::Device::find()?;
    let config = GfxConfig::load(CONFIG_PATH.into());' \
      --replace-fail 'error!("Gfx control: {}", err);' 'return Err(err);'
  '';
  postInstall = old.postInstall + ''
    mkdir -p $out/share/doc/supergfxctl
    cp -r LICENSE Cargo.toml Cargo.lock src $out/share/doc/supergfxctl/
    test -x $out/bin/supergfx-identify
  '';
})
