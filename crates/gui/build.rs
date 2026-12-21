fn main() {
    // `native` resolves to the platform style (Fluent on Windows, Cupertino on macOS).
    let config = slint_build::CompilerConfiguration::new().with_style("native".into());
    slint_build::compile_with_config("ui/app.slint", config).unwrap();
}
