# Wayland support in Voir

This is the MIT-licensed source of [smithay-clipboard 0.7.3](https://crates.io/crates/smithay-clipboard/0.7.3), patched locally through Cargo so Voir and egui-winit use the same Wayland data device.

[Mutter 50.1](https://github.com/GNOME/mutter/blob/50.1/src/wayland/meta-wayland-data-device.c) selects a single data device for the drag target. A separate drop listener can lose events to the clipboard worker depending on registration order and focus changes. Upstream's clipboard worker ignores those events.

The local changes are in `src/drops.rs`, the module export in `src/lib.rs`, the seat and transfer state in `src/state.rs`, and the `raw-window-handle` dependency. The worker accepts copy-only URI lists, reads after release with a size limit and timeout, and wakes the target window. Voir validates the local file URI and handles the open request.

When upgrading, check `cargo tree -i smithay-clipboard` for one shared copy. On GNOME Wayland, start Voir empty, switch to Files and drag a PNG into Voir. Repeat after changing focus and restarting Voir. Check that clicking the filename in image details still copies its path to another application. With `WAYLAND_DEBUG=client`, expect one `get_data_device` per seat in Voir and a completed URI transfer. Remove the patch when the window backend delivers native drops itself.
