fn main() {
    // Using proc-macro based UniFFI exports, so we just need to set up scaffolding
    // The uniffi::setup_scaffolding!() macro in lib.rs handles the rest
    uniffi::generate_scaffolding("uniffi/trackrecord.udl").unwrap();
}
