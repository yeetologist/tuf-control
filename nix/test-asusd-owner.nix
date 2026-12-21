{ pkgs, ... }:
let
  python = pkgs.python3.withPackages (p: [ p.dbus-next ]);
  writer = pkgs.writeText "asusd-owner.py" ''
    import asyncio
    from dbus_next.aio import MessageBus
    from dbus_next import BusType
    async def main():
        bus = await MessageBus(bus_type=BusType.SYSTEM).connect()
        await bus.request_name('xyz.ljones.Asusd')
        await bus.wait_for_disconnect()
    asyncio.run(main())
  '';
in {
  services.dbus.packages = [ (pkgs.writeTextDir "share/dbus-1/system.d/test-asusd.conf" ''
    <busconfig><policy user="root"><allow own="xyz.ljones.Asusd"/></policy></busconfig>
  '') ];
  systemd.services.fixture-asusd-owner.serviceConfig = {
    Type = "dbus";
    BusName = "xyz.ljones.Asusd";
    ExecStart = "${python}/bin/python ${writer}";
  };
}
