# Mi Band heart rate

[中文](README.zh-CN.md)

Reads the heart rate your Xiaomi Smart Band broadcasts and does two things with
it: serves a web page you can add to OBS as a browser source, and sends the
number to any program that listens for OSC.

![The widget](doc/widget.png)

The page has a transparent background, so in OBS only the widget itself is
visible over your scene.

## What you need

- A Xiaomi Smart Band that can share its heart rate. Tested on the Mi Band 10.
- A computer with Bluetooth: Windows 10 or later, macOS, or Linux.
- On Linux, BlueZ. It is already installed on most desktop systems.

## Install

Download a binary for your system from the
[releases page](https://github.com/1zun4/miband-heart-rate/releases), or build
it yourself:

```sh
cargo install --git https://github.com/1zun4/miband-heart-rate
```

Building on Linux needs the D-Bus headers:

```sh
sudo apt install libdbus-1-dev pkg-config    # Debian, Ubuntu
sudo pacman -S dbus pkgconf                  # Arch
```

## Set it up

Run the program. The first time, it walks you through four steps.

![The setup](doc/setup.png)

1. **Turn on heart rate sharing.** On the band, open Settings and find "Share
   heart rate". Start sharing and keep the band on your wrist.
2. **Find your band.** The program scans and shows what it found. If more than
   one heart rate device is nearby, you pick yours from a list. It pairs if
   your system asks for it.
3. **Check the reading.** It connects and waits for a real heart rate, so you
   know it works before anything is saved.
4. **Send readings elsewhere.** Optional. Say no if you only want the overlay.

Your answers are saved. Every run after that starts straight away with no
questions.

![Running](doc/running.png)

To change your answers later, run it again with `--reconfigure`.

## Show it in OBS

1. Add a **Browser** source to your scene.
2. Set the URL to the address the program printed, `http://127.0.0.1:3030`.
3. Set the width and height to about 300 × 340.

Leave "Shutdown source when not visible" off, so the widget keeps its history
when you switch scenes. If you do switch it on, the widget redraws the full
history as soon as it comes back.

## Change how it looks

The widget is styled entirely through CSS custom properties. Put your changes
in the **Custom CSS** box of the browser source; they are applied on top of the
built-in style, so you only need to write the parts you want to change.

| Variant | Custom CSS |
| --- | --- |
| ![Ring only](doc/widget-style-ring.png) | `:root { --hr-accent: #7dd3fc; --hr-fg: #f0f9ff; }`<br>`.hr__history { display: none; }` |
| ![Number only](doc/widget-style-number.png) | `:root { --hr-size: 200px; --hr-fg: #bef264; }`<br>`.hr__ring,`<br>`.hr__history { display: none; }` |
| ![Large](doc/widget-style-large.png) | `:root { --hr-size: 300px; --hr-accent: #fff;`<br>`  --hr-ring-width: 3.5; --hr-value-weight: 300; }` |

### Properties

| Property | Default | What it does |
| --- | --- | --- |
| `--hr-size` | `240px` | Size of the whole widget. Everything else scales with it. |
| `--hr-accent` | `#ff5470` | The ring, the beat marker and the graph line. |
| `--hr-fg` | `#ffffff` | The number. |
| `--hr-muted` | white, 55% | "BPM" and the labels under the graph. |
| `--hr-track` | white, 16% | The unfilled part of the ring. |
| `--hr-bg` | `transparent` | Page background. |
| `--hr-font` | system sans | The number. |
| `--hr-label-font` | system mono | The labels. |
| `--hr-value-size` | 30% of size | Size of the number. |
| `--hr-value-weight` | `600` | Weight of the number. |
| `--hr-label-size` | 5.2% of size | Size of the labels. |
| `--hr-ring-width` | `1.8` | Ring thickness, in hundredths of `--hr-size`. |
| `--hr-ring-track-width` | `0.6` | Thickness of the unfilled part. |
| `--hr-dot-size` | `5` | Beat marker, in hundredths of `--hr-size`. |
| `--hr-history-height` | 24% of size | Height of the graph. |
| `--hr-line-width` | `1.5px` | Thickness of the graph line. |
| `--hr-fill-opacity` | `0.1` | Shading under the graph line. |
| `--hr-gap` | 6% of size | Space between the parts. |
| `--hr-halo` | dark shadow | Shadow behind the text. `none` removes it. |
| `--hr-shadow` | dark shadow | Shadow behind the ring and graph. `none` removes it. |
| `--hr-pulse-scale` | `1.9` | How far the beat marker pulses. `1` holds it still. |

### Parts you can hide

Every part of the widget has a class you can set `display: none` on.

| Class | Part |
| --- | --- |
| `.hr` | Everything |
| `.hr__gauge` | The ring and the number together |
| `.hr__ring` | The ring |
| `.hr__ring-dot` | The beat marker |
| `.hr__value` | The number |
| `.hr__unit` | The word "BPM" |
| `.hr__status` | The line that appears when there is no reading |
| `.hr__history` | The graph and its labels |
| `.hr__spark` | The graph, keeping its labels |
| `.hr__scale` | The labels under the graph |

### When there is no reading

The widget never shows an old number as though it were current. The outer
element carries a `data-state` attribute you can style against.

| State | Meaning |
| --- | --- |
| `live` | A recent reading from a band being worn. |
| `no-contact` | The band says it is not on a wrist. |
| `stale` | Connected, but nothing has arrived recently. |
| `offline` | Not connected. |

```css
/* Hide the widget entirely unless a reading is live */
.hr:not([data-state="live"]) { opacity: 0; }
```

## OSC

When OSC is on, every new reading is sent as a single integer to one address.
Nothing is sent while no reading is arriving, and repeated values are skipped.

```
/avatar/parameters/HR   i   78
```

The address, the target and the port are all set during the setup, or with
`--osc-host`, `--osc-port` and `--osc-address`. Use `127.0.0.1` when the
receiving program runs on the same computer.

## Settings

Settings live in a file you can edit by hand. Run `--print-config-path` to see
where it is.

- Linux: `~/.config/miband-heart-rate/config.toml`
- macOS: `~/Library/Application Support/miband-heart-rate/config.toml`
- Windows: `%APPDATA%\miband-heart-rate\config.toml`

```toml
[device]
id = "..."                  # chosen during setup
name = "Xiaomi Smart Band 10"

[server]
host = "127.0.0.1"          # 0.0.0.0 to reach it from another computer
port = 3030

[widget]
history_seconds = 60        # how much the graph shows, 10 to 3600
min_bpm = 50                # ring empty at this rate
max_bpm = 180               # ring full at this rate
stale_after_seconds = 10    # stop showing a number after this much silence

[osc]
enabled = false
host = "127.0.0.1"
port = 9000
address = "/avatar/parameters/HR"
```

## Options

Options override the settings file for one run without changing it.

```
--reconfigure           Go through the guided setup again
--simulate              Show made-up readings instead of connecting to a band
--config <FILE>         Read and write settings somewhere else
--print-config-path     Print where the settings are kept, then exit
--host <ADDRESS>        Address to serve the widget on
--port <PORT>           Port to serve the widget on
--history <SECONDS>     Seconds of history the graph shows
--osc / --no-osc        Turn OSC on or off
--osc-host <ADDRESS>    Where to send OSC to
--osc-port <PORT>       Which port to send OSC to
--osc-address <PATH>    Which OSC address to send on
-v, --verbose           Show more about what is happening
```

## When something is wrong

**The band is not found.** Heart rate sharing switches itself off after a
while. Start it again on the band, then run with `--reconfigure`.

**It finds the band but cannot connect.** A band only accepts a connection
while it is sharing. Check the band's screen, and make sure nothing else is
connected to it — a phone app holding the connection will keep the program out.

**The widget shows a dash instead of a number.** Nothing is arriving. The line
under the ring says why. The console says the same thing in more detail.

**The port is already in use.** Pass `--port` with a different number, and use
the same address in OBS.

**Nothing arrives over OSC.** Check the address and port match what the
receiving program expects, and that a firewall is not in the way. Run with
`-v` to see what is being sent.

## Use as a library

Without default features the crate is only the Bluetooth part: find a band,
connect, and get readings and connection changes until cancelled.

```toml
[dependencies]
miband-heart-rate = { git = "https://github.com/1zun4/miband-heart-rate", tag = "v0.1.0", default-features = false }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use miband_heart_rate::{BleError, CancellationToken, SCAN_TIMEOUT, Update, adapter, discover, run};

#[tokio::main]
async fn main() -> Result<(), BleError> {
    let adapter = adapter().await?;
    let found = discover(&adapter, SCAN_TIMEOUT).await?;
    let band = found.into_iter().next().ok_or(BleError::DeviceNotFound)?;

    run(adapter, band.into(), CancellationToken::new(), |update| match update {
        Update::Reading { bpm, .. } => println!("{bpm} bpm"),
        Update::Link(link) => println!("{link:?}"),
    })
    .await;
    Ok(())
}
```

## Working on it

`--simulate` runs everything except Bluetooth, feeding the widget made-up
readings. It needs no band and no setup, which makes it the quickest way to
work on the widget:

```sh
cargo run -- --simulate
```

```sh
cargo test
cargo clippy --all-targets
cargo fmt --check
```

## Credits

A fork of [Tnze/miband-heart-rate](https://github.com/Tnze/miband-heart-rate).
The original widget design came from
[StudyLeaks/heartbeat](https://github.com/StudyLeaks/heartbeat).

MIT licensed. See [LICENSE](LICENSE).
