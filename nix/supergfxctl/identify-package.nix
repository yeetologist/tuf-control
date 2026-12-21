{ runCommand, backend }:
runCommand "supergfx-identify-fa507ui" {} ''
  install -Dm755 ${backend}/bin/supergfx-identify $out/bin/supergfx-identify
  mkdir -p $out/share/doc/supergfx-identify-fa507ui
  cp -r ${backend}/share/doc/supergfxctl/. $out/share/doc/supergfx-identify-fa507ui/
  test -x $out/bin/supergfx-identify
  test ! -e $out/bin/supergfxd
  test ! -e $out/bin/supergfxctl
  test ! -e $out/lib/systemd/system/supergfxd.service
  test ! -e $out/share/dbus-1/system.d/org.supergfxctl.Daemon.conf
''
