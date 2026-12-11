# Coolwave

Lighting, cooling and pump-screen control for ASUS ROG hardware on Linux — one app, drawn with
GPUI, instead of Armoury Crate, OpenRGB and the ASUS LCD tool.

- **Lighting** — one effect engine drives every device in sync: ROG EURUX fans (three zones
  per fan), Aura motherboard ARGB headers, the AIO (Q-Connector), the Polymo Lighting II panel,
  and ASUS ROG graphics cards. 18 effects, including zone-aware ones (Aurora, Reactor, Spin,
  Scanner, Meteor shower, Ripple, Dual tone), plus the GPU's own built-in animations.
- **Cooling** — live RPM and temperatures, 5-point hardware fan curves for motherboard headers
  and the AIO pump (stored in the fan chip), and software curves for EURUX fan ports.
- **Pump screen** — photos, GIFs, videos and live stats widgets on the ROG Strix LC IV
  720×720 LCD, brightness, rotation, standby, and firmware updates.
- Tray icon, runs in the background, optional start at login. Settings in `~/.config/coolwave/`.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/xnixy/coolwave/main/install.sh | sh
```

The installer:

1. installs build dependencies if needed (xkbcommon, XCB and Wayland development files, the
   Vulkan loader, a C compiler; Fedora, Debian/Ubuntu, openSUSE and Arch are supported) and Rust via rustup if `cargo` is missing,
2. downloads the source to `~/.local/src/coolwave` and builds it,
3. installs the app to `~/.local/bin/coolwave` with its launcher entry and icon,
4. installs the root part with `sudo`: udev rules so your user can talk to the devices, the
   `coolwave-fanctl` fan helper with a polkit policy (no password prompt for the logged-in
   user), and `nct6775` and `i2c-dev` autoload for fan sensors and GPU lighting,
5. asks whether Coolwave should start at login (hidden in the tray).

Run the same command again to update. From a checkout you can run `./install.sh` instead.
Replug devices or reboot once afterwards so the new access rules apply.

Uninstall (add `--purge` to also delete settings):

```sh
curl -fsSL https://raw.githubusercontent.com/xnixy/coolwave/main/uninstall.sh | sh
```

`ffmpeg` is needed for photos and videos on the pump screen.

## Control from other programs

While Coolwave runs it listens on `$XDG_RUNTIME_DIR/coolwave/control.sock` (only your user can
open it), and `coolwave ctl` sends it one command. It exits at once with a non-zero status when
Coolwave is not running.

```sh
coolwave ctl state still|stir|swell|spill|off
coolwave ctl pump text "build finished"
coolwave ctl pump image /home/me/pictures/cat.png
coolwave ctl pump clear
coolwave ctl status
```

- `state` puts a look over your lighting on every device, in sync, without touching your saved
  settings: `still` is cool white at 10%, `stir` slow teal breathing, `swell` steady amber,
  `spill` one red ripple and then dim red. `off` gives your own lighting back.
- `pump text` and `pump image` cover the pump screen with a line of text or a picture. Your own
  picture, clip or dashboard keeps its place underneath and comes back with `pump clear`.
- `status` prints one JSON line with the current state and whether the devices are connected.

Every command answers with one line, `ok` or `error: ...`. A program can also write the same
lines to the socket itself, for example `echo "state swell" | socat - UNIX-CONNECT:$XDG_RUNTIME_DIR/coolwave/control.sock`.

## Windows

Coolwave also builds for Windows 10 and 11. The window there is native WinUI 3, through
Microsoft's [windows-reactor](https://github.com/microsoft/windows-rs/tree/master/crates/libs/reactor)
(a patched copy is in `vendor/`, see `vendor/README.md`), in the same look as
[Blurman](https://github.com/xnixy/blurman). It needs no installer, no admin rights and no extra
driver: the USB devices are reached through the Windows HID driver, and the graphics card through
NVAPI, which comes with the NVIDIA driver.

```powershell
git clone https://github.com/xnixy/coolwave.git
cd coolwave
cargo build --release -p coolwave
```

The first build downloads the Windows App Runtime from NuGet and puts its files next to
`target\release\coolwave.exe`. The app is that folder: the exe does not start without the DLLs,
`.pri` files and folders beside it, so copy them along if you move it. Quit Armoury Crate and the
ASUS pump screen program first, since they use the same USB connections. Settings are in
`%APPDATA%\coolwave\`.

To work on the window without touching any device or the settings file, run it with
`COOLWAVE_UI_PREVIEW=1`. `COOLWAVE_UI_PAGE` (`lighting`, `cooling`, `pump`, `settings`) opens it
on a page, and `COOLWAVE_UI_PUMP_TAB` (`show`, `widgets`, `screen`, `settings`) on a pump screen
tab.

What is different from Linux:

- **Motherboard fan headers and the AIO pump** are not controlled. Windows only lets a kernel
  driver reach the fan chip, and Coolwave does not ship one. They follow the fan curves set in
  the BIOS. The ROG EURUX fan ports work as on Linux.
- **CPU temperature** needs [HWiNFO](https://www.hwinfo.com/) running with **Shared Memory
  Support** turned on, both for the pump screen and as the source of a EURUX fan curve. Without
  it a curve can follow the graphics card's temperature. A curve whose sensor is gone runs its
  fans at 100 %.
- `ffmpeg.exe` must be on the `PATH` or next to `coolwave.exe` for photos and videos on the pump
  screen.

## Supported hardware

Developed and tested on a ROG Crosshair X870E Dark Hero system.

| Device | How Coolwave talks to it |
|---|---|
| ROG EURUX fan controller `0b05:1d98` | HID report `0x90`: static/animated colors per fan zone, RPM readback, fan duty |
| Aura motherboard controller `0b05:1bed` (`AULA3-AR36-*`) | HID report `0xEC`, direct mode: ARGB headers, Polymo panel, AIO Q-Connector |
| ASUS ROG GPUs (ENE controller, e.g. ROG Astral RTX 5090) | SMBus on the GPU's I2C bus, address `0x67`: direct colors and built-in animations |
| ROG Strix LC IV pump screen `0b05:1de7` | HID: live JPEG frames, settings, firmware |
| Motherboard fans and pump | `nct6775` hwmon driver (NCT67xx Super I/O) |

Other ASUS boards with the same controllers may work; header layouts are read from the
controller. Use **Identify** (target icon) on the Lighting page to find which header is which,
then switch off empty headers and set real LED counts — fewer LEDs make Aura effects smoother.

## Safety

The fan helper only writes PWM attributes of the `nct*` hwmon chip and rejects unsafe curves
(the last point must be 100 %, speeds may not drop as temperature rises, max 100 °C). EURUX
software curves go to 100 % if their temperature sensor disappears, and never below 20 %.
The UI keeps the pump header at 40 % or more.

## Development

```sh
cargo build --release
cargo test --workspace
COOLWAVE_DEBUG=1 ./target/release/coolwave          # device status and frame rates
cargo run --release -p coolwave-core --example showcase   # cycle through effects headless
cargo check -p coolwave --target x86_64-pc-windows-gnu    # the Windows build, from Linux
COOLWAVE_UI_PREVIEW=1 cargo run -p coolwave --features egui   # the Windows window on Linux, no devices touched
```

Crates: `coolwave-core` (device drivers, effects engine, settings), `coolwave` (the GPUI app on
Linux, the WinUI app on Windows), `coolwave-gpui` (the Linux window's look, shared with Guesthouse), `coolwave-ui` (the look shared with Blurman),
`coolwave-fanctl` (root fan helper), `coolwave-pump` (pump screen, merged from
[strix-lc-screen](https://github.com/xnixy/strix-lc-screen)). Protocol notes are in the doc
comments at the top of `crates/coolwave-core/src/{eurux,aura,ene}.rs`.

## Disclaimer

Not affiliated with or endorsed by ASUS. ROG, Aura and Armoury Crate are trademarks of ASUSTeK.
The device protocols were worked out for interoperability; use at your own risk.

## License

MIT — see [LICENSE](LICENSE). The Rajdhani fonts are under the SIL Open Font License
(`crates/coolwave-pump/assets/fonts/OFL.txt`).
