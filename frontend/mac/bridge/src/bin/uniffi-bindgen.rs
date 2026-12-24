//! Writes the Swift side of the bridge. build.sh runs it.

fn main() {
    uniffi::uniffi_bindgen_main();
}
