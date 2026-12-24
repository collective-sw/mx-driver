# MX Driver

A small native Mac app, written in Rust, for reprogramming the buttons of a Logitech MX Master 4.

![The MX Driver window: a 3D MX Master 4 with a labelled line to each control, and a side panel listing what each control does](assets/screenshot.png)

## Download

**[Download MX Driver for Mac](https://github.com/collective-sw/mx-driver/releases/latest/download/MX-Driver.dmg)**

That link always gives the newest release. It needs a Mac with Apple silicon and macOS 12 or later. Open the disk image, drag MX Driver to Applications, and start it from there.

After that it keeps itself up to date. MX Driver looks for a newer release when it starts and every six hours while it runs. When there is one, an update button appears in the bottom left corner of the window (and in the menu bar menu). One click downloads the release, checks that it was signed by the same developer and notarized by Apple, swaps it in and restarts. To look right away, choose Check for Updates… from the MX Driver menu at the top left, or from the menu bar icon. The check only asks GitHub for the address of the newest release. It sends nothing about you or your mouse.

The mouse floats in the middle of the window as a ray-marched 3D model. Drag to turn it all the way around, scroll to zoom. Every control has a line running to a label that says what it does right now. Click a label (or the control on the model) to change it.

The model is built in code to the real mouse's proportions (12.8 cm long, 8.8 wide, 5.1 tall) and lit like a product photo. Under Colors in the side panel you can change the shell (graphite, pale grey, black, or anything from the picker) and the highlight used for the selected control.

Under **Appearance** in the side panel, choose **System**, **Light**, or **Dark**. System follows macOS by default. Your choice is saved separately from the mouse and highlight colors.

## Build it yourself

```sh
./scripts/bundle.sh          # builds dist/MX Driver.app
open "dist/MX Driver.app"
```

or, while developing, `cargo run --release`.

The first time you assign a keystroke, macOS asks for Accessibility permission (System Settings, Privacy & Security, Accessibility). Without it the app can see button presses but can't type shortcuts for you. macOS ties that permission to the app's signature. Put a certificate hash from `security find-identity -v -p codesigning` in `.signing-identity` (or set `MX_SIGN_IDENTITY`) and `scripts/bundle.sh` signs with it, so the permission survives rebuilds. Without one the bundle is ad hoc signed and macOS asks again after each rebuild.

## Supported mice

Built for and tested with the **MX Master 4** on a Logi Bolt receiver. That is the only combination that has been tried on real hardware.

The app talks to any Logitech mouse that offers the reprogrammable controls feature (`0x1b04`), so older MX Masters should connect too. What each one reports about itself (taken from the device listings the Solaar project publishes) suggests this, none of it tested:

| Mouse | Buttons you can remap | Hold and move gestures | Thumb wheel modes | Status |
| --- | --- | --- | --- | --- |
| MX Master 4 | Wheel, mode shift, back, forward, gesture, haptic panel | Yes | Yes | Tested (Bolt) |
| MX Master 3S, MX Master 3 | Wheel, mode shift, back, forward, gesture | Yes | Yes | Untested |
| MX Master 2S | Wheel, mode shift, back, forward, gesture | Yes | No, it scrolls sideways only | Untested |
| MX Master (the first one) | Wheel, mode shift, back, forward, gesture | No, a gesture button only runs its click action | No | Untested |

Things to know with the older ones: the picture is always an MX Master 4 (controls a mouse doesn't have are left out of the list), connections over Bluetooth or a Unifying receiver are untested, and the 2S and the first MX Master can't report presses of buttons you haven't remapped, so those only light up for clicks inside the window.

## What you can assign

| Control | Options |
| --- | --- |
| Wheel button, mode shift, back, forward, gesture button, haptic panel | Any preset (Mission Control, copy, paste, media keys, tabs, mouse clicks and more), your own recorded keyboard shortcut, open an app, hold and move gestures, or nothing at all |
| Thumb wheel | Sideways scroll (built in), volume, zoom, tab switching, screen brightness |
| Left and right buttons | Fixed. The mouse does not let software take these over. |

Click a control to choose what it does:

![The gesture button selected on the model, with the list of actions it can be given](assets/screenshot-editor.png)

Settings live in `~/Library/Application Support/MX Driver/config.json`.

## How it works

The app speaks Logitech's HID++ 2.0 protocol to the mouse, either through a Logi Bolt receiver or directly over Bluetooth. For each control you customise it asks the mouse to "divert" that control (feature `0x1b04`), which makes the mouse report presses to the app instead of acting on them. The app then performs your action with synthetic macOS events.

Because the mouse only remembers diversions until it is power cycled, **the app has to be running** for your assignments to work. It lives in the menu bar: closing the window takes it out of the Dock and leaves a small mouse icon at the top of the screen, with a menu to open the window again, turn Start at login on or off, and quit. Turn on **Start at login** (there or in the side panel) to have the app start in the menu bar every time you log in (it writes `~/Library/LaunchAgents/app.mxdriver.MXDriver.plist`).

Buttons light up on the model when you use them. Remapped buttons report to the app anyway. For the rest, the app asks the mouse to mention each press on the side while it carries on handling the button itself. On quit (and on SIGINT or SIGTERM) every control is handed back to the mouse. If the app is ever killed outright, launch it again or switch the mouse off and on to get the built in behavior back.

Don't run it next to Logi Options+. Both would fight over the same buttons.

| File | Role |
| --- | --- |
| `src/hidpp.rs` | HID++ transport and the few features used |
| `src/device.rs` | Background thread: find the mouse, apply the plan, pass its reports on |
| `src/buttons.rs` | The button logic with no hardware in it: what to ask of the mouse, what its reports mean, which actions follow |
| `src/actions.rs` | Action catalogue and macOS event injection |
| `src/config.rs` | Saved assignments, colors and appearance |
| `src/theme.rs` | Light and dark palettes |
| `src/login.rs` | Start at login |
| `src/tray.rs` | Menu bar icon and menu, and the app menu at the top left |
| `src/update.rs` | Looking for a newer release on GitHub and installing it |
| `src/model.rs` | Controls, their HID++ ids and where they sit on the model |
| `src/shader.wgsl`, `src/scene.rs` | The ray-marched mouse and camera |
| `src/app.rs` | Window, callouts and the inspector |

## Tests

```sh
cargo test                  # unit tests, no mouse needed
cargo test -- --ignored     # the two tests below that need more than this repo
```

The unit tests replay the reports an MX Master 4 sends and check, for every remappable button and every preset, that the right request goes to the mouse and the right action comes out. Two tests are ignored by default. One does the first half against a real, connected mouse and puts it back the way it was (quit MX Driver first). The other downloads the newest release from GitHub and installs it over a copy of `dist/MX Driver.app`, checking on the way that an update from another developer, or one that is not newer, is refused. It needs a build signed with your certificate.

## CI and releases

`.github/workflows/ci.yml` runs the unit tests on every pull request and every push to `main`. It does not build the app; only a release does.

`.github/workflows/release.yml` runs when you push a `vMAJOR.MINOR.PATCH` tag. The tag is the source of truth; no manual version bump is needed:

```sh
git tag v0.1.0 && git push origin v0.1.0
```

CI first stamps the tag's version into `Cargo.toml` and the root package entry in `Cargo.lock`, without changing dependency versions or committing those edits. The compiled updater and macOS bundle both read that version. The checked-in `0.0.0` is only a development placeholder. For a versioned local build, run `python3 scripts/set-release-version.py "$(git describe --tags --exact-match)"` before building (this modifies both Cargo files locally).

It builds the app for Apple silicon Macs (there is no Intel build), signs it with your Developer ID certificate, has Apple notarize it, packs it into a disk image, and attaches that to a GitHub release as `MX-Driver.dmg`. The file name is the same for every release, which is what lets the download link above always point at the newest one. It needs these repository secrets (Settings, Secrets and variables, Actions):

| Secret | What it is |
| --- | --- |
| `MACOS_CERTIFICATE_P12` | Your Developer ID Application certificate and its private key, exported from Keychain Access as a `.p12` file, then `base64 -i certificate.p12 \| pbcopy` |
| `MACOS_CERTIFICATE_PASSWORD` | The password you chose when exporting the `.p12` |
| `APPLE_ID` | The Apple ID of your developer account |
| `APPLE_TEAM_ID` | Your ten character team id |
| `APPLE_APP_PASSWORD` | An app specific password for that Apple ID, made at account.apple.com |

Both workflows run on GitHub's Intel Mac runners, because its Apple silicon runners were never assigned to this repo's jobs. The release still builds for Apple silicon (`MX_TARGET=aarch64-apple-darwin`).

Every copy of MX Driver from 0.1.1 on finds a new release by itself, so a release is also how an update reaches people. The updater downloads `MX-Driver.dmg` from the release whose tag is the newest version, so keep that file name and the `v0.1.0` style of tag.

To make the same kind of build by hand: `MX_HARDENED=1 ./scripts/bundle.sh`, then `./scripts/dmg.sh` for the disk image.

## Developer commands

```sh
cargo run -- --probe                # dump what attached Logitech devices report
cargo run -- --selftest             # build one of each event without sending it
cargo run --release -- --render out.png 800 600 55,28 -40,30   # offscreen renders (yaw,pitch in degrees; BODY=c2c4c6 sets the shell, DIST the camera)
MX_SHOT=shot.png cargo run          # open the window, save a screenshot, exit (MX_SHOT_AT=5 waits five seconds first)
MX_UPDATE_CHECK=1 cargo run         # as if Check for Updates… had been chosen
cargo run -- --glyph glyph.png      # the menu bar icon, enlarged
```

Bluetooth connections may need Input Monitoring permission, since macOS treats the whole mouse as one HID device there. Through the Bolt receiver no extra permission is needed to talk to the mouse.
