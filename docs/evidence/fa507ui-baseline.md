# FA507UI reference observations — 2026-12-19

Sanitized historical measurements, not test fixtures, firmware specifications or writable ranges. Ryzen 9 8945H, BIOS 313, Linux 7.3.5, RTX 4070 Laptop, driver 615.78.08, dedicated graphics, conventional AC. NixOS generation 65; masked asusd, asus-shutdown, lactd, tuf-initialize, tuf-restore and tuf-power.timer for one boot. supergfxd retained. No workload applied. Do not assume the environment persists.

| Measurement | Prior environment | Isolated startup |
|---|---|---|
| Platform / boost / EPP | Performance / off / performance | Balanced / on / balance_performance |
| STAPM / slow PPT / fast PPT | 80 / 80 / 80 W | 65 / 70 / 80 W |
| Tctl target | 95°C | 93°C |
| NVIDIA ceiling | 40 W | 55 W |
| Charge end threshold | 80% | 80% |

Both custom fan enable flags read 2. NVIDIA P0 graphics and memory offsets read 0 MHz; no full V/F verification. CPU limit inspection used RyzenAdj, not passive sysfs observation.

After recording startup: (1) CO zero acknowledged, no voltage readback; (2) direct BAT1 threshold change 80 → 100 read back 100, charging observed later; (3) starting the enabled but inactive nvidia-powerd on AC preceded a 95 W ceiling observation, driver default remained 55 W. This is not GPU draw or evidence of a safe manual limit. No performance/stability benchmark. The battery change did not test the new controller or rollback. No live migration gate is satisfied by these historical readings.

Reference sources outside the project: asusctl 6.5.0, supergfxctl 5.2.7 (MPL-2.0), LACT 0.10.1 (MIT), RyzenAdj 0.19.0 (check CLI and library separately), ryzen_smu d298366, Niri 26.04, NVIDIA settings and open kernel modules 615.78.08. Check file-specific licenses before reuse. Treat installed benchmark sources as reference only. No proprietary powerd implementation was available.
