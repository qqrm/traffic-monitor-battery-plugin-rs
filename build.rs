//! The native compiler owns the TrafficMonitor C++ ABI; Rust never synthesizes it.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    for path in [
        "native/plugin.cpp",
        "native/battery_ffi.h",
        "native/resource.h",
        "native/plugin.rc",
        "native/PluginDraw.h",
        "native/LogitechMark.h",
        "native/DeviceMarkAssets.h",
        "native/ZapMark.h",
        "native/vendor/PluginInterface.h",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return Err(
            "TrafficMonitor plugins require the MSVC C++ ABI; use a windows-msvc target".into(),
        );
    }
    let version = format!("\"{}\"", env!("CARGO_PKG_VERSION"));
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .file("native/plugin.cpp")
        .include("native")
        .define("UNICODE", None)
        .define("_UNICODE", None)
        .define("WIN32_LEAN_AND_MEAN", None)
        .define("NOMINMAX", None)
        .define("WB_VERSION", Some(version.as_str()))
        .flag("/utf-8")
        .flag("/permissive-")
        .flag("/EHsc")
        .flag("/W4")
        .flag("/analyze")
        .warnings_into_errors(true)
        .compile("trafficmonitor_adapter");
    // msimg32 provides AlphaBlend used by the reused DibSurface/BlendSurface
    // drawing primitives (same as the proven AI-usage and native battery plugins).
    for lib in ["user32", "comctl32", "gdi32", "msimg32"] {
        println!("cargo:rustc-link-lib={lib}");
    }
    let major = env!("CARGO_PKG_VERSION_MAJOR").parse::<u16>()?;
    let minor = env!("CARGO_PKG_VERSION_MINOR").parse::<u16>()?;
    let patch = env!("CARGO_PKG_VERSION_PATCH").parse::<u16>()?;
    let definitions = [
        format!("APP_VERSION_MAJOR={major}"),
        format!("APP_VERSION_MINOR={minor}"),
        format!("APP_VERSION_PATCH={patch}"),
        format!("APP_VERSION_TEXT=\"{}\\0\"", env!("CARGO_PKG_VERSION")),
    ];
    embed_resource::compile("native/plugin.rc", definitions).manifest_required()?;
    Ok(())
}
