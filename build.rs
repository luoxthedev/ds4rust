// Compile l'interface (fichiers .slint) et embarque l'icône, le manifeste
// (styles visuels, DPI) et les infos de version dans ds4rust.exe.
// Si le compilateur de ressources est absent, le build continue sans elles.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into()).with_edition((1, 19));
    slint_build::compile_with_config("ui/main.slint", config).expect("interface Slint invalide");

    println!("cargo:rerun-if-changed=res/ds4rust.rc");
    println!("cargo:rerun-if-changed=res/ds4rust.ico");
    println!("cargo:rerun-if-changed=res/ds4rust.manifest");
    if let Err(e) = embed_resource::compile("res/ds4rust.rc", embed_resource::NONE).manifest_optional() {
        println!("cargo:warning=ressources Windows non embarquées : {e}");
    }
}
