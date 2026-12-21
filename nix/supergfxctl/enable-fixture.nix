{ supergfxctl }:
assert supergfxctl.version == "5.2.7";
supergfxctl.overrideAttrs (old: {
  pname = "supergfx-enable-fixture";
  cargoDeps = supergfxctl.cargoDeps;
  cargoBuildFlags = [ "--bin" "enable-fixture" ];
  postPatch = old.postPatch + ''
    echo '285e570f9649b158d36b584b3a8abb3d0f59b60b5c294f623d6be2e3c2f359e5  src/pci_device.rs' | sha256sum -c -
    echo 'c0955f5ca16a37d92995056691301bb2dc87aeac85c2225abdbcc5c71e9dd816  src/special_asus.rs' | sha256sum -c -
    substituteInPlace src/special_asus.rs --replace-fail '"/sys/devices/platform/asus-nb-wmi/dgpu_disable"' '"/run/gfx/sys/devices/platform/asus-nb-wmi/dgpu_disable"'
    substituteInPlace src/pci_device.rs --replace-fail '"/sys/bus/pci"' '"/run/gfx/sys/bus/pci"'
    mkdir -p src/bin
    cat >src/bin/enable-fixture.rs <<'RS'
    fn main() -> Result<(), supergfxctl::error::GfxError> {
        supergfxctl::special_asus::asus_dgpu_set_disabled(false)
    }
    RS
  '';
  postInstall = ''
    mkdir -p $out/share/doc/supergfxctl
    cp -r LICENSE Cargo.toml Cargo.lock src $out/share/doc/supergfxctl/
    test -x $out/bin/enable-fixture
    test ! -e $out/bin/supergfxd
    test ! -e $out/bin/supergfxctl
  '';
})
