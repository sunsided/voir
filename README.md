# voir

A quiet Rust / egui image viewer. Open a file immediately; discover its neighbors independently. No thumbnail crawler, recursive scan or speculative reads of the rest of your network drive.

```sh
# Rust 1.98+, NASM on x86/x86_64 (AVIF decoder assembly)
cargo run --release --features wayland-dnd -- /path/to/image.jpg
cargo run --release --features wayland-dnd -- --software /path/to/image.jpg
cargo test --features wayland-dnd
```

The `wayland-dnd` feature receives file drops on Wayland through a patched smithay-clipboard (see `Cargo.toml`); winit 0.30 has no Wayland drag and drop of its own. Without the feature, drops work on X11, Windows and macOS only. `task build`, `task run`, `task test` and `task lint` turn it on.

`cargo install voir` installs the latest release from crates.io. That build leaves out `wayland-dnd`, because crates.io can't carry the patched dependency, so files can't be dropped onto it under Wayland; use the `.deb`, AppImage or tarball for that.

The native application uses wgpu for display and CPU workers for decoding, editing and encoding. `--software` selects a CPU adapter: on Linux install Mesa's Vulkan software driver (lavapipe). A graphics card is not required, but a working window system and graphics API implementation are. Windows and macOS use eframe's native backends; those platforms have not yet been exercised here. Linux file dialogs use the desktop portal.

## Install on Linux

