# Windows accessibility adapter

Silah uses [AccessKit's winit adapter 0.34.3](https://github.com/AccessKit/accesskit/tree/6d0a5fef47a2b4a4395b8689eb6db9d35874f7f8/adapters/winit) under the [Apache 2.0 license](LICENSE-APACHE). The upstream crate archive has SHA-256 `0f40e0334712f85951a788509caa660b37a55fe92fd497efc5ce246174d74964`.

egui-winit enables the adapter's default Unix accessibility dependencies on resolution. These pull three discontinued D-Bus packages into Cargo.lock even for a Windows app. The local Cargo patch keeps the Windows UI Automation path. It uses the same maintained upstream libraries for tree updates, events and Windows integration.

The local manifest selects Windows and raw-window-handle 0.6. The adapter's `src/lib.rs` omits configuration for other platforms and handles. Upstream `src/platform_impl/windows.rs` becomes `src/platform_impl.rs` with the 0.6 imports and branch selected. The event handlers and Windows adapter behavior are unchanged.

## On each UI upgrade

1. Try removing the patch from [Cargo.toml](../../Cargo.toml). Resolve the upstream adapter and run `cargo audit --deny unmaintained` on the full lockfile. If the upstream graph is clean, remove this directory and refresh the notices.
2. If the patch is still needed, check the new upstream release and source archive digest. Review the two files against upstream, keep the Windows branch, and update the manifest, license and provenance.
3. Follow the [build and test guide](../../docs/development.md). Run the demo to exercise Windows UI Automation, including opening and closing dialogs with named controls.
