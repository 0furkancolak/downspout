fn main() {
    // Without it `cargo build` does not link on a Mac.
    pyo3_build_config::add_extension_module_link_args();
}
