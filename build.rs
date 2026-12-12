fn main() {
    // Compile the Slint markup into Rust code included via `slint::include_modules!()`.
    slint_build::compile("ui/app.slint").expect("failed to compile ui/app.slint");
}