Each [release](https://github.com/sunsided/voir/releases) ships, for x86_64 and aarch64:

- **`.deb`** (Ubuntu 22.04 and newer, Debian): `sudo apt install ./voir_<version>-1_amd64.deb`. Adds voir to the application menu and registers it for common image types. Make it the default in GNOME under *Settings → Apps → Default Apps → Photos*, in KDE under *System Settings → Default Applications*, or with `xdg-mime default voir.desktop image/jpeg image/png`.
- **AppImage** (any glibc distribution as new as Ubuntu 22.04): `chmod +x voir-<version>-x86_64.AppImage` and run it. An AppImage does not add a menu entry or file associations itself; use an integration tool such as Gear Lever or AppImageLauncher for that.
- **`tar.gz`** for glibc (`*-linux-gnu`) and for musl distributions such as Alpine (`*-linux-musl`, dynamically linked). On Alpine install the runtime libraries first: `apk add libgcc libxkbcommon wayland-libs-client vulkan-loader`, plus the Mesa Vulkan driver for your GPU (`mesa-vulkan-intel`, `mesa-vulkan-ati`, or `mesa-vulkan-swrast` for software rendering).

To get updates through apt instead, add the signed apt repository (Ubuntu 22.04 and newer, Debian 12 and newer, amd64 and arm64). It carries the latest stable release:

```sh
sudo install -d -m 0755 /etc/apt/keyrings
sudo curl -fsSLo /etc/apt/keyrings/voir-archive-keyring.gpg https://sunsided.github.io/voir/voir-archive-keyring.gpg
sudo tee /etc/apt/sources.list.d/voir.sources > /dev/null <<'EOF'
Types: deb
URIs: https://sunsided.github.io/voir
Suites: stable
Components: main
Signed-By: /etc/apt/keyrings/voir-archive-keyring.gpg
EOF
sudo apt update && sudo apt install voir
```

## Install on Windows

Each release also ships a portable zip for Windows 10 and 11, x64 (`*-x86_64-pc-windows-msvc.zip`) and Arm64 (`*-aarch64-pc-windows-msvc.zip`). Unzip it anywhere and run `voir.exe`: there is no installer, nothing is written to the registry, and no Visual C++ Redistributable is needed. Settings go to `%APPDATA%\voir` (see [Configuration](#configuration)). To open images with voir, choose *Open with → Choose another app → Choose an app on your PC* and pick `voir.exe`.

## Verifying downloads

Each binary embeds its dependency tree ([cargo auditable](https://github.com/rust-secure-code/cargo-auditable)), so `cargo audit bin voir` works on it. The `.cdx.json` next to each download is the CycloneDX SBOM extracted from that binary. Each downloaded file has its own build provenance attestation:

```sh
gh attestation verify voir_<version>-1_amd64.deb --repo sunsided/voir
```

## Controls

| Shortcut | Action |
| --- | --- |
| Ctrl+O / drop a file | Open |
| Left / Right | Previous / next image |
| H / V | Horizontal / vertical flip |
| L / R | Rotate left / right |
| Shift+C | Crop: drag a rectangle, then Apply crop |
| Ctrl+R | Resize in pixels or percent, optional aspect lock |
| Ctrl+L | Toggle pixel rulers and guides. Drag on the image to measure distance and angle. |
| Ctrl+H | Histogram over the image, of the channel in view (RGB when all are shown) |
| Ctrl+P | Palette page for indexed images (PCX, IFF, Stundenglas, Koala): palette, original pixel aspect, index view and palette cycling |
| Ctrl+K, Ctrl+/ or Ctrl+Shift+P | Command palette: type to find any menu action by name, Enter to run it |
| Ctrl+Shift+K | Curves: a master curve and one per channel, in sRGB, linear RGB, Oklab, HSL or HSV, over the image's histogram. Applying is one undo step. Drag the end points sideways to set the black and white levels; drag a point out of the graph to remove it. **Auto** stretches the tonal range. |
| Ctrl+Shift+L | Auto contrast: stretch the tonal range over the full scale, clipping the darkest and brightest 0.1 %, as one undo step |
| Ctrl+M / Ctrl+E | Jump to Overview / EXIF in image details |
| M | Toggle the zoom minimap |
| P | Switch between the spherical and flat views of an Insta360 photo |
| B | Toggle the checkerboard behind transparent pixels |
| Ctrl+0 … Ctrl+5 | View all channels, or only red, green, blue, alpha or luminance. The **Channel** menu also shows Oklab lightness, a, b, chroma and hue, HSL hue, saturation and lightness, and HSV saturation and value. Display only; edits and saving use the full image. |
| Ctrl+Shift+T | Show a single red, green or blue channel in its own color, and hue channels as colors, instead of gray |
| T | Toggle window transparency on supported compositors |
| Tab / Alt | Toggle the menu and status bar. Alt opens the same controls on Windows and Linux |
| Alt+F / E / V / T / P | Open File, Edit, View, Tools or Preferences on Windows and Linux |
| I | Color picker. Click to save and copy a color. Hold Shift for a magnifier. |
| Space + left drag / middle drag | Pan |
| Wheel / pinch | Zoom around the pointer |
| Shift + wheel / Ctrl + wheel | Pan horizontally / vertically |
| F / 1 | Fit / native pixel size |
| Ctrl+Z / Ctrl+Shift+Z | Undo / redo |
| Ctrl+Shift+S | Save as / convert |
| F2 | Rename the file in its folder. The name is shown selected, so it can also be copied; Enter renames, Escape cancels. voir never replaces another file with the new name. |
| Delete | Move the file to the trash after confirming with Enter. The image stays open, so it can still be saved. If the trash refuses the file, voir offers to delete it permanently. |
| S / D / C | In “Keep your changes”, open Save as / discard / cancel |
| F11 | Fullscreen |
| Ctrl+, | Rebind shortcuts (persisted between launches) |
| Escape | Dismiss active tool/window, otherwise close; protect unsaved edits |

Zoomed in, every image pixel is drawn as a sharp square of whole screen pixels: magnified views snap to whole screen pixels per image pixel and sample without smoothing, while reduced views stay smooth. From 4 screen points per pixel a faint grid marks every tenth pixel; from 8 it marks every pixel, with every tenth line stronger. Turn it off with **View → Pixel grid**.

The minimap appears in the lower right when part of the image is outside the canvas. Click or drag in the minimap to recenter the view. The window wraps each image snugly: it takes the image's size, or is scaled down with it to fit the screen, so the image fills it edge to edge; it never gets smaller than its minimum size, 640 × 440 unless [configured](#configuration), so smaller images keep bars. Turn off **View → Resize window to each image** to fit only the first image and keep the window's size while browsing, or **View → Seamless fit** to keep a margin around the image. The View menu's settings are saved in the [configuration file](#configuration). Turn on window transparency and turn off the checkerboard to see the desktop through transparent pixels. These settings affect display only.

Drag down from the top ruler for a horizontal guide or right from the left ruler for a vertical guide. Drag a guide to reposition it or return it to a ruler to remove it. Guides follow the image as you zoom and pan. They stay with the current image when you hide the rulers and never appear in exports.

The picker reads full-resolution pixels and suggests a nearby CSS color name. Hold Shift and move one magnifier cell to step one source pixel, even when zoomed out. Saved swatches retain their RGBA values across files and restarts. Click a swatch to copy it in HEX, RGB or HSL, or click × to remove it. HEX includes alpha.

## Configuration

voir keeps its view settings and the window's minimum size in `config.nova`, a [NOVA](https://novafile.dev/) text file:

| Platform | Path |
| --- | --- |
| Linux | `$XDG_CONFIG_HOME/voir/config.nova`, by default `~/.config/voir/config.nova` |
| macOS | `~/Library/Application Support/voir/config.nova` |
| Windows | `%APPDATA%\voir\config.nova` |

It is created when voir first closes and can be edited by hand while voir is closed:

```
@schema voir-config@1.0.0
view:
  seamless: true        # fit images edge to edge
  resize_window: false  # keep the window's size while browsing
window:
  min_width: 800
  min_height: 600
```

Keys you leave out take their defaults. [`assets/config.novs`](assets/config.novs) is the schema, with every key, its default and its allowed range; Linux packages install it as `/usr/share/voir/config.novs`. Check a file with `nvf validate config.nova --schema config.novs`. When a setting changes in voir, only that key is written back, so your comments and layout stay. A file that does not match the schema is ignored with a warning on standard error and never overwritten.

Keyboard shortcuts and saved colors are still stored with the window state, under `~/.local/share/voir` on Linux.

## Insta360 photos

Dual-fisheye INSP stills and compatible Insta360 DNGs open in an interactive 360° view. Drag to look around, scroll to zoom, and double-click or press F to reset. Press P to inspect the two original lens images. Pixel tools, edits and exports use the flat layout. Undo all edits to make spherical viewing available again.

The viewer projects the two lenses onto a sphere, using embedded lens centers and radii when available. It assumes an upright camera and blends the overlap approximately. Nearby objects can show a seam. The view has no stereoscopic depth or automatic horizon leveling. INSV video is unsupported.

Right-click the image for tools. Use the arrow keys to navigate menus, Enter to select, and Escape to dismiss. Tab keeps its normal focus behavior in dialogs. On macOS use Command in place of Ctrl and the system menu bar for application commands. The Edit menu also offers grayscale, inversion, brightness, contrast and curves. Files on disk change only through an explicit export. Undo retains up to 16 versions within a 256 MiB pixel-history budget.

## Image details

**Overview** shows the current dimensions and aspect ratio alongside the original file properties. Camera, lens, exposure and credit details appear when available. Click the filename to copy its path.

If the source has valid EXIF GPS coordinates, Overview marks them on an offline map. The map uses [Natural Earth 1:50m country boundaries](https://www.naturalearthdata.com/downloads/50m-cultural-vectors/50m-admin-0-countries-2/) (public domain). Only clicking the OpenStreetMap link opens those coordinates in a browser.

**EXIF** groups source fields by directory, including thumbnail tags. **Developer** shows source color and byte order, the current RGBA buffer layout, numeric tag IDs, TIFF types and raw values. Filter either view by name, value, type or hexadecimal ID. Click a value to copy it.

**Copy JSON** includes the current buffer properties and all parsed source tags, including location fields, regardless of the filter. Rationals are exact numerator-denominator pairs. Large arrays over 256 elements and ASCII payloads over 4 KiB are represented by an omission marker. AVIF currently provides image properties only.

## Rendering and responsiveness

- Two decoder workers, one directory worker, a tile worker and background edit/export jobs. Pending image requests are coalesced; generation IDs reject stale results.
- Opening the selected image does not depend on folder discovery. The scanner reads directory names, sorts paths and filters extensions from the codec registry; it never stats entries or opens neighbors. An OS directory read already in flight cannot be interrupted.
- Large images can show an embedded EXIF thumbnail or camera preview during decoding. Once the decoded pixels are available, a display pyramid starts with a whole-image overview and refines the visible region to match zoom and display density. The viewer switches levels only when the entire visible area is ready. This also keeps transparent pixels from blending over earlier levels.
- The pyramid uses 512×512 tiles internally with one-pixel gutters and a 128 MiB texture budget. The worker averages premultiplied colors for smaller levels and preserves original pixels at native size. At most four tiles await upload and at most four are uploaded per UI frame. Very large viewports use a coarser level to stay within budget.
- The full decoded image stays in CPU RAM. Images and resize outputs are limited to 128 megapixels. AVIF, RAW, INSP, PSD and PSB have a 256 MiB encoded input limit. No folder-wide image cache or prefetching.
- PNG exports with **Smaller file** checked run through [oxipng](https://crates.io/crates/oxipng): it drops an unused alpha channel, uses grayscale or a palette where that loses nothing, picks the best row filters and compresses with libdeflate. It starts no new attempt after about 15 seconds, but finishes the one running, so very large images can take longer. The pixels stay identical; files are often several times smaller than a plain PNG. Large images take seconds instead of milliseconds and need a few times their size in memory while being optimized; uncheck Smaller file for a quick, lean save.
- JPEG exports with **Smaller file** checked use [jpeg-encoder](https://crates.io/crates/jpeg-encoder) with Huffman tables fitted to the image: about 5 % smaller at the same quality setting.
- Exports encode beside the destination, flush and sync before replacement. Errors leave the existing destination intact. Existing files require explicit confirmation.

## Formats and extension seam

The viewer opens PNG, JPEG, JPEG XL, WebP, AVIF, GIF, TIFF, BMP, TGA, HDR, OpenEXR, ICO, Netpbm, QOI, DDS, Farbfeld and JPEG-based Insta360 INSP stills within the underlying decoders' supported variants. Animated GIF, WebP and PNG (APNG) play; any edit, or a single-channel view, shows the first frame, which is also what saving writes.

Indexed images from DOS, Amiga and C64 programs open read-only and keep their palette indices:

- PCX (ZSoft): 256-color VGA, 16-color EGA planes, and 1-, 2- and 4-bit images;
- IFF ILBM and PBM (Deluxe Paint, `.lbm`, `.iff`, `.ilbm`), including Extra-Half-Brite, mask planes and `CRNG` color cycling ranges. HAM pictures are not supported;
- *Das Stundenglas* room pictures (`BILDnn.BLD`), with the day and night palettes from a `PALETTEN.BIN` file in the same folder;
- Koala Painter multicolor bitmaps for the C64 (`.koa`, `.kla`), with the Pepto and Colodore palettes from VICE.

Their Palette page (Ctrl+P) chooses the palette, stretches rows to the original screen's pixel aspect, and shows indices as gray levels. Each change is one undo step, so saving writes what is shown. For files with color cycling ranges it plays the cycling, with a speed control and a toggle per range. Cycling is a display effect, so saving writes the unanimated image.

Photoshop PSD and PSB files open read-only using the saved composite, including transparency. If the file lacks a composite, save it in Photoshop with **Maximize Compatibility** enabled. Individual layers are unavailable. Decoded composite channels are limited to 1 GiB.

Camera RAW files (Nikon NEF/NRW, DNG, Sony ARW and Canon CR2) open read-only using [rawler](https://crates.io/crates/rawler) (LGPL-2.1). Camera and compression support depend on the decoder. A camera preview may look different from the final developed image. The viewer develops the sensor data with white balance, demosaicing and sRGB conversion, then applies orientation. Large RAW files can take several seconds and over a gigabyte of working memory. Editing and export use the developed 8-bit image. The original sensor data stays untouched.

Save: PNG, JPEG, WebP (lossless), AVIF, TIFF, BMP, GIF, QOI and TGA. JPEG/AVIF have quality controls; PNG/AVIF offer smaller/slower encoding. JPEG composites alpha onto white.

[`src/codecs.rs`](src/codecs.rs) owns the format registry. Each `Codec` declares a name, extensions, independent optional decoder and encoder callbacks, and supported encoding controls. Dialog filters, directory navigation, load dispatch and export choices all derive from the same registry. Built-ins use `image`, `jxl-oxide` and `avif-decode`.

To add a built-in, add a registry entry and its decoder/encoder callback; viewer widgets and workers need no format-specific branches. `Registry::register` validates additional providers and rejects overlapping capabilities. This is an in-process extension seam, **not a stable binary plugin ABI**. A future plugin host should own library/process lifetimes and translate a versioned protocol into these callbacks; Rust trait objects or structs should not cross a dynamic-library ABI boundary.

## About and licenses

**Help → About voir** shows the version, copyright and the notices bundled crates require, and lists every crate built into voir with its license. The list is `assets/licenses.tsv`, generated by `scripts/licenses.sh` from `cargo tree`; run it after changing dependencies. CI fails when it is out of date.

## Current limits

Animated AVIF shows its first frame only. Editing and display normalize to 8-bit RGBA. HDR tone mapping, wide-gamut/ICC color management and high-bit-depth editing are not implemented. Exports intentionally strip metadata. The inspector shows source tags. JPEG XL is decode-only. HEIC and SVG need additional codecs. WASM, dynamic plugin loading, packaging and platform-specific file associations are not implemented yet.

The tests cover all built-in export roundtrips (including AVIF), alpha handling, failed-export safety, undo state, codec registration, display pyramid coverage, GPS parsing, input controls and folder navigation with 10,000 neighboring files. Actual pCloud/network latency requires measurement on the target mount; local tests do not establish network performance.
