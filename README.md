# Proton gallery

Unofficial desktop app to browse Proton Drive photos, sort them into albums and fix wrong dates.
Not affiliated with Proton.

- **`app/`**: the interface, in Rust with GPUI
- **`helper/`**: a Bun program inside the app that does all Proton access through Proton's own SDK, pinned in `vendor/sdk`

## Build and run on a Mac

```sh
git clone --recurse-submodules https://github.com/khanetor/proton-gallery
cd proton-gallery
bun run app
open "dist/Proton gallery.app"
```

This needs rustup and Bun, not Xcode.

After a rebuild, macOS may ask whether `gallery-helper` can use your keychain, where your Proton session is. Choose
**Always Allow**.

## Saved on this computer

`~/Library/Application Support/com.khanetor.proton-gallery` holds the photo list, thumbnails and previews, **not encrypted**, and
`date-changes.jsonl` with every old date, which Undo uses. The session is in the keychain.
`bun run helper logout` removes all of it.

## Develop

`package.json` sits at the root so the SDK sources in `vendor/` find their packages. Proton's own lockfile
points at a server that is only reachable inside Proton.

```sh
bun run check && bun test helper
cargo test --manifest-path app/Cargo.toml
bun run helper    # lists commands for scanning and changing dates without the app
```

The `driver` feature lets a script click through the app and take screenshots, see `gpui_kit::driver`. Keep the
window in front (`GPUI_KIT_DRIVER_FOREGROUND=1`), because macOS does not redraw hidden windows.

## License

[GPL-3.0](LICENSE)
