# Blurman

Frosted glass behind the Windows apps you pick. Chrome, Edge, Electron apps, Notepad, Explorer, and anything else with a normal window.

<a href="https://apps.microsoft.com/detail/9NQ3GQNBM4LK"><img src="https://get.microsoft.com/images/en-us%20dark.svg" alt="Get it from Microsoft" width="200"></a>

![A Notes window frosted by Blurman: its text stays sharp while the colors behind it blur](docs/frosted.png)

<p align="center"><img src="docs/depth.png" alt="Depth of field: the Blurman window sharp in front, and the windows behind it soft" width="880"></p>

<p align="center">
  <img src="docs/home.png" alt="The Home page: what Blurman is frosting, the depth of field switch, and your apps" width="436">
  <img src="docs/app.png" alt="The Apps page: frosted apps on the left, and the selected app's glass on the right" width="436">
</p>

<p align="center">
  <img src="docs/presets.png" alt="The Presets page, with the six built-in looks" width="436">
  <img src="docs/settings.png" alt="The Settings page: theme, accent, backdrop, startup, and updates" width="436">
</p>

## Features

The window has a sidebar with five pages, and what Blurman is doing right now, with **Pause all** or **Resume**, stays at the top of it.

- **Apps** lists every app in one place, with its icon: frosted apps first, then apps whose rule is switched off, then everything else that is open. Search it, or use **Pick a window** to step Blurman aside and click the window you mean. Each frosted app has a switch to turn it off and on.
- Click an app to edit it. A **preview** at the top shows its glass, close to what Blurman puts behind the app, and follows every slider. **Look** sets **Frost** or **Acrylic**, **transparency**, and **blur**, and puts a preset on it. Frost blurs what is behind the window. Acrylic is the milky system glass, and its slider sets how milky it is. Changes apply as you make them.
- **Finish** adds a **tint** (a color you pick, or one that follows the Windows theme or accent color), **saturation** from grey to vivid, **milk**, **contrast**, and fine **grain**. Milk lifts what shows through to a bright, milky glass while keeping its color, the way Windows light acrylic does, so an app in light mode looks frosted instead of grey. Glass with no milk of its own gets it by itself while Windows apps are in light mode; **Adapt to light mode** turns that off for an app that stays dark. Acrylic takes the tint color too.
- **Behavior** is per app. **While you use it** can stay the same (the default), turn **Lighter**, or go **Solid** while the app has focus, fading back to frosted when you move on. **Only titles** and **Skip titles** frost some of an app's windows and not others, like every Chrome window except YouTube. Titles are checked again as they change.
- **Presets** keeps saved looks you can put on any app. Blurman comes with Subtle, Heavy glass, Vibrant, Smoke, Milky, and Light apps, which is made for apps in light mode. Save your own with Save as preset on an app's glass, and rename or delete them on the Presets page, where each shows a preview of its look, which can also add back any built-in preset your list lacks.
- New glass eases into focus instead of snapping on.
- Rules are saved per app and come back on every new window of that app. New windows are faded the moment the app creates them, so they never appear solid first.
- The Blurman window sits on glass of its own: **Frosted Glass**, a **Subtle** tint of the desktop, or **Solid**, picked in **Settings**. Made narrow, it shows the app list or the picked app, one at a time.
- **Settings** also picks the theme (light, dark, or whatever Windows is set to) and the accent: **Blue**, **Mauve**, or **Lavender**. A **compact sidebar** shows only icons.
- **Depth of field** blurs the windows behind the one you use, more the further back they are, and brings a window into focus with a short animation when you click it. Turn it on from Home or the tray menu; **Blur** and **Dim** set how soft and how dark each layer back gets. Clicks go through to the windows behind as usual.
- **Pause all** puts every app back without deleting rules. Deleting a rule, or every rule from Settings, asks first.
- **Auto-pause** does the same on its own while battery saver is on, during Do not disturb or presentation mode, or between two times of day, and frosts the apps again when that ends.
- **Shortcuts** work from any app, even while Blurman is in the tray. Click one to change it, then press the new keys.

  | Default | Does |
  | --- | --- |
  | Ctrl+Alt+B | Pause or resume |
  | Ctrl+Alt+F | Frost the app in front, or switch its rule off |
  | Ctrl+Alt+Z | Hold to see every frosted app solid |
  | Ctrl+Alt+PageUp / PageDown | Make the app in front more or less see-through |

