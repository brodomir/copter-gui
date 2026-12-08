# Copter GUI

![Copter GUI Screenshot](copter-gui.png)

A native desktop recreation of the classic arcade cave-flyer, written in Rust with `macroquad` and `rodio`.

> Inspired by the classic **Helicopter Caves** by **seethrou.co.uk**.

## Features
- Smooth 60 FPS scrolling cave with gradually tightening gaps and scaling brick obstacles
- Responsive helicopter inertia with spinning rotors and smoke trail
- Procedural retro rotor chop and crash sound via `rodio` (no external audio files)
- High score saved locally to `~/.local/share/copter-gui/highscore`

## Controls
- **Left Click / `Space` / `Up` / `W`:** Hold to climb, release to glide
- **`M`:** Mute / unmute sound
- **`R`:** Restart
- **`Q` / `Esc`:** Quit

## Build & Install
On Debian/Ubuntu, install `libasound2-dev libx11-dev libxi-dev libgl1-mesa-dev` first. On Arch Linux, `alsa-lib`, `libx11`, and `mesa` are typically already present.

```bash
cargo build --release
cargo install --path .
```

## License
Licensed under **CC BY-NC 4.0** (see [`LICENSE`](LICENSE)). Free to share, play, and modify for non-commercial purposes; commercial sale (including paid app store listings) is not permitted.
