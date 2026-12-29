use winresource::WindowsResource;

const ICON: &str = "../../assets/icon/serenade.ico";

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed={ICON}");
    WindowsResource::new()
        .set_icon(ICON)
        .set("ProductName", "Serenade")
        .set("FileDescription", "Serenade web player")
        .compile_for("serenade-web")
}