- **Start with Windows** runs Blurman quietly in the tray at sign-in. **Keep in tray on close** does the same for normal launches, so apps stay frosted while the window is closed. The tray menu pauses, switches single apps on or off, and frosts the last app you used.
- The Microsoft Store keeps Blurman up to date. Blurman itself never goes online.
- Glass follows the app as you move, resize, minimize, or switch virtual desktops.
- Fullscreen windows are left alone, so a game or a video that covers the screen is not faded.
- When Windows closes Blurman to update it, Blurman puts every app back first, and Windows opens it again in the tray afterwards. If Blurman crashes or is killed, the next start (or `blurman clear --all`) puts every app back.

## Install

**[Get Blurman from the Microsoft Store](https://apps.microsoft.com/detail/9NQ3GQNBM4LK)**. Microsoft signs it, so Windows trusts it and it runs with Smart App Control on. It updates itself, and it is free.

From a terminal, winget installs the same Store version:

```powershell
winget install 9NQ3GQNBM4LK --source msstore
```

The Store is the only place Blurman is published; there is no exe to download. The source is all here, so you can also [build it yourself](#build). A copy you build does the same thing as the Store version, and keeps its settings next to your user profile instead of in the Store app's own folder.

Blurman needs Windows 11 for adjustable blur, saturation, milk, contrast, and grain. Windows 10 works with system acrylic, where the blur slider sets how milky the glass is and the tint sets its color.

## Build

To build it yourself you need [Rust](https://rustup.rs) 1.95 or newer with the MSVC toolchain (`stable-x86_64-pc-windows-msvc`, the rustup default on Windows), and Visual Studio Build Tools with the **Desktop development with C++** workload, which provides the MSVC linker and Windows SDK. rustup offers to install it if it is missing.

The window is drawn with [GPUI](https://www.gpui.rs) (from crates.io) on its DirectX renderer; its parts are in `crates/blurman-ui`. It needs no runtime beside the exe.

```powershell
git clone https://github.com/ruxnlabs/blurman.git
cd blurman
cargo build --release
```

The app is `target\release\blurman.exe`, one file you can move anywhere; there is no installer. If you use **Start with Windows**, turn it on again after moving the folder, or just open Blurman once from the new place and it updates the startup entry itself.

Run the tests with `cargo test`. `packaging\msix\build.ps1` builds the Microsoft Store package; see [packaging/msix/STORE.md](packaging/msix/STORE.md).

Debug builds can open straight onto a screen, which helps when checking the window: set `BLURMAN_UI_PAGE` to a page name (`presets`, `shortcuts`, `auto-pause`, `settings`), `BLURMAN_UI_SELECT` to an app like `notepad.exe`, and `BLURMAN_UI_TAB` to `finish` or `behavior`. For screenshots, `BLURMAN_UI_REDACT=1` blanks out window titles, `BLURMAN_UI_DRY=1` shows rules without touching any window, `BLURMAN_UI_SHOW` lists only the open apps it names (like `chrome.exe,explorer.exe`), and `BLURMAN_UI_STORE=1` shows Settings as the Store version has it, and `BLURMAN_UI_AT=x,y` opens the window at that point without taking the focus. Use them with a `BLURMAN_PROFILE`, as the README pictures were taken.

## Use

Run `blurman.exe` to open the window. Running it again brings the window forward, or opens it if Blurman is in the tray.

There is also a command line, handy for scripts, AutoHotkey, or a Stream Deck:

```powershell
blurman list                                        # visible apps Blurman can frost
blurman apply chrome.exe --transparency 30 --blur 40 --style frost    # save a rule; opens Blurman if needed
blurman apply notepad.exe --transparency 30 --blur 60 --style acrylic # milky glass; blur sets how milky it is
blurman apply code.exe --preset Vibrant --focus solid                 # start from a preset; solid while you type
blurman apply chrome.exe --tint "#1a2b3c" --tint-amount 30 --saturation 150 --grain 20
blurman apply chrome.exe --tint-from accent         # follow the Windows accent color
blurman apply explorer.exe --preset "Light apps"    # milky glass for an app in light mode
blurman apply notepad.exe --milk 85                 # or just add milk
blurman apply discord.exe --adapt-light off         # a dark app: no milk in Windows light mode
blurman apply chrome.exe --contrast 30              # punchier glass
blurman apply chrome.exe --skip-title YouTube --skip-title Netflix    # leave those windows alone
blurman apply chrome.exe --skip-title ""            # clear the skip list
blurman clear chrome.exe                            # remove one rule
blurman clear --all                                 # remove every rule and put every app back
blurman pause                                       # also: resume, toggle
blurman status                                      # what is frosted; --json for scripts
blurman startup on                                  # start with Windows; also: off, or no word to see which
blurman export my-glass.json                        # rules and presets to a file
blurman import my-glass.json                        # add them back; --replace to start over with what the file has
```

Options you leave out of `apply` keep the app's current values. Transparency ranges from 10 to 70 percent, blur from 1 to 100, tint amount from 0 to 80, saturation from 0 to 200 (100 leaves colors as they are), milk and contrast from 0 to 100, and grain from 0 to 100. `--style` is `frost` (the default) or `acrylic`, `--tint-from` is `custom`, `theme`, or `accent`, `--adapt-light` is `on` or `off`, and `--focus` is `same`, `lighter`, or `solid`. A title pattern matches anywhere in the title, and `*` is a wildcard.

A copy you build yourself keeps rules in `%APPDATA%\Blurman\rules.json` and settings, shortcuts, and presets in `settings.json` next to it, and **Start with Windows** adds a `Blurman` entry under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. The Store version keeps the same files in its own app folder, which **Settings** shows, and starts through Windows' startup apps. `blurman export` and `blurman import` move rules and presets between the two.

To try a build without touching your own setup, set `BLURMAN_PROFILE` to a name such as `test`. That Blurman keeps its files in `%APPDATA%\Blurman-test`, uses its own startup entry, and runs beside your usual one. Do not give both a rule for the same app, or they fight over its windows.

## How it works

Windows cannot blur only the background of another app's window, so Blurman does two things. It fades the whole app with layered-window alpha, and it places a glass window of its own directly behind the app. The glass uses Windows composition to Gaussian-blur whatever is behind it, so what shows through the faded app is frosted instead of sharp. The blurred backdrop then goes through saturation and contrast effects, a luminosity blend for milk, a tint layer, and a tiled grain texture, and every slider changes those live without rebuilding the glass. Acrylic uses Windows' own milky blur instead, and its slider sets how milky that glass is. Because the fade applies to the whole window, text fades a little too. Transparency is capped at 70 percent so it stays readable, and setting **While you use it** to **Solid** keeps an app fully readable while you work in it.

Blurman watches window events, so a new window of a ruled app is faded as soon as the app creates it, usually before it is first drawn. The glass is added a few milliseconds later, when the window appears. Blurman only changes the window's style from outside the app; it never injects code into other processes.

Apps running as administrator can only be frosted when Blurman runs as administrator too. They show an **Admin** badge in the app list.

## Uninstall

Right-click the tray icon and choose **Exit**, or close the window. Every app goes back to normal. Then:

- **Microsoft Store version:** right-click Blurman in Start and choose **Uninstall**, or remove it in Settings, Apps. That removes its settings and its startup entry too.
- **A copy you built yourself:** if **Start with Windows** is on, turn it off in Settings first (it is the `Blurman` value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`). Delete the folder `blurman.exe` is in, and delete `%APPDATA%\Blurman` to remove your rules and settings too.

## Privacy policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

Blurman makes no network requests. The Microsoft Store keeps it up to date, and a copy you build yourself is updated by building it again.

Blurman collects no personal data. Its rules and settings stay on your PC.

## License

[MIT](LICENSE)
