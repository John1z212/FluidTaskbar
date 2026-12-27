//! Puts the icon into the program, and the name that Windows shows for it.

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=dock.ico");
    let mut about = winresource::WindowsResource::new();
    about.set_icon("dock.ico").set("ProductName", "FluidTaskbar").set("FileDescription", "FluidTaskbar");
    about.compile()
}
